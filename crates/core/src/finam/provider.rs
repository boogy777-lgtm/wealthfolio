//! Adapter for the standard quote registry; only the synthetic instrument is accepted.
use super::FinamService;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use std::{str::FromStr, sync::Arc};
use wealthfolio_market_data::errors::MarketDataError;
use wealthfolio_market_data::{
    Coverage, InstrumentId, InstrumentKind, MarketDataProvider, ProviderCapabilities,
    ProviderInstrument, Quote, QuoteContext, RateLimit,
};

pub struct FinamProvider(pub Arc<FinamService>);
fn err() -> MarketDataError {
    MarketDataError::ProviderError {
        provider: "FINAM".into(),
        message: "Demo data unavailable".into(),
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
        let v = self.0.demo_quote().map_err(|_| err())?;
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
        let raw = self.0.demo_history_raw().map_err(|_| err())?;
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
