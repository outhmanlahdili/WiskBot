use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use keyring::Entry;
use reqwest::{redirect::Policy, Client, Url};
use wiskbot_core::validation::reject_symlink_or_reparse;
use wiskbot_core::{
    generate_daemon_token, read_daemon_runtime_info, read_daemon_token_file,
    remove_daemon_runtime_info_if_pid, validate_bot_id, validate_daemon_token,
    validate_request_id, write_daemon_token_file, ApprovalDecision, CoreError,
    DaemonStatusResponse, ErrorPayload, QueuedApproval, ResolveQueuedApprovalRequest,
    ResolveQueuedApprovalResponse, TriggerRunRequest, TriggerRunResponse, DAEMON_KEYRING_ACCOUNT,
    DAEMON_KEYRING_SERVICE, DAEMON_PORT_ENV, DAEMON_TOKEN_ENV, DEFAULT_DAEMON_HOST,
    DEFAULT_DAEMON_PORT,
};

static DAEMON_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

#[derive(Debug)]
pub enum DaemonClientError {
    /// Daemon could not be reached over localhost TCP (offline / not running).
    Unreachable(String),
    /// Daemon responded with an HTTP error, invalid payload, validation error, or request timeout.
    Remote(CoreError),
}

impl From<DaemonClientError> for CoreError {
    fn from(err: DaemonClientError) -> Self {
        match err {
            DaemonClientError::Unreachable(msg) => CoreError::Provider {
                provider: "wiskbot-daemon".to_string(),
                message: msg,
            },
            DaemonClientError::Remote(core) => core,
        }
    }
}

fn http_client() -> Result<&'static Client, CoreError> {
    if let Some(existing) = DAEMON_HTTP_CLIENT.get() {
        return Ok(existing);
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .redirect(Policy::none())
        .build()
        .map_err(|e| CoreError::Provider {
            provider: "wiskbot-daemon".to_string(),
            message: format!("Failed to build local daemon HTTP client: {e}"),
        })?;
    Ok(DAEMON_HTTP_CLIENT.get_or_init(|| client))
}

pub fn resolve_daemon_port(data_dir: &Path) -> u16 {
    if let Ok(env_port) = std::env::var(DAEMON_PORT_ENV) {
        if let Ok(parsed) = env_port.trim().parse::<u16>() {
            if parsed >= 1024 {
                return parsed;
            }
        }
    }
    if let Some(info) = read_daemon_runtime_info(data_dir) {
        if info.port >= 1024 {
            return info.port;
        }
    }
    DEFAULT_DAEMON_PORT
}

pub fn resolve_daemon_token(data_dir: &Path) -> Option<String> {
    if let Ok(env_val) = std::env::var(DAEMON_TOKEN_ENV) {
        if let Ok(valid) = validate_daemon_token(&env_val) {
            return Some(valid);
        }
    }

    if let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_KEYRING_ACCOUNT) {
        if let Ok(secret) = entry.get_password() {
            if let Ok(valid) = validate_daemon_token(&secret) {
                return Some(valid);
            }
        }
    }

    read_daemon_token_file(data_dir).ok().flatten()
}

pub fn ensure_daemon_token(data_dir: &Path) -> Result<String, CoreError> {
    if let Some(existing) = resolve_daemon_token(data_dir) {
        return Ok(existing);
    }

    let generated = generate_daemon_token()?;
    if let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_KEYRING_ACCOUNT) {
        if entry.set_password(&generated).is_ok() {
            return Ok(generated);
        }
    }

    write_daemon_token_file(data_dir, &generated)?;
    Ok(generated)
}

async fn resolve_endpoint_and_token(
    data_dir: &Path,
) -> Result<(u16, String), DaemonClientError> {
    let dir = data_dir.to_path_buf();
    let (port, token_opt) = tauri::async_runtime::spawn_blocking(move || {
        (resolve_daemon_port(&dir), resolve_daemon_token(&dir))
    })
    .await
    .map_err(|e| {
        DaemonClientError::Remote(CoreError::Validation(format!(
            "Failed to read daemon credentials: {e}"
        )))
    })?;

    let token = token_opt.ok_or_else(|| {
        DaemonClientError::Unreachable("Daemon auth token not initialized".to_string())
    })?;
    Ok((port, token))
}

/// Safely constructs a localhost daemon URL via `Url::path_segments_mut` & `query_pairs_mut`,
/// preventing dot-segment path traversal or query/fragment injection.
fn build_daemon_url(
    port: u16,
    segments: &[&str],
    query: &[(&str, &str)],
) -> Result<Url, CoreError> {
    let mut url = Url::parse(&format!("http://{DEFAULT_DAEMON_HOST}:{port}")).map_err(|_| {
        CoreError::Validation("Invalid localhost daemon URL".to_string())
    })?;
    {
        let mut path_segs = url
            .path_segments_mut()
            .map_err(|()| CoreError::Validation("Invalid daemon URL path".to_string()))?;
        path_segs.clear();
        for seg in segments {
            path_segs.push(seg);
        }
    }
    if !query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in query {
            pairs.append_pair(k, v);
        }
    }
    Ok(url)
}

fn daemon_err(message: impl Into<String>) -> CoreError {
    CoreError::Provider {
        provider: "wiskbot-daemon".to_string(),
        message: message.into(),
    }
}

fn classify_send_error(err: reqwest::Error) -> DaemonClientError {
    if err.is_connect() {
        DaemonClientError::Unreachable(format!("Daemon unreachable: {}", err.without_url()))
    } else if err.is_timeout() {
        DaemonClientError::Remote(daemon_err(
            "Timed out waiting for wiskbot-daemon response (action may still be running)",
        ))
    } else {
        DaemonClientError::Unreachable(format!("Daemon connection error: {}", err.without_url()))
    }
}

async fn decode_response<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, DaemonClientError> {
    let status = resp.status();
    if status.is_success() {
        return resp
            .json::<T>()
            .await
            .map_err(|e| DaemonClientError::Remote(daemon_err(format!("Invalid daemon JSON: {e}"))));
    }

    let body = resp.text().await.unwrap_or_default();
    if let Ok(ep) = serde_json::from_str::<ErrorPayload>(&body) {
        return Err(DaemonClientError::Remote(daemon_err(ep.message)));
    }
    Err(DaemonClientError::Remote(daemon_err(format!(
        "Daemon returned HTTP {}",
        status.as_u16()
    ))))
}

pub async fn fetch_daemon_status(data_dir: &Path) -> Result<DaemonStatusResponse, DaemonClientError> {
    let (port, token) = resolve_endpoint_and_token(data_dir).await?;
    let url = build_daemon_url(port, &["status"], &[]).map_err(DaemonClientError::Remote)?;
    let resp = http_client()
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(classify_send_error)?;

    decode_response(resp).await
}

pub async fn fetch_daemon_approvals(
    data_dir: &Path,
    bot_id: Option<&str>,
) -> Result<Vec<QueuedApproval>, DaemonClientError> {
    if let Some(id) = bot_id {
        validate_bot_id(id).map_err(DaemonClientError::Remote)?;
    }
    let (port, token) = resolve_endpoint_and_token(data_dir).await?;
    let query: Vec<(&str, &str)> = bot_id.map(|id| vec![("bot_id", id)]).unwrap_or_default();
    let url = build_daemon_url(port, &["approvals"], &query).map_err(DaemonClientError::Remote)?;

    let resp = http_client()
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(classify_send_error)?;

    decode_response(resp).await
}

pub async fn trigger_daemon_run(
    data_dir: &Path,
    bot_id: &str,
    routine_id: Option<String>,
    prompt: Option<String>,
) -> Result<TriggerRunResponse, CoreError> {
    validate_bot_id(bot_id)?;
    let (port, token) = resolve_endpoint_and_token(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(port, &["bots", bot_id, "run"], &[])?;

    let resp = http_client()?
        .post(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(120))
        .json(&TriggerRunRequest { routine_id, prompt })
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;

    decode_response(resp).await.map_err(CoreError::from)
}

pub async fn resolve_daemon_approval(
    data_dir: &Path,
    request_id: &str,
    bot_id: &str,
    decision: ApprovalDecision,
) -> Result<ResolveQueuedApprovalResponse, DaemonClientError> {
    validate_request_id(request_id).map_err(DaemonClientError::Remote)?;
    validate_bot_id(bot_id).map_err(DaemonClientError::Remote)?;

    let (port, token) = resolve_endpoint_and_token(data_dir).await?;
    let url = build_daemon_url(port, &["approvals", request_id], &[])
        .map_err(DaemonClientError::Remote)?;

    let resp = http_client()
        .map_err(DaemonClientError::Remote)?
        .post(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(60))
        .json(&ResolveQueuedApprovalRequest {
            bot_id: bot_id.to_string(),
            decision,
        })
        .send()
        .await
        .map_err(classify_send_error)?;

    decode_response(resp).await
}

pub async fn cancel_daemon_run(
    data_dir: &Path,
    bot_id: &str,
    routine_id: &str,
) -> Result<(), CoreError> {
    validate_bot_id(bot_id)?;
    let (port, token) = resolve_endpoint_and_token(data_dir).await?;
    let url = build_daemon_url(port, &["bots", bot_id, "cancel", routine_id], &[])?;
    let resp = http_client()?
        .post(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(classify_send_error)?;
    decode_response::<bool>(resp).await?;
    Ok(())
}

pub async fn request_daemon_shutdown(data_dir: &Path) -> Result<(), CoreError> {
    let Ok((port, token)) = resolve_endpoint_and_token(data_dir).await else {
        return Ok(());
    };
    let url = build_daemon_url(port, &["shutdown"], &[])?;
    let _ = http_client()?
        .post(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(2))
        .send()
        .await;
    Ok(())
}

fn daemon_binary_name() -> &'static str {
    if cfg!(windows) {
        "wiskbot-daemon.exe"
    } else {
        "wiskbot-daemon"
    }
}

fn verified_regular_binary(path: &Path) -> Option<PathBuf> {
    if reject_symlink_or_reparse(path).is_err() {
        return None;
    }
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    std::fs::canonicalize(path).ok()
}

/// Resolves the `wiskbot-daemon` executable safely.
/// In release builds, ONLY the canonicalized sibling binary next to `current_exe()` is accepted
/// (blocking CWD and `PATH` binary hijacking). Debug builds additionally check `target/{debug,release}`.
fn find_daemon_binary() -> Result<PathBuf, CoreError> {
    let bin = daemon_binary_name();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(sibling) = verified_regular_binary(&dir.join(bin)) {
                return Ok(sibling);
            }

            #[cfg(debug_assertions)]
            if let Some(target_dir) = dir.parent() {
                for profile in ["debug", "release"] {
                    if let Some(candidate) =
                        verified_regular_binary(&target_dir.join(profile).join(bin))
                    {
                        return Ok(candidate);
                    }
                }
            }
        }
    }

    #[cfg(debug_assertions)]
    if let Ok(cwd) = std::env::current_dir() {
        for rel in [
            PathBuf::from("target").join("release").join(bin),
            PathBuf::from("target").join("debug").join(bin),
            PathBuf::from("..").join("target").join("release").join(bin),
            PathBuf::from("..").join("target").join("debug").join(bin),
        ] {
            if let Some(candidate) = verified_regular_binary(&cwd.join(rel)) {
                return Ok(candidate);
            }
        }
    }

    Err(CoreError::Validation(format!(
        "Could not locate '{bin}' next to the WiskBot desktop binary. Build it with `cargo build --release -p wiskbot-daemon`."
    )))
}

pub fn spawn_local_daemon(
    data_dir: &Path,
    managed_child: &Arc<Mutex<Option<Child>>>,
) -> Result<(), CoreError> {
    // Reap any previously exited child before spawning a new one.
    if let Ok(mut guard) = managed_child.lock() {
        if let Some(mut existing) = guard.take() {
            match existing.try_wait() {
                Ok(Some(_)) => {} // already exited and reaped
                Ok(None) => {
                    // Still running; keep tracking it.
                    *guard = Some(existing);
                    return Ok(());
                }
                Err(_) => {}
            }
        }
    }

    let _ = ensure_daemon_token(data_dir)?;
    let port = resolve_daemon_port(data_dir);
    let bin_path = find_daemon_binary()?;

    let mut cmd = Command::new(&bin_path);
    cmd.arg("--data-dir")
        .arg(data_dir)
        .arg("--port")
        .arg(port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child = cmd.spawn().map_err(|source| CoreError::Io {
        path: bin_path.to_string_lossy().to_string(),
        source,
    })?;

    if let Ok(mut guard) = managed_child.lock() {
        *guard = Some(child);
    }

    Ok(())
}

/// Returns `Some(exit_status_msg)` if the managed daemon child has already exited unexpectedly.
pub fn check_managed_daemon_exited(
    managed_child: &Arc<Mutex<Option<Child>>>,
) -> Option<String> {
    let mut guard = managed_child.lock().ok()?;
    let child = guard.as_mut()?;
    match child.try_wait() {
        Ok(Some(status)) => {
            guard.take();
            Some(format!("wiskbot-daemon exited immediately with status {status}"))
        }
        _ => None,
    }
}

pub fn kill_managed_daemon(data_dir: &Path, managed_child: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = managed_child.lock() {
        if let Some(mut child) = guard.take() {
            let pid = child.id();
            let _ = child.kill();
            let _ = child.wait();
            remove_daemon_runtime_info_if_pid(data_dir, pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_daemon_url_encodes_segments_and_prevents_traversal() {
        let u = build_daemon_url(47831, &["bots", "wisk", "run"], &[]).expect("url");
        assert_eq!(u.as_str(), "http://127.0.0.1:47831/bots/wisk/run");

        let q = build_daemon_url(47831, &["approvals"], &[("bot_id", "wisk")]).expect("query");
        assert_eq!(q.as_str(), "http://127.0.0.1:47831/approvals?bot_id=wisk");

        // validate_request_id blocks path traversal before build_daemon_url is ever reached.
        assert!(validate_request_id("../shutdown").is_err());
        assert!(validate_bot_id("../shutdown").is_err());
    }
}
