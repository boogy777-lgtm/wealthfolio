//! Offline Finam simulator. This module has no network transport or trading operations.
pub mod provider;
mod transport;

use crate::secrets::{SecretStore, FINAM_DEMO_KEY};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use transport::{Mock, Op, Session, CLOCK};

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
            Self::Select => "Select an available demo account",
            Self::Stale => "Response is stale",
            Self::Expired => "Session expired",
            Self::Revoked => "Key revoked",
            Self::Rate(_) => "Rate limited",
            Self::Storage => "Secret store unavailable",
            Self::Contract => "Invalid simulator response",
            Self::Protocol => "Simulator connection failed",
            Self::Input => "Only the demo-readonly key is accepted",
        })
    }
}
fn format_time(t: i64) -> String {
    DateTime::from_timestamp(t, 0)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}
fn now() -> i64 {
    Utc::now().timestamp().max(CLOCK)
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
}
#[derive(Default)]
struct State {
    broker: Mock,
    session: Option<Session>,
    connected: bool,
    flags: [bool; 3],
    selected: Option<String>,
    snapshot: Option<Snapshot>,
    generation: u64,
    versions: [u64; 3],
    retired: bool,
}
/// One instance belongs to one profile runtime. The mutex serializes refresh and admission.
pub struct FinamService {
    state: Mutex<State>,
    store: Arc<dyn SecretStore>,
    profile: String,
}
impl FinamService {
    pub fn new(store: Arc<dyn SecretStore>, profile: String) -> Self {
        Self {
            state: Mutex::new(State::default()),
            store,
            profile,
        }
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| Error::Storage)
    }
    fn has_key(&self) -> Result<bool> {
        self.store
            .get_secret(FINAM_DEMO_KEY)
            .map(|key| key.as_deref() == Some(DEMO_KEY))
            .map_err(|_| Error::Storage)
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
            .is_some_and(|session| session.until > now())
        {
            return Ok(());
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
        s.generation = s.generation.wrapping_add(1);
        s.connected = false;
        s.flags = [false; 3];
        s.session = None;
        s.selected = None;
        s.snapshot = None;
    }
    fn status_locked(&self, s: &State) -> Result<Status> {
        Ok(Status {
            connected: s.connected && !s.retired,
            has_key: self.has_key()?,
            quotes_enabled: s.flags[0],
            stream_enabled: s.flags[1],
            account_enabled: s.flags[2],
            accounts: s
                .session
                .as_ref()
                .map(|x| x.accounts.clone())
                .unwrap_or_default(),
            selected_account: s.selected.clone(),
            snapshot: s.snapshot.clone(),
            delay_seconds: s.session.as_ref().and_then(|x| x.delay),
        })
    }
    pub fn status(&self) -> Result<Status> {
        let s = self.lock()?;
        if s.retired {
            return Err(Error::Off);
        }
        self.status_locked(&s)
    }
    pub fn connect(&self, key: Option<String>) -> Result<Status> {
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
    pub fn set_permissions(&self, quotes: bool, stream: bool, account: bool) -> Result<Status> {
        let mut s = self.lock()?;
        self.ensure(&mut s)?;
        let session = s.session.as_ref().ok_or(Error::Off)?;
        if (quotes || stream) && session.delay.is_none() || account && session.accounts.is_empty() {
            return Err(Error::Rights);
        }
        for (i, flag) in [quotes, stream, account].into_iter().enumerate() {
            if s.flags[i] != flag {
                s.versions[i] = s.versions[i].wrapping_add(1);
            }
        }
        if !account {
            s.selected = None;
            s.snapshot = None;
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
        self.lock()
            .is_ok_and(|s| !s.retired && s.connected && s.flags[0])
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
        s.selected = Some(id);
        s.snapshot = None;
        self.status_locked(&s)
    }
    pub fn refresh_account(&self, requested: &str) -> Result<Status> {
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
        if id != requested {
            return Err(Error::Stale);
        }
        let at = now();
        let raw = s.broker.send(Op::Snapshot, Some(&id), at)?;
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
    fn accept_quote(&self, ticket: (u64, u64)) -> Result<()> {
        let s = self.lock()?;
        if s.retired
            || !s.connected
            || !s.flags[0]
            || ticket != (s.generation, s.versions[0])
            || !s
                .session
                .as_ref()
                .is_some_and(|session| session.until > now())
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
    pub fn demo_quote(&self) -> Result<serde_json::Value> {
        self.demo_op(Op::Quote)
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
        let raw = s.broker.send(Op::History, None, at)?;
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
        let raw = s.broker.send(op, None, at)?;
        transport::decode(op, &raw, None, at)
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
            .delete_secret(FINAM_DEMO_KEY)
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
            assert!(svc.refresh_account("test-sim-1").is_err());
            assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
            if mask & 4 != 0 {
                svc.select_account("test-sim-1".into()).unwrap();
                assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
                assert!(svc
                    .refresh_account("test-sim-1")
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
        svc.refresh_account("test-sim-1").unwrap();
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
            svc.refresh_account("test-sim-2"),
            Err(Error::Stale)
        ));
        assert_eq!(svc.lock().unwrap().broker.counts.account, 0);
        assert!(svc.status().unwrap().snapshot.is_none());
        assert!(svc
            .refresh_account("test-sim-1")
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
                .refresh_account("test-sim-2")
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
            let status = svc.refresh_account("test-sim-2").unwrap();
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
            svc.refresh_account("test-sim-2"),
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
