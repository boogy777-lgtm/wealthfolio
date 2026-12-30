//! Deterministic M5 page source. The transport is a controlled fixture and cannot
//! reach a remote host. The Finam demo service owns session/permission tickets.
use super::{
    lifecycle::{Decision, Failure, PageRetry, RunTicket, Start, Trigger},
    plan::{self, Slot, Window},
    profile::{Profile, COOLDOWN, RECHECK},
};
use crate::candle_archive::{finam::M5Day, ArchiveBatch, Coverage, WriteStats};
use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;
use wealthfolio_core::finam;

#[derive(Default)]
pub struct Source {
    pub bars: BTreeMap<i64, i32>,
    pub faults: VecDeque<Failure>,
    pub calls: Vec<Window>,
    pub renewals: usize,
    pub elapsed_ms: u64,
    pub mock_us: u128,
    pub prepare_us: u128,
    pub publish_us: u128,
    pub writes_us: u128,
    pub stats: WriteStats,
}
impl Source {
    pub fn dense(start: i64, end: i64, slot: fn(i64) -> Slot) -> Self {
        let bars = (start..=end)
            .step_by(300)
            .filter(|&t| slot(t) == Slot::Trading)
            .map(|t| (t, 100 + (t / 300 % 19) as i32))
            .collect();
        Self {
            bars,
            ..Self::default()
        }
    }
    pub fn page(
        &self,
        w: Window,
        observed: i64,
        symbol: &str,
        key: &crate::candle_archive::SeriesKey,
    ) -> Result<ArchiveBatch, &'static str> {
        let mut wire = Vec::new();
        // Deliberately include the exclusive right endpoint.
        for (&t, &price) in self.bars.range(w.start..=w.end) {
            let amount = json!({"value":price.to_string()});
            wire.push(json!({"timestamp":DateTime::from_timestamp(t,0).ok_or("invalid timestamp")?.to_rfc3339_opts(SecondsFormat::Secs,true),
               "open":amount,"close":amount,"high":amount,"low":amount,"volume":{"value":"7"}}));
        }
        let bytes = serde_json::to_vec(&json!({"symbol":symbol,"bars":wire}))
            .map_err(|_| "invalid bars")?;
        let bars =
            finam::decode_m5_page(&bytes, symbol, w.start, w.end).map_err(|_| "invalid bars")?;
        if bars.iter().any(|b| !plan::page_contains(w, b.timestamp)) {
            return Err("page bound");
        }
        let mut batch = M5Day::new(false, "ALFA@MISX", "2026-12-28")
            .ok_or("invalid symbol")?
            .batch(bars, observed);
        batch.series = key.clone();
        // WF-06's built-in calendar has five slots only. This fixture uses its
        // own versioned calendar. Never mark an absent slot as covered.
        batch.coverage.clear();
        for c in &batch.candles {
            if let Some(last) = batch.coverage.last_mut().filter(|s| s.end == c.start) {
                last.end = c.end;
            } else {
                batch.coverage.push(Coverage {
                    start: c.start,
                    end: c.end,
                    status: "covered".into(),
                });
            }
        }
        Ok(batch)
    }
}

#[derive(Clone, Copy)]
pub struct Horizon {
    pub start: i64,
    pub now: i64,
    pub delay: i64,
    pub slot: fn(i64) -> Slot,
    pub recheck: Option<Window>,
}

impl Horizon {
    pub fn end(self) -> i64 {
        i64::try_from((i128::from(self.now) - i128::from(self.delay)).div_euclid(300) * 300)
            .unwrap_or(i64::MIN)
    }
}

pub async fn recover(
    p: &Profile,
    src: &mut Source,
    h: Horizon,
    trigger: Trigger,
) -> Result<Value, &'static str> {
    if h.delay < 0
        || i64::try_from((i128::from(h.now) - i128::from(h.delay)).div_euclid(300) * 300).is_err()
    {
        return Err("invalid horizon");
    }
    if p.service.is_read_only_build() || !p.enabled() {
        return Err("addon unavailable");
    }
    if let Some(value) = p.setting(COOLDOWN) {
        if value.parse::<i64>().map_err(|_| "bad cooldown")? > h.now {
            return Err("cooldown");
        }
    }
    let started = Instant::now();
    let Start::Started(run) = p.gate.start(trigger, src.elapsed_ms) else {
        return Err("not admitted");
    };
    let result = run_pages(p, src, h, &run, started).await;
    if !p
        .gate
        .finish(&run, result.as_ref().is_ok_and(|v| v["complete"] == true))
    {
        return Err("stale");
    }
    result
}

async fn run_pages(
    p: &Profile,
    src: &mut Source,
    h: Horizon,
    run: &RunTicket,
    started: Instant,
) -> Result<Value, &'static str> {
    let now_ms = |src: &Source| {
        src.elapsed_ms
            .saturating_add(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
    };
    let view = p.view(h.start, h.end(), h.now).await?;
    let times: Vec<_> = view.rows.iter().map(|r| r.candle.start).collect();
    let mut conflicts = p
        .setting(RECHECK)
        .filter(|v| !v.is_empty())
        .map(|v| serde_json::from_str::<BTreeMap<String, [i64; 2]>>(&v))
        .transpose()
        .map_err(|_| "bad recheck")?
        .unwrap_or_default();
    let conflict_scope = json!([p.scope.profile, p.scope.db, p.scope.symbol]).to_string();
    let pending = conflicts
        .get(&conflict_scope)
        .copied()
        .filter(|[start, end]| *start >= h.start && *end <= h.end());
    let mut unresolved = pending;
    let recheck = pending
        .map(|[start, end]| Window { start, end })
        .or(h.recheck);
    let work = plan::plan(h.now, h.delay, h.start, &times, h.slot, recheck)?;
    drop(view);
    for w in work.pages {
        let mut retry = PageRetry::new();
        loop {
            let ticket = p.gate.begin_request(run, now_ms(src)).ok_or("cancelled")?;
            let at = Instant::now();
            let auth = p
                .service
                .demo_candle_ticket(&p.scope.symbol)
                .map_err(|_| "denied")?;
            src.calls.push(w);
            src.elapsed_ms = src.elapsed_ms.saturating_add(10);
            if let Some(failure) = src.faults.pop_front() {
                let decision = retry.decide(&p.gate, &ticket, now_ms(src), failure);
                if let Decision::Cooldown { until_ms, .. } = decision {
                    let wait = until_ms.saturating_sub(now_ms(src)).div_ceil(1000);
                    let until = i64::try_from(i128::from(h.now) + i128::from(wait))
                        .map_err(|_| "bad cooldown")?;
                    p.guarded_put(COOLDOWN, until.to_string(), &ticket, now_ms(src))
                        .await?;
                    if !p.gate.end_request(&ticket) {
                        return Err("stale");
                    }
                    return Err("cooldown");
                }
                if !p.gate.end_request(&ticket) {
                    return Err("stale");
                }
                match decision {
                    Decision::Retry { reauthorize } => {
                        if reauthorize {
                            if !p.gate.may_request(run, now_ms(src)) {
                                return Err("cancelled");
                            }
                            src.renewals += 1;
                        }
                        continue;
                    }
                    Decision::Cooldown { .. } => return Err("cooldown"),
                    Decision::Stop => return Err("permanent or exhausted"),
                }
            }
            if !p.gate.is_valid(&ticket, now_ms(src)) {
                return Err("stale");
            }
            let batch = src.page(w, h.now, &p.scope.symbol, &p.key)?;
            if batch
                .candles
                .iter()
                .any(|c| (h.slot)(c.start) == Slot::Break)
            {
                return Err("unexpected break candle");
            }
            src.mock_us += at.elapsed().as_micros();
            let (gate, t, service, ms, registry_open) = (
                p.gate.clone(),
                ticket.clone(),
                p.service.clone(),
                now_ms(src),
                p.registry_open.clone(),
            );
            let at = Instant::now();
            let resolved = unresolved.is_some_and(|[start, end]| {
                batch
                    .candles
                    .iter()
                    .any(|c| c.start == start && c.end == end)
            });
            let applied = p
                .archive
                .write_batch(batch.clone(), move || {
                    registry_open()
                        && gate.is_valid(&t, ms + at.elapsed().as_millis() as u64)
                        && service.check_candle_ticket(&auth).is_ok()
                })
                .await;
            src.writes_us += at.elapsed().as_micros();
            if !p.gate.is_valid(&ticket, ms) {
                return Err("stale");
            }
            match applied {
                Ok(stats) => {
                    if resolved {
                        conflicts.remove(&conflict_scope);
                        p.guarded_put(
                            RECHECK,
                            serde_json::to_string(&conflicts).map_err(|_| "bad recheck")?,
                            &ticket,
                            ms,
                        )
                        .await?;
                        unresolved = None;
                    }
                    src.stats.inserted += stats.inserted;
                    src.stats.corrected += stats.corrected;
                    src.stats.unchanged += stats.unchanged;
                }
                Err(wealthfolio_core::errors::Error::Validation(
                    wealthfolio_core::errors::ValidationError::InvalidInput(message),
                )) if message == "correction must have a later availability time" => {
                    let current = p
                        .archive
                        .view(&batch.series, w.start, w.end, None)
                        .map_err(|_| "cannot locate conflict")?;
                    let conflict = batch
                        .candles
                        .iter()
                        .find(|c| {
                            current.rows.iter().any(|r| {
                                let mut prior = r.candle.clone();
                                if prior.start != c.start || prior.available_at < c.available_at {
                                    return false;
                                }
                                prior.available_at = c.available_at;
                                &prior != *c
                            })
                        })
                        .ok_or("cannot locate conflict")?;
                    if unresolved.is_none() {
                        conflicts.insert(conflict_scope.clone(), [conflict.start, conflict.end]);
                        p.guarded_put(
                            RECHECK,
                            serde_json::to_string(&conflicts).map_err(|_| "bad recheck")?,
                            &ticket,
                            ms,
                        )
                        .await?;
                    }
                    return Err("ambiguous revision");
                }
                Err(_) => return Err("archive rejected page"),
            }
            if !p.gate.end_request(&ticket) {
                return Err("stale");
            }
            break;
        }
    }
    if unresolved.is_some() {
        return Err("conflict unresolved");
    }
    // A separate generation check for publication, even after an empty request plan.
    let publish = p.gate.begin_request(run, now_ms(src)).ok_or("cancelled")?;
    let before = Instant::now();
    let draft = p.prepare(h.start, h.now, h.delay, h.slot).await?;
    src.prepare_us += before.elapsed().as_micros();
    let before = Instant::now();
    let outcome = p.publish(draft, &publish, now_ms(src)).await?;
    src.publish_us += before.elapsed().as_micros();
    if !p.gate.end_request(&publish) {
        return Err("stale");
    }
    Ok(outcome)
}
