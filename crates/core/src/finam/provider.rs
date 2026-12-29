//! Adapter for the standard quote registry; only the synthetic instrument is accepted.
use super::FinamService;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use std::{cell::Cell, str::FromStr, sync::Arc};
use wealthfolio_market_data::errors::MarketDataError;
use wealthfolio_market_data::{
    Coverage, InstrumentId, InstrumentKind, MarketDataProvider, ProviderCapabilities,
    ProviderInstrument, Quote, QuoteContext, RateLimit,
};

// Carries admission across registry awaits without holding a lock across await.
tokio::task_local! {
    static ADMISSION: Admission;
}
struct Admission {
    ticket: (u64, u64),
    retry_at: Cell<Option<i64>>,
}

pub struct FinamProvider(pub Arc<FinamService>);
fn err() -> MarketDataError {
    MarketDataError::ProviderError {
        provider: "FINAM".into(),
        message: "Demo data unavailable".into(),
    }
}
fn provider_error(error: super::Error) -> MarketDataError {
    match error {
        super::Error::Rate(until) => {
            let _ = ADMISSION.try_with(|admission| admission.retry_at.set(Some(until)));
            MarketDataError::RateLimited {
                provider: "FINAM".into(),
            }
        }
        _ => err(),
    }
}
fn valid(context: &QuoteContext, instrument: &ProviderInstrument) -> bool {
    context
        .currency_hint
        .as_deref()
        .is_none_or(|currency| currency == "RUB")
        && matches!(&context.instrument, InstrumentId::Equity { ticker, mic: Some(mic) } if ticker.as_ref() == "ALFA" && mic.as_ref() == "MISX")
        && matches!(instrument, ProviderInstrument::EquitySymbol { symbol } if symbol.as_ref() == "ALFA")
}
fn field<'a>(v: &'a serde_json::Value, name: &str) -> Result<&'a str, MarketDataError> {
    v.get(name).and_then(|v| v.as_str()).ok_or_else(err)
}
fn decimal(v: &serde_json::Value) -> Result<Decimal, MarketDataError> {
    Decimal::from_str(field(v, "value")?).map_err(|_| err())
}
#[async_trait]
impl MarketDataProvider for FinamProvider {
    fn id(&self) -> &'static str {
        "FINAM"
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            instrument_kinds: &[InstrumentKind::Equity],
            coverage: Coverage {
                equity_mic_allow: Some(&["MISX"]),
                equity_mic_deny: None,
                allow_unknown_mic: false,
                metal_quote_ccy_allow: None,
            },
            supports_latest: true,
            supports_historical: true,
            supports_search: false,
            supports_profile: false,
            supports_dividends: false,
        }
    }
    fn rate_limit(&self) -> RateLimit {
        RateLimit::default()
    }
    async fn get_latest_quote(
        &self,
        context: &QuoteContext,
        instrument: ProviderInstrument,
    ) -> Result<Quote, MarketDataError> {
        if !valid(context, &instrument) {
            return Err(MarketDataError::SymbolNotFound(
                "Demo instrument unavailable".into(),
            ));
        }
        let v = ADMISSION
            .try_with(|admission| self.0.demo_quote_ticket(admission.ticket))
            .unwrap_or_else(|_| self.0.demo_quote())
            .map_err(provider_error)?;
        let timestamp = DateTime::parse_from_rfc3339(field(&v, "timestamp")?)
            .map_err(|_| err())?
            .with_timezone(&Utc);
        let price = Decimal::from_str(field(&v, "last")?).map_err(|_| err())?;
        Ok(Quote::new(timestamp, price, "RUB".into(), "FINAM".into()))
    }
    async fn get_historical_quotes(
        &self,
        context: &QuoteContext,
        instrument: ProviderInstrument,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<Quote>, MarketDataError> {
        if !valid(context, &instrument) {
            return Err(MarketDataError::SymbolNotFound(
                "Demo instrument unavailable".into(),
            ));
        }
        let raw = self.0.demo_history_raw().map_err(provider_error)?;
        let mut result = Vec::new();
        for bar in raw["bars"].as_array().ok_or_else(err)? {
            let time = DateTime::parse_from_rfc3339(field(bar, "timestamp")?)
                .map_err(|_| err())?
                .with_timezone(&Utc);
            if time >= start && time <= end {
                result.push(Quote::ohlcv(
                    time,
                    decimal(&bar["open"])?,
                    decimal(&bar["high"])?,
                    decimal(&bar["low"])?,
                    decimal(&bar["close"])?,
                    decimal(&bar["volume"])?,
                    "RUB".into(),
                    "FINAM".into(),
                ));
            }
        }
        Ok(result)
    }
}

/// Separate registry for explicit demo requests. It has no portfolio or storage access.
pub struct DemoRegistry {
    service: Arc<FinamService>,
    registry: wealthfolio_market_data::ProviderRegistry,
}
impl DemoRegistry {
    pub fn new(service: Arc<FinamService>) -> Self {
        let provider = Arc::new(FinamProvider(service.clone()));
        let registry = wealthfolio_market_data::ProviderRegistry::new(
            vec![provider],
            Arc::new(wealthfolio_market_data::ResolverChain::new()),
        );
        Self { service, registry }
    }
    fn context() -> QuoteContext {
        QuoteContext {
            instrument: InstrumentId::Equity {
                ticker: Arc::from("ALFA"),
                mic: Some("MISX".into()),
            },
            identifiers: Default::default(),
            overrides: None,
            currency_hint: Some("RUB".into()),
            preferred_provider: Some("FINAM".into()),
            bond_metadata: None,
            custom_provider_code: None,
        }
    }
    pub async fn quote(&self) -> Result<serde_json::Value, super::Error> {
        let ticket = self.service.quote_ticket()?;
        let (quote, retry_at) = ADMISSION
            .scope(
                Admission {
                    ticket,
                    retry_at: Cell::new(None),
                },
                async {
                    let result = self.registry.fetch_latest_quote(&Self::context()).await;
                    let retry_at = ADMISSION.with(|admission| admission.retry_at.get());
                    (result, retry_at)
                },
            )
            .await;
        let quote = quote.map_err(|error| match error {
            MarketDataError::RateLimited { .. } => super::Error::Rate(retry_at.unwrap_or(0)),
            _ => super::Error::Contract,
        })?;
        self.service.accept_quote(ticket)?;
        Ok(
            serde_json::json!({"symbol":"ALFA@MISX", "source":"FINAM", "last":quote.close.to_string(), "timestamp":quote.timestamp.to_rfc3339()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::SecretStore;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Store(Mutex<Option<String>>);
    impl SecretStore for Store {
        fn set_secret(&self, _: &str, value: &str) -> crate::Result<()> {
            *self.0.lock().unwrap() = Some(value.into());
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
    #[tokio::test]
    async fn delayed_registry_admission_cannot_dispatch_after_reenable() {
        let service = Arc::new(FinamService::new(Arc::new(Store::default()), "test".into()));
        service
            .connect(Some(super::super::DEMO_KEY.into()))
            .unwrap();
        service.set_permissions(true, false, false).unwrap();
        let ticket = service.quote_ticket().unwrap();
        let provider = FinamProvider(service.clone());
        ADMISSION
            .scope(
                Admission {
                    ticket,
                    retry_at: Cell::new(None),
                },
                async {
                    tokio::task::yield_now().await;
                    service.set_permissions(false, false, false).unwrap();
                    service.set_permissions(true, false, false).unwrap();
                    let instrument = ProviderInstrument::EquitySymbol {
                        symbol: Arc::from("ALFA"),
                    };
                    assert!(provider
                        .get_latest_quote(&DemoRegistry::context(), instrument)
                        .await
                        .is_err());
                },
            )
            .await;
        assert_eq!(service.lock().unwrap().broker.counts.quotes, 0);
    }

    #[tokio::test]
    async fn explicit_registry_reads_only_demo_instrument() {
        let service = Arc::new(FinamService::new(Arc::new(Store::default()), "test".into()));
        let registry = DemoRegistry::new(service.clone());
        assert!(registry.quote().await.is_err());
        service
            .connect(Some(super::super::DEMO_KEY.into()))
            .unwrap();
        service.set_permissions(true, false, false).unwrap();
        let quote = registry.quote().await.unwrap();
        assert_eq!(quote["last"], "104.25");
        let start = DateTime::parse_from_rfc3339("2026-12-24T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let end = DateTime::parse_from_rfc3339("2026-12-29T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let history = registry
            .registry
            .fetch_quotes(&DemoRegistry::context(), start, end)
            .await
            .unwrap();
        assert_eq!(history.len(), 3);
        service.lock().unwrap().broker.fault = super::super::transport::Fault::Rate;
        let until = match registry.quote().await {
            Err(super::super::Error::Rate(until)) => until,
            _ => unreachable!(),
        };
        assert!(until >= super::super::now() + 30);
        assert_eq!(
            service.status().unwrap().retry_at,
            Some(super::super::format_time(until))
        );
        service.set_permissions(false, false, false).unwrap();
        assert!(registry.quote().await.is_err());
    }
}
