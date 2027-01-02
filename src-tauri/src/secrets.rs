use keyring::Entry;
use wiskbot_core::{env_api_key_for_provider, CoreError};

const KEYRING_SERVICE: &str = "com.wiskbot.desktop";
const TAVILY_KEYRING_ACCOUNT: &str = "web:tavily_api_key";
const EXTENSION_TOKEN_ACCOUNT: &str = "bridge:extension_token";

fn entry_for_extension_bridge() -> Result<Entry, CoreError> {
    Entry::new(KEYRING_SERVICE, EXTENSION_TOKEN_ACCOUNT).map_err(|e| CoreError::Provider {
        provider: "extension_bridge".to_string(),
        message: format!("OS keyring unavailable: {e}"),
    })
}

pub fn get_extension_bridge_token() -> Result<Option<String>, CoreError> {
    let entry = entry_for_extension_bridge()?;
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
            provider: "extension_bridge".to_string(),
            message: format!("Failed to read extension pairing token from OS keyring: {e}"),
        }),
    }
}

pub fn get_or_create_extension_bridge_token() -> Result<String, CoreError> {
    if let Some(existing) = get_extension_bridge_token()? {
        return Ok(existing);
    }
    rotate_extension_bridge_token()
}

pub fn rotate_extension_bridge_token() -> Result<String, CoreError> {
    let token = wiskbot_core::generate_daemon_token()?;
    let entry = entry_for_extension_bridge()?;
    entry
        .set_password(&token)
        .map_err(|e| CoreError::Provider {
            provider: "extension_bridge".to_string(),
            message: format!("Failed to store extension pairing token in OS keyring: {e}"),
        })?;
    Ok(token)
}

fn entry_for_provider(provider: &str) -> Result<Entry, CoreError> {
    let account = format!("provider:{provider}");
    Entry::new(KEYRING_SERVICE, &account).map_err(|e| CoreError::Provider {
        provider: provider.to_string(),
        message: format!("OS keyring unavailable: {e}"),
    })
}

fn mcp_secret_account(server_id: &str, key: &str) -> Result<String, CoreError> {
    let sid = server_id.trim();
    let k = key.trim();
    if sid.is_empty()
        || sid.len() > 100
        || sid.contains(':')
        || sid.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::Validation("Invalid MCP server id for keyring.".into()));
    }
    if k.is_empty()
        || k.len() > 128
        || k.contains(':')
        || k.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::Validation("Invalid MCP env key for keyring.".into()));
    }
    Ok(format!("mcp:{sid}:{k}"))
}

fn entry_for_mcp_env(server_id: &str, key: &str) -> Result<Entry, CoreError> {
    let account = mcp_secret_account(server_id, key)?;
    Entry::new(KEYRING_SERVICE, &account).map_err(|e| CoreError::Provider {
        provider: format!("mcp:{server_id}"),
        message: format!("OS keyring unavailable: {e}"),
    })
}

pub fn get_mcp_env_secret(server_id: &str, key: &str) -> Result<Option<String>, CoreError> {
    let entry = entry_for_mcp_env(server_id, key)?;
    match entry.get_password() {
        Ok(val) => {
            if val.is_empty() {
                Ok(None)
            } else {
                Ok(Some(val))
            }
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(CoreError::Provider {
            provider: format!("mcp:{server_id}"),
            message: format!("Failed to read MCP secret '{key}' from OS keyring: {e}"),
        }),
    }
}

pub fn set_mcp_env_secret(server_id: &str, key: &str, secret: &str) -> Result<(), CoreError> {
    let entry = entry_for_mcp_env(server_id, key)?;
    entry
        .set_password(secret)
        .map_err(|e| CoreError::Provider {
            provider: format!("mcp:{server_id}"),
            message: format!("Failed to store MCP secret '{key}' in OS keyring: {e}"),
        })
}

pub fn delete_mcp_env_secret(server_id: &str, key: &str) -> Result<(), CoreError> {
    let entry = entry_for_mcp_env(server_id, key)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CoreError::Provider {
            provider: format!("mcp:{server_id}"),
            message: format!("Failed to delete MCP secret '{key}' from OS keyring: {e}"),
        }),
    }
}

fn entry_for_tavily() -> Result<Entry, CoreError> {
    Entry::new(KEYRING_SERVICE, TAVILY_KEYRING_ACCOUNT).map_err(|e| CoreError::Provider {
        provider: "tavily".to_string(),
        message: format!("OS keyring unavailable: {e}"),
    })
}

fn entry_for_telegram_bridge() -> Result<Entry, CoreError> {
    Entry::new(KEYRING_SERVICE, wiskbot_core::TELEGRAM_KEYRING_ACCOUNT).map_err(|e| {
        CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!("OS keyring unavailable: {e}"),
        }
    })
}

pub fn resolve_telegram_bridge_token() -> Result<(Option<String>, String), CoreError> {
    if let Ok(env_val) = std::env::var(wiskbot_core::TELEGRAM_TOKEN_ENV) {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return Ok((Some(trimmed.to_string()), "env".to_string()));
        }
    }
    let entry = entry_for_telegram_bridge()?;
    match entry.get_password() {
        Ok(val) => {
            let trimmed = val.trim().to_string();
            if trimmed.is_empty() {
                Ok((None, "none".to_string()))
            } else {
                Ok((Some(trimmed), "keyring".to_string()))
            }
        }
        Err(keyring::Error::NoEntry) => Ok((None, "none".to_string())),
        Err(e) => Err(CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!("Failed to read Telegram token from OS keyring: {e}"),
        }),
    }
}

pub fn set_telegram_bridge_token(token: &str) -> Result<(), CoreError> {
    let valid = wiskbot_core::validate_telegram_token(token)?;
    let entry = entry_for_telegram_bridge()?;
    entry.set_password(&valid).map_err(|e| CoreError::Provider {
        provider: "telegram".to_string(),
        message: format!("Failed to store Telegram token in OS keyring: {e}"),
    })
}

pub fn delete_telegram_bridge_token() -> Result<(), CoreError> {
    let entry = entry_for_telegram_bridge()?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!("Failed to delete Telegram token from OS keyring: {e}"),
        }),
    }
}

pub fn get_tavily_keyring_key() -> Result<Option<String>, CoreError> {
    let entry = entry_for_tavily()?;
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
            provider: "tavily".to_string(),
            message: format!("Failed to read Tavily API key from OS keyring: {e}"),
        }),
    }
}

pub fn set_tavily_keyring_key(secret: &str) -> Result<(), CoreError> {
    let trimmed = secret.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return Err(CoreError::Validation(
            "Invalid Tavily API key.".to_string(),
        ));
    }
    let entry = entry_for_tavily()?;
    entry
        .set_password(trimmed)
        .map_err(|e| CoreError::Provider {
            provider: "tavily".to_string(),
            message: format!("Failed to store Tavily API key in OS keyring: {e}"),
        })
}

pub fn delete_tavily_keyring_key() -> Result<(), CoreError> {
    let entry = entry_for_tavily()?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CoreError::Provider {
            provider: "tavily".to_string(),
            message: format!("Failed to remove Tavily API key from OS keyring: {e}"),
        }),
    }
}

/// Resolves the Tavily web search API key from OS keyring (`web:tavily_api_key`),
/// then legacy `provider:tavily` keyring entry if present, then `TAVILY_API_KEY` env var.
pub fn resolve_tavily_api_key() -> Result<(Option<String>, String), CoreError> {
    if let Some(secret) = get_tavily_keyring_key()? {
        return Ok((Some(secret), "keyring".to_string()));
    }
    if let Ok(Some(legacy)) = get_keyring_key("tavily") {
        return Ok((Some(legacy), "keyring".to_string()));
    }
    if let Ok(env_val) = std::env::var("TAVILY_API_KEY") {
        let trimmed = env_val.trim().to_string();
        if !trimmed.is_empty() {
            return Ok((Some(trimmed), "env".to_string()));
        }
    }
    Ok((None, "none".to_string()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires live OpenRouter API key in OS keyring and network access"]
    fn live_openrouter_free_model_smoke_test() {
        tauri::async_runtime::block_on(async {
            let (api_key, key_source) =
                resolve_provider_secret("openrouter").expect("read openrouter secret");
            assert!(
                api_key.is_some(),
                "expected OpenRouter API key in OS keyring or OPENROUTER_API_KEY env var"
            );
            println!("Keyring check OK (source={key_source})");

            let health = wiskbot_core::check_provider_health(
                "openrouter",
                None,
                api_key.as_deref(),
                &key_source,
            )
            .await
            .expect("provider health call");
            println!(
                "Health: available={}, auth_error={}, status={}, top_models={:?}",
                health.available,
                health.auth_error,
                health.status_message,
                health.models.iter().take(6).collect::<Vec<_>>()
            );
            assert!(health.available, "OpenRouter health check failed: {}", health.status_message);
            assert!(!health.auth_error, "OpenRouter auth failed");
            assert_eq!(
                health.models.first().map(String::as_str),
                Some("openrouter/free"),
                "expected openrouter/free first in model list"
            );

            // Try free models in order (handles transient upstream 429 on individual free slugs).
            let candidates = [
                "openrouter/free",
                "google/gemma-4-31b-it:free",
                "google/gemma-4-26b-a4b-it:free",
                "scaledown/toolcall-fast:free",
            ];
            let mut succeeded_model = None;
            let mut reply = String::new();
            let mut last_err = String::new();

            for model_id in candidates {
                let cfg = wiskbot_core::ProviderRequestConfig {
                    provider: "openrouter".to_string(),
                    api_format: None,
                    requires_api_key: None,
                    model_id: model_id.to_string(),
                    base_url: None,
                    api_key: api_key.clone(),
                    temperature: 0.2,
                    reasoning_effort: wiskbot_core::ReasoningEffort::Low,
                };
                let messages = vec![
                    wiskbot_core::ProviderMessage::text(
                        wiskbot_core::ChatRole::System,
                        "You are Wisk, a concise local-first assistant.".to_string(),
                    ),
                    wiskbot_core::ProviderMessage::text(
                        wiskbot_core::ChatRole::User,
                        "Reply with exactly: WISKBOT_OK".to_string(),
                    ),
                ];
                let cancel = tokio_util::sync::CancellationToken::new();
                let mut chunks = 0usize;
                match wiskbot_core::stream_chat(&cfg, &messages, cancel, |_delta| {
                    chunks += 1;
                })
                .await
                {
                    Ok(text) if !text.trim().is_empty() => {
                        println!(
                            "Stream OK on model={model_id} (chunks={chunks}): {:?}",
                            text.trim()
                        );
                        succeeded_model = Some(model_id);
                        reply = text;
                        break;
                    }
                    Ok(_) => {
                        last_err = format!("{model_id}: empty response");
                    }
                    Err(e) => {
                        println!("Candidate {model_id} failed: {e}");
                        last_err = e.to_string();
                    }
                }
            }

            assert!(
                succeeded_model.is_some() && !reply.trim().is_empty(),
                "all OpenRouter free model candidates failed; last error: {last_err}"
            );
        });
    }

    #[test]
    #[ignore = "requires live OpenRouter API key in OS keyring and network access"]
    fn live_openrouter_chat_and_tool_loop_e2e() {
        tauri::async_runtime::block_on(async {
            let (api_key, key_source) =
                resolve_provider_secret("openrouter").expect("read openrouter secret");
            assert!(api_key.is_some(), "missing OpenRouter API key");
            println!("=== Live E2E OpenRouter Chat + Tool Loop (key_source={key_source}) ===");

            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let base = std::env::temp_dir().join(format!("wiskbot_live_e2e_{stamp}"));
            let data_dir = base.join("data");
            let workspace_dir = base.join("workspace");
            std::fs::create_dir_all(&workspace_dir).expect("create workspace");
            std::fs::write(workspace_dir.join("seed.txt"), "WiskBot Phase 3 live workspace")
                .expect("write seed file");

            let store = wiskbot_core::BotStore::new(data_dir.clone());
            store.init_and_seed().expect("seed starter bots");
            let mut bot = store.get_bot("wisk").expect("get wisk");
            let mut cfg = bot.config.clone().expect("wisk config");
            cfg.model.provider = "openrouter".to_string();
            cfg.model.model_id = "openrouter/free".to_string();
            cfg.permissions.allowed_root = Some(workspace_dir.to_string_lossy().to_string());
            store
                .update_bot_config(
                    "wisk",
                    wiskbot_core::UpdateBotConfigRequest {
                        name: cfg.name,
                        avatar_id: cfg.avatar_id,
                        description: cfg.description,
                        role: cfg.role,
                        execution_target: cfg.execution_target,
                        model: cfg.model,
                        permissions: cfg.permissions,
                        schedule: cfg.schedule,
                    },
                )
                .expect("save config");
            bot = store.get_bot("wisk").expect("reload wisk");

            let system_prompt = wiskbot_core::build_system_prompt(&bot);
            let user_prompt = "Use the write_file tool to create a file named greeting.txt with content 'Hello from WiskBot OpenRouter!' and then confirm once done.";
            println!("User: {user_prompt}");

            let candidates = [
                "google/gemma-4-31b-it:free",
                "scaledown/toolcall-fast:free",
                "openrouter/free",
            ];

            let mut used_model = None;
            let mut first_reply = String::new();
            let mut parsed_tool = None;

            for model_id in candidates {
                let req_cfg = wiskbot_core::ProviderRequestConfig {
                    provider: "openrouter".to_string(),
                    api_format: None,
                    requires_api_key: None,
                    model_id: model_id.to_string(),
                    base_url: None,
                    api_key: api_key.clone(),
                    temperature: 0.2,
                    reasoning_effort: wiskbot_core::ReasoningEffort::Low,
                };
                let msgs = vec![
                    wiskbot_core::ProviderMessage::text(
                        wiskbot_core::ChatRole::System,
                        system_prompt.clone(),
                    ),
                    wiskbot_core::ProviderMessage::text(
                        wiskbot_core::ChatRole::User,
                        user_prompt.to_string(),
                    ),
                ];
                let cancel = tokio_util::sync::CancellationToken::new();
                match wiskbot_core::stream_chat(&req_cfg, &msgs, cancel, |_| {}).await {
                    Ok(reply) => {
                        println!("\n[Turn 1 | model={model_id}]\n{reply}");
                        match wiskbot_core::parse_tool_call_from_response(&reply) {
                            Ok(Some(parsed)) => {
                                used_model = Some(model_id);
                                first_reply = reply;
                                parsed_tool = Some(parsed);
                                break;
                            }
                            Ok(None) => {
                                println!("(Model {model_id} replied without a wiskbot_tool block; trying next candidate)");
                            }
                            Err(e) => {
                                println!("(Model {model_id} emitted malformed tool block: {e}; trying next candidate)");
                            }
                        }
                    }
                    Err(e) => {
                        println!("(Model {model_id} request failed: {e})");
                    }
                }
            }

            let model_id = used_model.expect("at least one free OpenRouter model should emit a valid wiskbot_tool call");
            let parsed = parsed_tool.expect("parsed tool");
            println!(
                "\n[Parsed Tool] name={}, risk={:?}, preview={}",
                parsed.call.name(),
                parsed.call.risk_level(),
                parsed.call.arguments_preview()
            );

            let perms = &bot.config.as_ref().expect("cfg").permissions;
            let verdict = wiskbot_core::evaluate_tool_policy(&parsed.call, perms, false);
            println!("[Policy Gate] verdict={verdict:?}");
            assert_eq!(
                verdict,
                wiskbot_core::PolicyVerdict::RequireApproval {
                    allow_session_option: false
                },
                "write_file must require explicit approval without session bypass"
            );

            // Simulate user clicking "Approve Once"
            let cancel = tokio_util::sync::CancellationToken::new();
            let tool_out = wiskbot_core::execute_sync_tool(
                &parsed.call,
                Some(&workspace_dir),
                Some(&data_dir),
                "wisk",
                &store,
                &cancel,
            )
            .expect("execute approved write_file");
            println!("[Executed Tool After Approval] {tool_out}");

            let written = std::fs::read_to_string(workspace_dir.join("greeting.txt"))
                .expect("greeting.txt created on disk");
            println!("[Disk Check] greeting.txt = {written:?}");
            assert!(!written.trim().is_empty());

            // Log audit entry and send Turn 2 back to OpenRouter
            store
                .append_audit_entry(
                    "wisk",
                    &wiskbot_core::AuditEntry::new(
                        "wisk".to_string(),
                        parsed.call.name().to_string(),
                        parsed.call.arguments_preview(),
                        parsed.call.risk_level(),
                        wiskbot_core::ApprovalOutcome::ApprovedOnce,
                        "executed".to_string(),
                        tool_out.clone(),
                    ),
                )
                .expect("write audit.jsonl");

            let req_cfg = wiskbot_core::ProviderRequestConfig {
                provider: "openrouter".to_string(),
                api_format: None,
                requires_api_key: None,
                model_id: model_id.to_string(),
                base_url: None,
                api_key: api_key.clone(),
                temperature: 0.2,
                reasoning_effort: wiskbot_core::ReasoningEffort::Low,
            };
            let turn2_msgs = vec![
                wiskbot_core::ProviderMessage::text(
                    wiskbot_core::ChatRole::System,
                    system_prompt,
                ),
                wiskbot_core::ProviderMessage::text(
                    wiskbot_core::ChatRole::User,
                    user_prompt.to_string(),
                ),
                wiskbot_core::ProviderMessage::text(
                    wiskbot_core::ChatRole::Assistant,
                    first_reply,
                ),
                wiskbot_core::ProviderMessage::text(
                    wiskbot_core::ChatRole::User,
                    format!("[Tool Result: {}]\n{}", parsed.call.name(), tool_out),
                ),
            ];
            let final_reply = wiskbot_core::stream_chat(&req_cfg, &turn2_msgs, cancel, |_| {})
                .await
                .expect("turn 2 final assistant reply");
            println!("\n[Turn 2 Final Assistant Reply | model={model_id}]\n{}", final_reply.trim());
            assert!(!final_reply.trim().is_empty());

            let audit_entries = store.load_audit_log("wisk").expect("load audit.jsonl");
            assert_eq!(audit_entries.len(), 1);
            println!("[Audit Log Verified] {} entry persisted to audit.jsonl", audit_entries.len());

            let _ = std::fs::remove_dir_all(&base);
        });
    }

    #[test]
    fn windows_bundle_config_invariants_match_keyring_and_license() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let conf_raw = std::fs::read_to_string(manifest_dir.join("tauri.conf.json"))
            .expect("read tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(&conf_raw).expect("parse tauri.conf.json");

        assert_eq!(conf["productName"].as_str(), Some("WiskBot"));
        assert_eq!(conf["identifier"].as_str(), Some(KEYRING_SERVICE));

        let ver = conf["version"].as_str().expect("version string");
        let parts: Vec<&str> = ver.split('.').collect();
        assert_eq!(parts.len(), 3, "MSI requires numeric MAJOR.MINOR.PATCH: {ver}");
        for p in parts {
            assert!(p.parse::<u32>().is_ok(), "non-numeric version segment in {ver}");
        }

        let bundle = &conf["bundle"];
        assert_eq!(bundle["publisher"].as_str(), Some("WiskBot"));
        assert_eq!(bundle["copyright"].as_str(), Some("Copyright © 2027 WiskBot"));
        assert_eq!(bundle["license"].as_str(), Some("MIT"));

        let license_rel = bundle["licenseFile"].as_str().expect("bundle.licenseFile");
        let license_text = std::fs::read_to_string(manifest_dir.join(license_rel))
            .expect("MIT LICENSE file must exist for distribution");
        assert!(license_text.contains("MIT License"));
        assert!(license_text.contains("2027 WiskBot"));

        let targets: Vec<&str> = bundle["targets"]
            .as_array()
            .expect("bundle.targets array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(targets.contains(&"nsis"));
        assert!(targets.contains(&"msi"));

        for icon in bundle["icon"].as_array().expect("bundle.icon array") {
            let rel = icon.as_str().expect("icon path");
            assert!(
                manifest_dir.join(rel).is_file(),
                "missing bundled icon: {rel}"
            );
        }

        let win = &bundle["windows"];
        assert_eq!(
            win["webviewInstallMode"]["type"].as_str(),
            Some("downloadBootstrapper")
        );
        assert!(win["certificateThumbprint"].is_null());
        assert_eq!(win["nsis"]["installMode"].as_str(), Some("currentUser"));
        let upgrade_code = win["wix"]["upgradeCode"].as_str().expect("wix.upgradeCode");
        assert_eq!(upgrade_code.len(), 36);
        assert!(!conf_raw.to_ascii_lowercase().contains("api_key"));
    }
}
