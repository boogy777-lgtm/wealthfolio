//! SWARM-005-INTEGRATION. One synthetic M5 series, two native calculations and no real network.
mod analytics;
mod crash;
mod host_check;
mod lifecycle;
mod plan;
mod plan_check;
mod profile;
mod recovery;
mod recovery_check;
mod restore;

use lifecycle::{Failure, Start, Trigger};
use plan::{Slot, Window};
use profile::Profile;
use recovery::{recover, Horizon, Source};
use serde_json::json;
use std::io::Write;
use std::time::Instant;
use wealthfolio_core::addons::AddonServiceTrait;

const SYMBOL: &str = "ALFA@MISX";
const DAY: i64 = 86400;
const END: i64 = 1798632000; // 2026-12-30 noon UTC
fn trading(_: i64) -> Slot {
    Slot::Trading
}
fn schedule(t: i64) -> Slot {
    // One simulated Sunday off. Saturday trades. Daily intermission at noon UTC.
    let day = t.div_euclid(DAY);
    if (day + 4).rem_euclid(7) == 0 || (43200..45000).contains(&t.rem_euclid(DAY)) {
        Slot::Break
    } else {
        Slot::Trading
    }
}
fn horizon(start: i64, end: i64) -> Horizon {
    Horizon {
        start,
        now: end + 55,
        delay: 35,
        slot: trading,
        recheck: None,
    }
}
async fn installed(dir: &tempfile::TempDir) -> Profile {
    let p = Profile::open(dir.path()).await;
    p.install().await;
    p.consent(true).await.unwrap();
    p.activate(true, true);
    p
}

fn control() -> (Horizon, Source) {
    let h = horizon(END - 1500, END);
    let mut src = Source::default();
    for (i, c) in [100, 100, 100, 104, 101, 999].into_iter().enumerate() {
        src.bars.insert(h.start + 300 * i as i64, c);
    }
    (h, src)
}

fn config(period: u32, revision: u32, chain: bool) -> String {
    let mut stages = vec![json!({"id":"first","method":"EMA","input":"close","period":period})];
    if chain {
        stages.push(json!({"id":"next","method":"SMA","input":"first","period":2}));
    }
    json!({"schema":1,"variants":[{"id":"A","revision":revision,"stages":stages},{"id":"B","revision":1,
    "stages":[{"id":"first","method":"SMA","period":3,"input":"close"}]}]}).to_string()
}

async fn emit(p: &Profile, h: Horizon, label: &str, period: u32, chain: bool, reset: &[usize]) {
    let view = p.view(h.start, h.end(), h.now).await;
    let closes: Vec<_> = view
        .rows
        .iter()
        .map(|r| r.candle.close.to_string().parse::<f64>().unwrap())
        .collect();
    let result = analytics::calculate(
        &p.key,
        &view.rows,
        h.now,
        h.slot,
        p.config().await.as_deref(),
    )
    .unwrap();
    let a: Vec<_> = result.a.stages[if chain { "next" } else { "first" }]
        .iter()
        .map(|x| x.value)
        .collect();
    let b: Vec<_> = result.b.stages["first"].iter().map(|x| x.value).collect();
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::var("WF005_ROWS").unwrap())
        .unwrap();
    let timestamps: Vec<_> = view.rows.iter().map(|row| row.candle.start).collect();
    let series = json!({"case":label,"periodA":period,"chain":chain,"close":closes,"a":a,"b":b,"reset":reset,"utc":timestamps});
    writeln!(out, "{series}").unwrap();
}

#[tokio::test]
async fn control_restart_offline_settings_and_disable() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let (h, mut src) = control();
    let base = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    assert_eq!(base["a"]["latest"], 101.5);
    assert!((base["b"]["latest"].as_f64().unwrap() - 305. / 3.).abs() < 1e-9);
    assert_eq!(src.stats.inserted, 5);
    assert_eq!(base["complete"], true);
    assert_eq!(base["dataThrough"], END);
    assert!(
        p.prepare(h.start, h.now, h.delay, h.slot)
            .await
            .unwrap()
            .reused
    );
    emit(&p, h, "WF06", 3, false, &[0]).await;
    let previous = p.cached().unwrap();
    assert_eq!(previous["freshness"], "last-known");
    assert_eq!(base["freshness"], "verified");
    p.writer.shutdown().await;
    drop(p);
    let p = Profile::open(dir.path()).await;
    p.activate(false, true);
    assert_eq!(p.cached(), Some(previous));
    assert_eq!(
        recover(&p, &mut src, h, Trigger::ColdStart).await,
        Err("not admitted")
    );
    assert_eq!(src.calls.len(), 1);
    assert!(!p.service.quotes_enabled());
    p.gate.set_online(true);
    p.set_config(&config(2, 2, false)).await;
    let next = recover(&p, &mut src, h, Trigger::NetworkRestored)
        .await
        .unwrap();
    assert_eq!(next["b"], base["b"]);
    assert!((next["a"]["latest"].as_f64().unwrap() - 101.5555555556).abs() < 1e-9);
    assert_eq!(next["a"]["revision"], 2);
    emit(&p, h, "A2", 2, false, &[0]).await;
    p.set_config(&config(3, 3, true)).await;
    let chain = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
    assert_eq!(chain["a"]["latest"], 101.75);
    emit(&p, h, "chain", 3, true, &[0]).await;
    p.set_config("{bad").await;
    assert_eq!(
        recover(&p, &mut src, h, Trigger::Manual).await,
        Err("invalid config")
    );
    assert_eq!(p.config().await.as_deref(), Some("{bad"));
    assert_eq!(p.cached().unwrap()["a"]["latest"], 101.75);
    p.addons.toggle_addon("terminal-analytics", false).unwrap();
    assert!(p.cached().is_none());
    let count = src.calls.len();
    assert_eq!(
        recover(&p, &mut src, h, Trigger::Manual).await,
        Err("addon unavailable")
    );
    assert_eq!(count, src.calls.len());
    p.addons
        .uninstall_addon("terminal-analytics")
        .await
        .unwrap();
    assert!(p.config().await.is_none());
}

#[tokio::test]
async fn consent_missing_changed_revoked_and_restored() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Profile::open(dir.path()).await;
    p.install().await;
    let (h, mut src) = control();
    for (allow, store) in [(false, true), (true, false), (false, false)] {
        if allow {
            p.consent(true).await.unwrap();
        }
        p.activate(true, store);
        assert!(recover(&p, &mut src, h, Trigger::ColdStart).await.is_err());
    }
    assert!(p.cached().is_none());
    p.scope.connection = "rotated".into();
    p.activate(true, true);
    assert!(recover(&p, &mut src, h, Trigger::ColdStart).await.is_err());
    p.consent(true).await.unwrap();
    p.put("instance_id", "restored".into()).await.unwrap();
    p.writer.shutdown().await;
    drop(p);
    let p = Profile::open(dir.path()).await;
    p.activate(true, true);
    assert!(recover(&p, &mut src, h, Trigger::ColdStart).await.is_err());
    assert!(src.calls.is_empty());
    assert!(!p.service.quotes_enabled());
    p.consent(true).await.unwrap();
    p.activate(true, true);
    recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    p.consent(false).await.unwrap();
    p.activate(true, true);
    assert!(recover(&p, &mut src, h, Trigger::Manual).await.is_err());
    assert_eq!(src.calls.len(), 1);
    assert!(p.cached().is_some());
}

#[tokio::test]
async fn transient_errors_and_persistent_rate_limit() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let (h, mut src) = control();
    src.faults
        .extend([Failure::Unauthorized, Failure::Unavailable503]);
    assert!(recover(&p, &mut src, h, Trigger::ColdStart).await.is_err());
    assert_eq!((src.calls.len(), src.renewals), (2, 1));
    src.faults.push_back(Failure::GatewayTimeout504);
    recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
    assert_eq!(src.calls.len(), 4);
    let previous = p.cached();
    src.faults.push_back(Failure::Forbidden);
    assert!(recover(&p, &mut src, h, Trigger::Manual).await.is_err());
    assert_eq!(src.calls.len(), 5);
    let until_ms = src.elapsed_ms + 90000;
    src.faults.push_back(Failure::RateLimited { until_ms });
    assert_eq!(
        recover(&p, &mut src, h, Trigger::Manual).await,
        Err("cooldown")
    );
    p.writer.shutdown().await;
    drop(p);
    let p = Profile::open(dir.path()).await;
    p.activate(true, true);
    assert_eq!(
        recover(
            &p,
            &mut src,
            Horizon {
                now: h.now + 89,
                ..h
            },
            Trigger::ColdStart
        )
        .await,
        Err("cooldown")
    );
    assert_eq!(p.cached(), previous);
    assert_eq!(src.calls.len(), 6);
    recover(
        &p,
        &mut src,
        Horizon {
            now: h.now + 90,
            ..h
        },
        Trigger::ColdStart,
    )
    .await
    .unwrap();
    assert_eq!(src.calls.len(), 7);
}

#[tokio::test]
async fn same_second_conflict_late_patch_and_optimistic_publication() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let (h, mut src) = control();
    recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    let old = p.cached().unwrap();
    src.bars.insert(h.start + 300, 107);
    let later = Horizon {
        now: h.now + 1,
        ..h
    };
    recover(&p, &mut src, later, Trigger::Manual).await.unwrap();
    assert_eq!(src.stats.corrected, 0);
    let check = Window {
        start: h.start,
        end: h.start + 600,
    };
    assert_eq!(
        recover(
            &p,
            &mut src,
            Horizon {
                recheck: Some(check),
                ..h
            },
            Trigger::Manual
        )
        .await,
        Err("ambiguous revision")
    );
    assert_eq!(p.cached(), Some(old.clone()));
    assert_eq!(p.view(h.start, END, h.now).await.rows[1].revision, 1);
    let saved = src.bars.remove(&(h.start + 300)).unwrap();
    assert_eq!(
        recover(&p, &mut src, later, Trigger::Manual).await,
        Err("conflict unresolved")
    );
    assert_eq!(p.cached(), Some(old.clone()));
    src.bars.insert(h.start + 300, saved);
    let patch = recover(&p, &mut src, later, Trigger::Manual).await.unwrap();
    assert_eq!(src.stats.corrected, 1);
    assert_ne!(patch["inputs"], old["inputs"]);
    assert_ne!(patch["a"]["latest"], old["a"]["latest"]);
    assert_eq!(p.view(h.start, END, h.now).await.rows[1].revision, 1);
    assert_eq!(p.view(h.start, END, later.now).await.rows[1].revision, 2);
    // Pause publication, mutate a non-tail row, and ensure the old result cannot win.
    p.set_config(&config(2, 2, false)).await;
    let mut newest = Horizon {
        now: h.now + 2,
        ..h
    };
    let draft = p
        .prepare(h.start, newest.now, h.delay, h.slot)
        .await
        .unwrap();
    assert_eq!(draft.snapshot["a"]["revision"], 2);
    let Start::Started(run) = p.gate.start(Trigger::Manual, 0) else {
        panic!()
    };
    let req = p.gate.begin_request(&run, 0).unwrap();
    src.bars.insert(h.start + 600, 103);
    let batch = src
        .page(
            Window {
                start: h.start + 600,
                end: h.start + 900,
            },
            newest.now,
        )
        .unwrap();
    p.archive.write_batch(batch, || true).await.unwrap();
    assert_eq!(p.publish(draft, &req, 5).await, Err("changed inputs"));
    let draft = p
        .prepare(h.start, newest.now, h.delay, h.slot)
        .await
        .unwrap();
    p.set_config(&config(3, 3, false)).await;
    assert_eq!(p.publish(draft, &req, 6).await, Err("changed inputs"));
    p.gate.invalidate();
    p.writer.shutdown().await;
    drop(p);
    let p = Profile::open(dir.path()).await;
    assert_eq!(p.cached().unwrap()["inputs"], patch["inputs"]);
    p.activate(true, true);
    newest.now += 1;
    let recovered = recover(&p, &mut src, newest, Trigger::ColdStart)
        .await
        .unwrap();
    assert_ne!(recovered["inputs"], patch["inputs"]);
    assert_eq!(recovered["a"]["revision"], 3);
    emit(&p, newest, "corrected", 3, false, &[0]).await;
}

#[tokio::test]
async fn recover_24h_7d_30d_and_compare_clean_final_state() {
    for days in [1, 7, 30] {
        let dir = tempfile::tempdir().unwrap();
        let p = installed(&dir).await;
        let slot: fn(i64) -> Slot = if days == 7 { schedule } else { trading };
        let h = Horizon {
            slot,
            ..horizon(END - days * DAY - 600, END)
        };
        let mut src = Source::dense(h.start, END, slot);
        let seed = Window {
            start: h.start,
            end: h.start + 600,
        };
        let prefix = src.page(seed, seed.end).unwrap();
        p.archive
            .write_batch(prefix.clone(), || true)
            .await
            .unwrap();
        let hole = END - DAY - 2700;
        let restore = if days == 7 {
            Some(src.bars.remove(&hole).unwrap())
        } else {
            None
        };
        let started = Instant::now();
        let first = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
        let duration = started.elapsed();
        let initial_calls = src.calls.len();
        let hwm = std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let initial = p.view(h.start, END, h.now).await;
        assert!(initial
            .rows
            .iter()
            .all(|r| r.candle.end <= END && r.revision == 1));
        assert_eq!(initial.rows[0].candle.start, h.start);
        assert!(src
            .calls
            .iter()
            .all(|w| w.start.div_euclid(DAY) == (w.end - 1).div_euclid(DAY)
                && w.start >= h.now - 30 * DAY
                && w.end <= END));
        assert_eq!(
            src.calls.len(),
            match days {
                1 => 2,
                7 => 7,
                _ => 31,
            }
        );
        let size = |name| {
            std::fs::metadata(dir.path().join(name))
                .map(|m| m.len())
                .unwrap_or(0)
        };
        println!(
            "METRICS {}",
            json!({"days":days,"requests":src.calls.len(),"rows":initial.rows.len(),
        "inserted":src.stats.inserted,"overlap":src.stats.unchanged,"corrections":src.stats.corrected,
        "duration_us":duration.as_micros(),"process_hwm_kib":hwm,"prepare_us":src.prepare_us,"publish_us":src.publish_us,"mock_us":src.mock_us,"archive_write_us":src.writes_us,
        "db":size("test.db"),"wal":size("test.db-wal"),"snapshot":first.to_string().len()})
        );
        if days == 30 {
            assert_eq!(first["complete"], false);
            assert_eq!(
                first["unavailable"]["first"],
                json!([h.start, END - 30 * DAY + 300])
            );
            assert_eq!(
                first["unavailableMissing"]["first"],
                json!([END - 30 * DAY, END - 30 * DAY + 300])
            );
            assert_eq!(initial.rows.len(), 8641);
            // The local prefix predates provider depth. One inaccessible slot is missing.
            emit(&p, h, "30d", 3, false, &[0, 2]).await;
        } else if days == 7 {
            assert_eq!(first["missing"]["first"], json!([hole, hole + 300]));
            assert_eq!(first["complete"], false);
            let reset = initial.rows.partition_point(|r| r.candle.start < hole);
            emit(&p, h, "7d-gap", 3, false, &[0, reset]).await;
            src.bars.insert(hole, restore.unwrap());
            let fixed = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
            assert_eq!(fixed["complete"], true);
            assert_eq!(fixed["a"]["available"], initial.rows.len() + 1);
            emit(&p, h, "7d-healed", 3, false, &[0]).await;
        } else {
            assert_eq!(first["complete"], true);
            assert_eq!(initial.rows.len(), 290);
            assert_eq!(src.stats.unchanged, 2);
            emit(&p, h, "24h", 3, false, &[0]).await;
        }
        let current = p.view(h.start, END, h.now).await;
        let repeat = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
        assert_eq!(current, p.view(h.start, END, h.now).await);
        assert_eq!(src.stats.corrected, 0);
        // Replay the exact journal with original availability times and compare revisions too.
        let replay_dir = tempfile::tempdir().unwrap();
        let replay = installed(&replay_dir).await;
        replay.archive.write_batch(prefix, || true).await.unwrap();
        for (index, &w) in src.calls.clone().iter().enumerate() {
            if days == 7 && index == 0 {
                src.bars.remove(&hole);
            }
            if days == 7 && index == initial_calls {
                src.bars.insert(hole, restore.unwrap());
            }
            replay
                .archive
                .write_batch(src.page(w, h.now).unwrap(), || true)
                .await
                .unwrap();
        }
        let same_journal = replay
            .prepare(h.start, h.now, h.delay, h.slot)
            .await
            .unwrap();
        assert_eq!(current, same_journal.view);
        for field in [
            "inputs",
            "a",
            "b",
            "complete",
            "gaps",
            "missing",
            "unknown",
            "unavailableMissing",
        ] {
            assert_eq!(
                same_journal.snapshot[field], repeat[field],
                "replay mismatch in {field}"
            );
        }
        // Same information set, different order and partition of arrival.
        let other = tempfile::tempdir().unwrap();
        let clean = installed(&other).await;
        if days == 30 {
            src.bars.remove(&(END - 30 * DAY));
        }
        for start in (h.start..END).step_by(DAY as usize) {
            let w = Window {
                start,
                end: (start + DAY).min(END),
            };
            clean
                .archive
                .write_batch(src.page(w, h.now).unwrap(), || true)
                .await
                .unwrap();
        }
        let reference = clean
            .prepare(h.start, h.now, h.delay, h.slot)
            .await
            .unwrap();
        assert_eq!(reference.view.coverage, current.coverage);
        assert_eq!(reference.view.checkpoint, current.checkpoint);
        assert_eq!(reference.view.rows.len(), current.rows.len());
        for (lhs, rhs) in reference.view.rows.iter().zip(&current.rows) {
            let mut l = lhs.candle.clone();
            l.available_at = rhs.candle.available_at;
            assert_eq!(l, rhs.candle);
        }
        for kind in ["a", "b"] {
            let expected = &reference.snapshot[kind];
            let got = &repeat[kind];
            assert_eq!(expected["status"], got["status"]);
            assert!(
                (expected["latest"].as_f64().unwrap() - got["latest"].as_f64().unwrap()).abs()
                    < 1e-9
            );
        }
        assert_eq!(reference.snapshot["complete"], repeat["complete"]);
        if days == 30 {
            // The final old slot was already on disk in a second profile.
            let t = END - 30 * DAY;
            let stored = Source::dense(t, t + 300, trading)
                .page(
                    Window {
                        start: t,
                        end: t + 300,
                    },
                    t + 300,
                )
                .unwrap();
            clean.archive.write_batch(stored, || true).await.unwrap();
            let kept = clean
                .prepare(h.start, h.now, h.delay, h.slot)
                .await
                .unwrap();
            assert_eq!(kept.snapshot["complete"], true);
            assert_eq!(kept.snapshot["unavailableMissing"]["count"], 0);
        }
    }
}

#[tokio::test]
async fn stale_cache_calendar_disabled_and_distinct_series() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let (h, mut src) = control();
    let ok = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    let reused = p.prepare(h.start, h.now, h.delay, h.slot).await.unwrap();
    assert!(reused.reused);
    let unknown = p
        .prepare(h.start, h.now, h.delay, |t| {
            if t == END - 600 {
                Slot::Unknown
            } else {
                Slot::Trading
            }
        })
        .await
        .unwrap();
    assert!(!unknown.reused);
    assert_eq!(unknown.snapshot["complete"], false);
    assert_eq!(unknown.snapshot["a"]["status"], "unconfirmed");
    let Start::Started(run) = p.gate.start(Trigger::Manual, 100) else {
        panic!()
    };
    let ticket = p.gate.begin_request(&run, 110).unwrap();
    p.set_config(&config(2, 2, false)).await;
    assert_eq!(p.publish(reused, &ticket, 120).await, Err("changed inputs"));
    let draft = p.prepare(h.start, h.now, h.delay, h.slot).await.unwrap();
    p.addons.toggle_addon("terminal-analytics", false).unwrap();
    assert_eq!(p.publish(draft, &ticket, 130).await, Err("changed inputs"));
    p.addons.toggle_addon("terminal-analytics", true).unwrap();
    assert_eq!(p.cached().unwrap()["inputs"], ok["inputs"]);
    let mut another = p.key.clone();
    another.interval = "D1".into();
    assert!(p
        .archive
        .view(&another, h.start, END, None)
        .unwrap()
        .rows
        .is_empty());
    let mut different = p.key.clone();
    different.instrument = "BETA@MISX".into();
    assert!(p
        .archive
        .view(&different, h.start, END, None)
        .unwrap()
        .rows
        .is_empty());
    let batch = src
        .page(
            Window {
                start: h.start,
                end: END,
            },
            h.now,
        )
        .unwrap();
    let gate = p.gate.clone();
    let scope = p.scope.clone();
    let count = std::sync::atomic::AtomicUsize::new(0);
    // Change the selection A → B → A after admission but before the last guard.
    let mut corrected = batch;
    corrected.candles[0].available_at += 10;
    corrected.candles[0].high += rust_decimal::Decimal::ONE;
    let result = p
        .archive
        .write_batch(corrected, move || {
            if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                let mut other = scope.clone();
                other.symbol = "BETA@MISX".into();
                gate.select(other, true);
                gate.select(scope.clone(), true);
            }
            gate.is_valid(&ticket, 150)
        })
        .await;
    assert!(result.is_err());
    let view = p.archive.view(&p.key, h.start, END, None).unwrap();
    assert!(view.rows.iter().all(|r| r.revision == 1));
    assert_eq!(view.checkpoint, Some(END));
}

#[tokio::test]
async fn no_candles_future_rows_bad_response_and_failed_consent() {
    let dir = tempfile::tempdir().unwrap();
    let p = installed(&dir).await;
    let (h, src) = control();
    let mut empty = Source::default();
    let first = recover(&p, &mut empty, h, Trigger::ColdStart)
        .await
        .unwrap();
    assert_eq!(first["complete"], false);
    assert_eq!(first["a"]["status"], "warming");
    assert_eq!(first["missing"]["first"], json!([h.start, END]));
    assert!(first["dataThrough"].is_null());
    let batch = src
        .page(
            Window {
                start: h.start,
                end: END,
            },
            h.now + 100,
        )
        .unwrap();
    p.archive.write_batch(batch, || true).await.unwrap();
    let draft = p.prepare(h.start, h.now, h.delay, h.slot).await.unwrap();
    assert!(draft.view.rows.is_empty());
    assert_eq!(draft.snapshot["complete"], false);
    assert_eq!(p.view(h.start, END, h.now + 100).await.rows.len(), 5);
    assert!(wealthfolio_core::finam::decode_m5_page(
        &vec![0; 2 * 1024 * 1024 + 1],
        SYMBOL,
        h.start,
        END
    )
    .is_err());
    let wrong = br#"{"symbol":"BETA@MISX","bars":[]}"#;
    assert!(wealthfolio_core::finam::decode_m5_page(wrong, SYMBOL, h.start, END).is_err());
    p.consent(false).await.unwrap();
    p.writer.shutdown().await;
    assert!(p.consent(true).await.is_err());
    p.activate(true, true);
    assert_eq!(p.gate.start(Trigger::ColdStart, 0), Start::Blocked);
}

#[tokio::test]
async fn corrupt_snapshot_rebuild_and_no_cross_profile_result() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = installed(&dir).await;
    let (h, mut src) = control();
    let expected = recover(&p, &mut src, h, Trigger::ColdStart).await.unwrap();
    for invalid in ["[]", "17", "{", r#"{"key":null}"#] {
        p.put("local.swarm005.snapshot", invalid.into())
            .await
            .unwrap();
        assert!(p.cached().is_none());
        let next = recover(&p, &mut src, h, Trigger::Manual).await.unwrap();
        assert_eq!(next, expected);
    }
    p.scope.profile = "other-profile".into();
    p.activate(true, true);
    assert!(p.cached().is_none());
    let before = src.calls.len();
    assert_eq!(
        recover(&p, &mut src, h, Trigger::ColdStart).await,
        Err("not admitted")
    );
    assert_eq!(src.calls.len(), before);
}
