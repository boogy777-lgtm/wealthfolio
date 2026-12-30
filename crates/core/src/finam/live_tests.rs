//! Exercise the real read-only session code with a local, scripted HTTP boundary.
use super::{rest, Error, FinamService, Result, SecretStore, FINAM_READONLY_KEY};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

#[derive(Default)]
struct Store(Mutex<Option<String>>);
impl SecretStore for Store {
    fn get_secret(&self, name: &str) -> crate::Result<Option<String>> {
        assert_eq!(name, FINAM_READONLY_KEY);
        Ok(self.0.lock().unwrap().clone())
    }
    fn set_secret(&self, name: &str, value: &str) -> crate::Result<()> {
        assert_eq!(name, FINAM_READONLY_KEY);
        *self.0.lock().unwrap() = Some(value.to_owned());
        Ok(())
    }
    fn delete_secret(&self, name: &str) -> crate::Result<()> {
        assert_eq!(name, FINAM_READONLY_KEY);
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

#[derive(Default)]
struct Fake {
    paths: Mutex<Vec<String>>,
    block_account: bool,
    block_login: bool,
    block_bars: bool,
    rate: bool,
    trading: bool,
}
impl Fake {
    fn count(&self, prefix: &str) -> usize {
        self.paths
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.starts_with(prefix))
            .count()
    }
}
#[async_trait::async_trait]
impl rest::Transport for Fake {
    async fn request(
        &self,
        method: Method,
        path: &str,
        _: Option<Zeroizing<String>>,
        bearer: Option<&str>,
    ) -> Result<rest::Response> {
        self.paths.lock().unwrap().push(path.into());
        let mut status = StatusCode::OK;
        let body = match (method, path) {
            (Method::POST, "/v1/sessions") if self.block_login => std::future::pending().await,
            (Method::POST, "/v1/sessions") => json!({"token":"never-expose-this-fixture"}),
            (Method::POST, "/v1/sessions/details") => json!({
                "readonly": !self.trading, "account_ids":["one","two"],
                "expires_at":"2099-01-01T00:00:00Z",
                "md_permissions":[{"mic":"MISX","quote_level":"QUOTE_LEVEL_LAST_PRICE","delay_minutes":15}]
            }),
            (Method::GET, "/v1/accounts/one") if self.block_account => std::future::pending().await,
            (Method::GET, "/v1/accounts/one") => {
                assert!(bearer.is_some());
                json!({"account_id":"one","cash":[],"positions":[]})
            }
            (Method::GET, path) if path.starts_with("/v1/instruments/PAPER%40MISX/bars?") => {
                assert!(bearer.is_some());
                if self.block_bars {
                    std::future::pending::<()>().await;
                }
                json!({"symbol":"PAPER@MISX","bars":[{"timestamp":"2020-01-01T00:00:00Z","open":{"value":"10"},"high":{"value":"11"},"low":{"value":"9"},"close":{"value":"10.5"},"volume":{"value":"0"}}]})
            }
            (Method::GET, "/v1/instruments/PAPER%40MISX/quotes/latest") => {
                assert!(bearer.is_some());
                if self.rate {
                    status = StatusCode::TOO_MANY_REQUESTS;
                }
                json!({"symbol":"PAPER@MISX","quote":{"symbol":"PAPER@MISX","timestamp":"2020-01-01T00:00:00Z","last":{"value":"104.25"}}})
            }
            _ => panic!("unexpected provider request"),
        };
        Ok(rest::Response {
            status,
            retry_after: Some("45".into()),
            body: Zeroizing::new(serde_json::to_vec(&body).unwrap()),
        })
    }
}

fn service(fake: Fake) -> (Arc<FinamService>, Arc<Fake>) {
    let mock = Arc::new(fake);
    let mut svc = FinamService::new(Arc::new(Store::default()), "profile".to_owned());
    svc.read_only = true;
    assert!(svc
        .http
        .set(rest::RestClient {
            transport: mock.clone()
        })
        .is_ok());
    (Arc::new(svc), mock)
}

async fn connect(svc: &FinamService) {
    let state = svc
        .open_connection(Some("local-fixture".into()))
        .await
        .unwrap();
    assert!(state.connected && state.read_only_mode && state.has_key);
    assert_eq!(state.delay_seconds, Some(900));
    assert!(!state.quotes_enabled && !state.account_enabled && !state.stream_enabled);
    assert!(matches!(
        svc.set_permissions(true, true, true),
        Err(Error::Rights)
    ));
    assert_eq!(svc.permissions().unwrap(), [false; 3]);
    svc.set_permissions(true, false, true).unwrap();
}

#[tokio::test]
async fn read_only_session_requires_a_fresh_button_press() {
    let (svc, mock) = service(Fake::default());
    connect(&svc).await;
    assert!(svc.demo_stream().is_err());
    assert!(svc.demo_quote().is_err());
    let old = svc.select_account("one".into()).unwrap();
    svc.select_account("two".into()).unwrap();
    let current = svc.select_account("one".into()).unwrap();
    assert!(matches!(
        svc.read_account("one", &old.selection_version).await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        svc.read_quote("PAPER@OTHER").await,
        Err(Error::Input)
    ));
    assert_eq!(
        svc.read_quote("PAPER@MISX").await.unwrap()["last"],
        "104.25"
    );
    assert_eq!(mock.count("/v1/accounts/"), 0);
    let s = svc
        .read_account("one", &current.selection_version)
        .await
        .unwrap();
    assert_eq!(s.snapshot.as_ref().unwrap().account_id, "one");
    let ipc = serde_json::to_string(&s).unwrap();
    assert!(!ipc.contains("local-fixture") && !ipc.contains("never-expose"));
    svc.disconnect().unwrap();
    assert!(svc.read_quote("PAPER@MISX").await.is_err());
    let next = svc.open_connection(None).await.unwrap();
    assert!(next.snapshot.is_none() && next.selected_account.is_none());
    svc.delete().unwrap();
    assert!(svc.open_connection(None).await.is_err());
    assert_eq!(mock.count("/v1/accounts/"), 1);
    assert_eq!(mock.count("/v1/instruments/"), 1);
    assert_eq!(mock.count("/v1/sessions/details"), 2);
}

#[tokio::test]
async fn reauthorization_is_shared_by_concurrent_requests() {
    let (svc, mock) = service(Fake::default());
    connect(&svc).await;
    {
        let mut s = svc.lock().unwrap();
        s.access = Some(Arc::new(rest::Session::fixture(vec!["one".into()], 1)));
        s.session.as_mut().unwrap().until = 1;
    }
    let mut reads = Vec::new();
    for _ in 0..32 {
        let svc = svc.clone();
        reads.push(tokio::spawn(
            async move { svc.read_quote("PAPER@MISX").await },
        ));
    }
    for read in reads {
        read.await.unwrap().unwrap();
    }
    assert_eq!(mock.count("/v1/sessions/details"), 2);
    assert_eq!(mock.count("/v1/accounts/"), 0);
}

#[tokio::test]
async fn disconnect_aborts_pending_auth_and_ignores_old_account_reads() {
    let (svc, mock) = service(Fake {
        block_login: true,
        ..Fake::default()
    });
    let open = svc.open_connection(Some("local-fixture".into()));
    tokio::pin!(open);
    tokio::select! { biased; _ = &mut open => panic!("unexpected completion"), _ = tokio::task::yield_now()=>{} }
    svc.disconnect().unwrap();
    assert!(matches!(open.await, Err(Error::Stale)));
    assert_eq!(mock.count("/v1/sessions/details"), 0);
    assert!(!svc.status().unwrap().has_key);
    let (svc, mock) = service(Fake {
        block_account: true,
        ..Fake::default()
    });
    connect(&svc).await;
    let state = svc.select_account("one".into()).unwrap();
    let read = svc.read_account("one", &state.selection_version);
    tokio::pin!(read);
    tokio::select! { biased; _ = &mut read => panic!("unexpected completion"), _ = tokio::task::yield_now()=>{} }
    assert_eq!(mock.count("/v1/accounts/"), 1);
    svc.invalidate();
    assert!(matches!(read.await, Err(Error::Stale)));
    assert!(svc.status().unwrap().snapshot.is_none());
}

#[tokio::test]
async fn forbidden_sessions_and_throttled_reads_never_retry() {
    let (svc, _) = service(Fake {
        trading: true,
        ..Fake::default()
    });
    assert!(matches!(
        svc.open_connection(Some("local-fixture".into())).await,
        Err(Error::Rights)
    ));
    assert!(!svc.status().unwrap().has_key);
    let (svc, mock) = service(Fake {
        rate: true,
        ..Fake::default()
    });
    connect(&svc).await;
    for _ in 0..2 {
        assert!(matches!(
            svc.read_quote("PAPER@MISX").await,
            Err(Error::Rate(_))
        ));
    }
    assert!(svc.status().unwrap().retry_at.is_some());
    assert_eq!(mock.count("/v1/instruments/"), 1);
}

#[tokio::test]
async fn candles_cancel_and_reject_old_tickets_after_disable_enable() {
    let (svc, mock) = service(Fake::default());
    connect(&svc).await;
    let from = 1_577_836_800;
    let batch = svc
        .read_candles("PAPER@MISX", from, from + 300)
        .await
        .unwrap();
    assert_eq!(batch.candles.len(), 1);
    assert_eq!(batch.delay_seconds, 900);
    svc.check_candle_ticket(&batch.ticket).unwrap();
    svc.set_quotes(false).unwrap();
    assert!(matches!(
        svc.read_candles("PAPER@MISX", from, from + 300).await,
        Err(Error::Off)
    ));
    assert_eq!(mock.count("/v1/instruments/"), 1);
    svc.set_quotes(true).unwrap();
    assert!(matches!(
        svc.check_candle_ticket(&batch.ticket),
        Err(Error::Stale)
    ));
    let (other, _) = service(Fake::default());
    connect(&other).await;
    assert!(matches!(
        other.check_candle_ticket(&batch.ticket),
        Err(Error::Stale)
    ));

    let (svc, mock) = service(Fake {
        block_bars: true,
        ..Fake::default()
    });
    connect(&svc).await;
    let read = svc.read_candles("PAPER@MISX", from, from + 300);
    tokio::pin!(read);
    tokio::select! { biased; _ = &mut read => panic!("unexpected completion"), _ = tokio::task::yield_now()=>{} }
    assert_eq!(mock.count("/v1/instruments/"), 1);
    svc.set_quotes(false).unwrap();
    svc.set_quotes(true).unwrap();
    assert!(matches!(read.await, Err(Error::Stale)));
}
