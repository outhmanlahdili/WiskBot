//! Shared cloud-first model routing, route pinning metadata, and host-aware credential errors.
//!
//! Precedence (enforced identically across desktop chat, rooms, workflows, routines, daemon,
//! and connector automation):
//! 1. Pinned run route (retries and approval resumes of an already-started run or step)
//! 2. Explicit run override (where an entry point supports it)
//! 3. Bot's explicit provider and model (`!inherit_workspace_default`)
//! 4. Execution host's cloud-only workspace default (`providers.json -> default_model`)
//! 5. Fail closed with an actionable error — never silently fall back.

use std::path::Path;

use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::CoreError;
use crate::models::{BotConfig, ExecutionTarget, ReasoningEffort};
use crate::provider_store::{validate_cloud_workspace_default, ProviderStore};
use crate::providers::{
    is_builtin_provider, provider_env_vars, provider_requires_api_key,
    resolve_and_validate_provider_url, ProviderApiFormat, ProviderRequestConfig,
};
use crate::validation::validate_model_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteSource {
    RunOverride,
    BotOverride,
    WorkspaceDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteTransport {
    Cloud,
    Local,
}

/// Optional per-run model override accepted by entry points that support one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOverride {
    pub provider: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// Non-secret resolved inference route persisted before the first provider request
/// for durable routines and workflow steps. Never holds credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedModelRoute {
    pub provider: String,
    pub model_id: String,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_format: Option<ProviderApiFormat>,
    pub requires_api_key: bool,
    pub transport: RouteTransport,
    pub source: RouteSource,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
}

/// Returns `true` strictly for loopback hosts (`localhost`, `127.0.0.1`, `[::1]`).
pub fn is_loopback_endpoint(url: &str) -> bool {
    Url::parse(url.trim())
        .ok()
        .is_some_and(|parsed| matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
}

/// Classifies transport from effective endpoint and model ID (never from provider label alone).
/// Ollama cloud-proxy tags (`*cloud*`) and non-loopback URLs always classify as `Cloud`.
pub fn classify_route_transport(
    provider: &str,
    model_id: &str,
    effective_url: &str,
) -> RouteTransport {
    let p = provider.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();
    if is_loopback_endpoint(effective_url)
        && !m.contains("cloud")
        && (matches!(p.as_str(), "ollama" | "lmstudio") || !is_builtin_provider(&p))
    {
        RouteTransport::Local
    } else {
        RouteTransport::Cloud
    }
}

/// Canonical non-secret JSON fragment used to bind approval `context_tag` digests to the route.
pub fn route_binding_json(route: &PinnedModelRoute) -> Value {
    json!({
        "provider": route.provider,
        "model_id": route.model_id,
        "base_url": route.base_url,
        "api_format": route.api_format,
    })
}

fn resolve_concrete_route(
    pstore: &ProviderStore,
    provider: &str,
    model_id: &str,
    base_override: Option<&str>,
    reasoning_effort: ReasoningEffort,
    source: RouteSource,
) -> Result<PinnedModelRoute, CoreError> {
    let provider_clean = provider.trim();
    let model_clean = model_id.trim();
    if provider_clean.is_empty() {
        return Err(CoreError::Validation("Model provider cannot be empty.".into()));
    }
    validate_model_id(provider_clean, model_clean)?;

    let override_url = base_override.map(str::trim).filter(|s| !s.is_empty());

    let (api_format, requires_api_key, effective_base_input) =
        if let Some(custom) = pstore.get_custom_provider(provider_clean)? {
            let base = override_url
                .map(str::to_string)
                .or(Some(custom.base_url));
            (Some(custom.api_format), custom.requires_api_key, base)
        } else if is_builtin_provider(provider_clean) {
            let base = if !provider_requires_api_key(provider_clean) {
                override_url
                    .map(str::to_string)
                    .or(pstore.local_base_url(provider_clean)?)
            } else {
                override_url.map(str::to_string)
            };
            (None, provider_requires_api_key(provider_clean), base)
        } else {
            return Err(CoreError::Validation(format!(
                "Unsupported provider '{provider_clean}'."
            )));
        };

    let validated_base_url =
        resolve_and_validate_provider_url(provider_clean, effective_base_input.as_deref())?;
    let transport = classify_route_transport(provider_clean, model_clean, &validated_base_url);

    Ok(PinnedModelRoute {
        provider: provider_clean.to_string(),
        model_id: model_clean.to_string(),
        base_url: validated_base_url,
        api_format,
        requires_api_key,
        transport,
        source,
        reasoning_effort,
    })
}

/// Resolves the effective non-secret route according to Sprint 3 precedence rules.
pub fn resolve_model_route(
    data_dir: &Path,
    bot_cfg: &BotConfig,
    target: ExecutionTarget,
    run_override: Option<&ModelOverride>,
    pinned: Option<&PinnedModelRoute>,
) -> Result<PinnedModelRoute, CoreError> {
    if let Some(existing) = pinned {
        validate_model_id(&existing.provider, &existing.model_id)?;
        let validated_url =
            resolve_and_validate_provider_url(&existing.provider, Some(&existing.base_url))?;
        let mut out = existing.clone();
        out.base_url = validated_url;
        out.transport = classify_route_transport(&out.provider, &out.model_id, &out.base_url);
        return Ok(out);
    }

    let pstore = ProviderStore::new(data_dir.to_path_buf());

    if let Some(ov) = run_override {
        return resolve_concrete_route(
            &pstore,
            &ov.provider,
            &ov.model_id,
            ov.base_url.as_deref(),
            ov.reasoning_effort.unwrap_or(bot_cfg.model.reasoning_effort),
            RouteSource::RunOverride,
        );
    }

    let bot_has_explicit = !bot_cfg.model.inherit_workspace_default
        && !bot_cfg.model.provider.trim().is_empty()
        && !bot_cfg.model.model_id.trim().is_empty();
    if bot_has_explicit {
        return resolve_concrete_route(
            &pstore,
            &bot_cfg.model.provider,
            &bot_cfg.model.model_id,
            bot_cfg.model.base_url.as_deref(),
            bot_cfg.model.reasoning_effort,
            RouteSource::BotOverride,
        );
    }

    let data = pstore.load()?;
    let Some(def) = data.default_model.as_ref() else {
        let msg = match target {
            ExecutionTarget::Remote => format!(
                "Bot '{}' inherits the workspace default model, but no cloud default is configured on the daemon host. Set default_model in {}/providers.json (or assign an explicit model to this bot).",
                bot_cfg.id,
                data_dir.display()
            ),
            ExecutionTarget::Local => format!(
                "No cloud default model configured yet. Choose a cloud provider in Settings → Providers & Keys, or pick an explicit model for '{}'.",
                bot_cfg.name
            ),
        };
        return Err(CoreError::Validation(msg));
    };

    let valid_def = validate_cloud_workspace_default(&data, def)?;
    resolve_concrete_route(
        &pstore,
        &valid_def.provider,
        &valid_def.model_id,
        valid_def.base_url.as_deref(),
        bot_cfg.model.reasoning_effort,
        RouteSource::WorkspaceDefault,
    )
}

/// Builds a `ProviderRequestConfig` from a resolved route and host-local credential lookup.
/// Emits host-specific actionable errors before any HTTP request is made.
pub fn resolve_provider_request(
    route: &PinnedModelRoute,
    temperature: f32,
    target: ExecutionTarget,
    secret: impl FnOnce(&str) -> Result<Option<String>, CoreError>,
) -> Result<ProviderRequestConfig, CoreError> {
    let validated_base_url =
        resolve_and_validate_provider_url(&route.provider, Some(&route.base_url))?;
    let api_key = secret(&route.provider)?;

    if route.requires_api_key && api_key.is_none() {
        let env_vars = provider_env_vars(&route.provider);
        let env_hint = if env_vars.is_empty() {
            format!("provider:{}", route.provider)
        } else {
            env_vars.join(" / ")
        };
        let message = match target {
            ExecutionTarget::Remote => format!(
                "Missing API key for '{}' on the daemon host. Set {env_hint} in the daemon environment or store 'provider:{}' in the daemon host keyring. Desktop credentials are never synced.",
                route.provider, route.provider
            ),
            ExecutionTarget::Local => format!(
                "Missing API key for '{}'. Open Settings → Providers & Keys to store one in the OS keyring.",
                route.provider
            ),
        };
        return Err(CoreError::Provider {
            provider: route.provider.clone(),
            message,
        });
    }

    Ok(ProviderRequestConfig {
        provider: route.provider.clone(),
        api_format: route.api_format,
        requires_api_key: Some(route.requires_api_key),
        model_id: route.model_id.clone(),
        base_url: Some(validated_base_url),
        api_key,
        temperature,
        reasoning_effort: route.reasoning_effort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ModelSettings;
    use crate::provider_store::{UpsertCustomProviderRequest, WorkspaceDefaultModel};
    use crate::storage::BotStore;
    use tempfile::tempdir;

    #[test]
    fn cloud_only_workspace_default_rejects_local_and_loopback_custom() {
        let dir = tempdir().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());

        // Built-in local runners rejected.
        for local in ["ollama", "lmstudio"] {
            let err = pstore
                .set_default_model(Some(WorkspaceDefaultModel {
                    provider: local.into(),
                    model_id: "llama3.2".into(),
                    base_url: None,
                }))
                .unwrap_err();
            assert!(err.to_string().contains("cloud provider"), "unexpected error: {err}");
        }

        // Loopback custom provider rejected.
        let local_custom = pstore
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some("local-vllm".into()),
                name: "Local vLLM".into(),
                api_format: ProviderApiFormat::Openai,
                base_url: "http://127.0.0.1:8000/v1".into(),
                default_model: "qwen".into(),
                models: vec!["qwen".into()],
                requires_api_key: false,
            })
            .unwrap();
        assert!(pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: local_custom.id,
                model_id: "qwen".into(),
                base_url: None,
            }))
            .is_err());

        // Built-in cloud provider accepted.
        let saved = pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "groq".into(),
                model_id: "llama-3.3-70b-versatile".into(),
                base_url: None,
            }))
            .unwrap()
            .unwrap();
        assert_eq!(saved.provider, "groq");

        // HTTPS custom provider accepted.
        let cloud_custom = pstore
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some("corp-gateway".into()),
                name: "Corp Gateway".into(),
                api_format: ProviderApiFormat::Openai,
                base_url: "https://llm.example.com/v1".into(),
                default_model: "gpt-4.1-mini".into(),
                models: vec!["gpt-4.1-mini".into()],
                requires_api_key: true,
            })
            .unwrap();
        let saved_custom = pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: cloud_custom.id,
                model_id: "gpt-4.1-mini".into(),
                base_url: None,
            }))
            .unwrap()
            .unwrap();
        assert_eq!(saved_custom.provider, "corp-gateway");
    }

    #[test]
    fn precedence_pinned_gt_run_override_gt_bot_override_gt_workspace_default_gt_error() {
        let dir = tempdir().unwrap();
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());

        // Fresh starter bot inherits workspace default; fails closed when none configured.
        let mut cfg = store.get_bot("wisk").unwrap().config.unwrap();
        assert!(cfg.model.inherit_workspace_default);
        assert!(resolve_model_route(dir.path(), &cfg, ExecutionTarget::Local, None, None).is_err());

        // Configure workspace cloud default -> starter bot and newly created bot inherit it.
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "google_ai_studio".into(),
                model_id: "gemini-2.5-flash".into(),
                base_url: None,
            }))
            .unwrap();

        let from_default =
            resolve_model_route(dir.path(), &cfg, ExecutionTarget::Local, None, None).unwrap();
        assert_eq!(from_default.source, RouteSource::WorkspaceDefault);
        assert_eq!(from_default.transport, RouteTransport::Cloud);
        assert_eq!(from_default.provider, "google_ai_studio");
        assert_eq!(from_default.model_id, "gemini-2.5-flash");

        let created = store
            .create_bot(crate::CreateBotRequest {
                name: "Helper".into(),
                id: None,
                avatar_id: None,
                description: None,
                role: None,
                execution_target: None,
                model: None,
            })
            .unwrap();
        let created_cfg = created.config.unwrap();
        assert!(created_cfg.model.inherit_workspace_default);
        let created_route =
            resolve_model_route(dir.path(), &created_cfg, ExecutionTarget::Local, None, None)
                .unwrap();
        assert_eq!(created_route.provider, "google_ai_studio");
        assert_eq!(created_route.source, RouteSource::WorkspaceDefault);

        // Bot explicit override wins over workspace default.
        cfg.model = ModelSettings {
            inherit_workspace_default: false,
            provider: "ollama".into(),
            model_id: "llama3.2".into(),
            base_url: Some("http://127.0.0.1:11434".into()),
            temperature: 0.5,
            context_window: 8192,
            reasoning_effort: ReasoningEffort::Low,
        };
        let from_bot =
            resolve_model_route(dir.path(), &cfg, ExecutionTarget::Local, None, None).unwrap();
        assert_eq!(from_bot.source, RouteSource::BotOverride);
        assert_eq!(from_bot.transport, RouteTransport::Local);
        assert_eq!(from_bot.provider, "ollama");

        // Run override wins over bot override.
        let run_ov = ModelOverride {
            provider: "groq".into(),
            model_id: "llama-3.3-70b-versatile".into(),
            base_url: None,
            reasoning_effort: Some(ReasoningEffort::Medium),
        };
        let from_run = resolve_model_route(
            dir.path(),
            &cfg,
            ExecutionTarget::Local,
            Some(&run_ov),
            None,
        )
        .unwrap();
        assert_eq!(from_run.source, RouteSource::RunOverride);
        assert_eq!(from_run.transport, RouteTransport::Cloud);
        assert_eq!(from_run.provider, "groq");

        // Pinned route wins over everything (including changed default & run override).
        let pinned = from_default.clone();
        let from_pinned = resolve_model_route(
            dir.path(),
            &cfg,
            ExecutionTarget::Local,
            Some(&run_ov),
            Some(&pinned),
        )
        .unwrap();
        assert_eq!(from_pinned.provider, "google_ai_studio");
        assert_eq!(from_pinned.source, RouteSource::WorkspaceDefault);
    }

    #[test]
    fn upgrade_preserves_legacy_local_override_and_daemon_missing_key_names_env_var() {
        let dir = tempdir().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "groq".into(),
                model_id: "llama-3.3-70b-versatile".into(),
                base_url: None,
            }))
            .unwrap();

        // Legacy config.json without `inherit_workspace_default`.
        let legacy: BotConfig = serde_json::from_str(
            r#"{"id":"legacy","name":"Legacy","model":{"provider":"ollama","model_id":"llama3.2","base_url":"http://127.0.0.1:11434","temperature":0.7}}"#,
        )
        .unwrap();
        assert!(!legacy.model.inherit_workspace_default);
        let route =
            resolve_model_route(dir.path(), &legacy, ExecutionTarget::Local, None, None).unwrap();
        assert_eq!(route.provider, "ollama");
        assert_eq!(route.source, RouteSource::BotOverride);

        // Daemon missing key error explicitly names daemon host + env var.
        let mut cloud_bot = legacy;
        cloud_bot.model.inherit_workspace_default = true;
        cloud_bot.model.provider.clear();
        cloud_bot.model.model_id.clear();
        let cloud_route =
            resolve_model_route(dir.path(), &cloud_bot, ExecutionTarget::Remote, None, None)
                .unwrap();
        let err = resolve_provider_request(&cloud_route, 0.7, ExecutionTarget::Remote, |_| Ok(None))
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("daemon host"), "got: {msg}");
        assert!(msg.contains("GROQ_API_KEY"), "got: {msg}");
        assert!(msg.contains("never synced"), "got: {msg}");

        // Transport classification never trusts provider label alone.
        assert_eq!(
            classify_route_transport("ollama", "qwen3:cloud", "http://127.0.0.1:11434"),
            RouteTransport::Cloud
        );
        assert_eq!(
            classify_route_transport("ollama", "llama3.2", "https://ollama.example.com"),
            RouteTransport::Cloud
        );
        assert_eq!(
            classify_route_transport("ollama", "llama3.2", "http://127.0.0.1:11434"),
            RouteTransport::Local
        );
    }
}
