//! Narrow Finam REST adapter. It contains no trading endpoints or persistence.
//! Contract: https://api.finam.ru/docs/rest/ and Finam's auth_service.proto.
use super::{Balance, Candle, Error, Position, Result, Snapshot};
use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::{header, Client, Method, StatusCode};
use rust_decimal::Decimal;
use serde::Deserialize;
use std::{str::FromStr, sync::Arc, time::Duration};
use zeroize::Zeroizing;

const BASE: &str = "https://api.finam.ru";
const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_SECRET: usize = 16 * 1024;

#[derive(Clone)]
struct Permission {
    mic: Option<String>,
    worldwide: bool,
    allowed: bool,
    delay: u32,
}

pub(super) struct Session {
    token: Zeroizing<String>,
    pub(super) account_ids: Vec<String>,
    pub(super) expires_at: i64,
    permissions: Vec<Permission>,
}
impl Session {
    /// A quote is authorized only when the venue can be established and no
    /// conflicting or geographically ambiguous permission can apply.
    pub(super) fn delay_seconds(&self, mic: &str) -> Option<u32> {
        let mut delay = None;
        for p in &self.permissions {
            if p.mic.as_deref() == Some(mic) || p.worldwide {
                if !p.allowed {
                    return None;
                }
                delay = Some(delay.unwrap_or(0_u32).max(p.delay));
            } else if p.mic.is_none() {
                // Country/continent cannot be resolved from a symbol alone.
                return None;
            }
        }
        delay
    }
    #[cfg(test)]
    pub(super) fn fixture(account_ids: Vec<String>, expires_at: i64) -> Self {
        Self {
            token: Zeroizing::new("fixture".into()),
            account_ids,
            expires_at,
            permissions: vec![Permission {
                mic: Some("MISX".into()),
                worldwide: false,
                allowed: true,
                delay: 0,
            }],
        }
    }
}

pub(super) struct Quote {
    pub(super) symbol: String,
    pub(super) last: String,
    pub(super) timestamp: String,
}

pub(super) struct Response {
    pub(super) status: StatusCode,
    pub(super) retry_after: Option<String>,
    pub(super) body: Zeroizing<Vec<u8>>,
}
#[async_trait]
pub(super) trait Transport: Send + Sync {
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Zeroizing<String>>,
        bearer: Option<&str>,
    ) -> Result<Response>;
}
struct HttpTransport(Client);
#[async_trait]
impl Transport for HttpTransport {
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Zeroizing<String>>,
        bearer: Option<&str>,
    ) -> Result<Response> {
        let mut req = self.0.request(method, format!("{BASE}{path}"));
        if let Some(token) = bearer {
            req = req.bearer_auth(token);
        }
        if let Some(json) = body {
            // reqwest owns its outgoing request buffer. Never log the request or error.
            req = req
                .header(header::CONTENT_TYPE, "application/json")
                .body(json.to_string());
        }
        let mut response = req.send().await.map_err(|_| Error::Protocol)?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        if response
            .content_length()
            .is_some_and(|n| n > MAX_BODY as u64)
        {
            return Err(Error::Contract);
        }
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Protocol)? {
            if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
                return Err(Error::Contract);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Response {
            status,
            retry_after,
            body: bytes,
        })
    }
}

pub(super) struct RestClient {
    pub(super) transport: Arc<dyn Transport>,
}
impl RestClient {
    pub(super) fn new() -> Result<Self> {
        let client = wealthfolio_http::client_builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Error::Protocol)?;
        Ok(Self {
            transport: Arc::new(HttpTransport(client)),
        })
    }
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Zeroizing<String>>,
        token: Option<&str>,
        opening: bool,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let res = self.transport.request(method, path, body, token).await?;
        match res.status {
            StatusCode::OK => Ok(res.body),
            StatusCode::UNAUTHORIZED => Err(if opening {
                Error::Revoked
            } else {
                Error::Expired
            }),
            StatusCode::FORBIDDEN => Err(Error::Rights),
            StatusCode::TOO_MANY_REQUESTS => Err(Error::Rate(retry_time(
                res.retry_after.as_deref(),
                Utc::now().timestamp(),
            ))),
            _ => Err(Error::Protocol),
        }
    }
    pub(super) async fn open(&self, key: Zeroizing<String>) -> Result<Session> {
        if key.is_empty() || key.len() > MAX_SECRET {
            return Err(Error::Input);
        }
        let request = secret_body("secret", &key)?;
        let body = self
            .send(Method::POST, "/v1/sessions", Some(request), None, true)
            .await?;
        #[derive(Deserialize)]
        struct Token {
            token: String,
        }
        let mut issued: Token = serde_json::from_slice(&body).map_err(|_| Error::Contract)?;
        let token = Zeroizing::new(std::mem::take(&mut issued.token));
        if token.is_empty()
            || token.len() > MAX_SECRET
            || token.bytes().any(|b| b.is_ascii_control())
        {
            return Err(Error::Contract);
        }
        let body = self
            .send(
                Method::POST,
                "/v1/sessions/details",
                Some(secret_body("token", &token)?),
                None,
                false,
            )
            .await?;
        parse_session(&body, token, Utc::now().timestamp())
    }
    pub(super) async fn snapshot(&self, session: &Session, account_id: &str) -> Result<Snapshot> {
        valid_session(session)?;
        if !session.account_ids.iter().any(|a| a == account_id) {
            return Err(Error::Select);
        }
        let path = format!("/v1/accounts/{}", segment(account_id)?);
        let body = self
            .send(Method::GET, &path, None, Some(&session.token), false)
            .await?;
        parse_snapshot(&body, account_id, Utc::now())
    }
    pub(super) async fn bars(
        &self,
        session: &Session,
        symbol: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<Candle>> {
        valid_session(session)?;
        let delay = session.delay_seconds("MISX").ok_or(Error::Rights)?;
        validate_request(symbol, from, to)?;
        let start = DateTime::from_timestamp(from, 0)
            .ok_or(Error::Input)?
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let end = DateTime::from_timestamp(to, 0)
            .ok_or(Error::Input)?
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let path = format!("/v1/instruments/{}/bars?timeframe=TIME_FRAME_M5&interval.start_time={}&interval.end_time={}", segment(symbol)?, urlencoding::encode(&start), urlencoding::encode(&end));
        let body = self
            .send(Method::GET, &path, None, Some(&session.token), false)
            .await?;
        let mut bars = parse_bars(&body, symbol, from, to)?;
        retain_mature_bars(&mut bars, Utc::now().timestamp(), delay);
        Ok(bars)
    }
    pub(super) async fn quote(&self, session: &Session, symbol: &str) -> Result<Quote> {
        valid_session(session)?;
        let (_, mic) = symbol.rsplit_once('@').ok_or(Error::Input)?;
        if mic != "MISX" || session.delay_seconds(mic).is_none() {
            return Err(Error::Rights);
        }
        let path = format!("/v1/instruments/{}/quotes/latest", segment(symbol)?);
        let body = self
            .send(Method::GET, &path, None, Some(&session.token), false)
            .await?;
        parse_quote(&body, symbol)
    }
}
// Conservative local policy, not a provider guarantee of candle finality.
fn retain_mature_bars(bars: &mut Vec<Candle>, now: i64, delay_seconds: u32) {
    bars.retain(|bar| {
        bar.timestamp
            .checked_add(300 + i64::from(delay_seconds))
            .is_some_and(|end| end <= now)
    });
}

pub(super) fn validate_request(symbol: &str, from: i64, to: i64) -> Result<()> {
    let code = symbol.strip_suffix("@MISX").ok_or(Error::Input)?;
    if code.is_empty()
        || code.len() > 32
        || !code.as_bytes()[0].is_ascii_alphanumeric()
        || !code.bytes().all(|c| {
            c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
        || from >= to
        || from < -62_135_596_800
        || to > 253_402_300_799
        || to
            .checked_sub(from)
            .is_none_or(|span| span > 30 * 24 * 60 * 60)
        || DateTime::from_timestamp(from, 0).is_none()
        || DateTime::from_timestamp(to, 0).is_none()
    {
        return Err(Error::Input);
    }
    Ok(())
}

/// Validate a single, bounded M5 REST response. No authorization or I/O.
pub fn parse_bars(bytes: &[u8], symbol: &str, from: i64, to: i64) -> Result<Vec<Candle>> {
    if bytes.len() > MAX_BODY || from >= to {
        return Err(Error::Contract);
    }
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::Contract)?;
    if text(&v, "symbol")? != symbol {
        return Err(Error::Contract);
    }
    let bars = v
        .get("bars")
        .and_then(|v| v.as_array())
        .ok_or(Error::Contract)?;
    let mut previous = None;
    let mut result = Vec::with_capacity(bars.len());
    for bar in bars {
        let ts =
            DateTime::parse_from_rfc3339(text(bar, "timestamp")?).map_err(|_| Error::Contract)?;
        let timestamp = ts.timestamp();
        if ts.timestamp_subsec_nanos() != 0
            || timestamp < from
            || timestamp > to
            || timestamp.rem_euclid(300) != 0
            || previous.is_some_and(|p| timestamp <= p)
        {
            return Err(Error::Contract);
        }
        let get = |field: &str| -> Result<Decimal> {
            let val = decimal(text(&bar[field], "value")?)?;
            Decimal::from_str_exact(&val).map_err(|_| Error::Contract)
        };
        let candle = Candle {
            timestamp,
            open: get("open")?,
            high: get("high")?,
            low: get("low")?,
            close: get("close")?,
            volume: get("volume")?,
        };
        if candle.open <= Decimal::ZERO
            || candle.high <= Decimal::ZERO
            || candle.low <= Decimal::ZERO
            || candle.close <= Decimal::ZERO
            || candle.volume < Decimal::ZERO
            || candle.low > candle.open
            || candle.low > candle.close
            || candle.high < candle.open
            || candle.high < candle.close
            || candle.low > candle.high
        {
            return Err(Error::Contract);
        }
        previous = Some(timestamp);
        // Some Finam replies include the documented exclusive end; validate and drop it.
        if timestamp < to {
            result.push(candle);
        }
    }
    Ok(result)
}

fn valid_session(s: &Session) -> Result<()> {
    if s.expires_at <= Utc::now().timestamp() {
        Err(Error::Expired)
    } else {
        Ok(())
    }
}
fn secret_body(name: &str, value: &str) -> Result<Zeroizing<String>> {
    // Serialize from borrowed strings to avoid constructing another secret Value.
    let mut map = std::collections::BTreeMap::new();
    map.insert(name, value);
    serde_json::to_string(&map)
        .map(Zeroizing::new)
        .map_err(|_| Error::Contract)
}
fn segment(s: &str) -> Result<String> {
    // Reject separators and URL control characters before percent encoding.
    if s.is_empty()
        || s.len() > 256
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'@'))
        || s == "."
        || s == ".."
    {
        return Err(Error::Input);
    }
    Ok(urlencoding::encode(s).into_owned())
}
fn retry_time(value: Option<&str>, now: i64) -> i64 {
    let seconds = value
        .and_then(|s| s.parse::<u32>().ok())
        .map(|n| now.saturating_add(i64::from(n)));
    let date = value
        .and_then(|s| DateTime::parse_from_rfc2822(s).ok())
        .map(|d| d.timestamp());
    seconds.or(date).unwrap_or(now.saturating_add(60)).max(now)
}
fn time(s: &str) -> Result<i64> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .map_err(|_| Error::Contract)
}
fn decimal(s: &str) -> Result<String> {
    // Decimal's scientific notation and rounding must not silently alter wire values.
    let digits = s.strip_prefix('-').unwrap_or(s);
    let (a, b) = digits.split_once('.').unwrap_or((digits, "0"));
    if a.is_empty()
        || b.is_empty()
        || !a.bytes().all(|x| x.is_ascii_digit())
        || !b.bytes().all(|x| x.is_ascii_digit())
    {
        return Err(Error::Contract);
    }
    Decimal::from_str_exact(s).map_err(|_| Error::Contract)?;
    Ok(s.to_owned())
}
fn text<'a>(v: &'a serde_json::Value, key: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or(Error::Contract)
}
fn parse_session(bytes: &[u8], token: Zeroizing<String>, now: i64) -> Result<Session> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::Contract)?;
    if v.get("readonly").and_then(|v| v.as_bool()) != Some(true) {
        return Err(Error::Rights);
    }
    let expires_at = time(text(&v, "expires_at")?)?;
    if expires_at <= now {
        return Err(Error::Expired);
    }
    let account_ids = v
        .get("account_ids")
        .and_then(|x| x.as_array())
        .ok_or(Error::Contract)?
        .iter()
        .map(|x| {
            let id = x.as_str().ok_or(Error::Contract)?;
            segment(id).map_err(|_| Error::Contract)?;
            Ok(id.to_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    let mut permissions = Vec::new();
    for p in v
        .get("md_permissions")
        .and_then(|x| x.as_array())
        .ok_or(Error::Contract)?
    {
        let allowed = match text(p, "quote_level")? {
            "QUOTE_LEVEL_LAST_PRICE"
            | "QUOTE_LEVEL_BEST_BID_OFFER"
            | "QUOTE_LEVEL_DEPTH_OF_MARKET"
            | "QUOTE_LEVEL_DEPTH_OF_BOOK" => true,
            "QUOTE_LEVEL_ACCESS_FORBIDDEN" => false,
            _ => return Err(Error::Rights),
        };
        let delay = p
            .get("delay_minutes")
            .and_then(|x| x.as_u64())
            .and_then(|x| u32::try_from(x).ok())
            .and_then(|x| x.checked_mul(60))
            .ok_or(Error::Contract)?;
        // A malformed second scope must not be ignored next to an allowed MIC.
        let mut scopes = 0;
        for field in ["mic", "country", "continent"] {
            if p.get(field).is_some() {
                text(p, field)?;
                scopes += 1;
            }
        }
        let worldwide = match p.get("worldwide") {
            None => false,
            Some(v) => v.as_bool().ok_or(Error::Contract)?,
        };
        if scopes + usize::from(worldwide) != 1 {
            return Err(Error::Contract);
        }
        let mic = p.get("mic").and_then(|v| v.as_str()).map(str::to_owned);
        permissions.push(Permission {
            mic,
            worldwide,
            allowed,
            delay,
        });
    }
    Ok(Session {
        token,
        account_ids,
        expires_at,
        permissions,
    })
}
fn parse_snapshot(bytes: &[u8], requested: &str, at: DateTime<Utc>) -> Result<Snapshot> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::Contract)?;
    if text(&v, "account_id")? != requested {
        return Err(Error::Stale);
    }
    let positions = v
        .get("positions")
        .and_then(|v| v.as_array())
        .ok_or(Error::Contract)?
        .iter()
        .map(|p| {
            Ok(Position {
                symbol: text(p, "symbol")?.to_owned(),
                quantity: decimal(text(&p["quantity"], "value")?)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let balances = v
        .get("cash")
        .and_then(|v| v.as_array())
        .ok_or(Error::Contract)?
        .iter()
        .map(|p| {
            let units = text(p, "units")?
                .parse::<i64>()
                .map_err(|_| Error::Contract)?;
            let nanos = p
                .get("nanos")
                .and_then(|v| v.as_i64())
                .ok_or(Error::Contract)?;
            if !(-999_999_999..=999_999_999).contains(&nanos)
                || (units > 0 && nanos < 0)
                || (units < 0 && nanos > 0)
            {
                return Err(Error::Contract);
            }
            let amount = Decimal::from(units)
                .checked_add(Decimal::from_i128_with_scale(i128::from(nanos), 9))
                .ok_or(Error::Contract)?;
            Ok(Balance {
                currency: text(p, "currency_code")?.to_owned(),
                amount: amount.normalize().to_string(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Snapshot {
        account_id: requested.to_owned(),
        positions,
        balances,
        as_of: at.to_rfc3339_opts(SecondsFormat::Secs, true),
    })
}
fn parse_quote(bytes: &[u8], symbol: &str) -> Result<Quote> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Error::Contract)?;
    let q = &v["quote"];
    if text(&v, "symbol")? != symbol || text(q, "symbol")? != symbol {
        return Err(Error::Contract);
    }
    let timestamp = text(q, "timestamp")?;
    if time(timestamp)? > Utc::now().timestamp() {
        return Err(Error::Contract);
    }
    let last = decimal(text(&q["last"], "value")?)?;
    if Decimal::from_str(&last).map_err(|_| Error::Contract)? <= Decimal::ZERO {
        return Err(Error::Contract);
    }
    Ok(Quote {
        symbol: symbol.to_owned(),
        last,
        timestamp: timestamp.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::VecDeque, sync::Mutex};
    struct Fake {
        replies: Mutex<VecDeque<Response>>,
        calls: Mutex<Vec<(Method, String)>>,
    }
    impl Fake {
        fn new(bodies: Vec<serde_json::Value>) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(
                    bodies
                        .into_iter()
                        .map(|b| Response {
                            status: StatusCode::OK,
                            retry_after: None,
                            body: Zeroizing::new(serde_json::to_vec(&b).unwrap()),
                        })
                        .collect(),
                ),
                calls: Mutex::new(Vec::new()),
            })
        }
    }
    #[async_trait]
    impl Transport for Fake {
        async fn request(
            &self,
            method: Method,
            path: &str,
            _: Option<Zeroizing<String>>,
            _: Option<&str>,
        ) -> Result<Response> {
            self.calls.lock().unwrap().push((method, path.to_owned()));
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or(Error::Protocol)
        }
    }
    fn details() -> serde_json::Value {
        json!({"readonly":true,"expires_at":"2099-01-01T00:00:00Z","account_ids":["test-1","test-2"],
            "md_permissions":[{"quote_level":"QUOTE_LEVEL_LAST_PRICE","delay_minutes":15,"mic":"MISX"}]})
    }
    fn session(v: &serde_json::Value) -> Result<Session> {
        parse_session(
            &serde_json::to_vec(v).unwrap(),
            Zeroizing::new("fake".into()),
            0,
        )
    }
    #[tokio::test]
    async fn only_allowlisted_requests_and_all_records() {
        let fake = Fake::new(vec![
            json!({"token":"fake"}),
            details(),
            json!({"account_id":"test-2","positions":[{"symbol":"A@MISX","quantity":{"value":"-1.25"}},{"symbol":"B@MISX","quantity":{"value":"0.0001"}}],
                "cash":[{"currency_code":"RUB","units":"-1","nanos":-250000000},{"currency_code":"USD","units":"0","nanos":1}]}),
            json!({"symbol":"A@MISX","quote":{"symbol":"A@MISX","timestamp":"2020-01-01T00:00:00Z","last":{"value":"12.345"}}}),
        ]);
        let client = RestClient {
            transport: fake.clone(),
        };
        let s = client
            .open(Zeroizing::new("test-key".into()))
            .await
            .unwrap();
        assert_eq!(s.delay_seconds("MISX"), Some(900));
        assert!(matches!(
            client.snapshot(&s, "unknown").await,
            Err(Error::Select)
        ));
        assert!(matches!(
            client.quote(&s, "A@OTHER").await,
            Err(Error::Rights)
        ));
        let snapshot = client.snapshot(&s, "test-2").await.unwrap();
        assert_eq!(snapshot.positions.len(), 2);
        assert_eq!(snapshot.positions[0].quantity, "-1.25");
        assert_eq!(snapshot.balances[0].amount, "-1.25");
        assert_eq!(snapshot.balances[1].amount, "0.000000001");
        assert_eq!(client.quote(&s, "A@MISX").await.unwrap().last, "12.345");
        assert_eq!(
            *fake.calls.lock().unwrap(),
            vec![
                (Method::POST, "/v1/sessions".into()),
                (Method::POST, "/v1/sessions/details".into()),
                (Method::GET, "/v1/accounts/test-2".into()),
                (Method::GET, "/v1/instruments/A%40MISX/quotes/latest".into())
            ]
        );
    }
    #[test]
    fn rights_and_permission_scope_fail_closed() {
        let mut v = details();
        v["readonly"] = json!(false);
        assert!(matches!(session(&v), Err(Error::Rights)));
        v.as_object_mut().unwrap().remove("readonly");
        assert!(matches!(session(&v), Err(Error::Rights)));
        v = details();
        v["md_permissions"][0]["quote_level"] = json!("QUOTE_LEVEL_NEW");
        assert!(matches!(session(&v), Err(Error::Rights)));
        v = details();
        v["md_permissions"][0]["worldwide"] = json!("invalid");
        assert!(matches!(session(&v), Err(Error::Contract)));
        v = details();
        v["md_permissions"][0]["mic"] = json!("OTHER");
        assert_eq!(session(&v).unwrap().delay_seconds("MISX"), None);
        v = details();
        v["md_permissions"][0]["delay_minutes"] = json!(-1);
        assert!(matches!(session(&v), Err(Error::Contract)));
        v = details();
        v["md_permissions"].as_array_mut().unwrap().push(json!({"quote_level":"QUOTE_LEVEL_ACCESS_FORBIDDEN","delay_minutes":0,"worldwide":true}));
        assert_eq!(session(&v).unwrap().delay_seconds("MISX"), None);
        v = details();
        v["expires_at"] = json!("1970-01-01T00:00:00Z");
        assert!(matches!(session(&v), Err(Error::Expired)));
    }
    #[test]
    fn empty_wrong_and_invalid_snapshots() {
        let at = Utc::now();
        let empty = json!({"account_id":"test-1","positions":[],"cash":[]});
        let s = parse_snapshot(&serde_json::to_vec(&empty).unwrap(), "test-1", at).unwrap();
        assert!(s.positions.is_empty() && s.balances.is_empty());
        assert!(matches!(
            parse_snapshot(&serde_json::to_vec(&empty).unwrap(), "test-2", at),
            Err(Error::Stale)
        ));
        let invalid = json!({"account_id":"test-1","positions":[],"cash":[{"currency_code":"RUB","units":"-1","nanos":1}]});
        assert!(matches!(
            parse_snapshot(&serde_json::to_vec(&invalid).unwrap(), "test-1", at),
            Err(Error::Contract)
        ));
        assert!(decimal("0.12345678901234567890123456789").is_err());
        assert!(decimal("NaN").is_err());
    }
    #[tokio::test]
    async fn bars_use_official_path_and_exact_decimals() {
        let fake = Fake::new(vec![json!({"symbol":"A@MISX", "bars":[
            {"timestamp":"2020-01-01T00:00:00Z", "open":{"value":"1.23"}, "high":{"value":"2"}, "low":{"value":"1"}, "close":{"value":"1.5"}, "volume":{"value":"0"}}
        ]})]);
        let client = RestClient {
            transport: fake.clone(),
        };
        let session = Session::fixture(vec![], 4_102_444_800);
        let from = 1_577_836_800;
        let bars = client
            .bars(&session, "A@MISX", from, from + 300)
            .await
            .unwrap();
        assert_eq!(bars[0].open, Decimal::from_str_exact("1.23").unwrap());
        assert_eq!(bars[0].volume, Decimal::ZERO);
        let mut near = bars.clone();
        retain_mature_bars(&mut near, from + 299, 0);
        assert!(near.is_empty());
        let mut delayed = bars.clone();
        retain_mature_bars(&mut delayed, from + 300 + 899, 900);
        assert!(delayed.is_empty());
        let mut ready = bars.clone();
        retain_mature_bars(&mut ready, from + 300 + 900, 900);
        assert_eq!(ready.len(), 1);
        assert_eq!(fake.calls.lock().unwrap()[0].1, "/v1/instruments/A%40MISX/bars?timeframe=TIME_FRAME_M5&interval.start_time=2020-01-01T00%3A00%3A00Z&interval.end_time=2020-01-01T00%3A05%3A00Z");
    }

    #[test]
    fn bars_drop_inclusive_wire_end_for_adjacent_windows() {
        let from = 1_577_836_800;
        let row = |timestamp: &str| json!({"timestamp":timestamp,"open":{"value":"1"},"high":{"value":"2"},"low":{"value":"1"},"close":{"value":"1.5"},"volume":{"value":"0"}});
        let first = json!({"symbol":"A@MISX", "bars":[row("2020-01-01T00:00:00Z"),row("2020-01-01T00:05:00Z")]});
        let second = json!({"symbol":"A@MISX", "bars":[row("2020-01-01T00:05:00Z"),row("2020-01-01T00:10:00Z")]});
        let left = parse_bars(
            &serde_json::to_vec(&first).unwrap(),
            "A@MISX",
            from,
            from + 300,
        )
        .unwrap();
        let right = parse_bars(
            &serde_json::to_vec(&second).unwrap(),
            "A@MISX",
            from + 300,
            from + 600,
        )
        .unwrap();
        assert_eq!(
            left.iter()
                .chain(&right)
                .map(|c| c.timestamp)
                .collect::<Vec<_>>(),
            vec![from, from + 300]
        );
        let mut malformed = first;
        malformed["bars"][1]["close"]["value"] = json!("NaN");
        assert!(parse_bars(
            &serde_json::to_vec(&malformed).unwrap(),
            "A@MISX",
            from,
            from + 300
        )
        .is_err());
    }

    #[test]
    fn bars_reject_invalid_wire_and_ranges() {
        let from = 1_577_836_800;
        let good = json!({"symbol":"A@MISX", "bars":[
            {"timestamp":"2020-01-01T00:00:00Z", "open":{"value":"1"}, "high":{"value":"2"}, "low":{"value":"1"}, "close":{"value":"1.5"}, "volume":{"value":"0"}}
        ]});
        let parse = |v: &serde_json::Value| {
            parse_bars(&serde_json::to_vec(v).unwrap(), "A@MISX", from, from + 300)
        };
        assert_eq!(parse(&good).unwrap().len(), 1);
        let mut v = good.clone();
        v["bars"] = json!([]);
        assert!(parse(&v).unwrap().is_empty());
        for (field, value) in [
            ("open", "NaN"),
            ("high", "0.9"),
            ("low", "3"),
            ("close", "-1"),
            ("volume", "-1"),
            ("volume", "0.12345678901234567890123456789"),
        ] {
            let mut v = good.clone();
            v["bars"][0][field]["value"] = json!(value);
            assert!(parse(&v).is_err(), "{field} {value}");
        }
        for ts in [
            "2019-12-31T23:59:59Z",
            "2020-01-01T00:10:00Z",
            "2020-01-01T00:00:01Z",
            "2020-01-01T00:00:00.1Z",
            "bad",
        ] {
            let mut v = good.clone();
            v["bars"][0]["timestamp"] = json!(ts);
            assert!(parse(&v).is_err(), "{ts}");
        }
        let mut v = good.clone();
        v["symbol"] = json!("OTHER@MISX");
        assert!(parse(&v).is_err());
        let mut v = good.clone();
        let row = v["bars"][0].clone();
        v["bars"].as_array_mut().unwrap().push(row);
        assert!(parse(&v).is_err());
        assert!(validate_request("A@MISX", from, from).is_err());
        assert!(validate_request("A@MISX", from, from + 30 * 24 * 60 * 60 + 1).is_err());
        assert!(validate_request("A@OTHER", from, from + 300).is_err());
        assert!(validate_request("A@MISX", i64::MIN, i64::MAX).is_err());
    }

    #[test]
    fn retry_after_and_path_validation() {
        assert_eq!(retry_time(Some("15"), 100), 115);
        assert_eq!(retry_time(None, 100), 160);
        assert_eq!(retry_time(Some("Thu, 01 Jan 1970 00:03:20 GMT"), 100), 200);
        for bad in ["../orders", "a/b", "%2f", "", "..", "a?x"] {
            assert!(segment(bad).is_err());
        }
    }
    #[tokio::test]
    async fn expired_or_rate_limited_does_not_retry() {
        let fake = Fake::new(vec![]);
        fake.replies.lock().unwrap().push_back(Response {
            status: StatusCode::TOO_MANY_REQUESTS,
            retry_after: Some("30".into()),
            body: Zeroizing::new(vec![]),
        });
        let client = RestClient {
            transport: fake.clone(),
        };
        assert!(matches!(
            client.open(Zeroizing::new("fake".into())).await,
            Err(Error::Rate(_))
        ));
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
        let expired = Session::fixture(vec!["test-1".into()], 0);
        assert!(matches!(
            client.snapshot(&expired, "test-1").await,
            Err(Error::Expired)
        ));
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }
}
