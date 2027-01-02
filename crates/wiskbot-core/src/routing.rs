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
use crate::provider_store::{validate_cloud_workspace_default, ProviderStore, WorkspaceDefaultModel};
use crate::providers::{
    category_for_provider, is_builtin_provider, provider_env_vars, provider_requires_api_key,
    resolve_and_validate_provider_url, ProviderApiFormat, ProviderCategory, ProviderRequestConfig,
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
            let is_acp = crate::acp::is_acp_provider(provider_clean);
            let base = if is_acp {
                override_url.map(str::to_string)
            } else if !provider_requires_api_key(provider_clean) {
                override_url
                    .map(str::to_string)
                    .or(pstore.local_base_url(provider_clean)?)
            } else {
                override_url.map(str::to_string)
            };
            let fmt = if is_acp {
                Some(ProviderApiFormat::Acp)
            } else {
                None
            };
            (fmt, provider_requires_api_key(provider_clean), base)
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

/// Authoritative status for a resolved route displayed in the UI or checked before dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedRouteStatus {
    Resolved,
    Unconfigured,
    Unknown,
    Unavailable,
}

/// Non-secret summary of a single inference destination (interactive desktop or daemon scheduled).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveRouteSummary {
    pub status: ResolvedRouteStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<PinnedModelRoute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Authoritative non-secret routing snapshot distinguishing interactive desktop inference
/// from daemon-hosted scheduled execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotEffectiveRouting {
    pub interactive: EffectiveRouteSummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_scheduled: Option<EffectiveRouteSummary>,
}

/// Resolves and validates a host's cloud-only workspace default into a concrete non-secret route
/// (including custom cloud provider `base_url` and `api_format` from that host's `providers.json`).
pub fn resolve_workspace_default_route(
    data_dir: &Path,
) -> Result<Option<PinnedModelRoute>, CoreError> {
    let pstore = ProviderStore::new(data_dir.to_path_buf());
    let data = pstore.load()?;
    let Some(def) = data.default_model.as_ref() else {
        return Ok(None);
    };
    let valid_def = validate_cloud_workspace_default(&data, def)?;
    resolve_concrete_route(
        &pstore,
        &valid_def.provider,
        &valid_def.model_id,
        valid_def.base_url.as_deref(),
        ReasoningEffort::Low,
        RouteSource::WorkspaceDefault,
    )
    .map(Some)
}

fn bot_has_explicit_model(bot_cfg: &BotConfig) -> bool {
    !bot_cfg.model.inherit_workspace_default
        && !bot_cfg.model.provider.trim().is_empty()
        && !bot_cfg.model.model_id.trim().is_empty()
}

fn resolve_daemon_inherited_route(
    daemon_online: Option<bool>,
    daemon_default_model: Option<&WorkspaceDefaultModel>,
    daemon_default_route: Option<&PinnedModelRoute>,
) -> EffectiveRouteSummary {
    if daemon_online != Some(true) {
        return EffectiveRouteSummary {
            status: ResolvedRouteStatus::Unknown,
            route: None,
            reason: Some(
                "Daemon is offline — scheduled daemon default model is unknown.".to_string(),
            ),
        };
    }

    if let Some(d_route) = daemon_default_route {
        let provider_clean = d_route.provider.trim();
        let model_clean = d_route.model_id.trim();
        if matches!(provider_clean.to_ascii_lowercase().as_str(), "ollama" | "lmstudio") {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some(format!(
                    "Daemon default provider '{provider_clean}' must be a cloud provider."
                )),
            };
        }
        if let Err(err) = validate_model_id(provider_clean, model_clean) {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some(err.to_string()),
            };
        }
        let validated_url =
            match resolve_and_validate_provider_url(provider_clean, Some(&d_route.base_url)) {
                Ok(url) => url,
                Err(err) => {
                    return EffectiveRouteSummary {
                        status: ResolvedRouteStatus::Unavailable,
                        route: None,
                        reason: Some(err.to_string()),
                    };
                }
            };
        let transport = classify_route_transport(provider_clean, model_clean, &validated_url);
        if transport != RouteTransport::Cloud {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some("Daemon default endpoint must be a non-loopback cloud endpoint.".into()),
            };
        }
        return EffectiveRouteSummary {
            status: ResolvedRouteStatus::Resolved,
            route: Some(PinnedModelRoute {
                provider: provider_clean.to_string(),
                model_id: model_clean.to_string(),
                base_url: validated_url,
                api_format: d_route.api_format,
                requires_api_key: d_route.requires_api_key,
                transport,
                source: RouteSource::WorkspaceDefault,
                reasoning_effort: d_route.reasoning_effort,
            }),
            reason: None,
        };
    }

    if let Some(d_model) = daemon_default_model {
        let provider_clean = d_model.provider.trim();
        let model_clean = d_model.model_id.trim();
        if matches!(provider_clean.to_ascii_lowercase().as_str(), "ollama" | "lmstudio") {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some(format!(
                    "Daemon default provider '{provider_clean}' must be a cloud provider."
                )),
            };
        }
        if let Err(err) = validate_model_id(provider_clean, model_clean) {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some(err.to_string()),
            };
        }
        let custom_url = d_model.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let is_builtin_cloud = is_builtin_provider(provider_clean)
            && category_for_provider(provider_clean) == ProviderCategory::Cloud;
        let is_acp = crate::acp::is_acp_provider(provider_clean);
        if !is_builtin_cloud && custom_url.is_none() {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some(
                    "Daemon default provider cannot be verified without its endpoint.".to_string(),
                ),
            };
        }
        let validated_url = match resolve_and_validate_provider_url(provider_clean, custom_url) {
            Ok(url) => url,
            Err(err) => {
                return EffectiveRouteSummary {
                    status: ResolvedRouteStatus::Unavailable,
                    route: None,
                    reason: Some(err.to_string()),
                };
            }
        };
        let transport = classify_route_transport(provider_clean, model_clean, &validated_url);
        if transport != RouteTransport::Cloud {
            return EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unavailable,
                route: None,
                reason: Some("Daemon default endpoint must be a non-loopback cloud endpoint.".into()),
            };
        }
        return EffectiveRouteSummary {
            status: ResolvedRouteStatus::Resolved,
            route: Some(PinnedModelRoute {
                provider: provider_clean.to_string(),
                model_id: model_clean.to_string(),
                base_url: validated_url,
                api_format: if is_acp {
                    Some(ProviderApiFormat::Acp)
                } else {
                    None
                },
                requires_api_key: if is_builtin_cloud {
                    provider_requires_api_key(provider_clean)
                } else {
                    true
                },
                transport,
                source: RouteSource::WorkspaceDefault,
                reasoning_effort: ReasoningEffort::Low,
            }),
            reason: None,
        };
    }

    EffectiveRouteSummary {
        status: ResolvedRouteStatus::Unconfigured,
        route: None,
        reason: Some(
            "No cloud default configured on the daemon host. Set default_model in the daemon's providers.json."
                .to_string(),
        ),
    }
}

/// Computes the authoritative non-secret routing snapshot for a bot, strictly keeping
/// desktop interactive chat (always resolved against `desktop_data_dir`) separate from
/// daemon-hosted scheduled execution.
pub fn resolve_bot_effective_routing(
    desktop_data_dir: &Path,
    bot_cfg: &BotConfig,
    daemon_online: Option<bool>,
    daemon_default_model: Option<&WorkspaceDefaultModel>,
    daemon_default_route: Option<&PinnedModelRoute>,
) -> BotEffectiveRouting {
    let interactive = match resolve_model_route(
        desktop_data_dir,
        bot_cfg,
        ExecutionTarget::Local,
        None,
        None,
    ) {
        Ok(route) => EffectiveRouteSummary {
            status: ResolvedRouteStatus::Resolved,
            route: Some(route),
            reason: None,
        },
        Err(CoreError::Validation(msg))
            if !bot_has_explicit_model(bot_cfg)
                && matches!(
                    ProviderStore::new(desktop_data_dir.to_path_buf()).default_model(),
                    Ok(None)
                ) =>
        {
            EffectiveRouteSummary {
                status: ResolvedRouteStatus::Unconfigured,
                route: None,
                reason: Some(msg),
            }
        }
        Err(err) => EffectiveRouteSummary {
            status: ResolvedRouteStatus::Unavailable,
            route: None,
            reason: Some(err.to_string()),
        },
    };

    let daemon_scheduled = if bot_cfg.execution_target == ExecutionTarget::Remote {
        if bot_has_explicit_model(bot_cfg) {
            match resolve_model_route(
                desktop_data_dir,
                bot_cfg,
                ExecutionTarget::Remote,
                None,
                None,
            ) {
                Ok(route) => Some(EffectiveRouteSummary {
                    status: ResolvedRouteStatus::Resolved,
                    route: Some(route),
                    reason: None,
                }),
                Err(err) => Some(EffectiveRouteSummary {
                    status: ResolvedRouteStatus::Unavailable,
                    route: None,
                    reason: Some(err.to_string()),
                }),
            }
        } else {
            Some(resolve_daemon_inherited_route(
                daemon_online,
                daemon_default_model,
                daemon_default_route,
            ))
        }
    } else {
        None
    };

    BotEffectiveRouting {
        interactive,
        daemon_scheduled,
    }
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
    fn fresh_starter_bot_immediately_routes_to_onboarding_cloud_default() {
        let dir = tempdir().unwrap();
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "openrouter".into(),
                model_id: "openrouter/free".into(),
                base_url: None,
            }))
            .unwrap();

        let wisk_cfg = store.get_bot("wisk").unwrap().config.unwrap();
        let route = resolve_model_route(
            dir.path(),
            &wisk_cfg,
            ExecutionTarget::Local,
            None,
            None,
        )
        .unwrap();
        assert_eq!(route.provider, "openrouter");
        assert_eq!(route.model_id, "openrouter/free");
        assert_eq!(route.source, RouteSource::WorkspaceDefault);
        assert_eq!(route.transport, RouteTransport::Cloud);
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

    #[test]
    fn desktop_and_daemon_with_different_defaults_stay_distinct() {
        let dir = tempdir().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "openrouter".into(),
                model_id: "openrouter/free".into(),
                base_url: None,
            }))
            .unwrap();

        let daemon_default = WorkspaceDefaultModel {
            provider: "groq".into(),
            model_id: "llama-3.3-70b-versatile".into(),
            base_url: None,
        };
        let remote_cfg: BotConfig = serde_json::from_str(
            r#"{"id":"r1","name":"Remote","execution_target":"remote","model":{"inherit_workspace_default":true,"provider":"","model_id":"","temperature":0.7}}"#,
        )
        .unwrap();

        let routing = resolve_bot_effective_routing(
            dir.path(),
            &remote_cfg,
            Some(true),
            Some(&daemon_default),
            None,
        );
        assert_eq!(routing.interactive.status, ResolvedRouteStatus::Resolved);
        let ir = routing.interactive.route.unwrap();
        assert_eq!(ir.provider, "openrouter");
        assert_eq!(ir.model_id, "openrouter/free");
        assert_eq!(ir.transport, RouteTransport::Cloud);

        let daemon = routing.daemon_scheduled.expect("remote bot includes daemon route");
        assert_eq!(daemon.status, ResolvedRouteStatus::Resolved);
        let dr = daemon.route.unwrap();
        assert_eq!(dr.provider, "groq");
        assert_eq!(dr.model_id, "llama-3.3-70b-versatile");
        assert_eq!(dr.transport, RouteTransport::Cloud);
    }

    #[test]
    fn providers_json_non_loopback_local_override_classifies_as_cloud() {
        let dir = tempdir().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());
        pstore
            .set_local_base_url("ollama", Some("https://ollama.example.com".into()))
            .unwrap();

        let cfg: BotConfig = serde_json::from_str(
            r#"{"id":"o1","name":"Ollama","model":{"inherit_workspace_default":false,"provider":"ollama","model_id":"llama3.2","base_url":null,"temperature":0.3}}"#,
        )
        .unwrap();
        let routing = resolve_bot_effective_routing(dir.path(), &cfg, None, None, None);
        assert_eq!(routing.interactive.status, ResolvedRouteStatus::Resolved);
        let ir = routing.interactive.route.unwrap();
        assert_eq!(ir.provider, "ollama");
        assert_eq!(ir.base_url, "https://ollama.example.com");
        assert_eq!(ir.transport, RouteTransport::Cloud);
    }

    #[test]
    fn custom_provider_classification_and_unknown_provider_unavailable() {
        let dir = tempdir().unwrap();
        let pstore = ProviderStore::new(dir.path().to_path_buf());
        pstore
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some("local-gw".into()),
                name: "Local GW".into(),
                api_format: ProviderApiFormat::Openai,
                base_url: "http://127.0.0.1:8080/v1".into(),
                default_model: "local-m".into(),
                models: vec!["local-m".into()],
                requires_api_key: false,
            })
            .unwrap();
        pstore
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some("cloud-gw".into()),
                name: "Cloud GW".into(),
                api_format: ProviderApiFormat::Openai,
                base_url: "https://gw.example.com/v1".into(),
                default_model: "cloud-m".into(),
                models: vec!["cloud-m".into()],
                requires_api_key: true,
            })
            .unwrap();

        let local_cfg: BotConfig = serde_json::from_str(
            r#"{"id":"l","name":"L","model":{"inherit_workspace_default":false,"provider":"local-gw","model_id":"local-m","temperature":0.2}}"#,
        )
        .unwrap();
        let r_local = resolve_bot_effective_routing(dir.path(), &local_cfg, None, None, None);
        assert_eq!(r_local.interactive.route.unwrap().transport, RouteTransport::Local);

        let cloud_cfg: BotConfig = serde_json::from_str(
            r#"{"id":"c","name":"C","model":{"inherit_workspace_default":false,"provider":"cloud-gw","model_id":"cloud-m","temperature":0.2}}"#,
        )
        .unwrap();
        let r_cloud = resolve_bot_effective_routing(dir.path(), &cloud_cfg, None, None, None);
        assert_eq!(r_cloud.interactive.route.unwrap().transport, RouteTransport::Cloud);

        let missing_cfg: BotConfig = serde_json::from_str(
            r#"{"id":"m","name":"M","model":{"inherit_workspace_default":false,"provider":"ghost-gw","model_id":"x","temperature":0.2}}"#,
        )
        .unwrap();
        let r_missing = resolve_bot_effective_routing(dir.path(), &missing_cfg, None, None, None);
        assert_eq!(r_missing.interactive.status, ResolvedRouteStatus::Unavailable);
        assert!(r_missing.interactive.route.is_none());
    }

    #[test]
    fn missing_offline_and_invalid_daemon_default_states() {
        let dir = tempdir().unwrap();
        let remote_cfg: BotConfig = serde_json::from_str(
            r#"{"id":"r","name":"R","execution_target":"remote","model":{"inherit_workspace_default":true,"provider":"","model_id":"","temperature":0.7}}"#,
        )
        .unwrap();

        // Offline -> Unknown (and desktop interactive is Unconfigured because desktop default is unset).
        let offline = resolve_bot_effective_routing(dir.path(), &remote_cfg, Some(false), None, None);
        assert_eq!(offline.interactive.status, ResolvedRouteStatus::Unconfigured);
        assert_eq!(
            offline.daemon_scheduled.unwrap().status,
            ResolvedRouteStatus::Unknown
        );

        // Online with no daemon default -> Unconfigured.
        let uncfg = resolve_bot_effective_routing(dir.path(), &remote_cfg, Some(true), None, None);
        assert_eq!(
            uncfg.daemon_scheduled.unwrap().status,
            ResolvedRouteStatus::Unconfigured
        );

        // Online with invalid local daemon default -> Unavailable.
        let bad_local = WorkspaceDefaultModel {
            provider: "ollama".into(),
            model_id: "llama3.2".into(),
            base_url: None,
        };
        let invalid = resolve_bot_effective_routing(
            dir.path(),
            &remote_cfg,
            Some(true),
            Some(&bad_local),
            None,
        );
        assert_eq!(
            invalid.daemon_scheduled.unwrap().status,
            ResolvedRouteStatus::Unavailable
        );

        // Online with unknown custom daemon default lacking endpoint -> Unavailable.
        let opaque_custom = WorkspaceDefaultModel {
            provider: "custom-remote-gw".into(),
            model_id: "m1".into(),
            base_url: None,
        };
        let opaque = resolve_bot_effective_routing(
            dir.path(),
            &remote_cfg,
            Some(true),
            Some(&opaque_custom),
            None,
        );
        assert_eq!(
            opaque.daemon_scheduled.unwrap().status,
            ResolvedRouteStatus::Unavailable
        );
    }

    #[test]
    fn ollama_cloud_proxy_model_classifies_as_cloud() {
        let dir = tempdir().unwrap();
        let cfg: BotConfig = serde_json::from_str(
            r#"{"id":"p","name":"P","model":{"inherit_workspace_default":false,"provider":"ollama","model_id":"qwen3:cloud","base_url":"http://127.0.0.1:11434","temperature":0.2}}"#,
        )
        .unwrap();
        let routing = resolve_bot_effective_routing(dir.path(), &cfg, None, None, None);
        assert_eq!(routing.interactive.status, ResolvedRouteStatus::Resolved);
        assert_eq!(
            routing.interactive.route.unwrap().transport,
            RouteTransport::Cloud
        );
    }
}
