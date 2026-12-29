use crate::profiles::ProfileAccess;
use wealthfolio_core::health::HealthServiceTrait;
use wealthfolio_core::quotes::service::ProviderInfo;

use super::error::CommandResult;

#[tauri::command]
pub async fn get_market_data_providers_settings(
    context: ProfileAccess,
) -> CommandResult<Vec<ProviderInfo>> {
    let runtime = context.context()?;
    let mut providers = runtime.quote_service.get_providers_info().await?;
    // A saved preference cannot reactivate a session after a cold start.
    if let Some(provider) = providers.iter_mut().find(|p| p.id == "FINAM") {
        provider.enabled &= context.finam.quotes_enabled();
        if context.finam.is_read_only_build() {
            provider.name = "Finam".into();
            provider.description = None;
        }
    }
    Ok(providers)
}

#[tauri::command]
pub async fn update_market_data_provider_settings(
    context: ProfileAccess,
    provider_id: String,
    priority: i32,
    enabled: bool,
) -> CommandResult<()> {
    let _guard = if provider_id == "FINAM" {
        Some(context.finam_transition.lock().await)
    } else {
        None
    };
    let runtime = context.context()?;
    // A provider reorder carries a cached enabled bit. Only the Finam screen
    // can grant or revoke permissions, so ignore that bit in both directions.
    let enabled = if provider_id == "FINAM" {
        context.finam.quotes_enabled()
    } else {
        enabled
    };
    runtime
        .quote_service
        .update_provider_settings(&provider_id, priority, enabled)
        .await?;
    runtime.health_service().clear_cache().await;
    Ok(())
}
