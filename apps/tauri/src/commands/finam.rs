use crate::profiles::ProfileAccess;
use wealthfolio_core::finam::{Error, Status};
use wealthfolio_storage_sqlite::candle_archive::{
    finam::{ArchivePage, M5Day},
    WriteStats,
};

// Only reviewed codes cross IPC; no broker text or credential diagnostics.
fn public_error(error: Error) -> String {
    match error {
        Error::Revoked => "unauthorized",
        Error::Expired => "provider_unavailable",
        Error::Rights => "forbidden",
        Error::Rate(_) => "RATE_LIMITED",
        Error::Storage => "SECRET_STORE_UNAVAILABLE",
        Error::Input | Error::Select => "invalid_input",
        Error::Off | Error::Stale => "conflict",
        Error::Contract | Error::Protocol => "internal_error",
    }
    .into()
}

#[tauri::command]
pub async fn finam_status(profile: ProfileAccess) -> Result<Status, String> {
    profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    profile.finam.status().map_err(public_error)
}
#[tauri::command]
pub async fn finam_connect(
    profile: ProfileAccess,
    key: Option<String>,
    app: tauri::AppHandle,
) -> Result<Status, String> {
    {
        let _guard = profile.finam_transition.lock().await;
        let context = profile
            .context()
            .map_err(|_| "internal_error".to_string())?;
        super::finam_m5::revoke(&profile, &app).await?;
        // Never allow a reconnect to inherit an enabled database preference.
        update_quotes(&context, false).await?;
        if !profile.finam.is_read_only_build() {
            return profile.finam.connect(key).map_err(public_error);
        }
    }
    profile
        .finam
        .open_connection(key)
        .await
        .map_err(public_error)
}
#[tauri::command]
pub async fn finam_set_permissions(
    app: tauri::AppHandle,
    profile: ProfileAccess,
    quotes: bool,
    stream: bool,
    account: bool,
) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    let service = &profile.finam;
    service
        .validate_permissions(quotes, stream, account)
        .map_err(public_error)?;
    let previous = service.permissions().map_err(public_error)?;
    if !quotes {
        profile.m5.invalidate(None);
        service.set_quotes(false).map_err(public_error)?;
        super::finam_m5::revoke(&profile, &app).await?;
    }
    if previous[0] == quotes {
        return service
            .set_permissions(quotes, stream, account)
            .map_err(public_error);
    }
    if let Err(error) = update_quotes(&context, quotes).await {
        // The store may have committed before client refresh failed.
        let _ = update_quotes(&context, false).await;
        return Err(error);
    }
    match service.set_permissions(quotes, stream, account) {
        Ok(status) => Ok(status),
        Err(error) => {
            let _ = service.set_quotes(false);
            let _ = update_quotes(&context, false).await;
            Err(public_error(error))
        }
    }
}
#[tauri::command]
pub async fn finam_select_account(
    profile: ProfileAccess,
    account_id: String,
) -> Result<Status, String> {
    profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    profile
        .finam
        .select_account(account_id)
        .map_err(public_error)
}
#[tauri::command]
pub async fn finam_refresh_account(
    profile: ProfileAccess,
    account_id: String,
    selection_version: String,
) -> Result<Status, String> {
    profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    profile
        .finam
        .read_account(&account_id, &selection_version)
        .await
        .map_err(public_error)
}
#[tauri::command]
pub async fn finam_disconnect(
    profile: ProfileAccess,
    app: tauri::AppHandle,
) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    let status = profile.finam.disconnect().map_err(public_error);
    let recovery = super::finam_m5::revoke(&profile, &app).await;
    let persisted = update_quotes(&context, false).await;
    recovery?;
    status.and_then(|status| persisted.map(|_| status))
}
#[tauri::command]
pub async fn finam_delete(profile: ProfileAccess, app: tauri::AppHandle) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    // A keychain failure must not skip disabling the provider. Both operations
    // are idempotent and can be repeated after an interrupted deletion.
    let status = profile.finam.delete().map_err(public_error);
    let recovery = super::finam_m5::revoke(&profile, &app).await;
    let persisted = update_quotes(&context, false).await;
    recovery?;
    status.and_then(|status| persisted.map(|_| status))
}
#[tauri::command]
pub async fn finam_quote(
    profile: ProfileAccess,
    symbol: Option<String>,
) -> Result<serde_json::Value, String> {
    profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    if profile.finam.is_read_only_build() {
        let symbol = symbol
            .as_deref()
            .ok_or_else(|| public_error(Error::Input))?;
        profile.finam.read_quote(symbol).await.map_err(public_error)
    } else if symbol.is_none() {
        profile.finam_registry.quote().await.map_err(public_error)
    } else {
        Err(public_error(Error::Input))
    }
}
#[tauri::command]
pub async fn finam_demo_stream(profile: ProfileAccess) -> Result<serde_json::Value, String> {
    profile
        .context()
        .map_err(|_| "internal_error".to_string())?;
    if profile.finam.is_read_only_build() {
        return Err(public_error(Error::Off));
    }
    profile.finam.demo_stream().map_err(public_error)
}

// Only this read-only command is exposed to add-ons. No lazy login or fetch.
#[tauri::command]
pub async fn finam_archive(
    profile: ProfileAccess,
    symbol: String,
    day: String,
) -> Result<ArchivePage, String> {
    let range = archive_day(&profile, &symbol, &day)?;
    let context = profile.context().map_err(|_| public_error(Error::Stale))?;
    let result = tokio::task::spawn_blocking(move || range.read(&context.candle_archive))
        .await
        .map_err(|_| "internal_error")?
        .map_err(|_| "internal_error")?;
    profile.context().map_err(|_| public_error(Error::Stale))?;
    Ok(result)
}

fn archive_day(profile: &ProfileAccess, symbol: &str, day: &str) -> Result<M5Day, String> {
    M5Day::new(profile.finam.is_read_only_build(), symbol, day)
        .ok_or_else(|| public_error(Error::Input))
}

// Interactive only. Keep the profile lease through commit. Disconnect and
// permission edits can cancel network I/O; no transition lock spans the HTTP call.
#[tauri::command]
pub async fn finam_import_m5(
    profile: ProfileAccess,
    symbol: String,
    day: String,
) -> Result<WriteStats, String> {
    let range = archive_day(&profile, &symbol, &day)?;
    let context = profile.context().map_err(|_| public_error(Error::Stale))?;
    let service = profile.finam.clone();
    let now = chrono::Utc::now().timestamp();
    if service.is_read_only_build() && (range.start > now || range.end <= now - 30 * 86400) {
        return Err(public_error(Error::Input));
    }
    let reply = service
        .read_candles(&symbol, range.start, range.end)
        .await
        .map_err(public_error)?;
    let batch = range.batch(reply.candles, chrono::Utc::now().timestamp());
    let _guard = profile.finam_transition.lock().await;
    profile.context().map_err(|_| public_error(Error::Stale))?;
    service
        .check_candle_ticket(&reply.ticket)
        .map_err(public_error)?;
    let active = context.clone();
    let ticket = reply.ticket;
    let check = ticket.clone();
    let result = context
        .candle_archive
        .write_batch(batch, move || {
            active.is_active() && service.check_candle_ticket(&check).is_ok()
        })
        .await;
    profile.context().map_err(|_| public_error(Error::Stale))?;
    profile
        .finam
        .check_candle_ticket(&ticket)
        .map_err(public_error)?;
    result.map_err(|_| "internal_error".into())
}

// Preserve the user's priority when toggling the independent quote lane.
async fn update_quotes(
    context: &crate::context::ServiceContext,
    enabled: bool,
) -> Result<(), String> {
    let providers = context
        .quote_service
        .get_providers_info()
        .await
        .map_err(|_| "internal_error".to_string())?;
    let provider = providers
        .into_iter()
        .find(|provider| provider.id == "FINAM")
        .ok_or("internal_error")?;
    if provider.enabled == enabled {
        return Ok(());
    }
    context
        .quote_service
        .update_provider_settings("FINAM", provider.priority, enabled)
        .await
        .map_err(|_| "internal_error".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_reviewed_and_do_not_contain_diagnostics() {
        assert_eq!(public_error(Error::Revoked), "unauthorized");
        assert_eq!(public_error(Error::Expired), "provider_unavailable");
        assert_eq!(public_error(Error::Rights), "forbidden");
        assert_eq!(public_error(Error::Rate(1_234_567)), "RATE_LIMITED");
        assert_eq!(public_error(Error::Storage), "SECRET_STORE_UNAVAILABLE");
        assert_eq!(public_error(Error::Contract), "internal_error");
    }
}
