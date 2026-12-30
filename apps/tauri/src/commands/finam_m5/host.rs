//! Per-profile admission for the offline M5 simulator. No window, iframe or
//! timer owns the calculation. A stopped generation cannot publish on return.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Mutex;
use wealthfolio_storage_sqlite::candle_archive::recovery::{
    demo::{recover, Horizon, Source},
    lifecycle::{Lifecycle, Trigger},
    plan::Slot,
    profile::Profile,
};

const DELAY: i64 = 35;
const STEP: i64 = 300;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub symbol: String,
    pub days: u8,
    pub enabled: bool,
    pub profile: String,
    pub db: String,
}

impl Selection {
    pub fn valid(&self) -> bool {
        matches!(self.symbol.as_str(), "ALFA@MISX" | "BETA@MISX") && matches!(self.days, 1 | 7 | 30)
    }

    pub fn load(raw: Option<String>, profile: &str, db: &str) -> Self {
        raw.and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .filter(|s| s.valid() && s.profile == profile && s.db == db)
            .unwrap_or_else(|| Self {
                profile: profile.to_owned(),
                db: db.to_owned(),
                enabled: false,
                symbol: "ALFA@MISX".to_owned(),
                days: 1,
            })
    }

    pub async fn save(&self, p: &Profile) -> Result<(), &'static str> {
        if !self.valid() || self.profile != p.scope.profile || self.db != p.scope.db {
            return Err("invalid_input");
        }
        if self.enabled
            && (!p.enabled() || !p.service.quotes_enabled() || p.service.is_read_only_build())
        {
            return Err("forbidden");
        }
        p.save_selection(
            serde_json::to_string(self).map_err(|_| "invalid_input")?,
            self.enabled,
        )
        .await
        .map_err(|_| "internal_error")
    }
}

#[derive(Default)]
struct State {
    gate: Option<Lifecycle>,
    suspended: bool,
    verified: Option<String>,
    generation: u64,
    busy: bool,
}

#[derive(Default)]
pub struct Controller {
    state: Mutex<State>,
}

impl Controller {
    // A distinct gate per request prevents a delayed future from borrowing a
    // newly selected symbol's permission after A → B → A.
    pub fn gate(&self) -> Lifecycle {
        Lifecycle::new()
    }

    pub fn invalidate(&self, suspended: Option<bool>) {
        let mut state = self.state.lock().expect("M5 state poisoned");
        if let Some(value) = suspended {
            state.suspended = value;
            if !value {
                return;
            }
        }
        state.generation = state.generation.wrapping_add(1);
        state.busy = false;
        state.verified = None;
        if let Some(gate) = state.gate.take() {
            gate.invalidate();
        }
    }

    pub fn status(&self, p: &Profile, selection: &Selection, now: i64) -> Value {
        let available = p.enabled();
        let cached = available.then(|| p.cached()).flatten();
        let state = self.state.lock().expect("M5 state poisoned");
        let snapshot = cached.map(|v| {
            let count = |key: &str| v[key]["count"].as_u64().unwrap_or_default();
            let fresh = state.verified.is_some()
                && state.verified.as_deref() == v["integrity"].as_str()
                && v["end"].as_i64() == Some(end(now))
                && v["start"].as_i64() == Some(end(now) - 86_400 * i64::from(selection.days));
            json!({
                "validUntil": v["end"].as_i64().map(|t| t + STEP + DELAY),
                "asOf": v["as_of"], "lastStart": v["dataThrough"].as_i64().map(|t| t-STEP),
                "complete": v["complete"], "fresh": fresh,
                "gaps": count("missing")+count("unavailableMissing")+count("unknown"),
                "a": v["a"]["latest"], "b": v["b"]["latest"]
            })
        });
        json!({
            "available": available, "running": state.busy, "enabled": selection.enabled && available,
            "days": selection.days, "symbol": selection.symbol, "snapshot": snapshot
        })
    }

    // Called with the existing Finam transition lock. Release it before the
    // first archive await so stop/lock/revocation can invalidate this attempt.
    pub fn admit(
        &self,
        p: &Profile,
        s: &Selection,
        automatic: bool,
    ) -> Result<Option<u64>, &'static str> {
        if !s.valid()
            || p.service.is_read_only_build()
            || !p.enabled()
            || (automatic && !s.enabled)
            || s.profile != p.scope.profile
            || s.db != p.scope.db
            || s.symbol != p.scope.symbol
        {
            return Err("forbidden");
        }
        let mut state = self.state.lock().map_err(|_| "internal_error")?;
        if state.suspended {
            return Err("conflict");
        }
        if state.busy {
            return Ok(None);
        }
        // Only a previously opted-in demo can restore a disconnected session.
        // Never elevate an explicitly connected session with quotes disabled.
        if automatic && p.service.permissions().is_err() {
            p.service.connect(None).map_err(|_| "unauthorized")?;
            p.service.set_quotes(true).map_err(|_| "forbidden")?;
        }
        p.service
            .demo_candle_ticket(&s.symbol)
            .map_err(|_| "forbidden")?;
        state.gate = Some(p.gate.clone());
        p.gate.select(p.scope.clone(), true);
        p.gate.set_online(true);
        p.gate.set_foreground(true);
        state.verified = None;
        state.busy = true;
        state.generation = state.generation.wrapping_add(1);
        Ok(Some(state.generation))
    }

    pub async fn run(
        &self,
        p: &Profile,
        s: &Selection,
        generation: u64,
        now: i64,
        automatic: bool,
    ) -> Result<(), &'static str> {
        if self.state.lock().map_err(|_| "internal_error")?.generation != generation {
            return Err("conflict");
        }
        let horizon = Horizon {
            start: end(now) - 86_400 * i64::from(s.days),
            now,
            delay: DELAY,
            slot: |_| Slot::Trading,
            recheck: None,
        };
        let trigger = if automatic {
            Trigger::ColdStart
        } else {
            Trigger::Manual
        };
        let mut source = Source::dense(horizon.start, horizon.end(), horizon.slot);
        if s.symbol == "BETA@MISX" {
            for price in source.bars.values_mut() {
                *price += 50;
            }
        }
        let result = recover(p, &mut source, horizon, trigger).await;
        let mut state = self.state.lock().map_err(|_| "internal_error")?;
        if state.generation != generation {
            return Err("conflict");
        }
        state.busy = false;
        let snapshot = result.map_err(|error| match error {
            "cooldown" => "RATE_LIMITED",
            "denied" | "addon unavailable" => "forbidden",
            "not admitted" | "cancelled" | "stale" | "changed inputs" => "conflict",
            _ => "provider_unavailable",
        })?;
        state.verified = snapshot["integrity"].as_str().map(str::to_owned);
        Ok(())
    }
}

fn end(now: i64) -> i64 {
    (now - DELAY).div_euclid(STEP) * STEP
}
