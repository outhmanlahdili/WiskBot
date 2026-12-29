use crate::AppState;
use reqwest::{Client, Url};
use serde_json::Value;
use std::time::Duration;
use wiskbot_core::{BotConfig, ProviderRequestConfig};

type Result<T> = std::result::Result<T, String>;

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
