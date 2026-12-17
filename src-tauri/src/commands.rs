use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;
use wiskbot_core::{
    check_provider_health as core_check_provider_health, compute_context_budget,
    default_base_url_for_provider, env_api_key_for_provider, prepare_context_messages,
    provider_requires_api_key, resolve_and_validate_provider_url, stream_chat, validate_model_id,
    BotDetails, BotStore, BotSummary, ChatMessage, ChatRole, ContextBudget, CoreError,
    CreateBotRequest, ErrorPayload, ProviderHealth, ProviderRequestConfig, UpdateBotConfigRequest,
    WorkspaceInfo, KNOWN_PROVIDERS,
};

use crate::{ActiveStream, AppState};

static STREAM_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_API_KEY_BYTES: usize = 512;

#[derive(Debug, Clone, Serialize)]
pub struct ProviderSettingsSummary {
    pub provider: String,
    pub base_url: String,
    pub requires_api_key: bool,
    pub has_api_key: bool,
    pub key_source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendMessageAck {
    pub stream_id: String,
    pub user_message: ChatMessage,
    pub context_budget: ContextBudget,
}

#[derive(Debug, Clone, Serialize)]
struct ChatStreamChunkEvent {
    stream_id: String,
    bot_id: String,
    delta: String,
}

#[derive(Debug, Clone, Serialize)]
struct ChatStreamDoneEvent {
    stream_id: String,
    bot_id: String,
    message: Option<ChatMessage>,
    cancelled: bool,
    context_budget: ContextBudget,
}

#[derive(Debug, Clone, Serialize)]
struct ChatStreamErrorEvent {
    stream_id: String,
    bot_id: String,
    error: ErrorPayload,
    partial_message: Option<ChatMessage>,
    context_budget: Option<ContextBudget>,
}

fn lock_error(label: &str) -> ErrorPayload {
    ErrorPayload {
        code: "STATE_LOCK_ERROR".to_string(),
        message: format!("Internal {label} lock was poisoned"),
        details: None,
    }
}

async fn with_store<T, F>(store: Arc<Mutex<BotStore>>, op: F) -> Result<T, ErrorPayload>
where
    T: Send + 'static,
    F: FnOnce(&BotStore) -> Result<T, ErrorPayload> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let guard = store.lock().map_err(|_| lock_error("workspace state"))?;
        op(&guard)
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Background workspace operation failed: {e}"),
        details: None,
    })?
}

fn resolve_api_key(
    provider: &str,
    keys_map: &Arc<Mutex<HashMap<String, String>>>,
) -> (Option<String>, String) {
    if let Ok(guard) = keys_map.lock() {
        if let Some(val) = guard.get(provider) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return (Some(trimmed.to_string()), "memory".to_string());
            }
        }
    }
    if let Some(env_val) = env_api_key_for_provider(provider) {
        return (Some(env_val), "env".to_string());
    }
    (None, "none".to_string())
}

fn resolve_provider_base_url(
    provider: &str,
    bot_override: Option<&str>,
    session_urls: &Arc<Mutex<HashMap<String, String>>>,
) -> Option<String> {
    // For hosted BYOK providers, ignore untrusted per-bot `base_url` overrides during resolution;
    // official host-pinning is additionally enforced inside `resolve_and_validate_provider_url`.
    if !provider_requires_api_key(provider) {
        if let Some(url) = bot_override.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(url.to_string());
        }
    }
    if let Ok(guard) = session_urls.lock() {
        if let Some(url) = guard.get(provider) {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn build_provider_summary(
    provider: &str,
    keys_map: &Arc<Mutex<HashMap<String, String>>>,
    urls_map: &Arc<Mutex<HashMap<String, String>>>,
) -> ProviderSettingsSummary {
    let (key, source) = resolve_api_key(provider, keys_map);
    let base_url = urls_map
        .lock()
        .ok()
        .and_then(|g| g.get(provider).cloned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_base_url_for_provider(provider).to_string());

    ProviderSettingsSummary {
        provider: provider.to_string(),
        base_url,
        requires_api_key: provider_requires_api_key(provider),
        has_api_key: key.is_some(),
        key_source: source,
    }
}

fn cancel_active_stream(
    active_streams: &Arc<Mutex<HashMap<String, ActiveStream>>>,
    bot_id: &str,
    persist_partial: bool,
) -> Result<bool, ErrorPayload> {
    let mut guard = active_streams.lock().map_err(|_| lock_error("stream"))?;
    if let Some(active) = guard.remove(bot_id) {
        active
            .persist_on_cancel
            .store(persist_partial, Ordering::SeqCst);
        active.cancel.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn get_workspace_info(state: State<'_, AppState>) -> Result<WorkspaceInfo, ErrorPayload> {
    with_store(Arc::clone(&state.store), |store| Ok(store.workspace_info())).await
}

#[tauri::command]
pub async fn list_bots(state: State<'_, AppState>) -> Result<Vec<BotSummary>, ErrorPayload> {
    with_store(Arc::clone(&state.store), |store| {
        store.list_bots().map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn get_bot(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store.get_bot(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn create_bot(
    request: CreateBotRequest,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store.create_bot(request).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn update_bot_config(
    bot_id: String,
    update: UpdateBotConfigRequest,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store
            .update_bot_config(&bot_id, update)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_raw_config(
    bot_id: String,
    raw_json: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store
            .save_raw_config(&bot_id, &raw_json)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_skill(
    bot_id: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store.save_skill(&bot_id, &content).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_memory(
    bot_id: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store
            .save_memory(&bot_id, &content)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn delete_bot(bot_id: String, state: State<'_, AppState>) -> Result<(), ErrorPayload> {
    let _ = cancel_active_stream(&state.active_streams, &bot_id, false)?;
    with_store(Arc::clone(&state.store), move |store| {
        store.delete_bot(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn load_chat_history(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<ChatMessage>, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store.load_messages(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn clear_chat_history(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorPayload> {
    let _ = cancel_active_stream(&state.active_streams, &bot_id, false)?;
    with_store(Arc::clone(&state.store), move |store| {
        store.clear_history(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn get_context_budget(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<ContextBudget, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        let bot = store.get_bot(&bot_id).map_err(ErrorPayload::from)?;
        let history = store.load_messages(&bot_id).map_err(ErrorPayload::from)?;
        Ok(compute_context_budget(&bot, &history))
    })
    .await
}

#[tauri::command]
pub async fn get_provider_settings(
    state: State<'_, AppState>,
) -> Result<Vec<ProviderSettingsSummary>, ErrorPayload> {
    Ok(KNOWN_PROVIDERS
        .iter()
        .map(|provider| {
            build_provider_summary(provider, &state.provider_keys, &state.provider_base_urls)
        })
        .collect())
}

#[tauri::command]
pub async fn save_provider_settings(
    provider: String,
    base_url: Option<String>,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProviderSettingsSummary, ErrorPayload> {
    let provider_clean = provider.trim().to_string();
    if !KNOWN_PROVIDERS.contains(&provider_clean.as_str()) {
        return Err(ErrorPayload::from(CoreError::Validation(format!(
            "Unsupported provider '{provider_clean}'"
        ))));
    }

    if let Some(url) = base_url {
        let trimmed = url.trim();
        let mut guard = state
            .provider_base_urls
            .lock()
            .map_err(|_| lock_error("provider base_url"))?;
        if trimmed.is_empty() {
            guard.remove(&provider_clean);
        } else {
            let validated = resolve_and_validate_provider_url(&provider_clean, Some(trimmed))
                .map_err(ErrorPayload::from)?;
            guard.insert(provider_clean.clone(), validated);
        }
    }

    if let Some(key) = api_key {
        let trimmed = key.trim();
        if trimmed.len() > MAX_API_KEY_BYTES || trimmed.chars().any(|c| c.is_control()) {
            return Err(ErrorPayload::from(CoreError::Validation(
                "API key is too long or contains invalid control characters".to_string(),
            )));
        }
        let mut guard = state
            .provider_keys
            .lock()
            .map_err(|_| lock_error("provider keys"))?;
        if trimmed.is_empty() {
            guard.remove(&provider_clean);
        } else {
            guard.insert(provider_clean.clone(), trimmed.to_string());
        }
    }

    Ok(build_provider_summary(
        &provider_clean,
        &state.provider_keys,
        &state.provider_base_urls,
    ))
}

#[tauri::command]
pub async fn check_provider_health(
    provider: String,
    base_url: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProviderHealth, ErrorPayload> {
    let provider_clean = provider.trim().to_string();
    let effective_url =
        resolve_provider_base_url(&provider_clean, base_url.as_deref(), &state.provider_base_urls);
    let (api_key, key_source) = resolve_api_key(&provider_clean, &state.provider_keys);

    core_check_provider_health(
        &provider_clean,
        effective_url.as_deref(),
        api_key.as_deref(),
        &key_source,
    )
    .await
    .map_err(ErrorPayload::from)
}

#[tauri::command]
pub async fn stop_generation(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<bool, ErrorPayload> {
    cancel_active_stream(&state.active_streams, &bot_id, true)
}

#[tauri::command]
pub async fn send_chat_message(
    app: AppHandle,
    bot_id: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<SendMessageAck, ErrorPayload> {
    let trimmed = content.trim().to_string();
    if trimmed.is_empty() {
        return Err(ErrorPayload::from(CoreError::Validation(
            "Message cannot be empty".to_string(),
        )));
    }

    // Step 1: Read bot & preflight-validate provider, model_id, base_url, and required API key
    // BEFORE appending the user message to history.jsonl or spawning a stream.
    let bot_id_for_read = bot_id.clone();
    let bot = with_store(Arc::clone(&state.store), move |store| {
        store.get_bot(&bot_id_for_read).map_err(ErrorPayload::from)
    })
    .await?;

    let cfg = bot.config.clone().ok_or_else(|| {
        ErrorPayload::from(CoreError::Validation(
            "Repair config.json in the Config tab before chatting with this bot".to_string(),
        ))
    })?;

    validate_model_id(&cfg.model.provider, &cfg.model.model_id).map_err(ErrorPayload::from)?;

    let effective_base_url = resolve_provider_base_url(
        &cfg.model.provider,
        cfg.model.base_url.as_deref(),
        &state.provider_base_urls,
    );
    let validated_base_url =
        resolve_and_validate_provider_url(&cfg.model.provider, effective_base_url.as_deref())
            .map_err(ErrorPayload::from)?;

    let (api_key, _) = resolve_api_key(&cfg.model.provider, &state.provider_keys);
    if provider_requires_api_key(&cfg.model.provider) && api_key.is_none() {
        return Err(ErrorPayload::from(CoreError::Provider {
            provider: cfg.model.provider.clone(),
            message: format!(
                "Missing API key for '{}'. Open Provider Settings to add one or set its environment variable.",
                cfg.model.provider
            ),
        }));
    }

    // Step 2: Cancel any superseded active stream (without persisting its partial text) BEFORE appending.
    let _ = cancel_active_stream(&state.active_streams, &bot_id, false)?;

    // Step 3: Append the user message and prepare context window.
    let bot_id_for_append = bot_id.clone();
    let trimmed_for_append = trimmed.clone();
    let (user_message, prepared) = with_store(Arc::clone(&state.store), move |store| {
        let user_msg = ChatMessage::new(ChatRole::User, trimmed_for_append, None, None);
        store
            .append_message(&bot_id_for_append, &user_msg)
            .map_err(ErrorPayload::from)?;

        let history = store
            .load_messages(&bot_id_for_append)
            .map_err(ErrorPayload::from)?;
        let prepared = prepare_context_messages(&bot, &history);
        Ok((user_msg, prepared))
    })
    .await?;

    let req_cfg = ProviderRequestConfig {
        provider: cfg.model.provider.clone(),
        model_id: cfg.model.model_id.clone(),
        base_url: Some(validated_base_url),
        api_key,
        temperature: cfg.model.temperature,
    };

    let stream_id = format!("stream_{}", STREAM_SEQ.fetch_add(1, Ordering::Relaxed));
    let cancel_token = CancellationToken::new();
    let persist_on_cancel = Arc::new(AtomicBool::new(true));

    {
        let mut streams = state
            .active_streams
            .lock()
            .map_err(|_| lock_error("stream"))?;
        streams.insert(
            bot_id.clone(),
            ActiveStream {
                stream_id: stream_id.clone(),
                cancel: cancel_token.clone(),
                persist_on_cancel: Arc::clone(&persist_on_cancel),
            },
        );
    }

    let ack = SendMessageAck {
        stream_id: stream_id.clone(),
        user_message,
        context_budget: prepared.budget.clone(),
    };

    let store_bg = Arc::clone(&state.store);
    let streams_bg = Arc::clone(&state.active_streams);
    let bot_id_bg = bot_id.clone();
    let stream_id_bg = stream_id.clone();
    let provider_messages = prepared.messages;

    tauri::async_runtime::spawn(async move {
        let mut accumulated = String::new();
        let app_for_chunks = app.clone();
        let bot_id_chunks = bot_id_bg.clone();
        let stream_id_chunks = stream_id_bg.clone();

        let result = stream_chat(
            &req_cfg,
            &provider_messages,
            cancel_token.clone(),
            |delta| {
                accumulated.push_str(delta);
                let _ = app_for_chunks.emit(
                    "chat-stream-chunk",
                    ChatStreamChunkEvent {
                        stream_id: stream_id_chunks.clone(),
                        bot_id: bot_id_chunks.clone(),
                        delta: delta.to_string(),
                    },
                );
            },
        )
        .await;

        // Clean up active stream registration only if it still belongs to this stream_id.
        if let Ok(mut guard) = streams_bg.lock() {
            if guard
                .get(&bot_id_bg)
                .map(|s| s.stream_id == stream_id_bg)
                .unwrap_or(false)
            {
                guard.remove(&bot_id_bg);
            }
        }

        // Helper to persist assistant output off the async worker thread via `with_store` (`spawn_blocking`).
        async fn persist_output(
            store: Arc<Mutex<BotStore>>,
            bot_id: String,
            provider: String,
            model_id: String,
            text: String,
        ) -> Result<(Option<ChatMessage>, ContextBudget), ErrorPayload> {
            with_store(store, move |store| {
                let saved = if !text.trim().is_empty() {
                    let msg = ChatMessage::new(
                        ChatRole::Assistant,
                        text,
                        Some(provider),
                        Some(model_id),
                    );
                    store.append_message(&bot_id, &msg).map_err(ErrorPayload::from)?;
                    Some(msg)
                } else {
                    None
                };

                let fresh_bot = store.get_bot(&bot_id).map_err(ErrorPayload::from)?;
                let fresh_history = store.load_messages(&bot_id).map_err(ErrorPayload::from)?;
                let budget = compute_context_budget(&fresh_bot, &fresh_history);
                Ok((saved, budget))
            })
            .await
        }

        match result {
            Ok(final_text) => {
                let text = if final_text.is_empty() {
                    accumulated
                } else {
                    final_text
                };
                match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    text,
                )
                .await
                {
                    Ok((saved, budget)) => {
                        let _ = app.emit(
                            "chat-stream-done",
                            ChatStreamDoneEvent {
                                stream_id: stream_id_bg,
                                bot_id: bot_id_bg,
                                message: saved,
                                cancelled: false,
                                context_budget: budget,
                            },
                        );
                    }
                    Err(persist_err) => {
                        let _ = app.emit(
                            "chat-stream-error",
                            ChatStreamErrorEvent {
                                stream_id: stream_id_bg,
                                bot_id: bot_id_bg,
                                error: persist_err,
                                partial_message: None,
                                context_budget: None,
                            },
                        );
                    }
                }
            }
            Err(CoreError::Cancelled) => {
                // If cancelled by Clear / Delete / Superseded, discard silently without resurrecting history.jsonl.
                if !persist_on_cancel.load(Ordering::SeqCst) {
                    return;
                }
                match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    accumulated,
                )
                .await
                {
                    Ok((saved, budget)) => {
                        let _ = app.emit(
                            "chat-stream-done",
                            ChatStreamDoneEvent {
                                stream_id: stream_id_bg,
                                bot_id: bot_id_bg,
                                message: saved,
                                cancelled: true,
                                context_budget: budget,
                            },
                        );
                    }
                    Err(persist_err) => {
                        let _ = app.emit(
                            "chat-stream-error",
                            ChatStreamErrorEvent {
                                stream_id: stream_id_bg,
                                bot_id: bot_id_bg,
                                error: persist_err,
                                partial_message: None,
                                context_budget: None,
                            },
                        );
                    }
                }
            }
            Err(err) => {
                let (saved, budget) = match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    accumulated,
                )
                .await
                {
                    Ok((msg, b)) => (msg, Some(b)),
                    Err(_) => (None, None),
                };

                let _ = app.emit(
                    "chat-stream-error",
                    ChatStreamErrorEvent {
                        stream_id: stream_id_bg,
                        bot_id: bot_id_bg,
                        error: ErrorPayload::from(err),
                        partial_message: saved,
                        context_budget: budget,
                    },
                );
            }
        }
    });

    Ok(ack)
}
