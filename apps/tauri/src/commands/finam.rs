use crate::profiles::ProfileAccess;
use wealthfolio_core::finam::Status;

#[tauri::command]
pub async fn finam_status(profile: ProfileAccess) -> Result<Status, String> {
    profile.context().map_err(|e| e.to_string())?;
    profile.finam.status().map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn finam_connect(profile: ProfileAccess, key: Option<String>) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile.context().map_err(|e| e.to_string())?;
    let status = profile.finam.connect(key).map_err(|e| e.to_string())?;
    if let Err(error) = update_quotes(&context, false).await {
        let _ = profile.finam.disconnect();
        return Err(error);
    }
    Ok(status)
}
#[tauri::command]
pub async fn finam_set_permissions(
    profile: ProfileAccess,
    quotes: bool,
    stream: bool,
    account: bool,
) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile.context().map_err(|e| e.to_string())?;
    let previous = profile.finam.permissions().map_err(|e| e.to_string())?;
    if previous[0] != quotes {
        profile
            .finam
            .set_quotes(quotes)
            .map_err(|e| e.to_string())?;
        if let Err(error) = update_quotes(&context, quotes).await {
            let _ = profile.finam.set_quotes(previous[0]);
            return Err(error);
        }
    }
    profile
        .finam
        .set_permissions(quotes, stream, account)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn finam_select_account(
    profile: ProfileAccess,
    account_id: String,
) -> Result<Status, String> {
    profile.context().map_err(|e| e.to_string())?;
    profile
        .finam
        .select_account(account_id)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn finam_refresh_account(profile: ProfileAccess) -> Result<Status, String> {
    profile.context().map_err(|e| e.to_string())?;
    profile.finam.refresh_account().map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn finam_disconnect(profile: ProfileAccess) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile.context().map_err(|e| e.to_string())?;
    let status = profile.finam.disconnect().map_err(|e| e.to_string())?;
    update_quotes(&context, false).await?;
    Ok(status)
}
#[tauri::command]
pub async fn finam_delete(profile: ProfileAccess) -> Result<Status, String> {
    let _guard = profile.finam_transition.lock().await;
    let context = profile.context().map_err(|e| e.to_string())?;
    let status = profile.finam.delete().map_err(|e| e.to_string())?;
    update_quotes(&context, false).await?;
    Ok(status)
}
#[tauri::command]
pub async fn finam_demo_quote(profile: ProfileAccess) -> Result<serde_json::Value, String> {
    profile.context().map_err(|e| e.to_string())?;
    profile
        .finam_registry
        .quote()
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn finam_demo_stream(profile: ProfileAccess) -> Result<serde_json::Value, String> {
    profile.context().map_err(|e| e.to_string())?;
    profile.finam.demo_stream().map_err(|e| e.to_string())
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
        .map_err(|_| "Provider settings unavailable".to_string())?;
    let provider = providers
        .into_iter()
        .find(|provider| provider.id == "FINAM")
        .ok_or("Demo provider unavailable")?;
    context
        .quote_service
        .update_provider_settings("FINAM", provider.priority, enabled)
        .await
        .map_err(|_| "Provider settings unavailable".to_string())
}
