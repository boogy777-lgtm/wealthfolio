//! Process-death tests for the real local archive and its SQLite writer.
#![cfg(unix)]

use std::{
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use rust_decimal::Decimal;
use wealthfolio_core::finam::Candle;
use wealthfolio_storage_sqlite::{
    candle_archive::{finam::M5Day, ArchiveBatch, CandleArchive},
    db::{write_actor::spawn_writer, DbAccess},
};

fn archive(path: &Path) -> CandleArchive {
    let db = DbAccess::plaintext(path.to_str().unwrap());
    db.prepare().unwrap();
    db.run_migrations().unwrap();
    let pool = db.create_pool().unwrap();
    let writer = spawn_writer(pool.as_ref().clone()).unwrap();
    CandleArchive::new(pool, writer)
}

fn batches() -> (M5Day, ArchiveBatch, ArchiveBatch) {
    let day = M5Day::new(false, "ALFA@MISX", "2026-12-28").unwrap();
    let bars: Vec<_> = (0..5)
        .map(|i| {
            let price = Decimal::from(100 + i);
            Candle {
                timestamp: day.start + 36_000 + i64::from(i) * 300,
                open: price,
                high: price,
                low: price,
                close: price,
                volume: Decimal::from(10),
            }
        })
        .collect();
    let partial = day.batch(bars[..3].to_vec(), day.end);
    let mut revised = bars;
    revised[0].open = Decimal::from(110);
    revised[0].high = Decimal::from(110);
    revised[0].low = Decimal::from(110);
    revised[0].close = Decimal::from(110);
    let full = day.batch(revised, day.end + 1);
    (day, partial, full)
}

fn signal_and_pause() -> ! {
    std::fs::write(std::env::var_os("SWARM005_CRASH_READY").unwrap(), b"ready").unwrap();
    loop {
        thread::park();
    }
}

async fn child(stage: std::ffi::OsString) {
    let repo = archive(Path::new(&std::env::var_os("SWARM005_CRASH_DB").unwrap()));
    let (_, _, full) = batches();
    if stage == "before_commit" {
        let calls = AtomicUsize::new(0);
        let _ = repo
            .write_batch(full, move || {
                if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                    signal_and_pause();
                }
                true
            })
            .await;
        panic!("writer returned before the parent killed it");
    }
    assert_eq!(stage, "after_commit");
    repo.write_batch(full, || true).await.unwrap();
    signal_and_pause();
}

fn kill_at_marker(path: &Path, marker: &Path, stage: &str) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "crash::sigkill_before_and_after_commit_recover_idempotently",
            "--nocapture",
        ])
        .env("SWARM005_CRASH_STAGE", stage)
        .env("SWARM005_CRASH_DB", path)
        .env("SWARM005_CRASH_READY", marker)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !marker.exists() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("crash child exited before {stage} marker: {status}");
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            let _ = child.wait();
            panic!("timed out waiting for {stage} marker");
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap(); // On Unix std::process::Child::kill sends SIGKILL.
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(9));
}

fn integrity(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    let result: String = db
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(result, "ok");
}

fn assert_matches(
    actual: &CandleArchive,
    clean: &CandleArchive,
    day: &M5Day,
    batch: &ArchiveBatch,
) {
    let key = &batch.series;
    assert_eq!(
        actual.read(key, day.start, day.end).unwrap(),
        clean.read(key, day.start, day.end).unwrap()
    );
    assert_eq!(
        actual
            .read_at(key, day.start, day.end, Some(day.end))
            .unwrap(),
        clean
            .read_at(key, day.start, day.end, Some(day.end))
            .unwrap()
    );
    assert_eq!(
        actual.coverage(key, day.start, day.end).unwrap(),
        clean.coverage(key, day.start, day.end).unwrap()
    );
    assert_eq!(
        actual.checkpoint(key).unwrap(),
        clean.checkpoint(key).unwrap()
    );
}

#[tokio::test]
async fn sigkill_before_and_after_commit_recover_idempotently() {
    if let Some(stage) = std::env::var_os("SWARM005_CRASH_STAGE") {
        return child(stage).await;
    }
    for stage in ["before_commit", "after_commit"] {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("crash.sqlite");
        let clean_path = directory.path().join("clean.sqlite");
        let marker = directory.path().join("ready");
        let (day, partial, full) = batches();
        let repo = archive(&db_path);
        let clean = archive(&clean_path);
        let first = repo.write_batch(partial.clone(), || true).await.unwrap();
        assert_eq!((first.inserted, first.corrected), (3, 0));
        clean.write_batch(partial.clone(), || true).await.unwrap();
        clean.write_batch(full.clone(), || true).await.unwrap();
        drop(repo);

        kill_at_marker(&db_path, &marker, stage);
        integrity(&db_path);
        let recovered = archive(&db_path);
        let before = recovered.read(&full.series, day.start, day.end).unwrap();
        if stage == "before_commit" {
            assert_eq!(before.len(), 3);
            assert!(before.iter().all(|row| row.revision == 1));
            assert_eq!(
                recovered
                    .coverage(&full.series, day.start, day.end)
                    .unwrap(),
                partial.coverage
            );
            assert_eq!(
                recovered.checkpoint(&full.series).unwrap(),
                partial.checkpoint
            );
        } else {
            assert_eq!(before.len(), 5);
            assert_eq!(before[0].revision, 2);
            assert_matches(&recovered, &clean, &day, &full);
        }

        for attempt in 0..2 {
            let stats = recovered.write_batch(full.clone(), || true).await.unwrap();
            let expected = if stage == "before_commit" && attempt == 0 {
                (2, 1, 2)
            } else {
                (0, 0, 5)
            };
            assert_eq!((stats.inserted, stats.corrected, stats.unchanged), expected);
            assert_matches(&recovered, &clean, &day, &full);
            integrity(&db_path);
        }
    }
}
