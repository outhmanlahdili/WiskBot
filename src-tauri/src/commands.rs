use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use wiskbot_core::{
    api_format_for_provider, category_for_provider,
    check_provider_health_with_options as core_check_provider_health_with_options,
    compute_context_budget, curated_models_for_provider, default_base_url_for_provider,
    default_model_for_provider, describe_schedule, display_name_for_provider,
    evaluate_tool_policy, execute_command_tool, execute_sync_tool, is_builtin_provider,
    next_run_after, parse_schedule_expr, parse_tool_call_from_response,
    prepare_context_messages, provider_requires_api_key, resolve_and_validate_provider_url,
    stream_chat, strip_verbatim_prefix, validate_bot_id, validate_model_id, validate_request_id,
    verify_workspace_root_with_data_dir, ApprovalDecision, ApprovalOutcome, AuditEntry, BotDetails,
    BotLoadStatus, BotStore, BotSummary, ChatMessage, ChatRole, ContextBudget, CoreError,
    CreateBotRequest, CustomProviderConfig, DaemonBotStatus, DaemonRoutineStatus,
    DaemonStatusResponse, ErrorPayload, ExecutionTarget, PolicyVerdict, ProviderApiFormat,
    ProviderCategory, ProviderHealth, ProviderMessage, ProviderRequestConfig, ProviderStore,
    QueuedApproval, QueuedApprovalStatus, ResolveQueuedApprovalResponse,
    ScheduleValidationResult, ToolCallRecord, ToolRiskLevel, TriggerRunResponse,
    UpdateBotConfigRequest, UpsertCustomProviderRequest, WorkspaceInfo, KNOWN_PROVIDERS,
};

use crate::daemon_client::{
    check_managed_daemon_exited, fetch_daemon_approvals, fetch_daemon_status, kill_managed_daemon,
    request_daemon_shutdown, resolve_daemon_approval, resolve_daemon_port, spawn_local_daemon,
    trigger_daemon_run, DaemonClientError,
};
use crate::secrets::{delete_keyring_key, resolve_provider_secret, set_keyring_key};
use crate::{ActiveStream, AppState, PendingApproval};

static STREAM_SEQ: AtomicU64 = AtomicU64::new(1);
static APPROVAL_SEQ: AtomicU64 = AtomicU64::new(1);
static TOOL_RECORD_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_API_KEY_BYTES: usize = 512;
const MAX_TOOL_TURNS: usize = 6;
const APPROVAL_TIMEOUT_SECS: u64 = 300;
const MAX_HISTORY_TOOL_OUTPUT_CHARS: usize = 16_384;

#[derive(Debug, Clone, Serialize)]
pub struct ProviderSettingsSummary {
    pub provider: String,
    pub name: String,
    pub category: ProviderCategory,
    pub api_format: ProviderApiFormat,
    pub is_custom: bool,
    pub base_url: String,
    pub default_base_url: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub requires_api_key: bool,
    pub has_api_key: bool,
    pub key_source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectoryCheckResult {
    pub valid: bool,
    pub canonical_path: Option<String>,
    pub message: String,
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
struct ChatStreamResetEvent {
    stream_id: String,
    bot_id: String,
}

#[derive(Debug, Clone, Serialize)]
struct ChatToolEvent {
    stream_id: String,
    bot_id: String,
    record: ToolCallRecord,
}

#[derive(Debug, Clone, Serialize)]
struct ToolApprovalRequiredEvent {
    request_id: String,
    stream_id: String,
    bot_id: String,
    tool: String,
    arguments_preview: String,
    risk_level: ToolRiskLevel,
    allow_session_option: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ToolApprovalClearedEvent {
    request_id: String,
    bot_id: String,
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

struct ResolvedProviderExecution {
    api_format: Option<ProviderApiFormat>,
    requires_api_key: Option<bool>,
    base_url: Option<String>,
    configured_models: Vec<String>,
    display_name: Option<String>,
}

fn resolve_provider_execution(
    provider: &str,
    explicit_override: Option<&str>,
    provider_store: &ProviderStore,
) -> Result<ResolvedProviderExecution, CoreError> {
    let provider_clean = provider.trim();
    if let Some(custom) = provider_store.get_custom_provider(provider_clean)? {
        let base_url = explicit_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(Some(custom.base_url));
        return Ok(ResolvedProviderExecution {
            api_format: Some(custom.api_format),
            requires_api_key: Some(custom.requires_api_key),
            base_url,
            configured_models: custom.models,
            display_name: Some(custom.name),
        });
    }

    if !is_builtin_provider(provider_clean) {
        return Err(CoreError::Validation(format!(
            "Unsupported provider '{provider_clean}'"
        )));
    }

    let base_url = if !provider_requires_api_key(provider_clean) {
        explicit_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(provider_store.local_base_url(provider_clean)?)
    } else {
        None
    };

    Ok(ResolvedProviderExecution {
        api_format: None,
        requires_api_key: None,
        base_url,
        configured_models: Vec::new(),
        display_name: None,
    })
}

fn build_builtin_provider_summary(
    provider: &str,
    local_override: Option<&str>,
) -> ProviderSettingsSummary {
    let (key, source) = resolve_provider_secret(provider).unwrap_or((None, "none".to_string()));
    let default_url = default_base_url_for_provider(provider).to_string();
    let base_url = local_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| default_url.clone());

    ProviderSettingsSummary {
        provider: provider.to_string(),
        name: display_name_for_provider(provider).to_string(),
        category: category_for_provider(provider),
        api_format: api_format_for_provider(provider),
        is_custom: false,
        base_url,
        default_base_url: default_url,
        default_model: default_model_for_provider(provider),
        models: curated_models_for_provider(provider),
        requires_api_key: provider_requires_api_key(provider),
        has_api_key: key.is_some(),
        key_source: source,
    }
}

fn build_custom_provider_summary(custom: CustomProviderConfig) -> ProviderSettingsSummary {
    let (key, source) = resolve_provider_secret(&custom.id).unwrap_or((None, "none".to_string()));
    let default_base_url = custom.base_url.clone();
    ProviderSettingsSummary {
        provider: custom.id,
        name: custom.name,
        category: ProviderCategory::Custom,
        api_format: custom.api_format,
        is_custom: true,
        base_url: custom.base_url,
        default_base_url,
        default_model: custom.default_model,
        models: custom.models,
        requires_api_key: custom.requires_api_key,
        has_api_key: key.is_some(),
        key_source: source,
    }
}

async fn build_single_provider_summary_async(
    provider: String,
    provider_store: Arc<ProviderStore>,
) -> Result<ProviderSettingsSummary, ErrorPayload> {
    tauri::async_runtime::spawn_blocking(move || {
        let pfile = provider_store.load().map_err(ErrorPayload::from)?;
        if let Some(custom) = pfile
            .custom_providers
            .into_iter()
            .find(|p| p.id == provider)
        {
            return Ok(build_custom_provider_summary(custom));
        }

        if is_builtin_provider(&provider) {
            let local_override = pfile.local_base_urls.get(&provider).map(String::as_str);
            return Ok(build_builtin_provider_summary(&provider, local_override));
        }

        Err(ErrorPayload::from(CoreError::Validation(format!(
            "Unsupported provider '{provider}'"
        ))))
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to read provider settings: {e}"),
        details: None,
    })?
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

fn truncate_for_history(text: &str) -> String {
    let total = text.chars().count();
    if total <= MAX_HISTORY_TOOL_OUTPUT_CHARS {
        return text.to_string();
    }
    let prefix: String = text.chars().take(MAX_HISTORY_TOOL_OUTPUT_CHARS).collect();
    format!("{prefix}\n\n[Truncated in history.jsonl at {MAX_HISTORY_TOOL_OUTPUT_CHARS} chars]")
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
    let data_dir = state.data_dir.clone();
    if let Some(root) = update.permissions.allowed_root.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let root_owned = root.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            verify_workspace_root_with_data_dir(&root_owned, Some(&data_dir))
        })
        .await
        .map_err(|e| ErrorPayload {
            code: "TASK_JOIN_ERROR".to_string(),
            message: format!("Directory verification failed: {e}"),
            details: None,
        })?
        .map_err(ErrorPayload::from)?;
    }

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
    if let Ok(mut guard) = state.session_allowed_reads.lock() {
        guard.remove(&bot_id);
    }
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
pub async fn load_audit_log(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<AuditEntry>, ErrorPayload> {
    with_store(Arc::clone(&state.store), move |store| {
        store.load_audit_log(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn verify_directory_path(
    path: String,
    state: State<'_, AppState>,
) -> Result<DirectoryCheckResult, ErrorPayload> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        match verify_workspace_root_with_data_dir(&path, Some(&data_dir)) {
            Ok(canonical) => {
                let clean = strip_verbatim_prefix(&canonical);
                DirectoryCheckResult {
                    valid: true,
                    canonical_path: Some(clean.to_string_lossy().to_string()),
                    message: "Valid workspace directory".to_string(),
                }
            }
            Err(err) => DirectoryCheckResult {
                valid: false,
                canonical_path: None,
                message: err.to_string(),
            },
        }
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Directory check failed: {e}"),
        details: None,
    })
}

#[tauri::command]
pub async fn get_provider_settings(
    state: State<'_, AppState>,
) -> Result<Vec<ProviderSettingsSummary>, ErrorPayload> {
    let provider_store = Arc::clone(&state.provider_store);
    tauri::async_runtime::spawn_blocking(move || {
        let pfile = provider_store.load().map_err(ErrorPayload::from)?;
        let mut results = Vec::with_capacity(KNOWN_PROVIDERS.len() + pfile.custom_providers.len());

        for provider in KNOWN_PROVIDERS {
            let local_override = pfile.local_base_urls.get(*provider).map(String::as_str);
            results.push(build_builtin_provider_summary(provider, local_override));
        }
        for custom in pfile.custom_providers {
            results.push(build_custom_provider_summary(custom));
        }
        Ok(results)
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to load provider settings: {e}"),
        details: None,
    })?
}

fn validate_raw_api_key(trimmed: &str) -> Result<(), ErrorPayload> {
    if trimmed.len() > MAX_API_KEY_BYTES || trimmed.chars().any(|c| c.is_control()) {
        return Err(ErrorPayload::from(CoreError::Validation(
            "API key is too long or contains invalid control characters".to_string(),
        )));
    }
    Ok(())
}

#[tauri::command]
pub async fn save_provider_settings(
    provider: String,
    base_url: Option<String>,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProviderSettingsSummary, ErrorPayload> {
    let provider_clean = provider.trim().to_string();

    if let Some(ref key) = api_key {
        validate_raw_api_key(key.trim())?;
    }

    let provider_store = Arc::clone(&state.provider_store);
    let provider_for_check = provider_clean.clone();
    let base_url_for_store = base_url.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if is_builtin_provider(&provider_for_check) {
            if let Some(url) = base_url_for_store {
                let trimmed = url.trim();
                if provider_requires_api_key(&provider_for_check) {
                    if !trimmed.is_empty() {
                        let _ = resolve_and_validate_provider_url(&provider_for_check, Some(trimmed))
                            .map_err(ErrorPayload::from)?;
                    }
                } else {
                    provider_store
                        .set_local_base_url(&provider_for_check, Some(trimmed))
                        .map_err(ErrorPayload::from)?;
                }
            }
            return Ok(());
        }

        let Some(existing) = provider_store
            .get_custom_provider(&provider_for_check)
            .map_err(ErrorPayload::from)?
        else {
            return Err(ErrorPayload::from(CoreError::Validation(format!(
                "Unsupported provider '{provider_for_check}'"
            ))));
        };

        if let Some(url) = base_url_for_store {
            let trimmed = url.trim();
            if !trimmed.is_empty() && trimmed != existing.base_url {
                provider_store
                    .upsert_custom_provider(UpsertCustomProviderRequest {
                        id: Some(existing.id),
                        name: existing.name,
                        api_format: existing.api_format,
                        base_url: trimmed.to_string(),
                        default_model: existing.default_model,
                        models: existing.models,
                        requires_api_key: existing.requires_api_key,
                    })
                    .map_err(ErrorPayload::from)?;
            }
        }

        Ok(())
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to save provider settings: {e}"),
        details: None,
    })??;

    if let Some(key) = api_key {
        let trimmed = key.trim().to_string();
        let provider_for_keyring = provider_clean.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if trimmed.is_empty() {
                delete_keyring_key(&provider_for_keyring)
            } else {
                set_keyring_key(&provider_for_keyring, &trimmed)
            }
        })
        .await
        .map_err(|e| ErrorPayload {
            code: "TASK_JOIN_ERROR".to_string(),
            message: format!("Keyring operation failed: {e}"),
            details: None,
        })?
        .map_err(ErrorPayload::from)?;
    }

    build_single_provider_summary_async(provider_clean, Arc::clone(&state.provider_store)).await
}

#[tauri::command]
pub async fn upsert_custom_provider(
    request: UpsertCustomProviderRequest,
    api_key: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProviderSettingsSummary, ErrorPayload> {
    if let Some(ref key) = api_key {
        validate_raw_api_key(key.trim())?;
    }

    let provider_store = Arc::clone(&state.provider_store);
    let saved = tauri::async_runtime::spawn_blocking(move || {
        provider_store
            .upsert_custom_provider(request)
            .map_err(ErrorPayload::from)
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to save custom provider: {e}"),
        details: None,
    })??;

    if let Some(key) = api_key {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            let provider_for_keyring = saved.id.clone();
            tauri::async_runtime::spawn_blocking(move || {
                set_keyring_key(&provider_for_keyring, &trimmed)
            })
            .await
            .map_err(|e| ErrorPayload {
                code: "TASK_JOIN_ERROR".to_string(),
                message: format!("Keyring operation failed: {e}"),
                details: None,
            })?
            .map_err(ErrorPayload::from)?;
        }
    }

    build_single_provider_summary_async(saved.id, Arc::clone(&state.provider_store)).await
}

#[tauri::command]
pub async fn delete_custom_provider(
    provider: String,
    state: State<'_, AppState>,
) -> Result<bool, ErrorPayload> {
    let provider_clean = provider.trim().to_string();
    let provider_store = Arc::clone(&state.provider_store);
    let provider_for_delete = provider_clean.clone();

    let removed = tauri::async_runtime::spawn_blocking(move || {
        let removed = provider_store
            .delete_custom_provider(&provider_for_delete)
            .map_err(ErrorPayload::from)?;
        if removed {
            delete_keyring_key(&provider_for_delete).map_err(ErrorPayload::from)?;
        }
        Ok::<bool, ErrorPayload>(removed)
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to delete custom provider: {e}"),
        details: None,
    })??;

    Ok(removed)
}

#[tauri::command]
pub async fn delete_provider_api_key(
    provider: String,
    state: State<'_, AppState>,
) -> Result<ProviderSettingsSummary, ErrorPayload> {
    let provider_clean = provider.trim().to_string();
    let provider_store = Arc::clone(&state.provider_store);
    let provider_for_check = provider_clean.clone();

    let exists = tauri::async_runtime::spawn_blocking(move || {
        if is_builtin_provider(&provider_for_check) {
            return Ok::<bool, ErrorPayload>(true);
        }
        Ok(provider_store
            .get_custom_provider(&provider_for_check)
            .map_err(ErrorPayload::from)?
            .is_some())
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Provider check failed: {e}"),
        details: None,
    })??;

    if !exists {
        return Err(ErrorPayload::from(CoreError::Validation(format!(
            "Unsupported provider '{provider_clean}'"
        ))));
    }

    let provider_for_keyring = provider_clean.clone();
    tauri::async_runtime::spawn_blocking(move || delete_keyring_key(&provider_for_keyring))
        .await
        .map_err(|e| ErrorPayload {
            code: "TASK_JOIN_ERROR".to_string(),
            message: format!("Keyring operation failed: {e}"),
            details: None,
        })?
        .map_err(ErrorPayload::from)?;

    build_single_provider_summary_async(provider_clean, Arc::clone(&state.provider_store)).await
}

#[tauri::command]
pub async fn check_provider_health(
    provider: String,
    base_url: Option<String>,
    state: State<'_, AppState>,
) -> Result<ProviderHealth, ErrorPayload> {
    let provider_clean = provider.trim().to_string();
    let provider_store = Arc::clone(&state.provider_store);
    let provider_for_exec = provider_clean.clone();
    let override_for_exec = base_url.clone();

    let (resolved, api_key, key_source) = tauri::async_runtime::spawn_blocking(move || {
        let resolved = resolve_provider_execution(
            &provider_for_exec,
            override_for_exec.as_deref(),
            &provider_store,
        )
        .map_err(ErrorPayload::from)?;
        let (api_key, key_source) =
            resolve_provider_secret(&provider_for_exec).map_err(ErrorPayload::from)?;
        Ok::<_, ErrorPayload>((resolved, api_key, key_source))
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to read provider configuration: {e}"),
        details: None,
    })??;

    core_check_provider_health_with_options(
        &provider_clean,
        resolved.api_format,
        resolved.base_url.as_deref(),
        api_key.as_deref(),
        resolved.requires_api_key,
        &resolved.configured_models,
        resolved.display_name.as_deref(),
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
pub async fn resolve_tool_approval(
    request_id: String,
    bot_id: String,
    decision: ApprovalDecision,
    state: State<'_, AppState>,
) -> Result<bool, ErrorPayload> {
    let mut guard = state
        .pending_approvals
        .lock()
        .map_err(|_| lock_error("approval queue"))?;

    let matches_bot = guard
        .get(&request_id)
        .map(|entry| entry.bot_id == bot_id)
        .unwrap_or(false);

    if !matches_bot {
        return Ok(false);
    }

    if let Some(entry) = guard.remove(&request_id) {
        let _ = entry.tx.send(decision);
        Ok(true)
    } else {
        Ok(false)
    }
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

    let provider_store = Arc::clone(&state.provider_store);
    let provider_for_exec = cfg.model.provider.clone();
    let bot_override = cfg.model.base_url.clone();
    let (resolved, api_key) = tauri::async_runtime::spawn_blocking(move || {
        let resolved = resolve_provider_execution(
            &provider_for_exec,
            bot_override.as_deref(),
            &provider_store,
        )
        .map_err(ErrorPayload::from)?;
        let (api_key, _) =
            resolve_provider_secret(&provider_for_exec).map_err(ErrorPayload::from)?;
        Ok::<_, ErrorPayload>((resolved, api_key))
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Failed to read provider settings from OS keyring: {e}"),
        details: None,
    })??;

    let validated_base_url =
        resolve_and_validate_provider_url(&cfg.model.provider, resolved.base_url.as_deref())
            .map_err(ErrorPayload::from)?;

    let requires_key = resolved
        .requires_api_key
        .unwrap_or_else(|| provider_requires_api_key(&cfg.model.provider));
    if requires_key && api_key.is_none() {
        return Err(ErrorPayload::from(CoreError::Provider {
            provider: cfg.model.provider.clone(),
            message: format!(
                "Missing API key for '{}'. Open Providers & Keys to store one in the OS keyring.",
                cfg.model.provider
            ),
        }));
    }

    let _ = cancel_active_stream(&state.active_streams, &bot_id, false)?;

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
        api_format: resolved.api_format,
        model_id: cfg.model.model_id.clone(),
        base_url: Some(validated_base_url),
        api_key,
        requires_api_key: resolved.requires_api_key,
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

    let data_dir_bg = state.data_dir.clone();
    let store_bg = Arc::clone(&state.store);
    let streams_bg = Arc::clone(&state.active_streams);
    let approvals_bg = Arc::clone(&state.pending_approvals);
    let session_reads_bg = Arc::clone(&state.session_allowed_reads);
    let bot_id_bg = bot_id.clone();
    let stream_id_bg = stream_id.clone();
    let mut conversation_messages: Vec<ProviderMessage> = prepared.messages;

    tauri::async_runtime::spawn(async move {
        let mut collected_tools: Vec<ToolCallRecord> = Vec::new();
        let mut last_turn_text = String::new();
        let mut final_text = String::new();
        let mut loop_error: Option<CoreError> = None;

        for turn in 0..MAX_TOOL_TURNS {
            if cancel_token.is_cancelled() {
                loop_error = Some(CoreError::Cancelled);
                break;
            }

            if turn > 0 {
                let _ = app.emit(
                    "chat-stream-reset",
                    ChatStreamResetEvent {
                        stream_id: stream_id_bg.clone(),
                        bot_id: bot_id_bg.clone(),
                    },
                );
            }

            let mut turn_accumulated = String::new();
            let app_chunks = app.clone();
            let bot_chunks = bot_id_bg.clone();
            let stream_chunks = stream_id_bg.clone();

            let stream_res = stream_chat(
                &req_cfg,
                &conversation_messages,
                cancel_token.clone(),
                |delta| {
                    turn_accumulated.push_str(delta);
                    let _ = app_chunks.emit(
                        "chat-stream-chunk",
                        ChatStreamChunkEvent {
                            stream_id: stream_chunks.clone(),
                            bot_id: bot_chunks.clone(),
                            delta: delta.to_string(),
                        },
                    );
                },
            )
            .await;

            let turn_output = match stream_res {
                Ok(text) => {
                    if text.is_empty() {
                        turn_accumulated
                    } else {
                        text
                    }
                }
                Err(err) => {
                    last_turn_text = turn_accumulated;
                    loop_error = Some(err);
                    break;
                }
            };

            match parse_tool_call_from_response(&turn_output) {
                Ok(None) => {
                    final_text = turn_output;
                    break;
                }
                Err(validation_err) => {
                    let record = ToolCallRecord {
                        id: format!(
                            "tool_{}",
                            TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                        ),
                        tool: "invalid_tool_call".to_string(),
                        arguments_preview: "Invalid or blocked tool syntax".to_string(),
                        risk_level: ToolRiskLevel::Low,
                        decision: ApprovalOutcome::Blocked,
                        ok: false,
                        output: validation_err.to_string(),
                    };
                    let _ = log_audit_async(
                        Arc::clone(&store_bg),
                        bot_id_bg.clone(),
                        &record,
                        "blocked",
                    )
                    .await;
                    collected_tools.push(record.clone());
                    let _ = app.emit(
                        "chat-tool-event",
                        ChatToolEvent {
                            stream_id: stream_id_bg.clone(),
                            bot_id: bot_id_bg.clone(),
                            record,
                        },
                    );
                    conversation_messages.push(ProviderMessage {
                        role: ChatRole::Assistant,
                        content: turn_output,
                    });
                    conversation_messages.push(ProviderMessage {
                        role: ChatRole::User,
                        content: format!(
                            "[Tool Error] {validation_err}. Please fix the tool call or answer directly."
                        ),
                    });
                }
                Ok(Some(parsed)) => {
                    let tool_name = parsed.call.name().to_string();
                    let args_preview = parsed.call.arguments_preview();
                    let risk_level = parsed.call.risk_level();

                    // Load fresh bot permissions from disk before policy evaluation.
                    let bot_id_perm = bot_id_bg.clone();
                    let fresh_perms = match with_store(Arc::clone(&store_bg), move |store| {
                        let details = store.get_bot(&bot_id_perm).map_err(ErrorPayload::from)?;
                        details
                            .config
                            .map(|c| c.permissions)
                            .ok_or_else(|| ErrorPayload {
                                code: "INVALID_CONFIG".to_string(),
                                message: "Bot config.json is invalid".to_string(),
                                details: None,
                            })
                    })
                    .await
                    {
                        Ok(p) => p,
                        Err(e) => {
                            loop_error = Some(CoreError::Validation(e.message));
                            break;
                        }
                    };

                    let session_reads_allowed = session_reads_bg
                        .lock()
                        .map(|s| s.contains(&bot_id_bg))
                        .unwrap_or(false);

                    let verdict = evaluate_tool_policy(
                        &parsed.call,
                        &fresh_perms,
                        session_reads_allowed,
                    );

                    let outcome = match verdict {
                        PolicyVerdict::AutoAllow => ApprovalOutcome::AutoAllowed,
                        PolicyVerdict::Deny { reason } => {
                            let record = ToolCallRecord {
                                id: format!(
                                    "tool_{}",
                                    TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                                ),
                                tool: tool_name.clone(),
                                arguments_preview: args_preview.clone(),
                                risk_level,
                                decision: ApprovalOutcome::Blocked,
                                ok: false,
                                output: reason.clone(),
                            };
                            let _ = log_audit_async(
                                Arc::clone(&store_bg),
                                bot_id_bg.clone(),
                                &record,
                                "blocked",
                            )
                            .await;
                            collected_tools.push(record.clone());
                            let _ = app.emit(
                                "chat-tool-event",
                                ChatToolEvent {
                                    stream_id: stream_id_bg.clone(),
                                    bot_id: bot_id_bg.clone(),
                                    record,
                                },
                            );
                            conversation_messages.push(ProviderMessage {
                                role: ChatRole::Assistant,
                                content: turn_output,
                            });
                            conversation_messages.push(ProviderMessage {
                                role: ChatRole::User,
                                content: format!("[Tool Blocked: {tool_name}] {reason}"),
                            });
                            continue;
                        }
                        PolicyVerdict::RequireApproval {
                            allow_session_option,
                        } => {
                            let seq = APPROVAL_SEQ.fetch_add(1, Ordering::Relaxed);
                            let nanos = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_nanos())
                                .unwrap_or(0);
                            let req_id = format!("appr_{nanos:x}_{seq}");
                            let (tx, rx) = oneshot::channel::<ApprovalDecision>();
                            if let Ok(mut guard) = approvals_bg.lock() {
                                guard.insert(
                                    req_id.clone(),
                                    PendingApproval {
                                        bot_id: bot_id_bg.clone(),
                                        stream_id: stream_id_bg.clone(),
                                        tx,
                                    },
                                );
                            }

                            let _ = app.emit(
                                "tool-approval-required",
                                ToolApprovalRequiredEvent {
                                    request_id: req_id.clone(),
                                    stream_id: stream_id_bg.clone(),
                                    bot_id: bot_id_bg.clone(),
                                    tool: tool_name.clone(),
                                    arguments_preview: args_preview.clone(),
                                    risk_level,
                                    allow_session_option,
                                },
                            );

                            let decision_res = tokio::select! {
                                biased;
                                _ = cancel_token.cancelled() => {
                                    if let Ok(mut guard) = approvals_bg.lock() {
                                        guard.remove(&req_id);
                                    }
                                    let _ = app.emit(
                                        "tool-approval-cleared",
                                        ToolApprovalClearedEvent {
                                            request_id: req_id,
                                            bot_id: bot_id_bg.clone(),
                                        },
                                    );
                                    last_turn_text = parsed.preamble;
                                    loop_error = Some(CoreError::Cancelled);
                                    break;
                                }
                                _ = tokio::time::sleep(Duration::from_secs(APPROVAL_TIMEOUT_SECS)) => {
                                    if let Ok(mut guard) = approvals_bg.lock() {
                                        guard.remove(&req_id);
                                    }
                                    Ok(ApprovalDecision::Deny)
                                }
                                res = rx => res,
                            };

                            let _ = app.emit(
                                "tool-approval-cleared",
                                ToolApprovalClearedEvent {
                                    request_id: req_id,
                                    bot_id: bot_id_bg.clone(),
                                },
                            );

                            if cancel_token.is_cancelled() {
                                last_turn_text = parsed.preamble;
                                loop_error = Some(CoreError::Cancelled);
                                break;
                            }

                            match decision_res {
                                Ok(ApprovalDecision::ApproveOnce) => ApprovalOutcome::ApprovedOnce,
                                Ok(ApprovalDecision::AllowSession) if parsed.call.is_read_only() => {
                                    if let Ok(mut s) = session_reads_bg.lock() {
                                        s.insert(bot_id_bg.clone());
                                    }
                                    ApprovalOutcome::AllowedSession
                                }
                                Ok(ApprovalDecision::AllowSession) => ApprovalOutcome::ApprovedOnce,
                                Ok(ApprovalDecision::Deny) | Err(_) => ApprovalOutcome::Denied,
                            }
                        }
                    };

                    if outcome == ApprovalOutcome::Denied {
                        let record = ToolCallRecord {
                            id: format!(
                                "tool_{}",
                                TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                            ),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview.clone(),
                            risk_level,
                            decision: ApprovalOutcome::Denied,
                            ok: false,
                            output: "User denied this action (or approval timed out).".to_string(),
                        };
                        let _ = log_audit_async(
                            Arc::clone(&store_bg),
                            bot_id_bg.clone(),
                            &record,
                            "denied",
                        )
                        .await;
                        collected_tools.push(record.clone());
                        let _ = app.emit(
                            "chat-tool-event",
                            ChatToolEvent {
                                stream_id: stream_id_bg.clone(),
                                bot_id: bot_id_bg.clone(),
                                record,
                            },
                        );
                        conversation_messages.push(ProviderMessage {
                            role: ChatRole::Assistant,
                            content: turn_output,
                        });
                        conversation_messages.push(ProviderMessage {
                            role: ChatRole::User,
                            content: format!(
                                "[Tool Denied: {tool_name}] The user denied permission. Respect their decision and continue without executing this action."
                            ),
                        });
                        continue;
                    }

                    // Re-check cancellation and reload fresh permissions right before execution
                    // so mid-wait revocations or deletes cannot be bypassed.
                    if cancel_token.is_cancelled() {
                        last_turn_text = parsed.preamble;
                        loop_error = Some(CoreError::Cancelled);
                        break;
                    }

                    let bot_id_recheck = bot_id_bg.clone();
                    let latest_perms = match with_store(Arc::clone(&store_bg), move |store| {
                        let details = store.get_bot(&bot_id_recheck).map_err(ErrorPayload::from)?;
                        details
                            .config
                            .map(|c| c.permissions)
                            .ok_or_else(|| ErrorPayload {
                                code: "INVALID_CONFIG".to_string(),
                                message: "Bot config.json is invalid".to_string(),
                                details: None,
                            })
                    })
                    .await
                    {
                        Ok(p) => p,
                        Err(e) => {
                            loop_error = Some(CoreError::Validation(e.message));
                            break;
                        }
                    };

                    if let PolicyVerdict::Deny { reason } =
                        evaluate_tool_policy(&parsed.call, &latest_perms, false)
                    {
                        let record = ToolCallRecord {
                            id: format!(
                                "tool_{}",
                                TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                            ),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview.clone(),
                            risk_level,
                            decision: ApprovalOutcome::Blocked,
                            ok: false,
                            output: reason.clone(),
                        };
                        let _ = log_audit_async(
                            Arc::clone(&store_bg),
                            bot_id_bg.clone(),
                            &record,
                            "blocked",
                        )
                        .await;
                        collected_tools.push(record.clone());
                        let _ = app.emit(
                            "chat-tool-event",
                            ChatToolEvent {
                                stream_id: stream_id_bg.clone(),
                                bot_id: bot_id_bg.clone(),
                                record,
                            },
                        );
                        conversation_messages.push(ProviderMessage {
                            role: ChatRole::Assistant,
                            content: turn_output,
                        });
                        conversation_messages.push(ProviderMessage {
                            role: ChatRole::User,
                            content: format!("[Tool Blocked: {tool_name}] {reason}"),
                        });
                        continue;
                    }

                    let allowed_root = latest_perms
                        .allowed_root
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from);

                    let exec_res = match &parsed.call {
                        wiskbot_core::ToolCall::RunCommand { command } => {
                            execute_command_tool(
                                command,
                                allowed_root.as_deref(),
                                Some(data_dir_bg.as_path()),
                                cancel_token.clone(),
                            )
                            .await
                        }
                        _ => {
                            let call_clone = parsed.call.clone();
                            let bot_clone = bot_id_bg.clone();
                            let cancel_clone = cancel_token.clone();
                            let data_dir_clone = data_dir_bg.clone();
                            let root_clone = allowed_root.clone();

                            with_store(Arc::clone(&store_bg), move |store| {
                                execute_sync_tool(
                                    &call_clone,
                                    root_clone.as_deref(),
                                    Some(data_dir_clone.as_path()),
                                    &bot_clone,
                                    store,
                                    &cancel_clone,
                                )
                                .map_err(ErrorPayload::from)
                            })
                            .await
                            .map_err(|ep| {
                                if ep.code == "CANCELLED" {
                                    CoreError::Cancelled
                                } else {
                                    CoreError::Validation(ep.message)
                                }
                            })
                        }
                    };

                    if let Err(CoreError::Cancelled) = exec_res {
                        let cancelled_rec = ToolCallRecord {
                            id: format!(
                                "tool_{}",
                                TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                            ),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview,
                            risk_level,
                            decision: outcome,
                            ok: false,
                            output: "Tool execution cancelled by user.".to_string(),
                        };
                        let _ = log_audit_async(
                            Arc::clone(&store_bg),
                            bot_id_bg.clone(),
                            &cancelled_rec,
                            "cancelled",
                        )
                        .await;
                        last_turn_text = parsed.preamble;
                        loop_error = Some(CoreError::Cancelled);
                        break;
                    }

                    let (ok, raw_output_text) = match exec_res {
                        Ok(out) => (true, out),
                        Err(e) => (false, e.to_string()),
                    };

                    let record = ToolCallRecord {
                        id: format!(
                            "tool_{}",
                            TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
                        ),
                        tool: tool_name.clone(),
                        arguments_preview: args_preview,
                        risk_level,
                        decision: outcome,
                        ok,
                        output: truncate_for_history(&raw_output_text),
                    };

                    if let Err(audit_err) = log_audit_async(
                        Arc::clone(&store_bg),
                        bot_id_bg.clone(),
                        &record,
                        if ok { "success" } else { "error" },
                    )
                    .await
                    {
                        let _ = app.emit(
                            "chat-stream-error",
                            ChatStreamErrorEvent {
                                stream_id: stream_id_bg.clone(),
                                bot_id: bot_id_bg.clone(),
                                error: audit_err,
                                partial_message: None,
                                context_budget: None,
                            },
                        );
                    }

                    collected_tools.push(record.clone());
                    let _ = app.emit(
                        "chat-tool-event",
                        ChatToolEvent {
                            stream_id: stream_id_bg.clone(),
                            bot_id: bot_id_bg.clone(),
                            record,
                        },
                    );

                    conversation_messages.push(ProviderMessage {
                        role: ChatRole::Assistant,
                        content: turn_output,
                    });
                    conversation_messages.push(ProviderMessage {
                        role: ChatRole::User,
                        content: format!(
                            "[Tool Result: {tool_name} ({})]\n{raw_output_text}",
                            if ok { "success" } else { "error" }
                        ),
                    });

                    if turn == MAX_TOOL_TURNS - 1 {
                        final_text = format!(
                            "Reached the per-turn tool limit ({MAX_TOOL_TURNS}). Review the tool outputs above."
                        );
                    }
                }
            }
        }

        if let Ok(mut guard) = streams_bg.lock() {
            if guard
                .get(&bot_id_bg)
                .map(|s| s.stream_id == stream_id_bg)
                .unwrap_or(false)
            {
                guard.remove(&bot_id_bg);
            }
        }

        // Purge any orphaned pending approvals belonging to this finished stream_id.
        if let Ok(mut guard) = approvals_bg.lock() {
            guard.retain(|_, entry| entry.stream_id != stream_id_bg);
        }

        async fn persist_output(
            store: Arc<Mutex<BotStore>>,
            bot_id: String,
            provider: String,
            model_id: String,
            text: String,
            tools: Vec<ToolCallRecord>,
        ) -> Result<(Option<ChatMessage>, ContextBudget), ErrorPayload> {
            with_store(store, move |store| {
                let saved = if !text.trim().is_empty() || !tools.is_empty() {
                    let msg = ChatMessage::with_tools(
                        ChatRole::Assistant,
                        text,
                        Some(provider),
                        Some(model_id),
                        tools,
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

        match loop_error {
            None => {
                match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    final_text,
                    collected_tools,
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
            Some(CoreError::Cancelled) => {
                if !persist_on_cancel.load(Ordering::SeqCst) {
                    return;
                }
                match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    last_turn_text,
                    collected_tools,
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
            Some(err) => {
                let (saved, budget) = match persist_output(
                    store_bg,
                    bot_id_bg.clone(),
                    req_cfg.provider.clone(),
                    req_cfg.model_id.clone(),
                    last_turn_text,
                    collected_tools,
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

async fn log_audit_async(
    store: Arc<Mutex<BotStore>>,
    bot_id: String,
    record: &ToolCallRecord,
    status_label: &str,
) -> Result<(), ErrorPayload> {
    let entry = AuditEntry::new(
        bot_id.clone(),
        record.tool.clone(),
        record.arguments_preview.clone(),
        record.risk_level,
        record.decision,
        status_label.to_string(),
        record.output.clone(),
    );
    with_store(store, move |s| {
        s.append_audit_entry(&bot_id, &entry)
            .map_err(ErrorPayload::from)
    })
    .await
}

async fn build_offline_daemon_status(
    store: Arc<Mutex<BotStore>>,
    data_dir: PathBuf,
) -> Result<DaemonStatusResponse, ErrorPayload> {
    let port = resolve_daemon_port(&data_dir);
    with_store(store, move |store| {
        let now = Utc::now();
        let summaries = store.list_bots().map_err(ErrorPayload::from)?;
        let pending = store.load_pending_approvals(None).unwrap_or_default();
        let mut active_bots = Vec::new();

        for summary in summaries {
            if summary.status != BotLoadStatus::Ok
                || summary.execution_target != ExecutionTarget::Remote
            {
                continue;
            }
            let Ok(details) = store.get_bot(&summary.id) else {
                continue;
            };
            let Some(cfg) = details.config else {
                continue;
            };
            let routines = cfg
                .schedule
                .routines
                .iter()
                .map(|r| {
                    let next = if cfg.schedule.enabled && r.enabled {
                        next_run_after(&r.cron, now, r.last_run_at.as_deref())
                            .ok()
                            .flatten()
                            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    } else {
                        None
                    };
                    DaemonRoutineStatus {
                        id: r.id.clone(),
                        name: r.name.clone(),
                        cron: r.cron.clone(),
                        description: describe_schedule(&r.cron),
                        enabled: r.enabled,
                        last_run_at: r.last_run_at.clone(),
                        next_run_at: next,
                    }
                })
                .collect();

            let pending_for_bot = pending.iter().filter(|p| p.bot_id == cfg.id).count();
            active_bots.push(DaemonBotStatus {
                id: cfg.id,
                name: cfg.name,
                execution_target: cfg.execution_target,
                schedule_enabled: cfg.schedule.enabled,
                catch_up_missed: cfg.schedule.catch_up_missed,
                last_run_at: cfg.schedule.last_run_at,
                routines,
                pending_approvals: pending_for_bot,
            });
        }

        Ok(DaemonStatusResponse {
            online: false,
            uptime_secs: 0,
            port,
            data_dir: data_dir.to_string_lossy().to_string(),
            active_bots,
            total_pending_approvals: pending.len(),
            last_tick_at: None,
        })
    })
    .await
}

#[tauri::command]
pub async fn get_daemon_status(
    state: State<'_, AppState>,
) -> Result<DaemonStatusResponse, ErrorPayload> {
    if let Ok(live) = fetch_daemon_status(&state.data_dir).await {
        return Ok(live);
    }
    build_offline_daemon_status(Arc::clone(&state.store), state.data_dir.clone()).await
}

#[tauri::command]
pub async fn start_daemon(
    state: State<'_, AppState>,
) -> Result<DaemonStatusResponse, ErrorPayload> {
    let _lifecycle = state.daemon_lifecycle_lock.lock().await;

    if let Ok(live) = fetch_daemon_status(&state.data_dir).await {
        return Ok(live);
    }

    let data_dir = state.data_dir.clone();
    let child_arc = Arc::clone(&state.daemon_child);
    tauri::async_runtime::spawn_blocking(move || spawn_local_daemon(&data_dir, &child_arc))
        .await
        .map_err(|e| ErrorPayload {
            code: "TASK_JOIN_ERROR".to_string(),
            message: format!("Failed to spawn local daemon: {e}"),
            details: None,
        })?
        .map_err(ErrorPayload::from)?;

    // Wait briefly for the daemon HTTP server to become reachable on 127.0.0.1, failing fast if it exits.
    for _ in 0..15 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Ok(live) = fetch_daemon_status(&state.data_dir).await {
            return Ok(live);
        }
        if let Some(exit_msg) = check_managed_daemon_exited(&state.daemon_child) {
            return Err(ErrorPayload {
                code: "DAEMON_EXITED".to_string(),
                message: format!("{exit_msg} (check if port is already in use)"),
                details: None,
            });
        }
    }

    Err(ErrorPayload {
        code: "DAEMON_START_TIMEOUT".to_string(),
        message: "Started wiskbot-daemon process, but localhost control API did not respond in time."
            .to_string(),
        details: None,
    })
}

#[tauri::command]
pub async fn stop_daemon(
    state: State<'_, AppState>,
) -> Result<DaemonStatusResponse, ErrorPayload> {
    let _lifecycle = state.daemon_lifecycle_lock.lock().await;

    let _ = request_daemon_shutdown(&state.data_dir).await;

    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if fetch_daemon_status(&state.data_dir).await.is_err() {
            break;
        }
    }

    let data_dir_kill = state.data_dir.clone();
    let child_arc = Arc::clone(&state.daemon_child);
    let _ = tauri::async_runtime::spawn_blocking(move || {
        kill_managed_daemon(&data_dir_kill, &child_arc)
    })
    .await;

    // Report true status if an external daemon instance is still running.
    if let Ok(still_live) = fetch_daemon_status(&state.data_dir).await {
        return Ok(still_live);
    }

    build_offline_daemon_status(Arc::clone(&state.store), state.data_dir.clone()).await
}

#[tauri::command]
pub async fn trigger_bot_routine(
    bot_id: String,
    routine_id: Option<String>,
    prompt: Option<String>,
    state: State<'_, AppState>,
) -> Result<TriggerRunResponse, ErrorPayload> {
    validate_bot_id(&bot_id).map_err(ErrorPayload::from)?;
    trigger_daemon_run(&state.data_dir, &bot_id, routine_id, prompt)
        .await
        .map_err(ErrorPayload::from)
}

#[tauri::command]
pub async fn list_queued_approvals(
    bot_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<QueuedApproval>, ErrorPayload> {
    if let Some(ref id) = bot_id {
        validate_bot_id(id).map_err(ErrorPayload::from)?;
    }
    if let Ok(items) = fetch_daemon_approvals(&state.data_dir, bot_id.as_deref()).await {
        return Ok(items);
    }

    with_store(Arc::clone(&state.store), move |store| {
        store
            .load_pending_approvals(bot_id.as_deref())
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn resolve_queued_approval(
    request_id: String,
    bot_id: String,
    decision: ApprovalDecision,
    state: State<'_, AppState>,
) -> Result<ResolveQueuedApprovalResponse, ErrorPayload> {
    validate_request_id(&request_id).map_err(ErrorPayload::from)?;
    validate_bot_id(&bot_id).map_err(ErrorPayload::from)?;

    // Delegate to running daemon; ONLY fall back to offline execution when the daemon is unreachable
    // (never on HTTP 4xx/5xx or read timeout while the daemon may already be executing the tool).
    match resolve_daemon_approval(&state.data_dir, &request_id, &bot_id, decision).await {
        Ok(resp) => return Ok(resp),
        Err(DaemonClientError::Remote(err)) => return Err(ErrorPayload::from(err)),
        Err(DaemonClientError::Unreachable(_)) => {}
    }

    // Atomically claim Pending -> Approved under cross-process file lock before executing locally.
    let req_id_claim = request_id.clone();
    let bot_id_claim = bot_id.clone();
    let claimed = with_store(Arc::clone(&state.store), move |store| {
        store
            .claim_pending_approval(&req_id_claim, &bot_id_claim)
            .map_err(ErrorPayload::from)
    })
    .await?;

    // Re-derive metadata directly from validated `tool_call` (never trust raw disk preview strings).
    let tool_name = claimed.tool_call.name().to_string();
    let args_preview = claimed.tool_call.arguments_preview();
    let risk_level = claimed.tool_call.risk_level();

    if decision == ApprovalDecision::Deny {
        let output = "User denied this queued headless action.".to_string();
        let record = ToolCallRecord {
            id: format!(
                "tool_{}",
                TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
            ),
            tool: tool_name.clone(),
            arguments_preview: args_preview,
            risk_level,
            decision: ApprovalOutcome::Denied,
            ok: false,
            output: output.clone(),
        };
        let _ = log_audit_async(Arc::clone(&state.store), bot_id.clone(), &record, "denied").await;

        let req_id_upd = request_id.clone();
        let out_clone = output.clone();
        let updated = with_store(Arc::clone(&state.store), move |store| {
            let msg = ChatMessage::with_tools(
                ChatRole::Assistant,
                format!("Denied queued 24/7 action `{tool_name}`."),
                None,
                None,
                vec![record],
            );
            let _ = store.append_message(&bot_id, &msg);
            store
                .update_queued_approval(&req_id_upd, QueuedApprovalStatus::Denied, Some(out_clone))
                .map_err(ErrorPayload::from)
        })
        .await?;

        return Ok(ResolveQueuedApprovalResponse {
            approval: updated,
            executed: false,
            output,
        });
    }

    let bot_id_perm = bot_id.clone();
    let fresh_perms = with_store(Arc::clone(&state.store), move |store| {
        let details = store.get_bot(&bot_id_perm).map_err(ErrorPayload::from)?;
        details
            .config
            .map(|c| c.permissions)
            .ok_or_else(|| ErrorPayload {
                code: "INVALID_CONFIG".to_string(),
                message: "Bot config.json is invalid".to_string(),
                details: None,
            })
    })
    .await?;

    if let PolicyVerdict::Deny { reason } =
        evaluate_tool_policy(&claimed.tool_call, &fresh_perms, false)
    {
        let record = ToolCallRecord {
            id: format!(
                "tool_{}",
                TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
            ),
            tool: tool_name,
            arguments_preview: args_preview,
            risk_level,
            decision: ApprovalOutcome::Blocked,
            ok: false,
            output: reason.clone(),
        };
        let _ =
            log_audit_async(Arc::clone(&state.store), bot_id.clone(), &record, "blocked").await;
        let reason_clone = reason.clone();
        let updated = with_store(Arc::clone(&state.store), move |store| {
            store
                .update_queued_approval(&request_id, QueuedApprovalStatus::Failed, Some(reason_clone))
                .map_err(ErrorPayload::from)
        })
        .await?;

        return Ok(ResolveQueuedApprovalResponse {
            approval: updated,
            executed: false,
            output: reason,
        });
    }

    let allowed_root = fresh_perms
        .allowed_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let cancel = CancellationToken::new();

    let exec_res = match &claimed.tool_call {
        wiskbot_core::ToolCall::RunCommand { command } => {
            execute_command_tool(
                command,
                allowed_root.as_deref(),
                Some(state.data_dir.as_path()),
                cancel,
            )
            .await
        }
        _ => {
            let call_clone = claimed.tool_call.clone();
            let bot_clone = bot_id.clone();
            let data_dir_clone = state.data_dir.clone();
            let root_clone = allowed_root.clone();
            with_store(Arc::clone(&state.store), move |store| {
                execute_sync_tool(
                    &call_clone,
                    root_clone.as_deref(),
                    Some(data_dir_clone.as_path()),
                    &bot_clone,
                    store,
                    &cancel,
                )
                .map_err(ErrorPayload::from)
            })
            .await
            .map_err(|ep| CoreError::Validation(ep.message))
        }
    };

    let (ok, output_text) = match exec_res {
        Ok(out) => (true, out),
        Err(err) => (false, err.to_string()),
    };

    let record = ToolCallRecord {
        id: format!(
            "tool_{}",
            TOOL_RECORD_SEQ.fetch_add(1, Ordering::Relaxed)
        ),
        tool: tool_name.clone(),
        arguments_preview: args_preview,
        risk_level,
        decision: ApprovalOutcome::ApprovedOnce,
        ok,
        output: truncate_for_history(&output_text),
    };
    let _ = log_audit_async(
        Arc::clone(&state.store),
        bot_id.clone(),
        &record,
        if ok { "success" } else { "error" },
    )
    .await;

    let next_status = if ok {
        QueuedApprovalStatus::Executed
    } else {
        QueuedApprovalStatus::Failed
    };
    let out_for_store = truncate_for_history(&output_text);
    let summary = if ok {
        format!("Executed approved 24/7 action `{tool_name}`.")
    } else {
        format!("Approved 24/7 action `{tool_name}` failed: {output_text}")
    };

    let updated = with_store(Arc::clone(&state.store), move |store| {
        let msg = ChatMessage::with_tools(ChatRole::Assistant, summary, None, None, vec![record]);
        let _ = store.append_message(&bot_id, &msg);
        store
            .update_queued_approval(&request_id, next_status, Some(out_for_store))
            .map_err(ErrorPayload::from)
    })
    .await?;

    Ok(ResolveQueuedApprovalResponse {
        approval: updated,
        executed: ok,
        output: output_text,
    })
}

#[tauri::command]
pub async fn validate_schedule_expression(expr: String) -> ScheduleValidationResult {
    match parse_schedule_expr(&expr) {
        Ok(_) => {
            let next = next_run_after(&expr, Utc::now(), None)
                .ok()
                .flatten()
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            ScheduleValidationResult {
                valid: true,
                description: describe_schedule(&expr),
                next_run_at: next,
                error: None,
            }
        }
        Err(err) => ScheduleValidationResult {
            valid: false,
            description: String::new(),
            next_run_at: None,
            error: Some(err.to_string()),
        },
    }
}
