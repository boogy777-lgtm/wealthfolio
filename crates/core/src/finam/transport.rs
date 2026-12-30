//! Closed, synthetic transport. There is deliberately no network implementation.
use super::{format_time, Error, Result};
use chrono::DateTime;
use serde::Serialize;
use serde_json::{json, Value};

pub const SYMBOL: &str = "ALFA@MISX";
pub const CLOCK: i64 = 1_798_538_400;
pub const DETAILS: &str = include_str!("fixtures/details.json");
pub const QUOTE: &str = include_str!("fixtures/quote.json");
pub const HISTORY: &str = include_str!("fixtures/history.json");
pub const STREAM: &str = include_str!("fixtures/stream.json");

// These fault modes exercise the same offline contract in focused tests.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fault {
    #[default]
    Clear,
    Revoked,
    Expired,
    Trading,
    Forbidden,
    OtherMic,
    NoAccounts,
    Rate,
    WrongAccount,
    BadQuote,
    WrongVenue,
    NoHandshake,
    MissingReadOnly,
    BadDelay,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Quote,
    History,
    Stream,
    Snapshot,
}
impl Op {
    pub fn lane(self) -> usize {
        match self {
            Self::Quote | Self::History => 0,
            Self::Stream => 1,
            Self::Snapshot => 2,
        }
    }
}
#[derive(Default, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub sessions: u32,
    pub details: u32,
    pub quotes: u32,
    pub history: u32,
    pub stream: u32,
    pub account: u32,
}

#[derive(Default)]
pub struct Mock {
    pub counts: Counts,
    pub fault: Fault,
}

/// The ordinal is internal to the test process. No JWT is created, accepted or printed.
pub(crate) struct Session {
    pub _id: u32,
    pub until: i64,
    pub accounts: Vec<String>,
    pub delay: Option<u32>,
}

fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(Error::Contract)
}

fn num(v: &Value) -> Result<&str> {
    let n = v.as_str().ok_or(Error::Contract)?;
    let (a, b) = n.split_once('.').unwrap_or((n, "0"));
    if [a, b]
        .iter()
        .any(|s| s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err(Error::Contract);
    }
    Ok(n)
}
fn timestamp(v: &Value, k: &str) -> Result<i64> {
    DateTime::parse_from_rfc3339(text(v, k)?)
        .map(|t| t.timestamp())
        .map_err(|_| Error::Contract)
}

fn decode_details(id: u32, now: i64, body: &Value) -> Result<Session> {
    if body["readonly"].as_bool() != Some(true) {
        return Err(Error::Rights);
    }
    let until = timestamp(body, "expires_at")?;
    if until <= now {
        return Err(Error::Expired);
    }
    let accounts = body["account_ids"]
        .as_array()
        .ok_or(Error::Contract)?
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or(Error::Contract)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut delay = None;
    // The test instrument is restricted to one MIC. No market-access inference from the account list.
    for p in body["md_permissions"].as_array().ok_or(Error::Contract)? {
        if p["mic"] != "MISX" {
            continue;
        }
        match text(p, "quote_level")? {
            "QUOTE_LEVEL_LAST_PRICE"
            | "QUOTE_LEVEL_BEST_BID_OFFER"
            | "QUOTE_LEVEL_DEPTH_OF_MARKET"
            | "QUOTE_LEVEL_DEPTH_OF_BOOK" => {
                let minutes = p["delay_minutes"]
                    .as_u64()
                    .and_then(|m| u32::try_from(m).ok())
                    .ok_or(Error::Contract)?;
                let secs = minutes.checked_mul(60).ok_or(Error::Contract)?;
                delay = Some(delay.unwrap_or(0).max(secs));
            }
            _ => {
                delay = None;
                break;
            }
        }
    }
    Ok(Session {
        _id: id,
        until,
        accounts,
        delay,
    })
}

impl Mock {
    pub(crate) fn session(&mut self, profile: &str, now: i64) -> Result<Session> {
        self.counts.sessions += 1;
        if self.fault == Fault::Revoked {
            return Err(Error::Revoked);
        }
        let id = self.counts.sessions;
        let reply = json!({"token":format!("simulation-{id}")});
        let details_request = json!({"token":text(&reply,"token")?});
        if reply["token"] != details_request["token"] {
            return Err(Error::Contract);
        }
        self.counts.details += 1;
        let mut v: Value = serde_json::from_str(DETAILS).map_err(|_| Error::Contract)?;
        v["account_ids"] = json!([format!("{profile}-sim-1"), format!("{profile}-sim-2")]);
        let ttl = timestamp(&v, "expires_at")? - timestamp(&v, "created_at")?;
        v["created_at"] = json!(format_time(now));
        v["expires_at"] = json!(format_time(now + ttl));
        match self.fault {
            Fault::Trading => v["readonly"] = json!(false),
            Fault::MissingReadOnly => v["readonly"] = Value::Null,
            Fault::Expired => v["expires_at"] = json!(format_time(now)),
            Fault::Forbidden => {
                v["md_permissions"][0]["quote_level"] = json!("QUOTE_LEVEL_ACCESS_FORBIDDEN")
            }
            Fault::OtherMic => v["md_permissions"][0]["mic"] = json!("OTHER"),
            Fault::NoAccounts => v["account_ids"] = json!([]),
            Fault::BadDelay => v["md_permissions"][0]["delay_minutes"] = json!(-1),
            _ => {}
        }
        decode_details(id, now, &v)
    }
    pub(crate) fn bars_m5(
        &mut self,
        symbol: &str,
        from: i64,
        to: i64,
        now: i64,
    ) -> Result<Vec<super::Candle>> {
        self.counts.history += 1;
        if self.fault == Fault::Rate {
            return Err(Error::Rate(now + 30));
        }
        if symbol != SYMBOL {
            return Err(Error::Input);
        }
        let mut v: Value =
            serde_json::from_str(include_str!("fixtures/m5.json")).map_err(|_| Error::Contract)?;
        let rows = v["bars"].as_array_mut().ok_or(Error::Contract)?;
        rows.retain(|row| timestamp(row, "timestamp").is_ok_and(|at| at >= from && at < to));
        let bytes = serde_json::to_vec(&v).map_err(|_| Error::Contract)?;
        super::rest::parse_bars(&bytes, symbol, from, to)
    }
    pub(crate) fn send(&mut self, op: Op, account: Option<&str>, now: i64) -> Result<Value> {
        let fault = self.fault;
        let payload = match op {
            Op::Quote => {
                self.counts.quotes += 1;
                let mut raw: Value = serde_json::from_str(QUOTE).map_err(|_| Error::Contract)?;
                if fault == Fault::BadQuote {
                    raw["quote"]["last"]["value"] = json!("NaN")
                }
                if fault == Fault::WrongVenue {
                    raw["quote"]["symbol"] = json!("ALFA@OTHER")
                }
                raw
            }
            Op::History => {
                self.counts.history += 1;
                serde_json::from_str(HISTORY).map_err(|_| Error::Contract)?
            }
            Op::Snapshot => {
                let account = account.ok_or(Error::Select)?;
                self.counts.account += 1;
                // Fabricated financial fields exist only in the transient reply.
                let second = account.ends_with("-2");
                json!({"account_id":if fault==Fault::WrongAccount {"invalid"}else{account},
                 "positions":[{"symbol":if second {"PAPER-B"}else{"PAPER-A"},"quantity":{"value":if second {"7"}else{"3"}}}],
                 "cash":[{"currency_code":"RUB","units":if second {"25000"}else{"12000"},"nanos":0}]})
            }
            Op::Stream => {
                self.counts.stream += 1;
                let events: Value = serde_json::from_str(STREAM).map_err(|_| Error::Contract)?;
                if fault == Fault::NoHandshake
                    || events[0]["event_info"]["event"] != "HANDSHAKE_SUCCESS"
                {
                    return Err(Error::Protocol);
                }
                events
            }
        };
        if fault == Fault::Rate {
            return Err(Error::Rate(now + 30));
        }
        Ok(payload)
    }
}

pub(crate) fn decode(op: Op, v: &Value, account: Option<&str>, now: i64) -> Result<Value> {
    match op {
        Op::Quote => {
            let q = &v["quote"];
            if v["symbol"] != SYMBOL || q["symbol"] != SYMBOL || timestamp(q, "timestamp")? > now {
                return Err(Error::Contract);
            }
            Ok(
                json!({"last":num(&q["last"]["value"])?,"source":"FINAM","symbol":SYMBOL,"timestamp":q["timestamp"]}),
            )
        }
        Op::History => {
            let rows = v["bars"].as_array().ok_or(Error::Contract)?;
            if v["symbol"] != SYMBOL || rows.is_empty() {
                return Err(Error::Contract);
            }
            let mut closes = vec![];
            let mut previous = i64::MIN;
            for bar in rows {
                let at = timestamp(bar, "timestamp")?;
                if at <= previous || at > now {
                    return Err(Error::Contract);
                }
                previous = at;
                for k in ["open", "high", "low", "close", "volume"] {
                    num(&bar[k]["value"])?;
                }
                closes.push(num(&bar["close"]["value"])?);
            }
            Ok(json!({"symbol":SYMBOL,"source":"FINAM","closes":closes}))
        }
        Op::Stream => {
            let q = &v[1]["payload"]["quote"][0];
            let series = &v[2]["payload"];
            if v[1]["subscription_type"] != "QUOTES"
                || v[2]["subscription_type"] != "BARS"
                || q["symbol"] != SYMBOL
                || series["symbol"] != SYMBOL
                || v[1]["type"] != "DATA"
                || v[2]["type"] != "DATA"
            {
                return Err(Error::Contract);
            }
            Ok(json!({"last":num(&q["last"])?,"close":num(&series["bars"][0]["close"])?}))
        }
        Op::Snapshot => {
            if text(v, "account_id")? != account.ok_or(Error::Select)? {
                return Err(Error::Stale);
            }
            let p = &v["positions"][0];
            let cash = &v["cash"][0];
            if cash["nanos"] != 0 {
                return Err(Error::Contract);
            }
            Ok(
                json!({"position":format!("{} × {}",text(p,"symbol")?,num(&p["quantity"]["value"])?),
            "balance":format!("{} {}",num(&cash["units"])?,text(cash,"currency_code")?),"time":format_time(now)}),
            )
        }
    }
}
