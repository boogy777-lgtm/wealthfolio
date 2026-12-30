//! One Finam session per profile. Only an explicitly provisioned Android build can use REST.
mod live;
#[cfg(test)]
mod live_tests;
pub mod provider;
mod rest;
pub use rest::parse_bars as decode_m5_page;
mod transport;

use crate::secrets::{SecretStore, FINAM_DEMO_KEY, FINAM_READONLY_KEY};
use chrono::{DateTime, SecondsFormat, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use transport::{Mock, Op, Session};
use zeroize::Zeroizing;

/// A Finam M5 bar, with timestamp in UTC epoch seconds. No finality is implied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Candle {
    pub timestamp: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
}

/// Opaque admission token, valid only for the issuing service and permission generation.
#[derive(Clone, Debug)]
pub struct CandleTicket {
    service_id: uuid::Uuid,
    generation: u64,
    version: u64,
}

#[derive(Clone, Debug)]
pub struct CandleBatch {
    pub candles: Vec<Candle>,
    pub ticket: CandleTicket,
    pub delay_seconds: u32,
}

pub const DEMO_KEY: &str = "demo-readonly";
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Off,
    Rights,
    Select,
    Stale,
    Expired,
    Revoked,
    Rate(i64),
    Storage,
    Contract,
    Protocol,
    Input,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Function disabled",
            Self::Rights => "Access denied",
            Self::Select => "Select an available account",
            Self::Stale => "Response is stale",
            Self::Expired => "Session expired",
            Self::Revoked => "Key revoked",
            Self::Rate(_) => "Rate limited",
            Self::Storage => "Secret store unavailable",
            Self::Contract => "Invalid response",
            Self::Protocol => "Connection failed",
            Self::Input => "Invalid Finam input",
        })
    }
}
fn format_time(t: i64) -> String {
    DateTime::from_timestamp(t, 0)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}
fn now() -> i64 {
    Utc::now().timestamp().max(transport::CLOCK)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    symbol: String,
    quantity: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    currency: String,
    amount: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    account_id: String,
    positions: Vec<Position>,
    balances: Vec<Balance>,
    as_of: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    connected: bool,
    has_key: bool,
    quotes_enabled: bool,
    stream_enabled: bool,
    account_enabled: bool,
    accounts: Vec<String>,
    selected_account: Option<String>,
    snapshot: Option<Snapshot>,
    delay_seconds: Option<u32>,
    selection_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_at: Option<String>,
    read_only_mode: bool,
}
#[derive(Default)]
struct State {
    broker: Mock,
    // The JWT has one owner. The common Session is only the non-secret permission view.
    access: Option<Arc<rest::Session>>,
    cancel: Option<tokio::sync::watch::Sender<()>>,
    session: Option<Session>,
    connected: bool,
    flags: [bool; 3],
    selected: Option<String>,
    selection_version: String,
    retry_at: Option<i64>,
    snapshot: Option<Snapshot>,
    generation: u64,
    versions: [u64; 3],
    retired: bool,
}
/// One instance belongs to one profile runtime. The mutex serializes refresh and admission.
pub struct FinamService {
    state: Mutex<State>,
    service_id: uuid::Uuid,
    store: Arc<dyn SecretStore>,
    profile: String,
    read_only: bool,
    http: std::sync::OnceLock<rest::RestClient>,
    // Serialize only authorization. Revocation must not wait behind network I/O.
    authorizing: tokio::sync::Mutex<()>,
}
impl FinamService {
    pub fn new(store: Arc<dyn SecretStore>, profile: String) -> Self {
        Self {
            state: Mutex::new(State {
                selection_version: uuid::Uuid::new_v4().to_string(),
                ..State::default()
            }),
            service_id: uuid::Uuid::new_v4(),
            store,
            profile,
            read_only: false,
            http: std::sync::OnceLock::new(),
            authorizing: tokio::sync::Mutex::new(()),
        }
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| Error::Storage)
    }
    fn session_time(&self) -> i64 {
        if self.read_only {
            Utc::now().timestamp()
        } else {
            now()
        }
    }
    fn key_name(&self) -> &'static str {
        if self.read_only {
            FINAM_READONLY_KEY
        } else {
            FINAM_DEMO_KEY
        }
    }
    fn has_key(&self) -> Result<bool> {
        let key = self
            .store
            .get_secret(self.key_name())
            .map_err(|_| Error::Storage)?
            .map(Zeroizing::new);
        Ok(key.is_some_and(|k| {
            if self.read_only {
                !k.is_empty() && k.as_str() != DEMO_KEY
            } else {
                k.as_str() == DEMO_KEY
            }
        }))
    }
    fn ensure(&self, s: &mut State) -> Result<()> {
        if s.retired || !s.connected {
            return Err(Error::Off);
        }
        if !self.has_key()? {
            Self::reset(s);
            return Err(Error::Storage);
        }
        if s.session
            .as_ref()
            .is_some_and(|session| session.until > self.session_time())
        {
            return Ok(());
        }
        if self.read_only {
            return Err(Error::Expired);
        }
        let session = match s.broker.session(&self.profile, now()) {
            Ok(session) => session,
            Err(error) => {
                Self::reset(s);
                return Err(error);
            }
        };
        if session.delay.is_none() {
            s.flags[0] = false;
            s.flags[1] = false;
        }
        if session.accounts.is_empty() {
            s.flags[2] = false;
        }
        s.selection_version = uuid::Uuid::new_v4().to_string();
        s.snapshot = None;
        if s.selected
            .as_ref()
            .is_some_and(|id| !session.accounts.contains(id))
        {
            s.selected = None;
            s.snapshot = None;
        }
        s.generation = s.generation.wrapping_add(1);
        s.session = Some(session);
        Ok(())
    }
    fn reset(s: &mut State) {
        s.cancel = None;
        s.access = None;
        s.generation = s.generation.wrapping_add(1);
        s.connected = false;
        s.flags = [false; 3];
        s.session = None;
        s.selected = None;
        s.snapshot = None;
        s.selection_version = uuid::Uuid::new_v4().to_string();
        s.retry_at = None;
    }
    fn status_locked(&self, s: &State) -> Result<Status> {
        let has_key = self.has_key()?;
        let active = has_key
            && s.connected
            && !s.retired
            && s.session
                .as_ref()
                .is_some_and(|session| session.until > self.session_time());
        let session = s.session.as_ref().filter(|_| active);
        Ok(Status {
            connected: active,
            has_key,
            quotes_enabled: active && s.flags[0],
            stream_enabled: active && s.flags[1],
            account_enabled: active && s.flags[2],
            accounts: session.map(|x| x.accounts.clone()).unwrap_or_default(),
            selected_account: if active { s.selected.clone() } else { None },
            snapshot: if active && s.flags[2] {
                s.snapshot.clone()
            } else {
                None
            },
            delay_seconds: session.and_then(|x| x.delay),
            selection_version: s.selection_version.clone(),
            retry_at: s.retry_at.map(format_time),
            read_only_mode: self.read_only,
        })
    }

    pub fn status(&self) -> Result<Status> {
        let mut s = self.lock()?;
        if s.retired {
            return Err(Error::Off);
        }
        let status = self.status_locked(&s);
        if s.connected && !matches!(&status, Ok(value) if value.has_key) {
            Self::reset(&mut s);
        }
        status
    }
    pub fn connect(&self, key: Option<String>) -> Result<Status> {
        if self.read_only {
            return Err(Error::Off);
        }
        let mut s = self.lock()?;
        if s.retired {
            return Err(Error::Off);
        }
        match key.as_deref() {
            Some(DEMO_KEY) => {}
            None if self.has_key()? => {}
            _ => return Err(Error::Input),
        }
        Self::reset(&mut s);
        let session = s.broker.session(&self.profile, now())?;
        if session.delay.is_none() && session.accounts.is_empty() {
            return Err(Error::Rights);
        }
        if key.is_some() {
            self.store
                .set_secret(FINAM_DEMO_KEY, DEMO_KEY)
                .map_err(|_| Error::Storage)?;
        }
        s.session = Some(session);
        s.connected = true;
        self.status_locked(&s)
    }
    fn validate_mask(s: &State, quotes: bool, stream: bool, account: bool) -> Result<()> {
        if stream && s.access.is_some() {
            return Err(Error::Rights);
        }
        let session = s.session.as_ref().ok_or(Error::Off)?;
        if (quotes || stream) && session.delay.is_none() || account && session.accounts.is_empty() {
            return Err(Error::Rights);
        }
        Ok(())
    }
    pub fn validate_permissions(&self, quotes: bool, stream: bool, account: bool) -> Result<()> {
        let mut s = self.lock()?;
        self.ensure(&mut s)?;
        Self::validate_mask(&s, quotes, stream, account)
    }
    pub fn set_permissions(&self, quotes: bool, stream: bool, account: bool) -> Result<Status> {
        let mut s = self.lock()?;
        self.ensure(&mut s)?;
        Self::validate_mask(&s, quotes, stream, account)?;
        for (i, flag) in [quotes, stream, account].into_iter().enumerate() {
            if s.flags[i] != flag {
                s.versions[i] = s.versions[i].wrapping_add(1);
            }
        }
        if !account && s.flags[2] {
            s.selection_version = uuid::Uuid::new_v4().to_string();
            s.selected = None;
            s.snapshot = None;
        }
        if s.flags != [quotes, stream, account] {
            s.cancel = None;
        }
        s.flags = [quotes, stream, account];
        self.status_locked(&s)
    }
    pub fn permissions(&self) -> Result<[bool; 3]> {
        let s = self.lock()?;
        if s.retired || !s.connected {
            return Err(Error::Off);
        }
        Ok(s.flags)
    }
    pub fn quotes_enabled(&self) -> bool {
        self.lock().is_ok_and(|s| {
            !s.retired
                && s.connected
                && s.flags[0]
                && s.session
                    .as_ref()
                    .is_some_and(|v| v.until > self.session_time())
                && self.has_key().unwrap_or(false)
        })
    }
    pub fn set_quotes(&self, enabled: bool) -> Result<()> {
        let mut s = self.lock()?;
        if enabled {
            self.ensure(&mut s)?;
            if s.session
                .as_ref()
                .and_then(|session| session.delay)
                .is_none()
            {
                return Err(Error::Rights);
            }
        } else if s.retired {
            return Err(Error::Off);
        }
        if s.flags[0] != enabled {
            s.cancel = None;
            s.versions[0] = s.versions[0].wrapping_add(1);
        }
        s.flags[0] = enabled;
        Ok(())
    }
    pub fn select_account(&self, id: String) -> Result<Status> {
        let mut s = self.lock()?;
        if s.retired || !s.connected || !s.flags[2] {
            return Err(Error::Off);
        }
        self.ensure(&mut s)?;
        if !s.flags[2] {
            return Err(Error::Off);
        }
        if !s
            .session
            .as_ref()
            .is_some_and(|session| session.accounts.contains(&id))
        {
            return Err(Error::Select);
        }
        s.versions[2] = s.versions[2].wrapping_add(1);
        s.selection_version = uuid::Uuid::new_v4().to_string();
        s.cancel = None;
        s.selected = Some(id);
        s.snapshot = None;
        self.status_locked(&s)
    }
    pub fn refresh_account(&self, requested: &str, selection_version: &str) -> Result<Status> {
        if self.read_only {
            return Err(Error::Off);
        }
        let mut s = self.lock()?;
        if s.retired || !s.connected || !s.flags[2] {
            return Err(Error::Off);
        }
        self.ensure(&mut s)?;
        if !s.flags[2] {
            return Err(Error::Off);
        }
        // Bind the button press to its account, even when a newer selection
        // reaches the runtime before this IPC request.
        let id = s.selected.clone().ok_or(Error::Select)?;
        if id != requested || s.selection_version != selection_version {
            return Err(Error::Stale);
        }
        let at = now();
        let raw = Self::send(&mut s, Op::Snapshot, Some(&id), at)?;
        transport::decode(Op::Snapshot, &raw, Some(&id), at)?;
        let text = |v: &serde_json::Value| v.as_str().map(str::to_owned).ok_or(Error::Contract);
        s.snapshot = Some(Snapshot {
            account_id: id,
            positions: vec![Position {
                symbol: text(&raw["positions"][0]["symbol"])?,
                quantity: text(&raw["positions"][0]["quantity"]["value"])?,
            }],
            balances: vec![Balance {
                currency: text(&raw["cash"][0]["currency_code"])?,
                amount: text(&raw["cash"][0]["units"])?,
            }],
            as_of: format_time(at),
        });
        self.status_locked(&s)
    }
    // The ticket spans registry awaits. Disable, reconnect, refresh, or profile
    // retirement invalidates it before the result can leave the host.
    fn quote_ticket(&self) -> Result<(u64, u64)> {
        let mut s = self.lock()?;
        if s.retired || !s.connected || !s.flags[0] {
            return Err(Error::Off);
        }
        self.ensure(&mut s)?;
        if !s.flags[0] {
            return Err(Error::Rights);
        }
        Ok((s.generation, s.versions[0]))
    }
    /// Admit a page supplied by the offline M5 simulator. No quote, history or
    /// account request is made just to obtain a permission generation.
    pub fn demo_candle_ticket(&self, symbol: &str) -> Result<CandleTicket> {
        if self.is_read_only_build() {
            return Err(Error::Off);
        }
        if !matches!(symbol, "ALFA@MISX" | "BETA@MISX") {
            return Err(Error::Input);
        }
        let ticket = self.quote_ticket()?;
        let s = self.lock()?;
        self.check_quote(&s, ticket)?;
        if let Some(at) = s.retry_at.filter(|at| *at > self.session_time()) {
            return Err(Error::Rate(at));
        }
        Ok(self.candle_ticket(&s))
    }

    fn candle_ticket(&self, s: &State) -> CandleTicket {
        CandleTicket {
            service_id: self.service_id,
            generation: s.generation,
            version: s.versions[0],
        }
    }

    /// Check again at the database queue's admission point; the caller must
    /// also handle changes between this check and transaction commit.
    pub fn check_candle_ticket(&self, ticket: &CandleTicket) -> Result<()> {
        if ticket.service_id != self.service_id {
            return Err(Error::Stale);
        }
        let s = self.lock()?;
        if s.retired
            || !s.connected
            || !s.flags[0]
            || (ticket.generation, ticket.version) != (s.generation, s.versions[0])
            || !s
                .session
                .as_ref()
                .is_some_and(|session| session.until > self.session_time())
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    fn accept_quote(&self, ticket: (u64, u64)) -> Result<()> {
        let s = self.lock()?;
        self.check_quote(&s, ticket)
    }
    fn check_quote(&self, s: &State, ticket: (u64, u64)) -> Result<()> {
        if s.retired
            || !s.connected
            || !s.flags[0]
            || !self.has_key()?
            || ticket != (s.generation, s.versions[0])
            || !s
                .session
                .as_ref()
                .is_some_and(|session| session.until > self.session_time())
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn demo_quote_count(&self) -> u32 {
        self.lock().unwrap().broker.counts.quotes
    }
    pub fn demo_quote(&self) -> Result<serde_json::Value> {
        self.demo_op(Op::Quote)
    }
    fn demo_quote_ticket(&self, ticket: (u64, u64)) -> Result<serde_json::Value> {
        let mut s = self.lock()?;
        self.check_quote(&s, ticket)?;
        let at = now();
        let raw = Self::send(&mut s, Op::Quote, None, at)?;
        transport::decode(Op::Quote, &raw, None, at)
    }
    pub fn demo_stream(&self) -> Result<serde_json::Value> {
        self.demo_op(Op::Stream)
    }
    pub fn demo_history_raw(&self) -> Result<serde_json::Value> {
        let mut s = self.lock()?;
        if s.retired || !s.connected || !s.flags[0] {
            return Err(Error::Off);
        }
        self.ensure(&mut s)?;
        if !s.flags[0] {
            return Err(Error::Off);
        }
        let at = now();
        let raw = Self::send(&mut s, Op::History, None, at)?;
        transport::decode(Op::History, &raw, None, at)?;
        Ok(raw)
    }
    fn demo_op(&self, op: Op) -> Result<serde_json::Value> {
        let mut s = self.lock()?;
        if s.retired || !s.connected || !s.flags[op.lane()] {
            return Err(Error::Off);
        }
        self.ensure(&mut s)?;
        if !s.flags[op.lane()] {
            return Err(Error::Off);
        }
        let at = now();
        let raw = Self::send(&mut s, op, None, at)?;
        transport::decode(op, &raw, None, at)
    }
    fn send(s: &mut State, op: Op, account: Option<&str>, at: i64) -> Result<serde_json::Value> {
        if s.access.is_some() {
            return Err(Error::Off);
        }
        let result = s.broker.send(op, account, at);
        if let Err(Error::Rate(until)) = result {
            s.retry_at = Some(until);
        }
        result
    }
    /// Clear all access after a database restore while allowing a later connection.
    pub fn invalidate(&self) {
        if let Ok(mut s) = self.lock() {
            Self::reset(&mut s);
        }
    }
    pub fn disconnect(&self) -> Result<Status> {
        let mut s = self.lock()?;
        if s.retired {
            return Err(Error::Off);
        }
        Self::reset(&mut s);
        self.status_locked(&s)
    }
    pub fn delete(&self) -> Result<Status> {
        let mut s = self.lock()?;
        if s.retired {
            return Err(Error::Off);
        }
        Self::reset(&mut s);
        self.store
            .delete_secret(self.key_name())
            .or_else(|error| {
                // Some native stores report missing credentials on repeat removal.
                if matches!(self.store.get_secret(self.key_name()), Ok(None)) {
                    Ok(())
                } else {
                    Err(error)
                }
            })
            .map_err(|_| Error::Storage)?;
        self.status_locked(&s)
    }
    pub fn retire(&self) {
        if let Ok(mut s) = self.lock() {
            Self::reset(&mut s);
            s.retired = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Store(Mutex<Option<String>>);
    impl SecretStore for Store {
        fn set_secret(&self, _: &str, value: &str) -> crate::Result<()> {
            *self.0.lock().unwrap() = Some(value.to_owned());
            Ok(())
        }
        fn get_secret(&self, _: &str) -> crate::Result<Option<String>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn delete_secret(&self, _: &str) -> crate::Result<()> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }
    fn service() -> FinamService {
        FinamService::new(Arc::new(Store::default()), "test".into())
    }
    #[test]
    fn recovery_admission_does_not_read_or_grant_history() {
        let mut svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        assert!(svc.demo_candle_ticket("ALFA@MISX").is_err());
        svc.set_quotes(true).unwrap();
        assert!(svc.demo_candle_ticket("OTHER@MISX").is_err());
        let ticket = svc.demo_candle_ticket("BETA@MISX").unwrap();
        svc.check_candle_ticket(&ticket).unwrap();
        assert_eq!(svc.lock().unwrap().broker.counts.history, 0);
        svc.set_quotes(false).unwrap();
        assert!(svc.check_candle_ticket(&ticket).is_err());
        svc.read_only = true;
        assert!(matches!(
            svc.demo_candle_ticket("ALFA@MISX"),
            Err(Error::Off)
        ));
    }

    #[tokio::test]
    async fn m5_demo_adjacent_ranges_and_ticket_invalidation() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_quotes(true).unwrap();
        let from = chrono::DateTime::parse_from_rfc3339("2026-12-28T10:00:00Z")
            .unwrap()
            .timestamp();
        let left = svc
            .read_candles("ALFA@MISX", from, from + 900)
            .await
            .unwrap();
        let right = svc
            .read_candles("ALFA@MISX", from + 900, from + 1500)
            .await
            .unwrap();
        assert_eq!(left.candles.len(), 3);
        assert_eq!(right.candles.len(), 2);
        assert_eq!(
            left.candles
                .iter()
                .chain(&right.candles)
                .map(|c| c.close.to_string())
                .collect::<Vec<_>>(),
            vec!["100", "100", "100", "104", "101"]
        );
        svc.check_candle_ticket(&left.ticket).unwrap();
        svc.set_quotes(false).unwrap();
        let count = svc.lock().unwrap().broker.counts.history;
        assert!(matches!(
            svc.read_candles("ALFA@MISX", from, from + 300).await,
            Err(Error::Off)
        ));
        assert_eq!(svc.lock().unwrap().broker.counts.history, count);
        svc.set_quotes(true).unwrap();
        assert!(matches!(
            svc.check_candle_ticket(&left.ticket),
            Err(Error::Stale)
        ));
    }

    #[test]
    fn all_permissions_are_independent_and_account_is_explicit() {
        for mask in 0..8 {
            let svc = service();
            svc.connect(Some(DEMO_KEY.into())).unwrap();
            svc.set_permissions(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0)
                .unwrap();
            assert_eq!(svc.demo_quote().is_ok(), mask & 1 != 0);
            assert_eq!(svc.demo_history_raw().is_ok(), mask & 1 != 0);
            assert_eq!(svc.demo_stream().is_ok(), mask & 2 != 0);
            {
                let s = svc.lock().unwrap();
                assert_eq!(s.broker.counts.quotes, u32::from(mask & 1 != 0));
                assert_eq!(s.broker.counts.history, u32::from(mask & 1 != 0));
                assert_eq!(s.broker.counts.stream, u32::from(mask & 2 != 0));
            }
            assert!(svc
                .refresh_account("test-sim-1", &svc.status().unwrap().selection_version)
                .is_err());
            assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
            if mask & 4 != 0 {
                svc.select_account("test-sim-1".into()).unwrap();
                assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
                assert!(svc
                    .refresh_account("test-sim-1", &svc.status().unwrap().selection_version)
                    .unwrap()
                    .snapshot
                    .is_some());
            }
        }
    }
    #[test]
    fn refresh_is_single_for_32_concurrent_operations() {
        let svc = Arc::new(service());
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        svc.lock().unwrap().session.as_mut().unwrap().until = 0;
        let threads: Vec<_> = (0..32)
            .map(|_| {
                let svc = svc.clone();
                std::thread::spawn(move || svc.demo_quote().unwrap())
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(svc.lock().unwrap().broker.counts.sessions, 2);
    }
    #[test]
    fn disconnect_delete_and_profile_retirement_revoke_access() {
        let svc = service();
        assert!(svc.connect(Some("real-key".into())).is_err());
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, true, true).unwrap();
        svc.select_account("test-sim-1".into()).unwrap();
        svc.refresh_account("test-sim-1", &svc.status().unwrap().selection_version)
            .unwrap();
        let status = svc.disconnect().unwrap();
        assert!(status.has_key);
        assert!(status.snapshot.is_none());
        assert!(svc.demo_quote().is_err());
        assert!(svc.demo_stream().is_err());
        svc.connect(None).unwrap();
        assert!(!svc.delete().unwrap().has_key);
        assert!(svc.connect(None).is_err());
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.retire();
        assert!(svc.connect(None).is_err());
        assert!(svc.demo_quote().is_err());
    }
    #[test]
    fn late_quote_tickets_are_rejected_after_state_changes() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        let ticket = svc.quote_ticket().unwrap();
        svc.set_permissions(false, false, false).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        assert!(matches!(svc.accept_quote(ticket), Err(Error::Stale)));
        let ticket = svc.quote_ticket().unwrap();
        svc.lock().unwrap().session.as_mut().unwrap().until = 0;
        svc.demo_quote().unwrap();
        assert!(matches!(svc.accept_quote(ticket), Err(Error::Stale)));
        let ticket = svc.quote_ticket().unwrap();
        svc.disconnect().unwrap();
        svc.connect(None).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        assert!(matches!(svc.accept_quote(ticket), Err(Error::Stale)));
        let ticket = svc.quote_ticket().unwrap();
        svc.retire();
        assert!(matches!(svc.accept_quote(ticket), Err(Error::Stale)));
    }
    #[test]
    fn reordered_refresh_cannot_read_the_new_selection() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(false, false, true).unwrap();
        svc.select_account("test-sim-2".into()).unwrap();
        svc.select_account("test-sim-1".into()).unwrap();
        assert!(matches!(
            svc.refresh_account("test-sim-2", &svc.status().unwrap().selection_version),
            Err(Error::Stale)
        ));
        assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
        assert!(svc.status().unwrap().snapshot.is_none());
        assert!(svc
            .refresh_account("test-sim-1", &svc.status().unwrap().selection_version)
            .unwrap()
            .snapshot
            .is_some());
    }

    #[test]
    fn unavailable_or_revoked_session_cannot_keep_a_snapshot() {
        use transport::Fault;
        for fault in [
            Fault::Revoked,
            Fault::Expired,
            Fault::BadDelay,
            Fault::MissingReadOnly,
        ] {
            let svc = service();
            svc.connect(Some(DEMO_KEY.into())).unwrap();
            svc.set_permissions(true, true, true).unwrap();
            svc.select_account("test-sim-2".into()).unwrap();
            assert!(svc
                .refresh_account("test-sim-2", &svc.status().unwrap().selection_version)
                .unwrap()
                .snapshot
                .is_some());
            {
                let mut s = svc.lock().unwrap();
                s.session.as_mut().unwrap().until = 0;
                s.broker.fault = fault;
            }
            assert!(svc.demo_quote().is_err());
            assert!(svc.demo_stream().is_err());
            let status = svc.status().unwrap();
            assert!(!status.connected && status.snapshot.is_none());
            assert_eq!(svc.lock().unwrap().broker.counts.sessions, 2);
        }
    }

    #[test]
    fn quote_entitlement_and_account_entitlement_do_not_imply_each_other() {
        use transport::Fault;
        for fault in [Fault::Forbidden, Fault::OtherMic] {
            let svc = service();
            svc.lock().unwrap().broker.fault = fault;
            svc.connect(Some(DEMO_KEY.into())).unwrap();
            assert!(matches!(
                svc.set_permissions(true, false, false),
                Err(Error::Rights)
            ));
            svc.set_permissions(false, false, true).unwrap();
            svc.select_account("test-sim-2".into()).unwrap();
            let status = svc
                .refresh_account("test-sim-2", &svc.status().unwrap().selection_version)
                .unwrap();
            assert_eq!(status.snapshot.unwrap().positions[0].symbol, "PAPER-B");
            assert!(svc.demo_quote().is_err());
            assert_eq!(svc.lock().unwrap().broker.counts.quotes, 0);
        }
        let svc = service();
        svc.lock().unwrap().broker.fault = Fault::NoAccounts;
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        assert!(matches!(
            svc.set_permissions(false, false, true),
            Err(Error::Rights)
        ));
        svc.set_permissions(true, true, false).unwrap();
        assert!(svc.demo_quote().is_ok());
        assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
    }

    #[test]
    fn bad_replies_are_discarded_without_retry_or_cross_account_delivery() {
        use transport::Fault;
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, true, true).unwrap();
        svc.select_account("test-sim-2".into()).unwrap();
        svc.lock().unwrap().broker.fault = Fault::WrongAccount;
        assert!(matches!(
            svc.refresh_account("test-sim-2", &svc.status().unwrap().selection_version),
            Err(Error::Stale)
        ));
        assert!(svc.status().unwrap().snapshot.is_none());
        svc.lock().unwrap().broker.fault = Fault::NoHandshake;
        assert!(matches!(svc.demo_stream(), Err(Error::Protocol)));
        for fault in [Fault::BadQuote, Fault::WrongVenue] {
            svc.lock().unwrap().broker.fault = fault;
            assert!(svc.demo_quote().is_err());
        }
        svc.lock().unwrap().broker.fault = Fault::Rate;
        let before = now();
        assert!(matches!(svc.demo_quote(), Err(Error::Rate(until)) if until >= before+30));
        assert_eq!(svc.lock().unwrap().broker.counts.quotes, 3);
    }

    #[test]
    fn selection_tokens_reject_aba_reconnect_restore_and_new_runtime() {
        let store = Arc::new(Store::default());
        let svc = FinamService::new(store.clone(), "test".into());
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(false, false, true).unwrap();
        let old = svc
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        svc.select_account("test-sim-2".into()).unwrap();
        let current = svc
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        assert_ne!(old, current);
        assert!(matches!(
            svc.refresh_account("test-sim-1", &old),
            Err(Error::Stale)
        ));
        assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
        svc.refresh_account("test-sim-1", &current).unwrap();
        svc.disconnect().unwrap();
        svc.connect(None).unwrap();
        svc.set_permissions(false, false, true).unwrap();
        let reconnected = svc
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        assert_ne!(current, reconnected);
        svc.invalidate();
        assert!(!svc.status().unwrap().connected);
        svc.connect(None).unwrap();
        svc.set_permissions(false, false, true).unwrap();
        let restored = svc
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        assert_ne!(reconnected, restored);
        let another = FinamService::new(store, "test".into());
        another.connect(None).unwrap();
        another.set_permissions(false, false, true).unwrap();
        let recreated = another
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        assert_ne!(restored, recreated);
        assert!(matches!(
            another.refresh_account("test-sim-1", &restored),
            Err(Error::Stale)
        ));
        assert_eq!(another.lock().unwrap().broker.counts.account, 0);
    }

    #[test]
    fn expired_or_missing_marker_hides_snapshot_until_fresh_request() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, false, true).unwrap();
        let token = svc
            .select_account("test-sim-1".into())
            .unwrap()
            .selection_version;
        svc.refresh_account("test-sim-1", &token).unwrap();
        svc.lock().unwrap().session.as_mut().unwrap().until = 0;
        let status = svc.status().unwrap();
        assert!(!status.connected && status.snapshot.is_none());
        assert_eq!(svc.lock().unwrap().broker.counts.sessions, 1);
        svc.demo_quote().unwrap();
        assert!(svc.status().unwrap().snapshot.is_none());
        assert!(matches!(
            svc.refresh_account("test-sim-1", &token),
            Err(Error::Stale)
        ));
        svc.store.delete_secret(FINAM_DEMO_KEY).unwrap();
        let status = svc.status().unwrap();
        assert!(!status.connected && status.snapshot.is_none());
    }

    #[test]
    fn permissions_preflight_checks_the_entire_mask_without_enabling_anything() {
        let svc = service();
        svc.lock().unwrap().broker.fault = transport::Fault::NoAccounts;
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        assert!(matches!(
            svc.validate_permissions(true, true, true),
            Err(Error::Rights)
        ));
        assert_eq!(svc.permissions().unwrap(), [false; 3]);
        assert!(matches!(
            svc.set_permissions(true, true, true),
            Err(Error::Rights)
        ));
        assert_eq!(svc.permissions().unwrap(), [false; 3]);
        svc.validate_permissions(true, true, false).unwrap();
        assert_eq!(svc.permissions().unwrap(), [false; 3]);
    }

    #[test]
    fn invalidated_quote_ticket_cannot_dispatch() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        let ticket = svc.quote_ticket().unwrap();
        svc.set_permissions(false, false, false).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        assert!(matches!(svc.demo_quote_ticket(ticket), Err(Error::Stale)));
        assert_eq!(svc.lock().unwrap().broker.counts.quotes, 0);
    }

    #[test]
    fn rate_limit_is_serialized_with_its_retry_instant() {
        let svc = service();
        svc.connect(Some(DEMO_KEY.into())).unwrap();
        svc.set_permissions(true, false, false).unwrap();
        svc.lock().unwrap().broker.fault = transport::Fault::Rate;
        let until = match svc.demo_quote() {
            Err(Error::Rate(until)) => until,
            _ => unreachable!(),
        };
        let value = serde_json::to_value(svc.status().unwrap()).unwrap();
        assert_eq!(value["retryAt"], format_time(until));
        assert!(value["selectionVersion"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn key_with_trading_access_is_rejected() {
        let svc = service();
        svc.lock().unwrap().broker.fault = transport::Fault::Trading;
        assert!(matches!(
            svc.connect(Some(DEMO_KEY.into())),
            Err(Error::Rights)
        ));
        assert!(!svc.status().unwrap().has_key);
    }
}
