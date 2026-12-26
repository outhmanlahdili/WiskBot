use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use wiskbot_core::{
    bot_config_sync_hash, sha256_hex, validate_bot_id, validate_request_id, BotSyncPullResponse,
    BotSyncPushRequest, CoreError, DaemonHealthResponse, ErrorPayload,
    ResolveQueuedApprovalRequest, SyncBotMeta, TriggerRunRequest,
};

use crate::auth::bearer_auth_middleware;
use crate::scheduler::build_daemon_status;
use crate::{with_store, DaemonState};

const MAX_SYNC_BODY_BYTES: usize = 4 * 1024 * 1024;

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

/// Builds the authenticated Axum control & sync router.
pub fn build_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/health", get(get_health))
        .route("/status", get(get_status))
        .route("/bots/{id}/run", post(trigger_bot_run))
        .route("/approvals", get(list_approvals))
        .route("/approvals/{request_id}", post(resolve_approval))
        .route("/bots/{id}/cancel/{routine}", post(cancel_run))
        .route("/sync/bots", get(list_sync_bots))
        .route("/sync/bots/{id}", get(pull_sync_bot).put(push_sync_bot))
        .route("/shutdown", post(post_shutdown))
        .layer(DefaultBodyLimit::max(MAX_SYNC_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            bearer_auth_middleware,
        ))
        .with_state(state)
}
