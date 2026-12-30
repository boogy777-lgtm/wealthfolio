//! Simulator-only native calculation. Inputs must come from one `read_at` snapshot.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::candle_archive::{SeriesKey, StoredCandle};
use analytics_kernel::{begin_series, ema, push_close, sma};
use serde::{Deserialize, Serialize};

use super::plan::Slot;

pub const ALGORITHM_VERSION: &str = "analytics-kernel-wf06-v1";
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Stage {
    id: String,
    method: String,
    period: u32,
    input: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct ConfigVariant {
    id: String,
    revision: u64,
    stages: Vec<Stage>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Configuration {
    schema: u32,
    variants: Vec<ConfigVariant>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Point {
    pub start: i64,
    pub value: Option<f64>,
    pub cross: i32,
    /// False after an unresolved gap or when a source row is only elapsed.
    pub confirmed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct VariantOutput {
    pub id: String,
    pub revision: u64,
    /// Minimum number of contiguous observations for the last configured stage.
    pub required: usize,
    pub available: usize,
    pub stages: BTreeMap<String, Vec<Point>>,
    pub latest: Option<f64>,
    pub status: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Gap {
    pub start: i64,
    pub end: i64,
    pub kind: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Output {
    pub key: SeriesKey,
    pub as_of: i64,
    pub config_schema: u32,
    pub algorithm_version: String,
    pub a: VariantOutput,
    pub b: VariantOutput,
    pub gaps: Vec<Gap>,
}

fn defaults() -> Configuration {
    let variant = |id: &str, method: &str| ConfigVariant {
        id: id.into(),
        revision: 1,
        stages: vec![Stage {
            id: "first".into(),
            method: method.into(),
            period: 3,
            input: "close".into(),
        }],
    };
    Configuration {
        schema: 1,
        variants: vec![variant("A", "EMA"), variant("B", "SMA")],
    }
}

fn order(variant: &ConfigVariant) -> Result<Vec<usize>, &'static str> {
    if !(1..=MAX_SAFE_INTEGER).contains(&variant.revision)
        || variant.stages.is_empty()
        || variant.stages.len() > 16
    {
        return Err("invalid variant");
    }
    let mut by_id = HashMap::new();
    for (i, stage) in variant.stages.iter().enumerate() {
        let bytes = stage.id.as_bytes();
        if bytes.is_empty()
            || bytes.len() > 32
            || !bytes[0].is_ascii_lowercase()
            || !bytes[1..]
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
            || stage.id == "close"
            || !matches!(stage.method.as_str(), "EMA" | "SMA")
            || !(1..=65536).contains(&stage.period)
            || by_id.insert(stage.id.as_str(), i).is_some()
        {
            return Err("invalid stage");
        }
    }
    fn visit(
        i: usize,
        stages: &[Stage],
        by_id: &HashMap<&str, usize>,
        active: &mut HashSet<usize>,
        done: &mut HashSet<usize>,
        ordered: &mut Vec<usize>,
    ) -> Result<(), &'static str> {
        if done.contains(&i) {
            return Ok(());
        }
        if !active.insert(i) {
            return Err("cyclic stages");
        }
        if stages[i].input != "close" {
            let dependency = *by_id
                .get(stages[i].input.as_str())
                .ok_or("missing stage input")?;
            visit(dependency, stages, by_id, active, done, ordered)?;
        }
        active.remove(&i);
        done.insert(i);
        ordered.push(i);
        Ok(())
    }
    let (mut active, mut done, mut ordered) = (HashSet::new(), HashSet::new(), Vec::new());
    for i in 0..variant.stages.len() {
        visit(
            i,
            &variant.stages,
            &by_id,
            &mut active,
            &mut done,
            &mut ordered,
        )?;
    }
    Ok(ordered)
}

fn run_variant(
    variant: &ConfigVariant,
    rows: &[StoredCandle],
    segments: &[usize],
    unconfirmed: &[bool],
) -> Result<VariantOutput, &'static str> {
    let ordered = order(variant)?;
    let mut outputs: BTreeMap<String, Vec<Point>> = BTreeMap::new();
    let mut requirements: HashMap<String, usize> = HashMap::new();
    for index in ordered {
        let stage = &variant.stages[index];
        let required = if stage.input == "close" {
            1
        } else {
            *requirements
                .get(&stage.input)
                .ok_or("missing stage input")?
        } + stage.period as usize
            - 1;
        requirements.insert(stage.id.clone(), required);
        let mut points = Vec::with_capacity(rows.len());
        let mut segment = None;
        for (i, row) in rows.iter().enumerate() {
            if segment != Some(segments[i]) {
                if !begin_series(stage.period) {
                    return Err("invalid period");
                }
                segment = Some(segments[i]);
            }
            let input = if stage.input == "close" {
                Some(
                    row.candle
                        .close
                        .to_string()
                        .parse::<f64>()
                        .map_err(|_| "invalid close")?,
                )
            } else {
                outputs.get(&stage.input).ok_or("missing stage input")?[i].value
            };
            let (value, cross) = if let Some(input) = input {
                if !input.is_finite() {
                    return Err("non-finite input");
                }
                match push_close(input) {
                    2 => (None, 0),
                    status @ -1..=1 => {
                        let value = if stage.method == "EMA" { ema() } else { sma() };
                        if !value.is_finite() {
                            return Err("non-finite result");
                        }
                        (Some(value), if stage.method == "EMA" { status } else { 0 })
                    }
                    _ => return Err("kernel error"),
                }
            } else {
                (None, 0)
            };
            points.push(Point {
                start: row.candle.start,
                value,
                cross,
                confirmed: !unconfirmed[i],
            });
        }
        outputs.insert(stage.id.clone(), points);
    }
    let last = variant.stages.last().ok_or("empty stages")?;
    let required = *requirements.get(&last.id).ok_or("missing stage")?;
    let available = segments.last().map_or(0, |last| {
        segments.iter().rev().take_while(|s| *s == last).count()
    });
    let latest = outputs
        .get(&last.id)
        .and_then(|points| points.last())
        .and_then(|point| point.value);
    let status = if latest.is_none() {
        "warming"
    } else if unconfirmed.last().copied().unwrap_or(false) {
        "unconfirmed"
    } else {
        "ready"
    };
    Ok(VariantOutput {
        id: variant.id.clone(),
        revision: variant.revision,
        required,
        available,
        stages: outputs,
        latest,
        status: status.into(),
    })
}

/// The selected rows must all belong to `key`; StoredCandle does not carry its series key.
pub fn calculate(
    key: &SeriesKey,
    rows: &[StoredCandle],
    as_of: i64,
    slot: impl Fn(i64) -> Slot,
    config: Option<&str>,
) -> Result<Output, &'static str> {
    if [
        &key.source,
        &key.instrument,
        &key.venue,
        &key.trading_mode,
        &key.price_kind,
        &key.adjustment,
        &key.interval,
        &key.calendar_version,
    ]
    .iter()
    .any(|s| s.trim().is_empty())
        || key.interval != "M5"
    {
        return Err("invalid series");
    }
    let ticker = key
        .instrument
        .strip_suffix("@MISX")
        .ok_or("invalid instrument")?;
    if key.venue != "MISX"
        || key.price_kind != "trades"
        || key.adjustment != "as-received"
        || ticker.is_empty()
        || ticker.len() > 32
        || !ticker.as_bytes()[0].is_ascii_uppercase() && !ticker.as_bytes()[0].is_ascii_digit()
        || !ticker.bytes().all(|c| {
            c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'_')
        })
        || !matches!(
            (key.source.as_str(), key.trading_mode.as_str()),
            ("DEMO", "simulated") | ("FINAM", "provider-default")
        )
        || (key.source == "DEMO" && !matches!(key.instrument.as_str(), "ALFA@MISX" | "BETA@MISX"))
    {
        return Err("invalid series");
    }
    let config: Configuration = match config {
        Some(raw) => serde_json::from_str(raw).map_err(|_| "invalid config")?,
        None => defaults(),
    };
    if config.schema != 1 || config.variants.len() != 2 {
        return Err("invalid config");
    }
    let a = config
        .variants
        .iter()
        .find(|v| v.id == "A")
        .ok_or("invalid variants")?;
    let b = config
        .variants
        .iter()
        .find(|v| v.id == "B")
        .ok_or("invalid variants")?;
    let mut gaps: Vec<Gap> = Vec::new();
    let mut segments = Vec::with_capacity(rows.len());
    let mut unconfirmed = Vec::with_capacity(rows.len());
    let (mut segment, mut uncertain) = (0, false);
    let mut skipped_slots = 0_i128;
    for (i, row) in rows.iter().enumerate() {
        let c = &row.candle;
        if row.revision < 1
            || c.start.rem_euclid(300) != 0
            || c.start.checked_add(300) != Some(c.end)
            || c.available_at < c.end
            || c.available_at > as_of
            || c.end > as_of
            || !matches!(c.state.as_str(), "closed" | "elapsed")
            || c.price_unit.trim().is_empty()
            || c.volume_unit.trim().is_empty()
            || c.open <= Default::default()
            || c.high <= Default::default()
            || c.low <= Default::default()
            || c.close <= Default::default()
            || c.volume < Default::default()
            || c.high < c.low
            || c.high < c.open
            || c.high < c.close
            || c.low > c.open
            || c.low > c.close
        {
            return Err("invalid candle");
        }
        if (key.source == "DEMO"
            && (c.price_unit != "RUB" || c.volume_unit != "units" || c.state != "closed"))
            || (key.source == "FINAM"
                && (c.price_unit != "native" || c.volume_unit != "native" || c.state != "elapsed"))
        {
            return Err("candle does not match series");
        }
        match slot(c.start) {
            Slot::Unknown => uncertain = true,
            Slot::Break => return Err("candle during break"),
            Slot::Trading => {}
        }
        if let Some(first) = rows.first() {
            if c.price_unit != first.candle.price_unit || c.volume_unit != first.candle.volume_unit
            {
                return Err("mixed units");
            }
        }
        if i > 0 {
            let previous = &rows[i - 1].candle;
            if c.start < previous.end {
                return Err("unordered candles");
            }
            skipped_slots += (i128::from(c.start) - i128::from(previous.end)) / 300;
            if skipped_slots > 1_000_000 {
                return Err("gaps too large");
            }
            let mut cursor = previous.end;
            let mut broken = false;
            while cursor < c.start {
                let kind = match slot(cursor) {
                    Slot::Break => None,
                    Slot::Trading => Some("missing"),
                    Slot::Unknown => Some("unknown"),
                };
                if let Some(kind) = kind {
                    broken = true;
                    if let Some(last) = gaps
                        .last_mut()
                        .filter(|last| last.end == cursor && last.kind == kind)
                    {
                        last.end = cursor + 300;
                    } else {
                        gaps.push(Gap {
                            start: cursor,
                            end: cursor + 300,
                            kind: kind.into(),
                        });
                    }
                }
                cursor += 300;
            }
            if broken {
                segment += 1;
                uncertain = true;
            }
        }
        uncertain |= c.state == "elapsed";
        segments.push(segment);
        unconfirmed.push(uncertain);
    }
    Ok(Output {
        key: key.clone(),
        as_of,
        config_schema: config.schema,
        algorithm_version: ALGORITHM_VERSION.into(),
        a: run_variant(a, rows, &segments, &unconfirmed)?,
        b: run_variant(b, rows, &segments, &unconfirmed)?,
        gaps,
    })
}

impl Output {
    /// A compact snapshot; the caller attaches the input and coverage fingerprints.
    pub fn compact(&self) -> serde_json::Value {
        let compact_variant = |variant: &VariantOutput| {
            serde_json::json!({
                "id": variant.id, "revision": variant.revision,
                "required": variant.required, "available": variant.available,
                "latest": variant.latest, "status": variant.status,
                "stages": variant.stages.iter().map(|(id, points)| (id, points.last())).collect::<BTreeMap<_, _>>()
            })
        };
        serde_json::json!({"key": self.key, "as_of": self.as_of,
            "config_schema": self.config_schema, "algorithm_version": self.algorithm_version,
            "a": compact_variant(&self.a), "b": compact_variant(&self.b), "gaps": self.gaps})
    }
}
