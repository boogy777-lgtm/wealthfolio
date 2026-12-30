//! Native-only demo. Use the same profile lease and transition lock as Finam.
//! The add-on can change its own calculation.v1, never the host's approval.
pub mod host;
use crate::profiles::ProfileAccess;
use chrono::Utc;
use host::Selection;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use wealthfolio_storage_sqlite::candle_archive::recovery::{
    lifecycle::Scope,
    profile::{Profile, OPT_IN},
};

pub fn changed(app: &AppHandle) {
    let _ = app.emit("finam-m5-changed", ());
}

fn current(runtime: &ProfileAccess) -> Result<(Profile, Selection), String> {
    let context = runtime.context().map_err(|_| "conflict")?;
    if runtime.finam.is_read_only_build() {
        return Err("forbidden".into());
    }
    let raw = context
        .settings_service
        .get_setting_value(OPT_IN)
        .map_err(|_| "internal_error")?;
    let selection = Selection::load(
        raw,
        &runtime.profile_id.to_string(),
        &context.rating_instance_id,
    );
    let scope = Scope {
        profile: selection.profile.clone(),
        db: selection.db.clone(),
        symbol: selection.symbol.clone(),
        connection: format!("demo-1:{}", selection.days),
    };
    let weak = Arc::downgrade(&context);
    let p = Profile::new(
        context.candle_archive.clone(),
        context.addon_service.clone(),
        runtime.finam.clone(),
        runtime.m5.gate(),
        scope,
        Arc::new(move || weak.upgrade().is_some_and(|ctx| ctx.is_active())),
    )?;
    Ok((p, selection))
}

// Caller serializes with configure/reconnect. Clear persistent permission
// even when the add-on is unavailable or the Finam session is already gone.
pub async fn revoke(runtime: &ProfileAccess, app: &AppHandle) -> Result<(), String> {
    if runtime.finam.is_read_only_build() {
        return Ok(());
    }
    runtime.m5.invalidate(None);
    let (p, mut s) = current(runtime)?;
    if s.enabled {
        s.enabled = false;
        s.save(&p).await?;
    }
    changed(app);
    Ok(())
}

#[tauri::command]
pub async fn finam_m5_status(profile: ProfileAccess) -> Result<Option<Value>, String> {
    if profile.finam.is_read_only_build() {
        return Ok(None);
    }
    let (p, s) = current(&profile)?;
    let value = profile.m5.status(&p, &s, Utc::now().timestamp());
    profile.context().map_err(|_| "conflict")?;
    Ok(Some(value))
}

#[tauri::command]
pub async fn finam_m5_configure(
    profile: ProfileAccess,
    app: AppHandle,
    symbol: String,
    days: u8,
    enabled: bool,
) -> Result<Value, String> {
    let _guard = profile.finam_transition.lock().await;
    let (p, mut s) = current(&profile)?;
    s.symbol = symbol;
    s.days = days;
    s.enabled = enabled;
    profile.m5.invalidate(None);
    s.save(&p).await?;
    changed(&app);
    let (p, s) = current(&profile)?;
    Ok(profile.m5.status(&p, &s, Utc::now().timestamp()))
}

#[tauri::command]
pub async fn finam_m5_refresh(
    profile: ProfileAccess,
    app: AppHandle,
    automatic: bool,
) -> Result<Value, String> {
    #[cfg(mobile)]
    {
        use tauri::Manager;
        if app
            .state::<crate::profile_startup::ProfileStartup>()
            .backup_suspended
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err("conflict".into());
        }
    }
    let (p, s, generation) = {
        let _guard = profile.finam_transition.lock().await;
        let (p, s) = current(&profile)?;
        let Some(generation) = profile.m5.admit(&p, &s, automatic)? else {
            return Ok(profile.m5.status(&p, &s, Utc::now().timestamp()));
        };
        (p, s, generation)
    };
    changed(&app);
    let result = profile
        .m5
        .run(&p, &s, generation, Utc::now().timestamp(), automatic)
        .await;
    changed(&app);
    result?;
    profile.context().map_err(|_| "conflict")?;
    Ok(profile.m5.status(&p, &s, Utc::now().timestamp()))
}

#[tauri::command]
pub async fn finam_m5_stop(profile: ProfileAccess, app: AppHandle) -> Result<(), String> {
    profile.m5.invalidate(None);
    changed(&app);
    Ok(())
}
