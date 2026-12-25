use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use wiskbot_core::{
    validate_bot_id, validate_request_id, CoreError, DaemonHealthResponse, ErrorPayload,
    ResolveQueuedApprovalRequest, TriggerRunRequest,
};

use crate::auth::bearer_auth_middleware;
use crate::scheduler::build_daemon_status;
use crate::{with_store, DaemonState};

#[derive(Debug, Deserialize)]
pub struct ApprovalsQuery {
    pub bot_id: Option<String>,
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

async fn post_shutdown(State(state): State<Arc<DaemonState>>) -> impl IntoResponse {
    state.shutdown.cancel();
    (StatusCode::OK, Json(json!({ "status": "shutting_down" })))
}

/// Builds the authenticated localhost-only Axum control router.
pub fn build_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/health", get(get_health))
        .route("/status", get(get_status))
        .route("/bots/{id}/run", post(trigger_bot_run))
        .route("/approvals", get(list_approvals))
        .route("/approvals/{request_id}", post(resolve_approval))
        .route("/bots/{id}/cancel/{routine}", post(cancel_run))
        .route("/shutdown", post(post_shutdown))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            bearer_auth_middleware,
        ))
        .with_state(state)
}
