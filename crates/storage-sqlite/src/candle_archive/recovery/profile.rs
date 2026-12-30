//! Profile-scoped access to the existing SQLite archive, add-on and demo session.
use super::{
    analytics,
    lifecycle::{Lifecycle, RequestTicket, Scope},
    plan::{plan, Slot, Window},
};
use crate::{
    candle_archive::{finam::M5Day, ArchiveView, CandleArchive, SeriesKey},
    db::DbPool,
    get_connection,
    schema::{addon_storage, app_settings},
    StorageError, WriteHandle,
};
use diesel::prelude::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Instant};
use wealthfolio_core::{
    addons::{AddonService, AddonServiceTrait},
    finam::FinamService,
};

pub const ADDON: &str = "terminal-analytics";
pub const CONFIG: &str = "calculation.v1";
pub const SNAPSHOT: &str = "local.swarm005.snapshot";
pub const OPT_IN: &str = "local.swarm005.consent";
pub const COOLDOWN: &str = "local.swarm005.retry_after";
pub const RECHECK: &str = "local.swarm005.conflict";

pub struct Profile {
    pub pool: Arc<DbPool>,
    pub writer: WriteHandle,
    pub archive: CandleArchive,
    pub gate: Lifecycle,
    pub service: Arc<FinamService>,
    pub addons: Arc<AddonService>,
    pub scope: Scope,
    pub key: SeriesKey,
    pub registry_open: Arc<dyn Fn() -> bool + Send + Sync>,
}

fn compatible(addons: &AddonService) -> bool {
    addons.list_installed_addons().is_ok_and(|list| {
        list.iter().any(|a| {
            a.metadata.id == ADDON
                && a.metadata.is_enabled()
                && a.metadata.version.starts_with("0.3.")
        })
    })
}

fn local(c: &mut SqliteConnection, key: &str, value: &str) -> Result<(), StorageError> {
    diesel::replace_into(app_settings::table)
        .values((
            app_settings::setting_key.eq(key),
            app_settings::setting_value.eq(value),
        ))
        .execute(c)?;
    Ok(())
}

pub fn key(symbol: &str) -> Result<SeriesKey, &'static str> {
    if !matches!(symbol, "ALFA@MISX" | "BETA@MISX") {
        return Err("invalid symbol");
    }
    let mut key = M5Day::new(false, "ALFA@MISX", "2026-12-28")
        .ok_or("invalid symbol")?
        .batch(vec![], 0)
        .series;
    key.instrument = symbol.into();
    key.calendar_version = "swarm-005-v1".into();
    Ok(key)
}

// The digest detects accidental corruption of the complete snapshot, including results.
fn snapshot_digest(snapshot: &Value) -> Option<String> {
    let mut value = snapshot.clone();
    let object = value.as_object_mut()?;
    object.remove("integrity");
    object.remove("freshness");
    Some(hex::encode(Sha256::digest(
        serde_json::to_vec(&value).ok()?,
    )))
}

/// The same profile ID can have another DB after restore and another connection after rotation.
pub(crate) fn scope_id(s: &Scope) -> Value {
    json!([s.profile, s.db, s.connection, s.symbol])
}

impl Profile {
    pub fn new(
        archive: CandleArchive,
        addons: Arc<AddonService>,
        service: Arc<FinamService>,
        gate: Lifecycle,
        scope: Scope,
        registry_open: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Self, &'static str> {
        let key = key(&scope.symbol)?;
        let pool = archive.pool.clone();
        let writer = archive.writer.clone();
        Ok(Self {
            pool,
            writer,
            archive,
            gate,
            service,
            addons,
            scope,
            key,
            registry_open,
        })
    }
    pub fn enabled(&self) -> bool {
        (self.registry_open)() && compatible(&self.addons)
    }
    pub async fn config(&self) -> Option<String> {
        self.addons
            .get_addon_storage_item(ADDON, CONFIG)
            .await
            .ok()
            .flatten()
    }
    pub fn setting(&self, key: &str) -> Option<String> {
        app_settings::table
            .find(key)
            .select(app_settings::setting_value)
            .first(&mut get_connection(&self.pool).ok()?)
            .optional()
            .ok()?
    }
    pub async fn put(&self, key: &'static str, value: String) -> wealthfolio_core::Result<()> {
        self.writer
            .exec(move |conn| Ok(local(conn, key, &value)?))
            .await
    }
    /// Store the host's selection. Enabling is rechecked on the writer queue;
    /// disabling remains possible after the session or registry has closed.
    pub async fn save_selection(&self, value: String, enabled: bool) -> Result<(), &'static str> {
        let ticket = if enabled {
            Some(
                self.service
                    .demo_candle_ticket(&self.scope.symbol)
                    .map_err(|_| "denied")?,
            )
        } else {
            None
        };
        let (service, addons, registry_open) = (
            self.service.clone(),
            self.addons.clone(),
            self.registry_open.clone(),
        );
        let saved = self
            .writer
            .exec(move |conn| {
                if let Some(ticket) = ticket {
                    if !registry_open()
                        || service.check_candle_ticket(&ticket).is_err()
                        || !compatible(&addons)
                    {
                        return Ok(false);
                    }
                }
                local(conn, OPT_IN, &value)?;
                Ok(true)
            })
            .await
            .map_err(|_| "selection write failed")?;
        saved.then_some(()).ok_or("denied")
    }
    pub async fn guarded_put(
        &self,
        key: &'static str,
        value: String,
        ticket: &RequestTicket,
        ms: u64,
    ) -> Result<(), &'static str> {
        let (gate, ticket, registry_open) = (
            self.gate.clone(),
            ticket.clone(),
            self.registry_open.clone(),
        );
        let started = Instant::now();
        let updated = self
            .writer
            .exec(move |conn| {
                match gate.with_valid(
                    &ticket,
                    ms.saturating_add(
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    ),
                    || {
                        if registry_open() {
                            local(conn, key, &value).map(|()| true)
                        } else {
                            Ok(false)
                        }
                    },
                ) {
                    Some(result) => Ok(result?),
                    None => Ok(false),
                }
            })
            .await
            .map_err(|_| "local state write failed")?;
        updated.then_some(()).ok_or("stale")
    }
    pub fn cached(&self) -> Option<Value> {
        if !self.enabled() {
            return None;
        }
        let mut v: Value = serde_json::from_str(&self.setting(SNAPSHOT)?).ok()?;
        if !v.is_object()
            || !v["start"].is_i64()
            || !v["end"].is_i64()
            || !v["a"].is_object()
            || !v["b"].is_object()
            || !v["inputs"].is_string()
        {
            return None;
        }
        if v["integrity"].as_str() != snapshot_digest(&v).as_deref() {
            return None;
        }
        // A restart or another commit may have made this snapshot stale.
        v["freshness"] = json!("last-known");
        (v["scope"] == scope_id(&self.scope)
            && v["key"] == json!(self.key)
            && v["algorithm_version"] == analytics::ALGORITHM_VERSION
            && v["config_schema"] == 1)
            .then_some(v)
    }
    pub async fn view(&self, start: i64, end: i64, now: i64) -> Result<ArchiveView, &'static str> {
        let (repo, k) = (self.archive.clone(), self.key.clone());
        tokio::task::spawn_blocking(move || repo.view(&k, start, end, Some(now)))
            .await
            .map_err(|_| "archive read failed")?
            .map_err(|_| "archive read failed")
    }
    /// Re-read all inputs on the writer connection. A patch to the middle of the
    /// series or a concurrent settings update must invalidate a pending result.
    pub async fn publish(
        &self,
        draft: Draft,
        ticket: &RequestTicket,
        ms: u64,
    ) -> Result<Value, &'static str> {
        let Draft {
            view,
            raw,
            mut snapshot,
            reused,
        } = draft;
        let auth = self
            .service
            .demo_candle_ticket(&self.scope.symbol)
            .map_err(|_| "denied")?;
        let service = self.service.clone();
        snapshot["freshness"] = json!("verified");
        snapshot["integrity"] = json!(snapshot_digest(&snapshot).ok_or("invalid snapshot")?);
        let (gate, admission, k, addons, registry_open) = (
            self.gate.clone(),
            ticket.clone(),
            self.key.clone(),
            self.addons.clone(),
            self.registry_open.clone(),
        );
        let start = snapshot["start"].as_i64().ok_or("invalid snapshot")?;
        let end = snapshot["end"].as_i64().ok_or("invalid snapshot")?;
        let payload = snapshot.to_string();
        let db = self.scope.db.clone();
        let started = Instant::now();
        let saved = self
            .writer
            .exec(move |conn| {
                let now_ms = || {
                    ms.saturating_add(
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    )
                };
                if !(registry_open)()
                    || service.check_candle_ticket(&auth).is_err()
                    || !gate.is_valid(&admission, now_ms())
                {
                    return Ok(false);
                }
                let current = ArchiveView::load(conn, &k, start, end, None)?;
                let config = addon_storage::table
                    .find((ADDON, CONFIG))
                    .select(addon_storage::value)
                    .first::<String>(conn)
                    .optional()
                    .map_err(StorageError::from)?;
                let instance = app_settings::table
                    .find("instance_id")
                    .select(app_settings::setting_value)
                    .first::<String>(conn)
                    .optional()
                    .map_err(StorageError::from)?;
                if current != view || config != raw || instance != Some(db) || !compatible(&addons)
                {
                    return Ok(false);
                }
                if reused {
                    let prior = app_settings::table
                        .find(SNAPSHOT)
                        .select(app_settings::setting_value)
                        .first::<String>(conn)
                        .optional()
                        .map_err(StorageError::from)?;
                    let still_same = prior
                        .as_deref()
                        .and_then(|v| serde_json::from_str::<Value>(v).ok())
                        == serde_json::from_str::<Value>(&payload).ok();
                    return Ok(still_same
                        && registry_open()
                        && service.check_candle_ticket(&auth).is_ok()
                        && gate.is_valid(&admission, now_ms()));
                }
                match gate.with_valid(&admission, now_ms(), || {
                    if registry_open() && service.check_candle_ticket(&auth).is_ok() {
                        local(conn, SNAPSHOT, &payload).map(|()| true)
                    } else {
                        Ok(false)
                    }
                }) {
                    Some(result) => Ok(result?),
                    None => Ok(false),
                }
            })
            .await
            .map_err(|_| "snapshot write failed")?;
        if !saved
            || !self.gate.is_valid(
                ticket,
                ms.saturating_add(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
            )
        {
            return Err("changed inputs");
        }
        Ok(snapshot)
    }
    pub async fn prepare(
        &self,
        start: i64,
        now: i64,
        delay: i64,
        slot: fn(i64) -> Slot,
    ) -> Result<Draft, &'static str> {
        if !self.enabled() {
            return Err("addon unavailable");
        }
        let end = i64::try_from((i128::from(now) - i128::from(delay)).div_euclid(300) * 300)
            .map_err(|_| "time out of range")?;
        let view = self.view(start, end, now).await?;
        let config = self
            .addons
            .get_addon_storage_item(ADDON, CONFIG)
            .await
            .map_err(|_| "config read failed")?;
        let key = self.key.clone();
        let scope = scope_id(&self.scope);
        let cached = self.cached();
        tokio::task::spawn_blocking(move || {
            let starts: Vec<_> = view.rows.iter().map(|r| r.candle.start).collect();
            let rest = plan(now,delay,start,&starts,slot,None)?;
            let intervals = |ws: &[Window]| ws.iter().map(|w| (w.start,w.end)).collect::<Vec<_>>();
            let inputs = (&key,start,end,&config,&view,intervals(&rest.missing),
                intervals(&rest.unknown),intervals(&rest.unavailable),intervals(&rest.unavailable_missing));
            let digest = hex::encode(Sha256::digest(serde_json::to_vec(&inputs).map_err(|_| "invalid inputs")?));
            if let Some(snapshot) = cached.filter(|s| s["inputs"] == digest && s["start"]==start && s["end"]==end) {
                return Ok(Draft {view,raw:config,snapshot,reused:true});
            }
            let output = analytics::calculate(&key,&view.rows,now,slot,config.as_deref())?;
            let mut snapshot = output.compact();
            snapshot["scope"] = scope;
            snapshot["inputs"] = json!(digest);
            snapshot["start"] = json!(start);
            snapshot["end"] = json!(end);
            snapshot["dataThrough"] = json!(view.rows.last().map(|r| r.candle.end));
            let bounds = |windows: &[Window]| {
                json!({"count":windows.len(),"first":windows.first().map(|w| [w.start, w.end])})
            };
            snapshot["missing"] = bounds(&rest.missing);
            snapshot["unknown"] = bounds(&rest.unknown);
            snapshot["unavailable"] = bounds(&rest.unavailable);
            snapshot["unavailableMissing"] = bounds(&rest.unavailable_missing);
            let complete = rest.missing.is_empty() && rest.unknown.is_empty()
                && rest.unavailable_missing.is_empty() && output.gaps.is_empty() && !view.rows.is_empty();
            snapshot["complete"] = json!(complete);
            snapshot["gaps"] = json!({"count":output.gaps.len(),"first":output.gaps.first()});
            Ok(Draft {view,raw:config,snapshot,reused:false})
        }).await.map_err(|_| "calculation failed")?
    }
}

pub struct Draft {
    pub view: ArchiveView,
    pub raw: Option<String>,
    pub snapshot: Value,
    pub reused: bool,
}
