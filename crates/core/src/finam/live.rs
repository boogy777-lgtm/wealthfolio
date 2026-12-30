//! Explicit, read-only REST commands, sharing the profile's FinamService.
//! Never hold the state mutex over HTTP. Closing a watch sender drops pending I/O;
//! the generation and selection checks also reject a response racing cancellation.
use super::{rest, CandleBatch, Error, FinamService, Result, Session, State, Status, DEMO_KEY};
use std::sync::Arc;
use tokio::sync::watch;
use zeroize::Zeroizing;

#[derive(Clone, Copy)]
enum Read<'a> {
    Quote,
    Account(&'a str, &'a str),
}

impl State {
    fn cancellation(&mut self) -> watch::Receiver<()> {
        self.cancel
            .get_or_insert_with(|| watch::channel(()).0)
            .subscribe()
    }

    fn check_retry(&self) -> Result<()> {
        if let Some(at) = self
            .retry_at
            .filter(|at| *at > chrono::Utc::now().timestamp())
        {
            return Err(Error::Rate(at));
        }
        Ok(())
    }

    fn allow(&self, read: Read<'_>) -> Result<()> {
        if self.retired || !self.connected {
            return Err(Error::Off);
        }
        match read {
            Read::Quote if !self.flags[0] => return Err(Error::Off),
            Read::Account(..) if !self.flags[2] => return Err(Error::Off),
            Read::Account(id, version)
                if self.selected.as_deref() != Some(id) || self.selection_version != version =>
            {
                return Err(Error::Stale)
            }
            _ => {}
        }
        self.check_retry()
    }

    fn install_access(&mut self, access: rest::Session) -> Result<()> {
        let delay = access.delay_seconds("MISX");
        if delay.is_none() && access.account_ids.is_empty() {
            return Err(Error::Rights);
        }
        self.flags[0] &= delay.is_some();
        self.flags[1] = false;
        self.flags[2] &= !access.account_ids.is_empty();
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !access.account_ids.contains(id))
        {
            self.selected = None;
            self.selection_version = uuid::Uuid::new_v4().to_string();
        }
        self.snapshot = None;
        self.session = Some(Session {
            _id: 0,
            until: access.expires_at,
            accounts: access.account_ids.clone(),
            delay,
        });
        self.generation = self.generation.wrapping_add(1);
        self.access = Some(Arc::new(access));
        self.connected = true;
        self.retry_at = None;
        Ok(())
    }

    fn record_error(&mut self, error: Error) -> Error {
        match error {
            Error::Rate(at) => self.retry_at = Some(at),
            Error::Revoked | Error::Expired | Error::Rights | Error::Storage => {
                FinamService::reset(self)
            }
            _ => {}
        }
        error
    }
}

async fn cancellable<T>(
    stop: &mut watch::Receiver<()>,
    request: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = stop.changed() => Err(Error::Stale),
        output = request => output,
    }
}

impl FinamService {
    /// Chosen at build time, never from a webview argument or persisted setting.
    pub fn for_android_build(mut self) -> Self {
        self.read_only = cfg!(target_os = "android")
            && option_env!("WF_FINAM_READONLY") == Some("1")
            && option_env!("WF_SWARM_BENCH") != Some("1");
        self
    }

    pub fn is_read_only_build(&self) -> bool {
        self.read_only
    }

    fn http(&self) -> Result<&rest::RestClient> {
        if !self.read_only {
            return Err(Error::Off);
        }
        if self.http.get().is_none() {
            let _ = self.http.set(rest::RestClient::new()?);
        }
        self.http.get().ok_or(Error::Protocol)
    }

    fn saved_key(&self) -> Result<Zeroizing<String>> {
        self.store
            .get_secret(self.key_name())
            .map_err(|_| Error::Storage)?
            .map(Zeroizing::new)
            .filter(|s| !s.is_empty() && s.as_str() != DEMO_KEY)
            .ok_or(Error::Storage)
    }

    pub async fn open_connection(&self, key: Option<String>) -> Result<Status> {
        if !self.read_only {
            return self.connect(key);
        }
        let supplied = key.map(Zeroizing::new);
        let _guard = self.authorizing.try_lock().map_err(|_| Error::Stale)?;
        let (generation, mut stop, secret) = {
            let mut s = self.lock()?;
            if s.retired {
                return Err(Error::Off);
            }
            s.check_retry()?;
            let secret = match supplied.as_ref() {
                Some(k) if k.is_empty() || k.trim() != k.as_str() || k.as_str() == DEMO_KEY => {
                    return Err(Error::Input)
                }
                Some(k) => k.clone(),
                None => self.saved_key()?,
            };
            Self::reset(&mut s);
            (s.generation, s.cancellation(), secret)
        };
        let res = cancellable(&mut stop, self.http()?.open(secret)).await;
        let mut s = self.lock()?;
        if s.retired || s.generation != generation {
            return Err(Error::Stale);
        }
        let access = res.map_err(|e| s.record_error(e))?;
        s.install_access(access)?;
        // A rejected or malformed session never overwrites a working stored key.
        if let Some(secret) = supplied {
            if self.store.set_secret(self.key_name(), &secret).is_err() {
                return Err(s.record_error(Error::Storage));
            }
        }
        let status = self.status_locked(&s).map_err(|e| s.record_error(e))?;
        if !status.connected {
            return Err(s.record_error(Error::Storage));
        }
        Ok(status)
    }

    async fn access_for(
        &self,
        read: Read<'_>,
        stop: &mut watch::Receiver<()>,
    ) -> Result<Arc<rest::Session>> {
        // Only one caller renews. All waiters re-check their original authorization.
        let _guard = self.authorizing.lock().await;
        let secret = {
            let mut s = self.lock()?;
            if stop.has_changed().is_err() {
                return Err(Error::Stale);
            }
            s.allow(read)?;
            let secret = self.saved_key().map_err(|e| s.record_error(e))?;
            if let Some(access) = &s.access {
                if access.expires_at > chrono::Utc::now().timestamp() {
                    return Ok(access.clone());
                }
            }
            secret
        };
        let result = cancellable(stop, self.http()?.open(secret)).await;
        let mut s = self.lock()?;
        if stop.has_changed().is_err() {
            return Err(Error::Stale);
        }
        s.allow(read)?;
        let access = result.map_err(|e| s.record_error(e))?;
        s.install_access(access).map_err(|e| s.record_error(e))?;
        s.allow(read)?;
        s.access.clone().ok_or(Error::Off)
    }

    fn verify_read(
        &self,
        s: &mut State,
        read: Read<'_>,
        access: &Arc<rest::Session>,
        stop: &watch::Receiver<()>,
    ) -> Result<()> {
        if stop.has_changed().is_err() || !s.access.as_ref().is_some_and(|a| Arc::ptr_eq(a, access))
        {
            return Err(Error::Stale);
        }
        s.allow(read)?;
        if access.expires_at <= chrono::Utc::now().timestamp() {
            return Err(Error::Expired);
        }
        if !self.has_key().unwrap_or(false) {
            return Err(s.record_error(Error::Storage));
        }
        Ok(())
    }

    pub async fn read_account(&self, id: &str, version: &str) -> Result<Status> {
        if !self.read_only {
            return self.refresh_account(id, version);
        }
        let read = Read::Account(id, version);
        let (mut stop, serial) = {
            let mut s = self.lock()?;
            s.allow(read)?;
            s.snapshot = None;
            s.versions[2] = s.versions[2].wrapping_add(1);
            (s.cancellation(), s.versions[2])
        };
        let access = self.access_for(read, &mut stop).await?;
        {
            let mut s = self.lock()?;
            self.verify_read(&mut s, read, &access, &stop)?;
            if s.versions[2] != serial {
                return Err(Error::Stale);
            }
        }
        let result = cancellable(&mut stop, self.http()?.snapshot(&access, id)).await;
        let mut s = self.lock()?;
        self.verify_read(&mut s, read, &access, &stop)?;
        if s.versions[2] != serial {
            return Err(Error::Stale);
        }
        let snapshot = result.map_err(|e| s.record_error(e))?;
        s.snapshot = Some(snapshot);
        self.status_locked(&s)
    }

    /// Read M5 bars over the UTC half-open interval. Data is not marked final.
    pub async fn read_candles(&self, symbol: &str, from: i64, to: i64) -> Result<CandleBatch> {
        rest::validate_request(symbol, from, to)?;
        if !self.read_only {
            let mut s = self.lock()?;
            if s.retired || !s.connected || !s.flags[0] {
                return Err(Error::Off);
            }
            self.ensure(&mut s)?;
            if !s.flags[0] {
                return Err(Error::Rights);
            }
            if let Some(at) = s.retry_at.filter(|at| *at > self.session_time()) {
                return Err(Error::Rate(at));
            }
            let delay_seconds = s
                .session
                .as_ref()
                .and_then(|x| x.delay)
                .ok_or(Error::Rights)?;
            let ticket = self.candle_ticket(&s);
            let result = s.broker.bars_m5(symbol, from, to, self.session_time());
            if let Err(Error::Rate(at)) = result {
                s.retry_at = Some(at);
            }
            return Ok(CandleBatch {
                candles: result?,
                ticket,
                delay_seconds,
            });
        }
        let read = Read::Quote;
        let mut stop = {
            let mut s = self.lock()?;
            s.allow(read)?;
            s.cancellation()
        };
        let access = self.access_for(read, &mut stop).await?;
        let (ticket, delay_seconds) = {
            let mut s = self.lock()?;
            self.verify_read(&mut s, read, &access, &stop)?;
            (
                self.candle_ticket(&s),
                access.delay_seconds("MISX").ok_or(Error::Rights)?,
            )
        };
        let result = cancellable(&mut stop, self.http()?.bars(&access, symbol, from, to)).await;
        let mut s = self.lock()?;
        self.verify_read(&mut s, read, &access, &stop)?;
        self.check_quote(&s, (ticket.generation, ticket.version))?;
        let candles = result.map_err(|e| s.record_error(e))?;
        Ok(CandleBatch {
            candles,
            ticket,
            delay_seconds,
        })
    }

    pub async fn read_quote(&self, symbol: &str) -> Result<serde_json::Value> {
        if !self.read_only {
            return Err(Error::Off);
        }
        let code = symbol.strip_suffix("@MISX").ok_or(Error::Input)?;
        if code.is_empty()
            || code.len() > 32
            || !code.as_bytes()[0].is_ascii_alphanumeric()
            || !code.bytes().all(|c| {
                c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
            })
        {
            return Err(Error::Input);
        }
        let read = Read::Quote;
        let mut stop = self.lock()?.cancellation();
        let access = self.access_for(read, &mut stop).await?;
        {
            let mut s = self.lock()?;
            self.verify_read(&mut s, read, &access, &stop)?;
        }
        let result = cancellable(&mut stop, self.http()?.quote(&access, symbol)).await;
        let mut s = self.lock()?;
        self.verify_read(&mut s, read, &access, &stop)?;
        let q = result.map_err(|e| s.record_error(e))?;
        Ok(
            serde_json::json!({"symbol":q.symbol,"last":q.last,"timestamp":q.timestamp,"source":"FINAM"}),
        )
    }
}
