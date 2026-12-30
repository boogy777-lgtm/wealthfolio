//! Map one explicitly requested Finam UTC day to the profile archive.
//! A provider timestamp is provisionally interpreted as a bucket start.
use super::{ArchiveBatch, Candle, CandleArchive, Coverage, SeriesKey, StoredCandle};
use chrono::NaiveDate;
use serde::Serialize;
use wealthfolio_core::{errors::Result, finam};

const STEP: i64 = 300;
const DAY: i64 = 86_400;
const DEMO_DAY: &str = "2026-12-28";

#[derive(Clone)]
pub struct M5Day {
    key: SeriesKey,
    pub start: i64,
    pub end: i64,
}

#[derive(Serialize)]
pub struct ArchivePage {
    series: SeriesKey,
    rows: Vec<StoredCandle>,
    gaps: Vec<Coverage>,
}

impl M5Day {
    pub fn new(live: bool, symbol: &str, day: &str) -> Option<Self> {
        let ticker = symbol.strip_suffix("@MISX")?;
        if ticker.is_empty()
            || ticker.len() > 32
            || !ticker.as_bytes()[0].is_ascii_alphanumeric()
            || !ticker.bytes().all(|c| {
                c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-' | b'_')
            })
            || (!live && (symbol != "ALFA@MISX" || day != DEMO_DAY))
        {
            return None;
        }
        let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
        if date.to_string() != day || day.len() != 10 {
            return None;
        }
        let start = date.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
        Some(Self {
            key: SeriesKey {
                source: if live { "FINAM" } else { "DEMO" }.into(),
                instrument: symbol.into(),
                venue: "MISX".into(),
                trading_mode: if live {
                    "provider-default"
                } else {
                    "simulated"
                }
                .into(),
                price_kind: "trades".into(),
                adjustment: "as-received".into(),
                interval: "M5".into(),
                calendar_version: if live {
                    "provider-utc-unverified-v1"
                } else {
                    "wf06-v1"
                }
                .into(),
            },
            start,
            end: start + DAY,
        })
    }

    pub fn batch(&self, bars: Vec<finam::Candle>, observed: i64) -> ArchiveBatch {
        let demo = self.key.source == "DEMO";
        let candles: Vec<_> = bars
            .into_iter()
            .map(|b| Candle {
                start: b.timestamp,
                end: b.timestamp + STEP,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                volume: b.volume,
                available_at: observed,
                price_unit: if demo { "RUB" } else { "native" }.into(),
                volume_unit: if demo { "units" } else { "native" }.into(),
                state: if demo { "closed" } else { "elapsed" }.into(),
            })
            .collect();
        // Only the synthetic calendar defines expected slots. Do not invent
        // trades, gaps or coverage for exchange breaks and silent periods.
        let mut coverage = Vec::<Coverage>::new();
        let mut mark = |start: i64, status: &str| {
            if let Some(last) = coverage.last_mut() {
                if last.end == start && last.status == status {
                    last.end += STEP;
                    return;
                }
            }
            coverage.push(Coverage {
                start,
                end: start + STEP,
                status: status.into(),
            });
        };
        if demo {
            for i in 0..5 {
                let t = self.start + 36000 + i * STEP;
                mark(
                    t,
                    if candles.iter().any(|c| c.start == t) {
                        "covered"
                    } else {
                        "gap"
                    },
                );
            }
        } else {
            for c in &candles {
                mark(c.start, "covered");
            }
        }
        // This is a last stored boundary, not a certificate of completeness.
        let checkpoint = candles.last().map(|b| b.end);
        ArchiveBatch {
            series: self.key.clone(),
            candles,
            coverage,
            checkpoint,
        }
    }

    pub fn read(self, repo: &CandleArchive) -> Result<ArchivePage> {
        let rows = repo.read(&self.key, self.start, self.end)?;
        let gaps = repo
            .coverage(&self.key, self.start, self.end)?
            .into_iter()
            .filter(|s| s.status == "gap")
            .collect();
        Ok(ArchivePage {
            series: self.key,
            rows,
            gaps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    fn bar(timestamp: i64) -> finam::Candle {
        let d = Decimal::from_str_exact("123.0000000000000000000000001").unwrap();
        finam::Candle {
            timestamp,
            open: d,
            close: d,
            high: d,
            low: d,
            volume: Decimal::ZERO,
        }
    }
    #[test]
    fn exact_prices_unknown_market_calendar_and_demo_gaps() {
        let demo = M5Day::new(false, "ALFA@MISX", DEMO_DAY).unwrap();
        let t = demo.start + 36000;
        let batch = demo.batch(
            vec![bar(t), bar(t + 600), bar(t + 900), bar(t + 1200)],
            t + 3000,
        );
        assert_eq!(batch.coverage.len(), 3);
        assert_eq!(
            batch.coverage[1],
            Coverage {
                start: t + 300,
                end: t + 600,
                status: "gap".into()
            }
        );
        let wire = serde_json::to_value(&batch.candles[0]).unwrap();
        assert_eq!(wire["close"], "123.0000000000000000000000001");
        assert_eq!(wire["volume"], "0");
        assert_eq!(
            serde_json::from_value::<Candle>(wire).unwrap(),
            batch.candles[0]
        );
        let live = M5Day::new(true, "ALFA@MISX", DEMO_DAY).unwrap();
        let market = live.batch(vec![bar(t), bar(t + 600)], t + 3000);
        assert_ne!(batch.series, market.series);
        assert_eq!(market.coverage.len(), 2);
        assert!(market.coverage.iter().all(|c| c.status == "covered"));
        let empty = live.batch(vec![], t + 3000);
        assert!(empty.coverage.is_empty() && empty.checkpoint.is_none());
        for v in ["", "../../SBER@MISX", "SBER@OTHER", "@MISX", "sber@MISX"] {
            assert!(M5Day::new(true, v, DEMO_DAY).is_none());
        }
        assert!(M5Day::new(true, "SBER@MISX", "2026-02-31").is_none());
    }
}
