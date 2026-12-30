//! Host controller QA, Linux Rust 1.99.1. Uses actual production source and SQLite tests' disposable fixture.
#![allow(dead_code)]
use crate::profile as fixture;
#[path = "../../../../apps/tauri/src/commands/finam_m5/host.rs"]
mod host;
use fixture::Profile;
use host::{Controller, Selection};
use serde_json::json;
use std::time::Instant;
use wealthfolio_core::addons::AddonServiceTrait;
use wealthfolio_storage_sqlite::candle_archive::recovery::profile::{key, OPT_IN};
const SYMBOL: &str = "ALFA@MISX";
const END: i64 = 1798632000;
const NOW: i64 = END + 55;
fn lookup(p: &Profile) -> Selection {
    Selection::load(p.setting(OPT_IN), &p.scope.profile, &p.scope.db)
}
async fn installed(dir: &tempfile::TempDir) -> (Profile, Controller, Selection) {
    let mut p = Profile::open(dir.path()).await;
    p.install().await;
    let controller = Controller::default();
    p.gate = controller.gate();
    let mut s = lookup(&p);
    assert!(!s.enabled);
    assert!(controller.admit(&p, &s, true).is_err());
    assert!(controller.status(&p, &s, NOW)["snapshot"].is_null());
    s.enabled = true;
    assert!(s.save(&p).await.is_err());
    p.connect_demo().unwrap();
    s.save(&p).await.unwrap();
    let loaded = lookup(&p);
    assert!(loaded.enabled);
    (p, controller, loaded)
}
#[tokio::test]
async fn host_measure_empty_profile() {
    for days in [1u8, 7, 30] {
        let dir = tempfile::tempdir().unwrap();
        let (p, c, mut s) = installed(&dir).await;
        s.days = days;
        s.save(&p).await.unwrap();
        let start = Instant::now();
        let gen = c.admit(&p, &s, true).unwrap().unwrap();
        c.run(&p, &s, gen, NOW, true).await.unwrap();
        let status = c.status(&p, &s, NOW);
        let elapsed_us = start.elapsed().as_micros();
        let snap = &status["snapshot"];
        assert_eq!(snap["complete"], days != 30);
        assert_eq!(snap["gaps"], if days == 30 { 1 } else { 0 });
        assert_eq!(snap["lastStart"], END - 300);
        assert_eq!(status["running"], false);
        assert_eq!(snap["a"], 107.03710944578066);
        assert_eq!(snap["b"], 107.0);
        let n = if days == 30 {
            8639
        } else {
            288 * i64::from(days)
        };
        let rows = p
            .archive
            .view(&p.key, END - 86400 * i64::from(days), END, None)
            .unwrap()
            .rows;
        assert_eq!(rows.len(), n as usize);
        assert!(rows.iter().all(|r| r.revision == 1));
        let cache_start = Instant::now();
        let prev = Controller::default().status(&p, &s, NOW);
        let cache_us = cache_start.elapsed().as_micros();
        assert_eq!(prev["snapshot"]["fresh"], false);
        assert_eq!(prev["snapshot"]["a"], snap["a"]);
        println!(
            "HOST {}",
            json!({"days":days,"rows":n,"duration_us":elapsed_us,"load_us":cache_us,"gaps":snap["gaps"],"complete":snap["complete"]})
        );
        p.writer.shutdown().await;
    }
}
#[tokio::test]
async fn status_aging_disabled_and_reopening_saved_profile_without_session() {
    let dir = tempfile::tempdir().unwrap();
    let (p, c, s) = installed(&dir).await;
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    assert!(c.admit(&p, &s, false).unwrap().is_none());
    assert_eq!(c.status(&p, &s, NOW)["running"], true);
    c.run(&p, &s, gen, NOW, true).await.unwrap();
    assert_eq!(c.status(&p, &s, NOW)["snapshot"]["fresh"], true);
    assert_eq!(c.status(&p, &s, NOW + 300)["snapshot"]["fresh"], false);
    p.service.set_quotes(false).unwrap();
    assert!(c.admit(&p, &s, true).is_err());
    assert!(!p.service.quotes_enabled());
    p.service.set_quotes(true).unwrap();
    p.addons.toggle_addon("terminal-analytics", false).unwrap();
    assert!(!c.status(&p, &s, NOW)["available"].as_bool().unwrap());
    assert!(c.admit(&p, &s, false).is_err());
    p.addons.toggle_addon("terminal-analytics", true).unwrap();
    p.writer.shutdown().await;
    drop(p);
    let mut p = Profile::open(dir.path()).await;
    let c = Controller::default();
    p.gate = c.gate();
    let s = lookup(&p);
    assert!(s.enabled);
    assert_eq!(c.status(&p, &s, NOW)["snapshot"]["fresh"], false);
    assert!(
        c.admit(&p, &s, true).is_err(),
        "an absent demo key must not silently enable data retrieval"
    );
    assert!(!p.service.quotes_enabled());
    p.writer.shutdown().await;
}
#[tokio::test]
async fn invalidation_rejects_late_claim_and_never_uses_next_gate() {
    let dir = tempfile::tempdir().unwrap();
    let (p, c, s) = installed(&dir).await;
    let stale = c.admit(&p, &s, true).unwrap().unwrap();
    c.invalidate(Some(true));
    assert!(c.admit(&p, &s, false).is_err());
    c.invalidate(Some(false));
    let current = c.admit(&p, &s, true).unwrap().unwrap();
    assert!(c.run(&p, &s, stale, NOW, true).await.is_err());
    assert!(
        p.cached().is_none(),
        "old delayed generation must not publish"
    );
    assert!(p
        .archive
        .view(&p.key, END - 86400, END, None)
        .unwrap()
        .rows
        .is_empty());
    c.run(&p, &s, current, NOW, true).await.unwrap();
    assert!(p.cached().is_some());
    p.writer.shutdown().await;
}
#[tokio::test]
async fn automatic_is_bound_to_profile_and_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let (p, c, s) = installed(&dir).await;
    for raw in [Some("{bad".to_string()), Some("[]".into()), None] {
        assert!(!Selection::load(raw, &p.scope.profile, &p.scope.db).enabled);
    }
    for (profile, db) in [
        ("changed", p.scope.db.as_str()),
        (p.scope.profile.as_str(), "changed"),
    ] {
        let wrong = Selection::load(p.setting(OPT_IN), profile, db);
        assert!(!wrong.enabled);
        assert!(c.admit(&p, &wrong, true).is_err());
    }
    for days in [0u8, 2, 14, 31, 255] {
        let mut bad = s.clone();
        bad.days = days;
        assert!(bad.save(&p).await.is_err());
        assert!(c.admit(&p, &bad, false).is_err());
    }
    let mut disabled = s.clone();
    disabled.enabled = false;
    disabled.save(&p).await.unwrap();
    assert!(!lookup(&p).enabled);
    assert!(c.admit(&p, &disabled, true).is_err());
    let gen = c.admit(&p, &disabled, false).unwrap().unwrap();
    c.run(&p, &disabled, gen, NOW, false).await.unwrap();
    assert!(!lookup(&p).enabled);
    p.writer.shutdown().await;
}
#[tokio::test]
async fn host_synthetic_symbols_do_not_share_a_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, c, mut s) = installed(&dir).await;
    let mut results = Vec::new();
    for sym in ["ALFA@MISX", "BETA@MISX", "ALFA@MISX"] {
        c.invalidate(None);
        p.scope.symbol = sym.into();
        p.key = key(sym).unwrap();
        s.symbol = sym.into();
        s.save(&p).await.unwrap();
        assert!(c.status(&p, &s, NOW)["snapshot"].is_null());
        let gen = c.admit(&p, &s, true).unwrap().unwrap();
        c.run(&p, &s, gen, NOW, true).await.unwrap();
        let value = c.status(&p, &s, NOW)["snapshot"]["a"].as_f64().unwrap();
        results.push(value);
    }
    assert_eq!(results[0], results[2]);
    assert!((results[1] - results[0] - 50.).abs() < 1e-8);
    p.writer.shutdown().await;
}

#[tokio::test]
async fn suspended_mid_run_never_publishes_and_resume_works() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, c, s) = installed(&dir).await;
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    {
        let run = c.run(&p, &s, gen, NOW, true);
        tokio::pin!(run);
        tokio::select! {
            biased;
            _ = &mut run => panic!("expected an in-flight recovery"),
            _ = tokio::task::yield_now()=>{}
        }
        c.invalidate(Some(true));
        assert!(run.await.is_err());
    }
    assert!(p.cached().is_none());
    assert_eq!(c.status(&p, &s, NOW)["running"], false);
    c.invalidate(Some(false));
    p.gate = c.gate();
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    c.run(&p, &s, gen, NOW, true).await.unwrap();
    assert_eq!(c.status(&p, &s, NOW)["snapshot"]["fresh"], true);
    p.writer.shutdown().await;
}

#[tokio::test]
async fn host_managed_settings_changed_a_preserves_b() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, c, s) = installed(&dir).await;
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    c.run(&p, &s, gen, NOW, true).await.unwrap();
    let previous = p.cached().unwrap();
    let mut other = s.clone();
    other.days = 7;
    assert_eq!(c.status(&p, &other, NOW)["snapshot"]["fresh"], false);
    c.invalidate(None);
    p.set_config(&json!({"schema":1,"variants":[
        {"id":"A","revision":2,"stages":[{"id":"first","input":"close","period":2,"method":"EMA"}]},
        {"id":"B","revision":1,"stages":[{"id":"first","input":"close","period":3,"method":"SMA"}]}
    ]}).to_string()).await;
    p.gate = c.gate();
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    c.run(&p, &s, gen, NOW, true).await.unwrap();
    let current = p.cached().unwrap();
    assert_eq!(current["b"], previous["b"]);
    assert_eq!(current["a"]["revision"], 2);
    assert_ne!(current["a"]["latest"], previous["a"]["latest"]);
    assert_ne!(current["inputs"], previous["inputs"]);
    p.writer.shutdown().await;
}

/// Simulate the native store returning only a saved simulator credential.
struct SavedDemo;
impl wealthfolio_core::secrets::SecretStore for SavedDemo {
    fn get_secret(&self, name: &str) -> wealthfolio_core::Result<Option<String>> {
        assert_eq!(name, wealthfolio_core::secrets::FINAM_DEMO_KEY);
        Ok(Some(wealthfolio_core::finam::DEMO_KEY.to_owned()))
    }
    fn set_secret(&self, _: &str, _: &str) -> wealthfolio_core::Result<()> {
        panic!("this flow must not replace the stored demo credential")
    }
    fn delete_secret(&self, _: &str) -> wealthfolio_core::Result<()> {
        panic!("this flow must not delete the stored demo credential")
    }
}
#[tokio::test]
async fn opted_in_profile_reopens_with_last_known_then_fetches_one_new_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (p, c, s) = installed(&dir).await;
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    c.run(&p, &s, gen, NOW, true).await.unwrap();
    let old = c.status(&p, &s, NOW);
    p.writer.shutdown().await;
    drop(c);
    drop(p);
    let mut p = Profile::open(dir.path()).await;
    let c = Controller::default();
    p.gate = c.gate();
    p.service = std::sync::Arc::new(wealthfolio_core::finam::FinamService::new(
        std::sync::Arc::new(SavedDemo),
        p.scope.profile.clone(),
    ));
    let s = lookup(&p);
    assert!(s.enabled);
    assert!(p.service.permissions().is_err());
    let cached = c.status(&p, &s, NOW + 300);
    assert_eq!(cached["snapshot"]["fresh"], false);
    assert_eq!(cached["snapshot"]["a"], old["snapshot"]["a"]);
    assert_eq!(cached["snapshot"]["lastStart"], END - 300);
    let gen = c.admit(&p, &s, true).unwrap().unwrap();
    c.run(&p, &s, gen, NOW + 300, true).await.unwrap();
    let current = c.status(&p, &s, NOW + 300);
    assert_eq!(current["snapshot"]["fresh"], true);
    assert_eq!(current["snapshot"]["lastStart"], END);
    assert_eq!(p.service.permissions().unwrap(), [true, false, false]);
    let archived = p
        .archive
        .view(&p.key, END - 86400, END + 300, None)
        .unwrap();
    assert_eq!(archived.rows.len(), 289);
    assert!(archived.rows.iter().all(|r| r.revision == 1));
    p.writer.shutdown().await;
}
