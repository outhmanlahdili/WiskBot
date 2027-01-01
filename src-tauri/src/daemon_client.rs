use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use keyring::Entry;
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use wiskbot_core::sandbox::{
    validate_sandbox_rel_path, SandboxDirListing, SandboxFileContent, SandboxRemovalReport,
    MAX_SANDBOX_READ_BYTES,
};
use wiskbot_core::validation::reject_symlink_or_reparse;
use wiskbot_core::{
    bot_config_sync_hash, generate_daemon_token, read_daemon_connection_config,
    read_daemon_runtime_info, read_daemon_token_file, remove_daemon_runtime_info_if_pid,
    sha256_hex, validate_bot_id, validate_daemon_token, validate_remote_daemon_url,
    validate_request_id, write_daemon_token_file, ApprovalDecision, BotConfig,
    BotSyncPullResponse, BotSyncPushRequest, BotSyncPushResponse, CoreError, DaemonConnectionMode,
    DaemonHealthResponse, DaemonStatusResponse, ErrorPayload, QueuedApproval,
    ResolveQueuedApprovalRequest, ResolveQueuedApprovalResponse, SyncBotMeta, ToolCall,
    TriggerRunRequest, TriggerRunResponse, DAEMON_KEYRING_ACCOUNT, DAEMON_KEYRING_SERVICE,
    DAEMON_PORT_ENV, DAEMON_REMOTE_KEYRING_ACCOUNT, DAEMON_REMOTE_TOKEN_ENV, DAEMON_TOKEN_ENV,
    DEFAULT_DAEMON_HOST, DEFAULT_DAEMON_PORT,
};

static LOCAL_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static REMOTE_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct DaemonEndpoint {
    pub base_url: String,
    pub token: String,
    pub is_remote: bool,
}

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

fn http_client(is_remote: bool) -> Result<&'static Client, CoreError> {
    let slot = if is_remote {
        &REMOTE_HTTP_CLIENT
    } else {
        &LOCAL_HTTP_CLIENT
    };
    if let Some(existing) = slot.get() {
        return Ok(existing);
    }
    let connect_secs = if is_remote { 6 } else { 2 };
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(connect_secs))
        .redirect(Policy::none())
        .build()
        .map_err(|e| CoreError::Provider {
            provider: "wiskbot-daemon".to_string(),
            message: format!("Failed to build daemon HTTP client: {e}"),
        })?;
    Ok(slot.get_or_init(|| client))
}

pub fn resolve_remote_daemon_token() -> Option<String> {
    if let Ok(env_val) = std::env::var(DAEMON_REMOTE_TOKEN_ENV) {
        if let Ok(valid) = validate_daemon_token(&env_val) {
            return Some(valid);
        }
    }
    if let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_REMOTE_KEYRING_ACCOUNT) {
        if let Ok(secret) = entry.get_password() {
            if let Ok(valid) = validate_daemon_token(&secret) {
                return Some(valid);
            }
        }
    }
    None
}

pub fn save_remote_daemon_token(raw_token: &str) -> Result<(), CoreError> {
    let validated = validate_daemon_token(raw_token)?;
    let entry = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_REMOTE_KEYRING_ACCOUNT).map_err(|e| {
        CoreError::Validation(format!("OS keyring unavailable for remote daemon token: {e}"))
    })?;
    entry.set_password(&validated).map_err(|e| {
        CoreError::Validation(format!("Failed to save remote daemon token to OS keyring: {e}"))
    })
}

pub fn delete_remote_daemon_token() -> Result<(), CoreError> {
    let entry = Entry::new(DAEMON_KEYRING_SERVICE, DAEMON_REMOTE_KEYRING_ACCOUNT).map_err(|e| {
        CoreError::Validation(format!("OS keyring unavailable for remote daemon token: {e}"))
    })?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(CoreError::Validation(format!(
            "Failed to delete remote daemon token from OS keyring: {e}"
        ))),
    }
}

pub fn has_remote_daemon_token() -> bool {
    resolve_remote_daemon_token().is_some()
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

pub async fn resolve_daemon_endpoint(
    data_dir: &Path,
) -> Result<DaemonEndpoint, DaemonClientError> {
    let dir = data_dir.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = read_daemon_connection_config(&dir);
        if conn.mode == DaemonConnectionMode::Remote {
            let raw_url = conn.remote_url.ok_or_else(|| {
                DaemonClientError::Unreachable("Remote daemon URL not configured".to_string())
            })?;
            let base_url =
                validate_remote_daemon_url(&raw_url).map_err(DaemonClientError::Remote)?;
            let token = resolve_remote_daemon_token().ok_or_else(|| {
                DaemonClientError::Unreachable("Remote daemon bearer token not set".to_string())
            })?;
            return Ok(DaemonEndpoint {
                base_url,
                token,
                is_remote: true,
            });
        }

        let port = resolve_daemon_port(&dir);
        let token = resolve_daemon_token(&dir).ok_or_else(|| {
            DaemonClientError::Unreachable("Daemon auth token not initialized".to_string())
        })?;
        Ok(DaemonEndpoint {
            base_url: format!("http://{DEFAULT_DAEMON_HOST}:{port}"),
            token,
            is_remote: false,
        })
    })
    .await
    .map_err(|e| {
        DaemonClientError::Remote(CoreError::Validation(format!(
            "Failed to read daemon credentials: {e}"
        )))
    })?
}

/// Safely constructs a daemon URL by appending path segments onto `base_url`'s existing path
/// (preserving reverse-proxy subpaths like `https://vps.example.com/wiskbot`) and encoding queries.
fn build_daemon_url(
    base_url: &str,
    segments: &[&str],
    query: &[(&str, &str)],
) -> Result<Url, CoreError> {
    let mut url = Url::parse(base_url.trim().trim_end_matches('/'))
        .map_err(|_| CoreError::Validation("Invalid daemon URL".to_string()))?;
    {
        let mut path_segs = url
            .path_segments_mut()
            .map_err(|()| CoreError::Validation("Invalid daemon URL path".to_string()))?;
        path_segs.pop_if_empty();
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
    let ep = resolve_daemon_endpoint(data_dir).await?;
    let url = build_daemon_url(&ep.base_url, &["status"], &[]).map_err(DaemonClientError::Remote)?;
    let timeout = if ep.is_remote { 8 } else { 3 };
    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(timeout))
        .send()
        .await
        .map_err(classify_send_error)?;

    decode_response(resp).await
}

pub async fn test_remote_daemon_health(
    remote_url: &str,
    token: &str,
) -> Result<DaemonHealthResponse, CoreError> {
    let base_url = validate_remote_daemon_url(remote_url)?;
    let validated_token = validate_daemon_token(token)?;
    let url = build_daemon_url(&base_url, &["health"], &[])?;
    let resp = http_client(true)?
        .get(url)
        .bearer_auth(validated_token)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;
    decode_response(resp).await.map_err(CoreError::from)
}

pub async fn fetch_sync_bots(data_dir: &Path) -> Result<Vec<SyncBotMeta>, DaemonClientError> {
    let ep = resolve_daemon_endpoint(data_dir).await?;
    let url =
        build_daemon_url(&ep.base_url, &["sync", "bots"], &[]).map_err(DaemonClientError::Remote)?;
    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(classify_send_error)?;
    decode_response(resp).await
}

#[allow(dead_code)]
pub const SYNC_BOT_FILES: &[&str] = &["config.json", "SKILL.md", "MEMORY.md"];

pub fn validate_sync_bot_file(file: &str) -> Result<&'static str, CoreError> {
    match file {
        "config.json" => Ok("config.json"),
        "SKILL.md" => Ok("SKILL.md"),
        "MEMORY.md" => Ok("MEMORY.md"),
        _ => Err(CoreError::Validation(format!(
            "Unsupported sync file '{file}'. Expected one of: config.json, SKILL.md, MEMORY.md."
        ))),
    }
}

#[derive(Debug, Clone)]
pub enum RemoteBotFileContent {
    Config(Box<BotConfig>),
    SkillMd(String),
    MemoryMd(String),
}

impl RemoteBotFileContent {
    pub fn file_name(&self) -> &'static str {
        match self {
            Self::Config(_) => "config.json",
            Self::SkillMd(_) => "SKILL.md",
            Self::MemoryMd(_) => "MEMORY.md",
        }
    }

    pub fn sync_sha256(&self) -> String {
        match self {
            Self::Config(cfg) => bot_config_sync_hash(cfg),
            Self::SkillMd(text) | Self::MemoryMd(text) => sha256_hex(text),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RemoteBotFile {
    pub bot_id: String,
    pub file: String,
    pub content: RemoteBotFileContent,
    pub sha256: String,
}

async fn pull_remote_bot_sync_inner(
    data_dir: &Path,
    bot_id: &str,
    after_message_id: Option<&str>,
    after_audit_id: Option<&str>,
    include_logs: bool,
) -> Result<BotSyncPullResponse, DaemonClientError> {
    validate_bot_id(bot_id).map_err(DaemonClientError::Remote)?;
    let ep = resolve_daemon_endpoint(data_dir).await?;
    let mut query = Vec::new();
    if let Some(m) = after_message_id.filter(|s| !s.is_empty()) {
        query.push(("after_message_id", m));
    }
    if let Some(a) = after_audit_id.filter(|s| !s.is_empty()) {
        query.push(("after_audit_id", a));
    }
    if !include_logs {
        query.push(("include_logs", "false"));
    }
    let url = build_daemon_url(&ep.base_url, &["sync", "bots", bot_id], &query)
        .map_err(DaemonClientError::Remote)?;
    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(classify_send_error)?;
    decode_response(resp).await
}

pub async fn pull_remote_bot_sync(
    data_dir: &Path,
    bot_id: &str,
    after_message_id: Option<&str>,
    after_audit_id: Option<&str>,
) -> Result<BotSyncPullResponse, DaemonClientError> {
    pull_remote_bot_sync_inner(data_dir, bot_id, after_message_id, after_audit_id, true).await
}

/// Fetches a single remote bot brain file (`config.json`, `SKILL.md`, or `MEMORY.md`)
/// along with its canonical sync SHA-256 hash for 3-way conflict resolution.
pub async fn fetch_remote_bot_file(
    data_dir: &Path,
    bot_id: &str,
    file: &str,
) -> Result<RemoteBotFile, DaemonClientError> {
    let canonical = validate_sync_bot_file(file).map_err(DaemonClientError::Remote)?;
    let pulled = pull_remote_bot_sync_inner(data_dir, bot_id, None, None, false).await?;
    let content = match canonical {
        "config.json" => RemoteBotFileContent::Config(Box::new(pulled.config)),
        "SKILL.md" => RemoteBotFileContent::SkillMd(pulled.skill_md),
        "MEMORY.md" => RemoteBotFileContent::MemoryMd(pulled.memory_md),
        _ => unreachable!(),
    };
    let sha256 = content.sync_sha256();
    Ok(RemoteBotFile {
        bot_id: pulled.bot_id,
        file: canonical.to_string(),
        content,
        sha256,
    })
}

/// Pushes a single resolved bot brain file (`config.json`, `SKILL.md`, or `MEMORY.md`)
/// to the remote daemon while preserving the remote host's current copy of the other two files.
pub async fn push_remote_bot_file(
    data_dir: &Path,
    bot_id: &str,
    content: RemoteBotFileContent,
) -> Result<BotSyncPushResponse, DaemonClientError> {
    validate_bot_id(bot_id).map_err(DaemonClientError::Remote)?;
    if let RemoteBotFileContent::Config(cfg) = &content {
        if cfg.id != bot_id {
            return Err(DaemonClientError::Remote(CoreError::Validation(format!(
                "Bot config id '{}' does not match target bot '{}'",
                cfg.id, bot_id
            ))));
        }
    }
    let pulled = pull_remote_bot_sync_inner(data_dir, bot_id, None, None, false).await?;
    let mut req = BotSyncPushRequest {
        config: pulled.config,
        skill_md: pulled.skill_md,
        memory_md: pulled.memory_md,
    };
    match content {
        RemoteBotFileContent::Config(cfg) => req.config = *cfg,
        RemoteBotFileContent::SkillMd(skill_md) => req.skill_md = skill_md,
        RemoteBotFileContent::MemoryMd(memory_md) => req.memory_md = memory_md,
    }
    push_remote_bot_sync(data_dir, bot_id, &req).await
}

pub async fn push_remote_bot_sync(
    data_dir: &Path,
    bot_id: &str,
    req: &BotSyncPushRequest,
) -> Result<BotSyncPushResponse, DaemonClientError> {
    validate_bot_id(bot_id).map_err(DaemonClientError::Remote)?;
    let ep = resolve_daemon_endpoint(data_dir).await?;
    // Old daemons ignore unknown permission fields. Never send them a sandbox bot.
    let route = if req.config.permissions.sandbox { "sandbox-bots" } else { "bots" };
    let url = build_daemon_url(&ep.base_url, &["sync", route, bot_id], &[])
        .map_err(DaemonClientError::Remote)?;
    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .put(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(30))
        .json(req)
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
    let ep = resolve_daemon_endpoint(data_dir).await?;
    let query: Vec<(&str, &str)> = bot_id.map(|id| vec![("bot_id", id)]).unwrap_or_default();
    let url =
        build_daemon_url(&ep.base_url, &["approvals"], &query).map_err(DaemonClientError::Remote)?;
    let timeout = if ep.is_remote { 8 } else { 3 };

    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(timeout))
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
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "run"], &[])?;

    let resp = http_client(ep.is_remote)?
        .post(url)
        .bearer_auth(ep.token)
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

    let ep = resolve_daemon_endpoint(data_dir).await?;
    let url = build_daemon_url(&ep.base_url, &["approvals", request_id], &[])
        .map_err(DaemonClientError::Remote)?;

    let resp = http_client(ep.is_remote)
        .map_err(DaemonClientError::Remote)?
        .post(url)
        .bearer_auth(ep.token)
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
    let ep = resolve_daemon_endpoint(data_dir).await?;
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "cancel", routine_id], &[])?;
    let resp = http_client(ep.is_remote)?
        .post(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(classify_send_error)?;
    decode_response::<bool>(resp).await?;
    Ok(())
}

#[derive(Serialize)]
struct SandboxControlRequest<'a> {
    action: &'a str,
}

#[derive(Serialize)]
struct SandboxExecuteRequest<'a> {
    call: &'a ToolCall,
    decision: Option<ApprovalDecision>,
}

#[derive(Deserialize)]
struct SandboxOutputResponse {
    output: String,
}

pub async fn control_daemon_sandbox(
    data_dir: &Path,
    bot_id: &str,
    action: &str,
) -> Result<String, CoreError> {
    validate_bot_id(bot_id)?;
    crate::sandbox::validate_control_action(action)?;
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "sandbox", "control"], &[])?;

    let resp = http_client(ep.is_remote)?
        .post(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(300))
        .json(&SandboxControlRequest { action })
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;

    let payload: SandboxOutputResponse = decode_response(resp).await.map_err(CoreError::from)?;
    Ok(payload.output)
}

/// Lists a relative subdirectory inside a remote bot's Docker `/work` workspace.
/// Fails closed if the daemon or Docker container is offline (never falls back to local).
pub async fn list_daemon_sandbox_files(
    data_dir: &Path,
    bot_id: &str,
    rel_path: Option<&str>,
) -> Result<SandboxDirListing, CoreError> {
    validate_bot_id(bot_id)?;
    let validated_path = validate_sandbox_rel_path(rel_path.unwrap_or("."), true)?;
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(
        &ep.base_url,
        &["bots", bot_id, "sandbox", "files"],
        &[("path", validated_path.as_str())],
    )?;
    let timeout = if ep.is_remote { 30 } else { 15 };
    let resp = http_client(ep.is_remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(timeout))
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;
    decode_response(resp).await.map_err(CoreError::from)
}

/// Reads a bounded file preview or export payload from inside a remote bot's Docker `/work` workspace.
/// Fails closed if the daemon or Docker container is offline (never falls back to local).
pub async fn read_daemon_sandbox_file(
    data_dir: &Path,
    bot_id: &str,
    rel_path: &str,
    max_bytes: Option<usize>,
) -> Result<SandboxFileContent, CoreError> {
    validate_bot_id(bot_id)?;
    let validated_path = validate_sandbox_rel_path(rel_path, false)?;
    if let Some(0) = max_bytes {
        return Err(CoreError::Validation(
            "max_bytes must be greater than 0.".to_string(),
        ));
    }
    if let Some(n) = max_bytes {
        if n > MAX_SANDBOX_READ_BYTES {
            return Err(CoreError::Validation(format!(
                "max_bytes exceeds maximum allowed {MAX_SANDBOX_READ_BYTES} bytes."
            )));
        }
    }
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let max_str = max_bytes.map(|n| n.to_string());
    let mut query = vec![("path", validated_path.as_str())];
    if let Some(ref s) = max_str {
        query.push(("max_bytes", s.as_str()));
    }
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "sandbox", "file"], &query)?;
    let resp = http_client(ep.is_remote)?
        .get(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;
    decode_response(resp).await.map_err(CoreError::from)
}

/// Removes a remote bot's Docker container and named `/work` volume strictly verified by `sandbox.id`.
/// Fails closed if the daemon or Docker engine is offline (never falls back to local).
pub async fn remove_daemon_sandbox_resources(
    data_dir: &Path,
    bot_id: &str,
) -> Result<SandboxRemovalReport, CoreError> {
    validate_bot_id(bot_id)?;
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "sandbox"], &[])?;
    let resp = http_client(ep.is_remote)?
        .delete(url)
        .bearer_auth(ep.token)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(classify_send_error)
        .map_err(CoreError::from)?;
    decode_response(resp).await.map_err(CoreError::from)
}

pub async fn execute_daemon_sandbox(
    data_dir: &Path,
    bot_id: &str,
    call: &ToolCall,
    outcome: wiskbot_core::ApprovalOutcome,
    cancel: CancellationToken,
) -> Result<String, CoreError> {
    validate_bot_id(bot_id)?;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let ep = resolve_daemon_endpoint(data_dir)
        .await
        .map_err(CoreError::from)?;
    let url = build_daemon_url(&ep.base_url, &["bots", bot_id, "sandbox", "execute"], &[])?;
    let client = http_client(ep.is_remote)?;

    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(CoreError::Cancelled),
        res = async {
            let resp = client
                .post(url)
                .bearer_auth(ep.token)
                .timeout(Duration::from_secs(135))
                .json(&SandboxExecuteRequest {
                    call,
                    decision: match outcome {
                        wiskbot_core::ApprovalOutcome::ApprovedOnce => Some(ApprovalDecision::ApproveOnce),
                        wiskbot_core::ApprovalOutcome::AllowedSession => Some(ApprovalDecision::AllowSession),
                        wiskbot_core::ApprovalOutcome::AutoAllowed => None,
                        _ => return Err(CoreError::Validation("Missing computer approval.".into())),
                    },
                })
                .send()
                .await
                .map_err(classify_send_error)
                .map_err(CoreError::from)?;
            let payload: SandboxOutputResponse =
                decode_response(resp).await.map_err(CoreError::from)?;
            Ok(payload.output)
        } => res,
    }
}

pub async fn request_daemon_shutdown(data_dir: &Path) -> Result<(), CoreError> {
    let Ok(ep) = resolve_daemon_endpoint(data_dir).await else {
        return Ok(());
    };
    if ep.is_remote {
        return Ok(());
    }
    let url = build_daemon_url(&ep.base_url, &["shutdown"], &[])?;
    let _ = http_client(false)?
        .post(url)
        .bearer_auth(ep.token)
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
    fn build_daemon_url_encodes_segments_preserves_subpath_and_prevents_traversal() {
        let u = build_daemon_url("http://127.0.0.1:47831", &["bots", "wisk", "run"], &[])
            .expect("url");
        assert_eq!(u.as_str(), "http://127.0.0.1:47831/bots/wisk/run");

        let sub = build_daemon_url(
            "https://vps.example.com/wiskbot/",
            &["sync", "bots", "wisk"],
            &[("after_message_id", "msg_1")],
        )
        .expect("subpath url");
        assert_eq!(
            sub.as_str(),
            "https://vps.example.com/wiskbot/sync/bots/wisk?after_message_id=msg_1"
        );

        let q = build_daemon_url("http://127.0.0.1:47831", &["approvals"], &[("bot_id", "wisk")])
            .expect("query");
        assert_eq!(q.as_str(), "http://127.0.0.1:47831/approvals?bot_id=wisk");

        // validate_request_id blocks path traversal before build_daemon_url is ever reached.
        assert!(validate_request_id("../shutdown").is_err());
        assert!(validate_bot_id("../shutdown").is_err());
    }

    #[test]
    fn validate_sync_bot_file_accepts_only_brain_files() {
        assert_eq!(validate_sync_bot_file("config.json").unwrap(), "config.json");
        assert_eq!(validate_sync_bot_file("SKILL.md").unwrap(), "SKILL.md");
        assert_eq!(validate_sync_bot_file("MEMORY.md").unwrap(), "MEMORY.md");
        assert!(validate_sync_bot_file("../config.json").is_err());
        assert!(validate_sync_bot_file("history.jsonl").is_err());
        assert!(validate_sync_bot_file("").is_err());

        let skill = RemoteBotFileContent::SkillMd("# Hi".to_string());
        assert_eq!(skill.file_name(), "SKILL.md");
        assert_eq!(skill.sync_sha256(), sha256_hex("# Hi"));
    }

    #[test]
    fn daemon_sandbox_helpers_validate_paths_and_fail_closed_offline() {
        let dir = std::env::temp_dir().join(format!(
            "wiskbot-daemon-client-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        std::fs::write(
            dir.join(wiskbot_core::DAEMON_CONNECTION_FILE),
            r#"{"mode":"remote"}"#,
        )
        .expect("write connection config");

        tauri::async_runtime::block_on(async {
            // Traversal & invalid bounds rejected before any network call.
            assert!(list_daemon_sandbox_files(&dir, "wisk", Some("../etc"))
                .await
                .is_err());
            assert!(read_daemon_sandbox_file(&dir, "wisk", "../secret", Some(1024))
                .await
                .is_err());
            assert!(read_daemon_sandbox_file(&dir, "wisk", ".", Some(1024))
                .await
                .is_err());
            assert!(read_daemon_sandbox_file(&dir, "wisk", "notes.md", Some(0))
                .await
                .is_err());
            assert!(read_daemon_sandbox_file(
                &dir,
                "wisk",
                "notes.md",
                Some(MAX_SANDBOX_READ_BYTES + 1)
            )
            .await
            .is_err());
            assert!(remove_daemon_sandbox_resources(&dir, "../wisk")
                .await
                .is_err());

            // Valid arguments with unconfigured/offline remote daemon fail closed (never fall back to local).
            let err = list_daemon_sandbox_files(&dir, "wisk", Some("."))
                .await
                .expect_err("offline must fail closed");
            assert!(matches!(err, CoreError::Provider { .. }));

            let err = remove_daemon_sandbox_resources(&dir, "wisk")
                .await
                .expect_err("offline delete must fail closed");
            assert!(matches!(err, CoreError::Provider { .. }));
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
