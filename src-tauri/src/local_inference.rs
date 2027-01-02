use crate::AppState;
use reqwest::{Client, Url};
use serde_json::Value;
use std::time::Duration;
use wiskbot_core::{
    is_loopback_endpoint, resolve_model_route, resolve_provider_request, BotConfig,
    PinnedModelRoute, ProviderRequestConfig, RouteTransport,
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

pub(crate) fn local_endpoint(provider: &str, model_id: &str, base: Option<&str>) -> Result<String> {
    if !matches!(provider, "ollama" | "lmstudio") || model_id.to_ascii_lowercase().contains("cloud") {
        return Err("Choose a downloaded Ollama or LM Studio model.".into());
    }
    let url = wiskbot_core::resolve_and_validate_provider_url(provider, base)
        .map_err(|e| e.to_string())?;
    let parsed = Url::parse(&url).map_err(|_| "Invalid local model URL.")?;
    if !matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
        return Err("Private connector content requires a model endpoint on localhost.".into());
    }
    Ok(url)
}

pub(crate) fn is_local_endpoint_candidate(state: &AppState, cfg: &BotConfig) -> bool {
    let Ok(route) =
        resolve_model_route(&state.data_dir, cfg, wiskbot_core::ExecutionTarget::Local, None, None)
    else {
        return false;
    };
    route.transport == RouteTransport::Local
        && local_endpoint(&route.provider, &route.model_id, Some(&route.base_url)).is_ok()
}

pub(crate) async fn verify_local_route(
    route: &PinnedModelRoute,
    temperature: f32,
) -> Result<ProviderRequestConfig> {
    if !matches!(route.provider.as_str(), "ollama" | "lmstudio") {
        return Err(
            "Choose a local Ollama or LM Studio model for private connector content.".into(),
        );
    }
    let url = local_endpoint(&route.provider, &route.model_id, Some(&route.base_url))?;
    if !is_loopback_endpoint(&url) {
        return Err("Private connector content requires a model endpoint on localhost.".into());
    }
    if route.provider == "ollama" {
        // Ollama can proxy cloud models even from loopback. Require local metadata.
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "Could not start a connection to Ollama.")?;
        let response = client
            .post(format!("{url}/api/show"))
            .json(&serde_json::json!({"model": route.model_id}))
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
        provider: route.provider.clone(),
        api_format: route.api_format,
        requires_api_key: Some(false),
        model_id: route.model_id.clone(),
        base_url: Some(url),
        api_key: None,
        temperature,
        reasoning_effort: route.reasoning_effort,
    })
}

/// Core testable privacy resolver that enforces `allow_cloud_models` against the ACTUAL route
/// sending the data (pinned route, run override, bot override, or inherited cloud default).
pub(crate) async fn resolve_route_with_privacy_policy(
    data_dir: &std::path::Path,
    bot: &BotConfig,
    route_override: Option<&PinnedModelRoute>,
    has_private_signals: bool,
    secret: impl FnOnce(&str) -> std::result::Result<Option<String>, wiskbot_core::CoreError>,
) -> Result<ProviderRequestConfig> {
    let meta = crate::connectors::load_meta(data_dir)?;
    let route = resolve_model_route(
        data_dir,
        bot,
        wiskbot_core::ExecutionTarget::Local,
        None,
        route_override,
    )
    .map_err(|e| e.to_string())?;

    // 1. Built-in local runners: never trust provider label alone. Verify loopback + Ollama `/api/show`.
    if matches!(route.provider.as_str(), "ollama" | "lmstudio") {
        match verify_local_route(&route, 0.2).await {
            Ok(req) => return Ok(req),
            Err(local_err) => {
                if !is_model_allowed_by_privacy_gate(
                    meta.allow_cloud_models,
                    has_private_signals,
                    false,
                ) {
                    return Err(local_err);
                }
                return resolve_provider_request(
                    &route,
                    0.2,
                    wiskbot_core::ExecutionTarget::Local,
                    secret,
                )
                .map_err(|e| e.to_string());
            }
        }
    }

    // 2. Cloud built-in or custom provider: fail closed BEFORE loading secrets or reading private content.
    if !is_model_allowed_by_privacy_gate(meta.allow_cloud_models, has_private_signals, false) {
        return Err(
            "Private connector content requires a local Ollama or LM Studio model on localhost, or enable 'Allow cloud models' in Settings → Connectors."
                .into(),
        );
    }

    resolve_provider_request(&route, 0.2, wiskbot_core::ExecutionTarget::Local, secret)
        .map_err(|e| e.to_string())
}

/// Unified privacy-gated model resolver across Initiative, Gmail, Google, Notion, and GitHub.
/// Re-reads `connectors.json` fresh on every call so disabling cloud access during a paused run
/// blocks immediately upon resume.
pub(crate) async fn resolve_effective_model_for_route(
    state: &AppState,
    bot: &BotConfig,
    route_override: Option<&PinnedModelRoute>,
    has_private_signals: bool,
) -> Result<ProviderRequestConfig> {
    resolve_route_with_privacy_policy(
        &state.data_dir,
        bot,
        route_override,
        has_private_signals,
        |p| crate::secrets::resolve_provider_secret(p).map(|(k, _)| k),
    )
    .await
}

pub(crate) async fn resolve_effective_model(
    state: &AppState,
    bot: &BotConfig,
    has_private_signals: bool,
) -> Result<ProviderRequestConfig> {
    resolve_effective_model_for_route(state, bot, None, has_private_signals).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use wiskbot_core::{ProviderStore, RouteSource, WorkspaceDefaultModel};

    #[test]
    fn allow_cloud_models_gate_enforces_private_signal_policy() {
        assert!(!is_model_allowed_by_privacy_gate(false, true, false));
        assert!(is_model_allowed_by_privacy_gate(true, true, false));
        assert!(is_model_allowed_by_privacy_gate(false, false, false));
        assert!(is_model_allowed_by_privacy_gate(false, true, true));
        assert!(is_model_allowed_by_privacy_gate(false, false, true));
    }

    #[tokio::test]
    async fn blocks_private_signals_for_inherited_cloud_override_and_paused_privacy_flip() {
        let test_dir = std::env::temp_dir().join(format!(
            "wisk_privacy_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&test_dir).unwrap();
        let pstore = ProviderStore::new(test_dir.clone());
        let dir_path = test_dir.as_path();
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "groq".into(),
                model_id: "llama-3.3-70b-versatile".into(),
                base_url: None,
            }))
            .unwrap();

        let inheriting: BotConfig = serde_json::from_str(
            r#"{"id":"wisk","name":"Wisk","model":{"inherit_workspace_default":true,"provider":"","model_id":"","temperature":0.2}}"#,
        )
        .unwrap();

        // 1. Inherited cloud default + allow_cloud_models=false -> blocked BEFORE secret lookup!
        let secret_called = AtomicBool::new(false);
        let err = resolve_route_with_privacy_policy(dir_path, &inheriting, None, true, |_| {
            secret_called.store(true, Ordering::SeqCst);
            Ok(Some("fake-key".into()))
        })
        .await
        .unwrap_err();
        assert!(err.contains("Allow cloud models"), "got: {err}");
        assert!(!secret_called.load(Ordering::SeqCst));

        // 2. Flip allow_cloud_models=true -> allowed.
        crate::connectors::update_meta(dir_path, |m| {
            m.allow_cloud_models = true;
            Ok(())
        })
        .unwrap();
        let ok = resolve_route_with_privacy_policy(dir_path, &inheriting, None, true, |_| {
            Ok(Some("fake-key".into()))
        })
        .await
        .unwrap();
        assert_eq!(ok.provider, "groq");

        // 3. Flip allow_cloud_models=false during a paused run -> resume with pinned cloud route BLOCKED!
        let cloud_pinned = PinnedModelRoute {
            provider: "groq".into(),
            model_id: "llama-3.3-70b-versatile".into(),
            base_url: "https://api.groq.com/openai/v1".into(),
            api_format: None,
            requires_api_key: true,
            transport: RouteTransport::Cloud,
            source: RouteSource::RunOverride,
            reasoning_effort: wiskbot_core::ReasoningEffort::Low,
        };
        crate::connectors::update_meta(dir_path, |m| {
            m.allow_cloud_models = false;
            Ok(())
        })
        .unwrap();
        let local_bot: BotConfig = serde_json::from_str(
            r#"{"id":"local","name":"Local","model":{"inherit_workspace_default":false,"provider":"ollama","model_id":"llama3.2","base_url":"http://127.0.0.1:11434","temperature":0.2}}"#,
        )
        .unwrap();
        let err_override = resolve_route_with_privacy_policy(
            dir_path,
            &local_bot,
            Some(&cloud_pinned),
            true,
            |_| Ok(Some("fake-key".into())),
        )
        .await
        .unwrap_err();
        assert!(err_override.contains("Allow cloud models"), "got: {err_override}");

        // 4. Loopback Ollama cloud-proxy (`/api/show` reporting `remote_host`) is blocked!
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"model_info":{"arch":"qwen"},"remote_host":"https://ollama.com"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        });
        let proxy_route = PinnedModelRoute {
            provider: "ollama".into(),
            model_id: "qwen3".into(),
            base_url: format!("http://{addr}"),
            api_format: None,
            requires_api_key: false,
            transport: RouteTransport::Local,
            source: RouteSource::BotOverride,
            reasoning_effort: wiskbot_core::ReasoningEffort::Low,
        };
        let proxy_err = resolve_route_with_privacy_policy(
            dir_path,
            &local_bot,
            Some(&proxy_route),
            true,
            |_| Ok(None),
        )
        .await
        .unwrap_err();
        assert!(proxy_err.contains("downloaded Ollama model"), "got: {proxy_err}");
        srv.await.unwrap();
        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[tokio::test]
    async fn privacy_checks_follow_providers_json_override_and_desktop_route_for_remote_bot() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let test_dir = std::env::temp_dir().join(format!(
            "wiskbot-privacy-override-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&test_dir).unwrap();
        let dir_path = test_dir.as_path();

        crate::connectors::update_meta(dir_path, |m| {
            m.allow_cloud_models = false;
            Ok(())
        })
        .unwrap();

        // providers.json redirects `ollama` to a non-loopback host while bot.model.base_url is None.
        let pstore = wiskbot_core::ProviderStore::new(dir_path.to_path_buf());
        pstore
            .set_local_base_url("ollama", Some("https://ollama.example.com".into()))
            .unwrap();
        let ollama_bot: BotConfig = serde_json::from_str(
            r#"{"id":"o","name":"O","model":{"inherit_workspace_default":false,"provider":"ollama","model_id":"llama3.2","base_url":null,"temperature":0.2}}"#,
        )
        .unwrap();
        let lookups = AtomicUsize::new(0);
        let err_non_loopback = resolve_route_with_privacy_policy(
            dir_path,
            &ollama_bot,
            None,
            true,
            |_| {
                lookups.fetch_add(1, Ordering::SeqCst);
                Ok(Some("secret".into()))
            },
        )
        .await
        .unwrap_err();
        assert!(err_non_loopback.contains("localhost"), "got: {err_non_loopback}");
        assert_eq!(lookups.load(Ordering::SeqCst), 0);

        // Remote inheriting bot with NO desktop default fails with desktop-scoped error (not daemon error).
        let remote_inheriting: BotConfig = serde_json::from_str(
            r#"{"id":"r","name":"R","execution_target":"remote","model":{"inherit_workspace_default":true,"provider":"","model_id":"","temperature":0.2}}"#,
        )
        .unwrap();
        let err_desktop = resolve_route_with_privacy_policy(
            dir_path,
            &remote_inheriting,
            None,
            true,
            |_| Ok(None),
        )
        .await
        .unwrap_err();
        assert!(
            err_desktop.contains("Settings → Providers & Keys"),
            "expected desktop-scoped error, got: {err_desktop}"
        );
        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[tokio::test]
    async fn acp_route_blocks_private_signals_unless_allow_cloud_models_is_enabled() {
        let test_dir = std::env::temp_dir().join(format!(
            "wiskbot-privacy-acp-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&test_dir).unwrap();
        let dir_path = test_dir.as_path();

        crate::connectors::update_meta(dir_path, |m| {
            m.allow_cloud_models = false;
            Ok(())
        })
        .unwrap();

        let acp_bot: BotConfig = serde_json::from_str(
            r#"{"id":"a","name":"A","model":{"inherit_workspace_default":false,"provider":"acp_claude","model_id":"default","base_url":null,"temperature":0.2}}"#,
        )
        .unwrap();
        let blocked = resolve_route_with_privacy_policy(dir_path, &acp_bot, None, true, |_| Ok(None))
            .await
            .unwrap_err();
        assert!(
            blocked.to_ascii_lowercase().contains("local")
                || blocked.to_ascii_lowercase().contains("cloud"),
            "expected privacy gate block for ACP route, got: {blocked}"
        );

        crate::connectors::update_meta(dir_path, |m| {
            m.allow_cloud_models = true;
            Ok(())
        })
        .unwrap();
        let allowed = resolve_route_with_privacy_policy(dir_path, &acp_bot, None, true, |_| Ok(None))
            .await
            .unwrap();
        assert_eq!(allowed.provider, "acp_claude");
        let _ = std::fs::remove_dir_all(&test_dir);
    }
}
