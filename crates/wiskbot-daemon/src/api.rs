use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiskbot_core::{
    bot_config_sync_hash, evaluate_tool_policy, sha256_hex, validate_bot_id, validate_request_id,
    ApprovalDecision, ApprovalOutcome, AuditEntry, BotConfig, BotSyncPullResponse,
    BotSyncPushRequest, CoreError, DaemonHealthResponse, ErrorPayload, ExecutionTarget,
    PolicyVerdict, ResolveQueuedApprovalRequest, SyncBotMeta, ToolCall, ToolRiskLevel,
    TriggerRunRequest,
};

use crate::auth::bearer_auth_middleware;
use crate::scheduler::build_daemon_status;
use crate::{with_store, DaemonState};

const MAX_SYNC_BODY_BYTES: usize = 4 * 1024 * 1024;
const SANDBOX_CONTROL_ACTIONS: &[&str] = &["status", "start", "stop", "restart", "files"];

#[derive(Debug, Deserialize)]
struct SandboxControlRequest {
    action: String,
}

#[derive(Debug, Deserialize)]
struct SandboxExecuteRequest {
    call: ToolCall,
    #[serde(default)]
    decision: Option<ApprovalDecision>,
}

#[derive(Debug, Serialize)]
struct SandboxOutputResponse {
    output: String,
}

struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn forbidden_error(code: &str, message: impl Into<String>) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(ErrorPayload {
            code: code.to_string(),
            message: message.into(),
            details: None,
        }),
    )
        .into_response()
}

async fn load_remote_sandbox_bot(
    state: &Arc<DaemonState>,
    bot_id: &str,
) -> Result<BotConfig, Response> {
    let id = bot_id.to_string();
    let cfg = with_store(Arc::clone(&state.store), move |store| {
        store.get_bot(&id)?.config.ok_or_else(|| {
            CoreError::Validation("Bot config.json is missing or invalid".to_string())
        })
    })
    .await
    .map_err(core_error_response)?;

    if cfg.execution_target != ExecutionTarget::Remote {
        return Err(forbidden_error(
            "SANDBOX_TARGET_MISMATCH",
            "Sandbox daemon endpoint is only available for remote bots.",
        ));
    }
    if !cfg.permissions.sandbox {
        return Err(forbidden_error(
            "SANDBOX_DISABLED",
            "Docker computer is disabled for this bot.",
        ));
    }
    Ok(cfg)
}

async fn append_sandbox_audit(
    state: &Arc<DaemonState>,
    bot_id: &str,
    entry: AuditEntry,
) -> Result<(), CoreError> {
    let id = bot_id.to_string();
    with_store(Arc::clone(&state.store), move |store| {
        store.append_audit_entry(&id, &entry)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct ApprovalsQuery {
    pub bot_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SyncPullQuery {
    pub after_message_id: Option<String>,
    pub after_audit_id: Option<String>,
}

fn core_error_response(err: CoreError) -> Response {
    let status = match &err {
        CoreError::BotNotFound(_) => StatusCode::NOT_FOUND,
        CoreError::InvalidBotId { .. }
        | CoreError::Validation(_)
        | CoreError::InvalidJson { .. } => StatusCode::BAD_REQUEST,
        CoreError::BotAlreadyExists(_) => StatusCode::CONFLICT,
        CoreError::Cancelled => StatusCode::REQUEST_TIMEOUT,
        CoreError::Provider { .. } => StatusCode::BAD_GATEWAY,
        CoreError::Io { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(ErrorPayload::from(err))).into_response()
}

async fn get_health(State(state): State<Arc<DaemonState>>) -> impl IntoResponse {
    let resp = DaemonHealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_secs: state.started_at.elapsed().as_secs(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        pid: std::process::id(),
        port: state.port,
    };
    (StatusCode::OK, Json(resp))
}

async fn get_status(State(state): State<Arc<DaemonState>>) -> Response {
    match build_daemon_status(&state).await {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn trigger_bot_run(
    State(state): State<Arc<DaemonState>>,
    Path(bot_id): Path<String>,
    body: Option<Json<TriggerRunRequest>>,
) -> Response {
    if let Err(err) = validate_bot_id(&bot_id) {
        return core_error_response(err);
    }

    let req = body.map(|Json(v)| v).unwrap_or_default();
    let res = state
        .scheduler
        .manual(&bot_id, req.routine_id, req.prompt)
        .await;

    match res {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn list_approvals(
    State(state): State<Arc<DaemonState>>,
    Query(query): Query<ApprovalsQuery>,
) -> Response {
    let bot_filter = query.bot_id;
    let res = with_store(Arc::clone(&state.store), move |guard| {
        guard.load_pending_approvals(bot_filter.as_deref())
    })
    .await;

    match res {
        Ok(items) => (StatusCode::OK, Json(items)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn resolve_approval(
    State(state): State<Arc<DaemonState>>,
    Path(request_id): Path<String>,
    Json(req): Json<ResolveQueuedApprovalRequest>,
) -> Response {
    if let Err(err) = validate_request_id(&request_id) {
        return core_error_response(err);
    }
    if let Err(err) = validate_bot_id(&req.bot_id) {
        return core_error_response(err);
    }

    let res = state
        .scheduler
        .resolve(&req.bot_id, &request_id, req.decision)
        .await;

    match res {
        Ok(resp) => (StatusCode::OK, Json(resp)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn cancel_run(
    State(state): State<Arc<DaemonState>>,
    Path((bot, routine)): Path<(String, String)>,
) -> Response {
    match state.scheduler.cancel(&bot, &routine) {
        Ok(()) => Json(true).into_response(),
        Err(e) => core_error_response(e),
    }
}

async fn post_shutdown(State(state): State<Arc<DaemonState>>) -> Response {
    if !state.allow_shutdown {
        return (
            StatusCode::FORBIDDEN,
            Json(ErrorPayload {
                code: "REMOTE_SHUTDOWN_DISABLED".to_string(),
                message: "Remote shutdown is disabled when bound to a non-loopback address (pass --allow-remote-shutdown to enable).".to_string(),
                details: None,
            }),
        )
            .into_response();
    }
    state.shutdown.cancel();
    (StatusCode::OK, Json(json!({ "status": "shutting_down" }))).into_response()
}

async fn list_sync_bots(State(state): State<Arc<DaemonState>>) -> Response {
    let res = with_store(Arc::clone(&state.store), |store| {
        let summaries = store.list_bots()?;
        let pending = store.load_pending_approvals(None)?;
        let mut out = Vec::new();
        for summary in summaries {
            let Ok(details) = store.get_bot(&summary.id) else {
                continue;
            };
            let Some(cfg) = details.config else {
                continue;
            };
            let pending_count = pending.iter().filter(|p| p.bot_id == summary.id).count();
            out.push(SyncBotMeta {
                id: cfg.id.clone(),
                name: cfg.name.clone(),
                execution_target: cfg.execution_target,
                config_sha256: bot_config_sync_hash(&cfg),
                skill_sha256: sha256_hex(&details.skill_md),
                memory_sha256: sha256_hex(&details.memory_md),
                last_run_at: cfg.schedule.last_run_at.clone(),
                pending_approvals: pending_count,
            });
        }
        Ok(out)
    })
    .await;

    match res {
        Ok(items) => (StatusCode::OK, Json(items)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn pull_sync_bot(
    State(state): State<Arc<DaemonState>>,
    Path(bot_id): Path<String>,
    Query(query): Query<SyncPullQuery>,
) -> Response {
    if let Err(err) = validate_bot_id(&bot_id) {
        return core_error_response(err);
    }

    let res = with_store(Arc::clone(&state.store), move |store| {
        let details = store.get_bot(&bot_id)?;
        let cfg = details.config.ok_or_else(|| {
            CoreError::Validation("Remote bot config.json is missing or invalid".to_string())
        })?;
        let routine_state = store.routine_state(&cfg).ok();
        let (messages, messages_cursor_found) =
            store.load_messages_after(&bot_id, query.after_message_id.as_deref())?;
        let (audit_entries, audit_cursor_found) =
            store.load_audit_entries_after(&bot_id, query.after_audit_id.as_deref())?;
        let pending_approvals = store.load_pending_approvals(Some(&bot_id))?;

        Ok(BotSyncPullResponse {
            bot_id,
            config: cfg,
            skill_md: details.skill_md,
            memory_md: details.memory_md,
            routine_state,
            messages,
            messages_cursor_found,
            audit_entries,
            audit_cursor_found,
            pending_approvals,
        })
    })
    .await;

    match res {
        Ok(payload) => (StatusCode::OK, Json(payload)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn push_sync_bot(
    State(state): State<Arc<DaemonState>>,
    Path(bot_id): Path<String>,
    Json(req): Json<BotSyncPushRequest>,
) -> Response {
    if let Err(err) = validate_bot_id(&bot_id) {
        return core_error_response(err);
    }

    let res = with_store(Arc::clone(&state.store), move |store| {
        store.apply_remote_sync_push(&bot_id, &req)
    })
    .await;

    match res {
        Ok(payload) => (StatusCode::OK, Json(payload)).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn sandbox_control(
    State(state): State<Arc<DaemonState>>,
    Path(bot_id): Path<String>,
    Json(req): Json<SandboxControlRequest>,
) -> Response {
    if let Err(err) = validate_bot_id(&bot_id) {
        return core_error_response(err);
    }
    if !SANDBOX_CONTROL_ACTIONS.contains(&req.action.as_str()) {
        return core_error_response(CoreError::Validation(format!(
            "Unsupported sandbox action '{}'",
            req.action
        )));
    }
    if let Err(resp) = load_remote_sandbox_bot(&state, &bot_id).await {
        return resp;
    }

    let result = wiskbot_core::sandbox::control(&state.data_dir, &bot_id, &req.action).await;
    if matches!(req.action.as_str(), "start" | "stop" | "restart") {
        let entry = AuditEntry::new(
            bot_id.clone(),
            "sandbox_control".into(),
            req.action,
            ToolRiskLevel::Medium,
            ApprovalOutcome::ApprovedOnce,
            if result.is_ok() { "ok" } else { "error" }.into(),
            result.as_ref().map_or_else(|e| e.to_string(), Clone::clone),
        );
        if let Err(err) = append_sandbox_audit(&state, &bot_id, entry).await {
            return core_error_response(err);
        }
    }
    match result {
        Ok(output) => Json(SandboxOutputResponse { output }).into_response(),
        Err(err) => core_error_response(err),
    }
}

async fn sandbox_execute(
    State(state): State<Arc<DaemonState>>,
    Path(bot_id): Path<String>,
    Json(req): Json<SandboxExecuteRequest>,
) -> Response {
    if let Err(err) = validate_bot_id(&bot_id) {
        return core_error_response(err);
    }
    let cfg = match load_remote_sandbox_bot(&state, &bot_id).await {
        Ok(cfg) => cfg,
        Err(resp) => return resp,
    };

    if !wiskbot_core::sandbox::handles(&req.call) {
        return forbidden_error("UNSUPPORTED_TOOL", "Not a computer tool.");
    }
    if let Err(err) = req.call.validate() {
        return core_error_response(err);
    }
    let verdict = evaluate_tool_policy(&req.call, &cfg.permissions, false);
    let outcome = match (verdict, req.decision) {
        (PolicyVerdict::Deny { .. }, _) => ApprovalOutcome::Blocked,
        (_, Some(ApprovalDecision::ApproveOnce)) => ApprovalOutcome::ApprovedOnce,
        (PolicyVerdict::AutoAllow, None) if req.call.is_read_only() => ApprovalOutcome::AutoAllowed,
        (
            PolicyVerdict::AutoAllow
            | PolicyVerdict::RequireApproval {
                allow_session_option: true,
            },
            Some(ApprovalDecision::AllowSession),
        ) if req.call.is_read_only() => ApprovalOutcome::AllowedSession,
        _ => ApprovalOutcome::Blocked,
    };
    let blocked = outcome == ApprovalOutcome::Blocked;
    let result = if blocked {
        Err(CoreError::Validation(
            "Computer permission or approval missing.".into(),
        ))
    } else {
        let cancel = state.shutdown.child_token();
        let _guard = CancelOnDrop(cancel.clone());
        // Keep the cancellation handler alive even if the HTTP client disconnects.
        let dir = state.data_dir.clone();
        let id = bot_id.clone();
        let call = req.call.clone();
        tokio::spawn(async move { wiskbot_core::sandbox::execute(&dir, &id, &call, cancel).await })
            .await
            .unwrap_or_else(|e| Err(CoreError::Validation(e.to_string())))
    };
    let entry = AuditEntry::new(
        bot_id.clone(),
        req.call.name().into(),
        req.call.arguments_preview(),
        req.call.risk_level(),
        outcome,
        if blocked {
            "blocked"
        } else if result.is_ok() {
            "ok"
        } else {
            "error"
        }
        .into(),
        result.as_ref().map_or_else(|e| e.to_string(), Clone::clone),
    );
    if let Err(err) = append_sandbox_audit(&state, &bot_id, entry).await {
        return core_error_response(err);
    }
    match result {
        Ok(output) => Json(SandboxOutputResponse { output }).into_response(),
        Err(err) if blocked => forbidden_error("APPROVAL_REQUIRED", err.to_string()),
        Err(err) => core_error_response(err),
    }
}

/// Builds the authenticated Axum control & sync router.
pub fn build_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/health", get(get_health))
        .route("/status", get(get_status))
        .route("/bots/{id}/run", post(trigger_bot_run))
        .route("/approvals", get(list_approvals))
        .route("/approvals/{request_id}", post(resolve_approval))
        .route("/bots/{id}/cancel/{routine}", post(cancel_run))
        .route("/bots/{id}/sandbox/control", post(sandbox_control))
        .route("/bots/{id}/sandbox/execute", post(sandbox_execute))
        .route("/sync/bots", get(list_sync_bots))
        .route("/sync/sandbox-bots/{id}", axum::routing::put(push_sync_bot))
        .route("/sync/bots/{id}", get(pull_sync_bot).put(push_sync_bot))
        .route("/shutdown", post(post_shutdown))
        .layer(DefaultBodyLimit::max(MAX_SYNC_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            bearer_auth_middleware,
        ))
        .with_state(state)
}
