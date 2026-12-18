use std::path::Path;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{header::AUTHORIZATION, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use keyring::Entry;
use wiskbot_core::{
    env_api_key_for_provider, generate_daemon_token, read_daemon_token_file,
    validate_bearer_header, validate_daemon_token, write_daemon_token_file, CoreError,
    ErrorPayload, DAEMON_KEYRING_ACCOUNT, DAEMON_KEYRING_SERVICE, DAEMON_TOKEN_ENV,
};

use crate::DaemonState;

fn read_keyring_daemon_token() -> Option<String> {
    let entry = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_KEYRING_ACCOUNT).ok()?;
    match entry.get_password() {
        Ok(val) => validate_daemon_token(&val).ok(),
        Err(_) => None,
    }
}

fn store_keyring_daemon_token(token: &str) -> bool {
    let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_KEYRING_ACCOUNT) else {
        return false;
    };
    entry.set_password(token).is_ok()
}

/// Loads an existing daemon bearer token (env -> OS keyring -> local `daemon_token` file),
/// or generates and persists a new 256-bit token if none exists yet.
pub fn load_or_create_daemon_token(data_dir: &Path) -> Result<(String, &'static str), CoreError> {
    if let Ok(env_val) = std::env::var(DAEMON_TOKEN_ENV) {
        if !env_val.trim().is_empty() {
            let validated = validate_daemon_token(&env_val)?;
            return Ok((validated, "env"));
        }
    }

    if let Some(keyring_token) = read_keyring_daemon_token() {
        return Ok((keyring_token, "keyring"));
    }

    if let Some(file_token) = read_daemon_token_file(data_dir)? {
        return Ok((file_token, "file"));
    }

    let generated = generate_daemon_token()?;
    if store_keyring_daemon_token(&generated) {
        return Ok((generated, "keyring"));
    }

    // Headless Linux / VPS fallback without an active OS keyring daemon:
    // store with strict 0600 permissions inside the workspace data_dir.
    write_daemon_token_file(data_dir, &generated)?;
    Ok((generated, "file"))
}

/// Resolves a model provider API key headlessly: OS keyring first, then environment variables.
/// Missing keyring backends on headless Linux VPS hosts fall through cleanly to env vars.
pub fn resolve_provider_secret_headless(provider: &str) -> (Option<String>, &'static str) {
    let account = format!("provider:{provider}");
    if let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, &account) {
        if let Ok(val) = entry.get_password() {
            let trimmed = val.trim().to_string();
            if !trimmed.is_empty() {
                return (Some(trimmed), "keyring");
            }
        }
    }

    if let Some(env_key) = env_api_key_for_provider(provider) {
        return (Some(env_key), "env");
    }

    (None, "none")
}

/// Axum middleware enforcing `Authorization: Bearer <token>` on every daemon endpoint.
pub async fn bearer_auth_middleware(
    State(state): State<Arc<DaemonState>>,
    request: Request,
    next: Next,
) -> Response {
    let auth_header = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    if !validate_bearer_header(auth_header, &state.auth_token) {
        let payload = ErrorPayload {
            code: "UNAUTHORIZED".to_string(),
            message: "Missing or invalid daemon bearer token".to_string(),
            details: None,
        };
        return (StatusCode::UNAUTHORIZED, Json(payload)).into_response();
    }

    next.run(request).await
}
