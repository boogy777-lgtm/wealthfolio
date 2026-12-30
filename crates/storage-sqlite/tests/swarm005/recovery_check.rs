//! Linux Rust 1.99.1. Independent integration checks using the installed add-on and SQLCipher in plaintext fixture mode.
#![allow(dead_code)]
use crate::profile as fixture;

use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;
use wealthfolio_storage_sqlite::candle_archive::recovery::{
    demo::{recover, Horizon, Source},
    lifecycle::{Failure, Trigger},
    plan::Slot,
    profile::{key, SNAPSHOT},
};
const SYMBOL: &str = "ALFA@MISX";
const END: i64 = 1798632000;
fn hours(n: i64) -> Horizon {
    Horizon {
        start: END - n * 3600,
        now: END + 55,
        delay: 35,
        slot: |_| Slot::Trading,
        recheck: None,
    }
}
fn source(h: Horizon) -> Source {
    Source::dense(h.start, h.end(), h.slot)
}
async fn installed(dir: &tempfile::TempDir) -> fixture::Profile {
    let p = fixture::Profile::open(dir.path()).await;
    p.install().await;
    p.consent(true).await.unwrap();
    p.activate(true, true);
    p.connect_demo().unwrap();
    p
}
fn process_sample() -> Value {
    let stat = std::fs::read_to_string("/proc/self/status").unwrap();
    let value = |k: &str| {
        stat.lines()
            .find(|line| line.starts_with(k))
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    json!({"rssKiB":value("VmRSS:"),"highWaterKiB":value("VmHWM:"),"threads":value("Threads:"),"fd":std::fs::read_dir("/proc/self/fd").unwrap().count()})
}
#[tokio::test]
async fn checksum_rejects_valid_json_and_recomputes() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let h = hours(1);
    let mut src = source(h);
    let good = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    assert_eq!(good["complete"], true);
    for field in 0..3 {
        let mut bad: Value = serde_json::from_str(&p.setting(SNAPSHOT).unwrap()).unwrap();
        match field {
            0 => bad["a"]["latest"] = json!(9999.99),
            1 => bad["complete"] = json!(false),
            _ => bad["b"]["revision"] = json!(777),
        }
        p.put(SNAPSHOT, bad.to_string()).await.unwrap();
        assert_eq!(p.cached(), None);
        let rebuilt = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
        assert_eq!(rebuilt, good);
    }
    assert_eq!(src.stats.corrected, 0);
    p.writer.shutdown().await;
}
#[tokio::test]
async fn concurrent_manual_and_auto_then_revoke_then_lock() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = installed(&dir).await;
    let h = hours(24);
    let mut first = source(h);
    let mut second = source(h);
    let (a, b) = tokio::join!(
        recover(&p, &mut first, h, Trigger::ColdStart),
        recover(&p, &mut second, h, Trigger::Manual)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(
        (
            first.calls.len() + second.calls.len(),
            first.stats.inserted + second.stats.inserted
        ),
        (2, 288)
    );
    assert!(!p.gate.is_running());
    let before = p.cached().unwrap();
    let mut denied = source(h);
    p.service.set_permissions(false, false, false).unwrap();
    assert!(recover(&p, &mut denied, h, Trigger::Manual).await.is_err());
    assert!(denied.calls.is_empty());
    assert_eq!(p.cached().unwrap(), before);
    let open = Arc::new(AtomicBool::new(true));
    let state = open.clone();
    p.registry_open = Arc::new(move || state.load(Ordering::Acquire));
    p.connect_demo().unwrap();
    open.store(false, Ordering::Release);
    assert!(p.cached().is_none());
    assert!(recover(&p, &mut denied, h, Trigger::Manual).await.is_err());
    assert!(denied.calls.is_empty());
    p.writer.shutdown().await;
}
#[tokio::test]
async fn symbols_are_isolated_after_a_b_a() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = installed(&dir).await;
    let h = hours(1);
    let mut src = source(h);
    let a = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    for (symbol, delta) in [("BETA@MISX", 50), ("ALFA@MISX", 0)] {
        p.gate.invalidate();
        p.scope.symbol = symbol.into();
        p.key = key(symbol).unwrap();
        assert!(p.cached().is_none());
        p.consent(true).await.unwrap();
        p.activate(true, true);
        p.connect_demo().unwrap();
        let mut src = source(h);
        for x in src.bars.values_mut() {
            *x += delta;
        }
        let current = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
        assert_eq!(current["key"]["instrument"], symbol);
        if delta > 0 {
            assert_eq!(src.stats.inserted, 12);
            assert!(
                (current["a"]["latest"].as_f64().unwrap()
                    - a["a"]["latest"].as_f64().unwrap()
                    - 50.)
                    .abs()
                    < 1e-10
            );
        } else {
            assert_eq!(src.stats.inserted, 0);
            assert_eq!(current, a);
        }
    }
    assert!(key("OTHER@MISX").is_err());
    p.writer.shutdown().await;
}
#[tokio::test]
async fn no_response_after_retry_keeps_snapshot_and_allows_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let h = hours(1);
    let mut src = source(h);
    recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    let cached = p.cached();
    for failure in [
        Failure::Timeout,
        Failure::Unavailable503,
        Failure::GatewayTimeout504,
        Failure::Unauthorized,
        Failure::Forbidden,
    ] {
        let mut src = source(h);
        src.faults.extend([failure, failure]);
        assert!(recover(&p, &mut src, h, Trigger::Manual).await.is_err());
        assert_eq!(
            src.calls.len(),
            if failure == Failure::Forbidden { 1 } else { 2 }
        );
        assert_eq!(p.cached(), cached);
        assert!(!p.gate.is_running());
    }
    let mut ok = source(h);
    recover(&p, &mut ok, h, Trigger::NetworkRestored)
        .await
        .unwrap();
    assert_eq!(ok.calls.len(), 1);
    assert_eq!(ok.stats.unchanged, 2);
    assert_eq!(p.cached(), cached);
    p.writer.shutdown().await;
}
#[tokio::test]
async fn repeat_no_data_has_bounded_resources_and_no_duplicate_auto_requests() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let h = hours(1);
    let mut base = source(h);
    let snapshot = recover(&p, &mut base, h, Trigger::ColdStart).await.unwrap();
    assert_eq!(base.stats.inserted, 12);
    let mut samples = Vec::new();
    let mut timings = Vec::new();
    for i in 1..=256 {
        let mut repeat = source(h);
        let started = Instant::now();
        let value = recover(&p, &mut repeat, h, Trigger::Manual).await.unwrap();
        timings.push(started.elapsed().as_micros() as u64);
        assert_eq!(value, snapshot);
        assert_eq!(repeat.calls.len(), 1);
        assert_eq!(
            (
                repeat.stats.unchanged,
                repeat.stats.inserted,
                repeat.stats.corrected
            ),
            (2, 0, 0)
        );
        for cause in [Trigger::ColdStart, Trigger::NetworkRestored] {
            assert!(recover(&p, &mut repeat, h, cause).await.is_err());
            assert_eq!(repeat.calls.len(), 1);
        }
        if i % 32 == 0 {
            samples.push(process_sample());
        }
    }
    timings.sort();
    println!(
        "SOAK {}",
        json!({"cycles":256,"manualRequests":256,"suppressedEvents":512,"insertedAfterSeed":0,"p50_us":timings[127],"p95_us":timings[243],"samplesEvery32":samples})
    );
    let first = &samples[0];
    let last = samples.last().unwrap();
    assert!(last["rssKiB"].as_u64().unwrap() <= first["rssKiB"].as_u64().unwrap() + 4096);
    assert!(last["fd"].as_u64().unwrap() <= first["fd"].as_u64().unwrap() + 2);
    p.writer.shutdown().await;
}
