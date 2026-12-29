//! RND-001 • indicators use closed, ordered prices from exactly one series.
//! The caller resets state between synchronous runs and never fills gaps with zeros.
use std::cell::RefCell;
use ta::Next;
use ta::indicators::{ExponentialMovingAverage, SimpleMovingAverage};

const WARMING: i32 = 2;
const INVALID: i32 = 3;

struct Series {
    sma: SimpleMovingAverage,
    ema: ExponentialMovingAverage,
    remaining: u32,
    last_sma: f64,
    last_ema: f64,
    above: Option<bool>,
}

impl Series {
    fn new(period: u32) -> Option<Self> {
        if !(1..=65536).contains(&period) {
            return None;
        }
        Some(Self {
            sma: SimpleMovingAverage::new(period as usize).ok()?,
            ema: ExponentialMovingAverage::new(period as usize).ok()?,
            remaining: period,
            last_sma: f64::NAN,
            last_ema: f64::NAN,
            above: None,
        })
    }

    fn push(&mut self, close: f64) -> i32 {
        let sma = self.sma.next(close);
        if self.remaining > 1 {
            self.remaining -= 1;
            return WARMING;
        }
        // ta starts EMA with the first value passed in. WF-06 seeds with SMA(N).
        self.last_sma = sma;
        self.last_ema = self.ema.next(if self.remaining == 1 { sma } else { close });
        self.remaining = 0;
        if !self.last_ema.is_finite() || !self.last_sma.is_finite() {
            return INVALID;
        }
        let above = close > self.last_ema;
        match (self.above.replace(above), above) {
            (Some(false), true) => 1,
            (Some(true), false) => -1,
            _ => 0,
        }
    }
}

// One synchronous calculation per instance. The ABI exchanges only scalars.
// No raw pointers, allocator exports, external state or host callbacks are needed.
thread_local! {
    static SERIES: RefCell<Option<Series>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
pub extern "C" fn begin_series(period: u32) -> bool {
    SERIES.with_borrow_mut(|state| {
        *state = Series::new(period);
        state.is_some()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn push_close(close: f64) -> i32 {
    SERIES.with_borrow_mut(|state| {
        let status = match state {
            Some(series) if close.is_finite() => series.push(close),
            _ => INVALID,
        };
        if status == INVALID {
            *state = None;
        }
        status
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ema() -> f64 {
    SERIES.with_borrow(|state| state.as_ref().map_or(f64::NAN, |s| s.last_ema))
}

#[unsafe(no_mangle)]
pub extern "C" fn sma() -> f64 {
    SERIES.with_borrow(|state| state.as_ref().map_or(f64::NAN, |s| s.last_sma))
}

/// Expiry only. Positive quantity = long, negative = short. Prices in points.
#[unsafe(no_mangle)]
pub extern "C" fn option_pnl(
    spot: f64,
    strike: f64,
    premium: f64,
    quantity: i32,
    sign: i32,
    multiplier: f64,
) -> f64 {
    if !spot.is_finite()
        || !option_break_even(strike, premium, sign).is_finite()
        || !multiplier.is_finite()
        || multiplier <= 0.0
        || quantity == 0
    {
        return f64::NAN;
    }
    let intrinsic = (f64::from(sign) * (spot - strike)).max(0.0);
    (intrinsic - premium) * f64::from(quantity) * multiplier
}

#[unsafe(no_mangle)]
pub extern "C" fn option_break_even(strike: f64, premium: f64, sign: i32) -> f64 {
    if !matches!(sign, 1 | -1) || !strike.is_finite() || !premium.is_finite() || premium < 0.0 {
        return f64::NAN;
    }
    strike + f64::from(sign) * premium
}

/// Example F01/F04. Risk limit 2%, entry 1000, stop 980, 10 RUB/point, margin 5000.
#[unsafe(no_mangle)]
pub extern "C" fn futures_size(capital: f64) -> f64 {
    if !capital.is_finite() || capital < 0.0 {
        return f64::NAN;
    }
    let loss = (1000.0 - 980.0) * 10.0;
    (capital * 0.02 / loss).min(capital / 5000.0).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wf06_seed_then_confirm_and_cancel() {
        assert!(begin_series(3));
        for value in [100.0, 100.0] {
            assert_eq!(push_close(value), WARMING);
            assert!(sma().is_nan() && ema().is_nan());
        }
        assert_eq!(push_close(100.0), 0);
        assert_eq!((ema(), sma()), (100.0, 100.0));
        assert_eq!(push_close(104.0), 1);
        assert_eq!((ema(), sma()), (102.0, 304.0 / 3.0));
        assert_eq!(push_close(101.0), -1);
        assert_eq!((ema(), sma()), (101.5, 305.0 / 3.0));
    }

    #[test]
    fn wf07_revision_and_equality() {
        assert!(begin_series(3));
        assert_eq!(
            [100., 100., 100., 100., 101.].map(|x| push_close(x)),
            [2, 2, 0, 0, 1]
        );
        assert_eq!(ema(), 100.5);
        assert_eq!(push_close(100.5), -1);
        assert_eq!(push_close(100.5), 0);
    }

    #[test]
    fn invalid_input_invalidates_the_series() {
        assert!(!begin_series(0));
        assert!(!begin_series(65537));
        assert_eq!(push_close(2.), INVALID);
        assert!(begin_series(1));
        assert_eq!(push_close(2.), 0);
        assert_eq!(push_close(f64::INFINITY), INVALID);
        assert!(ema().is_nan() && sma().is_nan());
        assert_eq!(push_close(3.), INVALID);
    }

    #[test]
    fn o01_and_f04() {
        assert_eq!(option_pnl(110., 100., 4., 2, 1, 10.), 120.);
        assert_eq!(option_pnl(100., 100., 4., 2, 1, 10.), -80.);
        assert_eq!(option_break_even(100., 4., 1), 104.);
        assert_eq!(futures_size(100000.), 10.);
        assert_eq!(futures_size(4000.), 0.);
    }

    #[test]
    fn o07_exact_zero_at_strike() {
        let payoff =
            |spot| option_pnl(spot, 90., 11., 4, 1, 10.) + option_pnl(spot, 100., 4., -1, -1, 10.);
        assert_eq!([99., 100., 101.].map(payoff), [-50., 0., 40.]);
    }
}
