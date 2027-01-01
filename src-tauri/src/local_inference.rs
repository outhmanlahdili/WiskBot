use crate::AppState;
use reqwest::{Client, Url};
use serde_json::Value;
use std::time::Duration;
use wiskbot_core::{
    is_builtin_provider, provider_requires_api_key, BotConfig, ProviderRequestConfig,
};

type Result<T> = std::result::Result<T, String>;

/// Pure policy gate: cloud models are permitted when there are NO private signals, OR when the
/// user explicitly opted into `allow_cloud_models`. Verified local models are always allowed.
pub(crate) fn is_model_allowed_by_privacy_gate(
    allow_cloud_models: bool,
    has_private_signals: bool,
    is_verified_local: bool,
) -> bool {
    is_verified_local || !has_private_signals || allow_cloud_models
}

pub(crate) fn is_local_endpoint_candidate(state: &AppState, cfg: &BotConfig) -> bool {
    let m = &cfg.model;
    if !matches!(m.provider.as_str(), "ollama" | "lmstudio") {
        return false;
    }
    if m.provider == "ollama" && m.model_id.to_ascii_lowercase().contains("cloud") {
        return false;
    }
    let configured = m
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| state.provider_store.local_base_url(&m.provider).ok().flatten());
    let Ok(url) = wiskbot_core::resolve_and_validate_provider_url(&m.provider, configured.as_deref())
    else {
        return false;
    };
    let Ok(parsed) = Url::parse(&url) else {
        return false;
    };
    matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

pub(crate) async fn local_model(
    state: &AppState,
    config: BotConfig,
) -> Result<ProviderRequestConfig> {
    let m = config.model;
    if !matches!(m.provider.as_str(), "ollama" | "lmstudio") {
        return Err(
            "Choose a local Ollama or LM Studio model for private connector content.".into(),
        );
    }
    let configured = m
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or(state
            .provider_store
            .local_base_url(&m.provider)
            .map_err(|e| e.to_string())?);
    let url = wiskbot_core::resolve_and_validate_provider_url(&m.provider, configured.as_deref())
        .map_err(|e| e.to_string())?;
    let parsed = Url::parse(&url).map_err(|_| "Invalid local model URL.")?;
    if !matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        return Err("Private connector content requires a model endpoint on localhost.".into());
    }
    if m.provider == "ollama" {
        // Ollama also proxies cloud models from its loopback endpoint. Require local model metadata.
        if m.model_id.to_ascii_lowercase().contains("cloud") {
            return Err("Choose a downloaded Ollama model.".into());
        }
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Could not start a connection to Ollama.")?;
        let response = client
            .post(format!("{url}/api/show"))
            .json(&serde_json::json!({"model":m.model_id}))
            .send()
            .await
            .map_err(|_| "Could not verify the local Ollama model.")?;
        if !response.status().is_success() {
            return Err("Choose a downloaded Ollama model.".into());
        }
        let info: Value = response
            .json()
            .await
            .map_err(|_| "Could not verify the local Ollama model.")?;
        if info
            .get("model_info")
            .and_then(Value::as_object)
            .is_none_or(|info| info.is_empty())
            || ["remote_model", "remote_host"].iter().any(|key| {
                info.get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty())
            })
        {
            return Err("Choose a downloaded Ollama model.".into());
        }
    }
    Ok(ProviderRequestConfig {
        provider: m.provider,
        api_format: None,
        requires_api_key: Some(false),
        model_id: m.model_id,
        base_url: Some(url),
        api_key: None,
        temperature: 0.2,
        reasoning_effort: m.reasoning_effort,
    })
}

/// Unified WB-03 privacy-gated model resolver across Initiative, Gmail, Google, Notion, and GitHub.
///
/// - Verifies local endpoints + Ollama `/api/show` (blocking Ollama cloud-proxy models).
/// - Fails closed before reading private Gmail/Calendar/Notion when the target is cloud and
///   `allow_cloud_models == false`.
/// - Allows cloud models (built-in and custom `provider_store`) when `has_private_signals == false`
///   OR `allow_cloud_models == true`.
pub(crate) async fn resolve_effective_model(
    state: &AppState,
    bot: &BotConfig,
    has_private_signals: bool,
) -> Result<ProviderRequestConfig> {
    let meta = crate::connectors::load_meta(&state.data_dir)?;
    let m = &bot.model;

    // 1. Check built-in local runners first (Ollama / LM Studio).
    if matches!(m.provider.as_str(), "ollama" | "lmstudio") {
        match local_model(state, bot.clone()).await {
            Ok(req) => return Ok(req),
            Err(local_err) => {
                // If local verification failed (e.g. non-localhost URL or Ollama cloud-proxy),
                // treat as cloud/remote and enforce the privacy gate strictly.
                if !is_model_allowed_by_privacy_gate(
                    meta.allow_cloud_models,
                    has_private_signals,
                    false,
                ) {
                    return Err(local_err);
                }
                let configured = m
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or(state
                        .provider_store
                        .local_base_url(&m.provider)
                        .map_err(|e| e.to_string())?);
                let url = wiskbot_core::resolve_and_validate_provider_url(
                    &m.provider,
                    configured.as_deref(),
                )
                .map_err(|e| e.to_string())?;
                return Ok(ProviderRequestConfig {
                    provider: m.provider.clone(),
                    api_format: None,
                    requires_api_key: Some(false),
                    model_id: m.model_id.clone(),
                    base_url: Some(url),
                    api_key: None,
                    temperature: 0.2,
                    reasoning_effort: m.reasoning_effort.clone(),
                });
            }
        }
    }

    // 2. Cloud built-in or custom provider: enforce fail-closed privacy gate first.
    if !is_model_allowed_by_privacy_gate(meta.allow_cloud_models, has_private_signals, false) {
        return Err(
            "Private connector content requires a local Ollama or LM Studio model on localhost, or enable 'Allow cloud models' in Settings → Connectors."
                .into(),
        );
    }

    let provider_clean = m.provider.trim();
    let (api_format, requires_api_key, configured_base_url) = if let Some(custom) = state
        .provider_store
        .get_custom_provider(provider_clean)
        .map_err(|e| e.to_string())?
    {
        let base_url = m
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or(Some(custom.base_url));
        (Some(custom.api_format), Some(custom.requires_api_key), base_url)
    } else if is_builtin_provider(provider_clean) {
        let base_url = m
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        (None, Some(provider_requires_api_key(provider_clean)), base_url)
    } else {
        return Err(format!("Unsupported provider '{provider_clean}'."));
    };

    let url = wiskbot_core::resolve_and_validate_provider_url(
        provider_clean,
        configured_base_url.as_deref(),
    )
    .map_err(|e| e.to_string())?;
    let (api_key, _) = crate::secrets::resolve_provider_secret(provider_clean)
        .map_err(|e| e.to_string())?;
    if requires_api_key.unwrap_or(true) && api_key.is_none() {
        return Err(format!(
            "Missing API key for '{provider_clean}'. Open Providers & Keys to store one."
        ));
    }

    Ok(ProviderRequestConfig {
        provider: provider_clean.to_string(),
        api_format,
        requires_api_key,
        model_id: m.model_id.clone(),
        base_url: Some(url),
        api_key,
        temperature: 0.2,
        reasoning_effort: m.reasoning_effort.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_cloud_models_gate_enforces_private_signal_policy() {
        // Private signals + cloud model + allow_cloud_models=false -> DENIED (fail closed).
        assert!(!is_model_allowed_by_privacy_gate(false, true, false));
        // Private signals + cloud model + allow_cloud_models=true -> ALLOWED.
        assert!(is_model_allowed_by_privacy_gate(true, true, false));
        // Non-private signals + cloud model + allow_cloud_models=false -> ALLOWED.
        assert!(is_model_allowed_by_privacy_gate(false, false, false));
        // Verified local model -> ALWAYS ALLOWED.
        assert!(is_model_allowed_by_privacy_gate(false, true, true));
        assert!(is_model_allowed_by_privacy_gate(false, false, true));
    }
}
