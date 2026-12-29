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
    let previous_quotes = context.finam.quotes_enabled();
    if provider_id == "FINAM" {
        let settings = runtime.quote_service.get_providers_info().await?;
        let was_enabled = settings
            .iter()
            .find(|setting| setting.id == "FINAM")
            .is_some_and(|setting| setting.enabled);
        // Changing only the priority must never activate a new session.
        if !enabled || !was_enabled {
            context.finam.set_quotes(enabled).map_err(|error| {
                super::error::CommandError::from(std::io::Error::other(error.to_string()))
            })?;
        }
    }
    if let Err(error) = runtime
        .quote_service
        .update_provider_settings(&provider_id, priority, enabled)
        .await
    {
        if provider_id == "FINAM" {
            let _ = context.finam.set_quotes(previous_quotes);
        }
        return Err(error.into());
    }
    let context = runtime;
    // Health names turned-off preferred providers.
    context.health_service().clear_cache().await;
    Ok(())
}
