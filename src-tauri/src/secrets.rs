use keyring::Entry;
use wiskbot_core::{env_api_key_for_provider, CoreError};

const KEYRING_SERVICE: &str = "com.wiskbot.desktop";

fn entry_for_provider(provider: &str) -> Result<Entry, CoreError> {
    let account = format!("provider:{provider}");
    Entry::new(KEYRING_SERVICE, &account).map_err(|e| CoreError::Provider {
        provider: provider.to_string(),
        message: format!("OS keyring unavailable: {e}"),
    })
}

pub fn get_keyring_key(provider: &str) -> Result<Option<String>, CoreError> {
    let entry = entry_for_provider(provider)?;
    match entry.get_password() {
        Ok(val) => {
            let trimmed = val.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Failed to read API key from OS keyring: {e}"),
        }),
    }
}

pub fn set_keyring_key(provider: &str, secret: &str) -> Result<(), CoreError> {
    let entry = entry_for_provider(provider)?;
    entry
        .set_password(secret)
        .map_err(|e| CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Failed to store API key in OS keyring: {e}"),
        })
}

pub fn delete_keyring_key(provider: &str) -> Result<(), CoreError> {
    let entry = entry_for_provider(provider)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Failed to remove API key from OS keyring: {e}"),
        }),
    }
}

/// Resolves a provider's API key from the OS keyring first, then environment variables.
/// Surfaces keyring backend errors explicitly instead of silently masking them.
pub fn resolve_provider_secret(provider: &str) -> Result<(Option<String>, String), CoreError> {
    if let Some(secret) = get_keyring_key(provider)? {
        return Ok((Some(secret), "keyring".to_string()));
    }
    if let Some(env_val) = env_api_key_for_provider(provider) {
        return Ok((Some(env_val), "env".to_string()));
    }
    Ok((None, "none".to_string()))
}
