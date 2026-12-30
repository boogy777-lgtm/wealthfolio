//! Test harness supplies a demo session; recovery itself is production code.
use super::Profile;
pub use demo::Horizon;
use serde_json::Value;
use std::ops::{Deref, DerefMut};
use wealthfolio_storage_sqlite::candle_archive::{
    recovery::{
        demo::{self, Source as Inner},
        lifecycle::Trigger,
        plan::Window,
        profile,
    },
    ArchiveBatch,
};
#[derive(Default)]
pub struct Source(Inner);
impl Deref for Source {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}
impl DerefMut for Source {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.0
    }
}
impl Source {
    pub fn dense(start: i64, end: i64, slot: fn(i64) -> super::plan::Slot) -> Self {
        Self(Inner::dense(start, end, slot))
    }
    pub fn page(&self, window: Window, observed: i64) -> Result<ArchiveBatch, &'static str> {
        self.0.page(
            window,
            observed,
            super::SYMBOL,
            &profile::key(super::SYMBOL)?,
        )
    }
}
pub async fn recover(
    p: &Profile,
    src: &mut Source,
    h: Horizon,
    trigger: Trigger,
) -> Result<Value, &'static str> {
    if p.gate.is_admitted() && p.enabled() {
        p.connect_demo()?;
    }
    demo::recover(p, &mut src.0, h, trigger).await
}
