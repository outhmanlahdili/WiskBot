use std::collections::BTreeMap;
use std::fs;
use std::net::IpAddr;
use std::path::Path;

use reqwest::Url;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::approvals::QueuedApproval;
use crate::audit::AuditEntry;
use crate::error::CoreError;
use crate::history::ChatMessage;
use crate::models::{BotConfig, ExecutionTarget};
use crate::storage::{
    read_optional_string_bounded, write_secret_string_safely, write_string_safely,
};
use crate::tools::{ApprovalDecision, ToolCallRecord};
use crate::validation::reject_symlink_or_reparse;

pub const DEFAULT_DAEMON_HOST: &str = "127.0.0.1";
pub const DEFAULT_DAEMON_PORT: u16 = 47831;
pub const DAEMON_RUNTIME_FILE: &str = "daemon.json";
pub const DAEMON_CONNECTION_FILE: &str = "daemon_connection.json";
pub const DAEMON_SYNC_STATE_FILE: &str = "sync_state.json";
pub const DAEMON_TOKEN_FILE: &str = "daemon_token";
pub const DAEMON_KEYRING_SERVICE: &str = "com.wiskbot.desktop";
pub const DAEMON_KEYRING_ACCOUNT: &str = "daemon:auth_token";
pub const DAEMON_REMOTE_KEYRING_ACCOUNT: &str = "daemon:remote_token";
pub const DAEMON_TOKEN_ENV: &str = "WISKBOT_DAEMON_TOKEN";
pub const DAEMON_REMOTE_TOKEN_ENV: &str = "WISKBOT_REMOTE_DAEMON_TOKEN";
pub const DAEMON_PORT_ENV: &str = "WISKBOT_DAEMON_PORT";
pub const DAEMON_BIND_ENV: &str = "WISKBOT_DAEMON_BIND";
pub const DEFAULT_AUTO_SYNC_SECS: u64 = 60;
const MIN_DAEMON_TOKEN_LEN: usize = 32;
const MAX_DAEMON_TOKEN_LEN: usize = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DaemonConnectionMode {
    #[default]
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonConnectionConfig {
    #[serde(default)]
    pub mode: DaemonConnectionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    #[serde(default = "default_auto_sync_secs")]
    pub auto_sync_secs: u64,
}

fn default_auto_sync_secs() -> u64 {
    DEFAULT_AUTO_SYNC_SECS
}

impl Default for DaemonConnectionConfig {
    fn default() -> Self {
        Self {
            mode: DaemonConnectionMode::Local,
            remote_url: None,
            auto_sync_secs: DEFAULT_AUTO_SYNC_SECS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonConnectionSummary {
    pub mode: DaemonConnectionMode,
    pub remote_url: Option<String>,
    pub has_remote_token: bool,
    pub auto_sync_secs: u64,
    pub last_synced_at: Option<String>,
    pub last_sync_error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSyncCursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_audit_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_error: Option<String>,
    #[serde(default)]
    pub bots: BTreeMap<String, BotSyncCursor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBotMeta {
    pub id: String,
    pub name: String,
    pub execution_target: ExecutionTarget,
    pub config_sha256: String,
    pub skill_sha256: String,
    pub memory_sha256: String,
    pub last_run_at: Option<String>,
    pub pending_approvals: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSyncPullResponse {
    pub bot_id: String,
    pub config: BotConfig,
    pub skill_md: String,
    pub memory_md: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_state: Option<crate::run_state::State>,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub messages_cursor_found: bool,
    #[serde(default)]
    pub audit_entries: Vec<AuditEntry>,
    #[serde(default)]
    pub audit_cursor_found: bool,
    #[serde(default)]
    pub pending_approvals: Vec<QueuedApproval>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSyncPushRequest {
    pub config: BotConfig,
    pub skill_md: String,
    pub memory_md: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSyncPushResponse {
    pub bot_id: String,
    pub created: bool,
    pub config_sha256: String,
    pub skill_sha256: String,
    pub memory_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflict {
    pub bot_id: String,
    pub file: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub synced_at: String,
    pub pushed_bots: Vec<String>,
    pub pulled_bots: Vec<String>,
    pub messages_merged: usize,
    pub audit_entries_merged: usize,
    pub conflicts: Vec<SyncConflict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonRuntimeInfo {
    pub port: u16,
    pub pid: u32,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonHealthResponse {
    pub status: String,
    pub version: String,
    pub uptime_secs: u64,
    pub data_dir: String,
    pub pid: u32,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonRoutineStatus {
    pub id: String,
    pub name: String,
    pub cron: String,
    pub description: String,
    pub enabled: bool,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonBotStatus {
    pub id: String,
    pub name: String,
    pub execution_target: ExecutionTarget,
    pub schedule_enabled: bool,
    pub catch_up_missed: bool,
    pub last_run_at: Option<String>,
    pub routines: Vec<DaemonRoutineStatus>,
    pub pending_approvals: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatusResponse {
    pub online: bool,
    pub uptime_secs: u64,
    pub port: u16,
    pub data_dir: String,
    pub active_bots: Vec<DaemonBotStatus>,
    pub total_pending_approvals: usize,
    pub last_tick_at: Option<String>,
    /// Non-secret cloud workspace default configured in the daemon host's `providers.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<crate::provider_store::WorkspaceDefaultModel>,
    /// Authoritative resolved non-secret route for the daemon's `default_model` (including custom endpoint & transport).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_route: Option<crate::routing::PinnedModelRoute>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerRunRequest {
    #[serde(default)]
    pub routine_id: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerRunResponse {
    pub bot_id: String,
    pub routine_id: Option<String>,
    pub ran_at: String,
    pub assistant_message: Option<ChatMessage>,
    pub queued_approvals: Vec<QueuedApproval>,
    pub tool_calls: Vec<ToolCallRecord>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveQueuedApprovalRequest {
    pub bot_id: String,
    pub decision: ApprovalDecision,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveQueuedApprovalResponse {
    pub approval: QueuedApproval,
    pub executed: bool,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleValidationResult {
    pub valid: bool,
    pub description: String,
    pub next_run_at: Option<String>,
    pub error: Option<String>,
}

/// Validates minimum entropy/character safety for daemon bearer tokens (e.g. from `WISKBOT_DAEMON_TOKEN`).
pub fn validate_daemon_token(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.len() < MIN_DAEMON_TOKEN_LEN || trimmed.len() > MAX_DAEMON_TOKEN_LEN {
        return Err(CoreError::Validation(format!(
            "Daemon bearer token must be between {MIN_DAEMON_TOKEN_LEN} and {MAX_DAEMON_TOKEN_LEN} characters"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_graphic())
    {
        return Err(CoreError::Validation(
            "Daemon bearer token must contain only printable non-whitespace ASCII characters"
                .to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Generates a 256-bit cryptographically random hex bearer token using the OS CSPRNG.
pub fn generate_daemon_token() -> Result<String, CoreError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| {
        CoreError::Validation(format!("Failed to generate random daemon auth token: {e}"))
    })?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

/// Constant-time byte slice comparison using `subtle::ConstantTimeEq`.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

/// Validates an HTTP `Authorization: Bearer <token>` header value in constant time.
pub fn validate_bearer_header(auth_header: Option<&str>, expected_token: &str) -> bool {
    if expected_token.len() < MIN_DAEMON_TOKEN_LEN {
        return false;
    }
    let Some(header) = auth_header else {
        return false;
    };
    let Some(provided) = header.strip_prefix("Bearer ").map(str::trim) else {
        return false;
    };
    if provided.is_empty() {
        return false;
    }
    constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

pub fn read_daemon_runtime_info(data_dir: &Path) -> Option<DaemonRuntimeInfo> {
    let path = data_dir.join(DAEMON_RUNTIME_FILE);
    let raw = read_optional_string_bounded(&path, 16 * 1024).ok()??;
    let info: DaemonRuntimeInfo = serde_json::from_str(&raw).ok()?;
    // Reject privileged/invalid port numbers in runtime metadata.
    if info.port < 1024 {
        return None;
    }
    Some(info)
}

pub fn write_daemon_runtime_info(
    data_dir: &Path,
    info: &DaemonRuntimeInfo,
) -> Result<(), CoreError> {
    let path = data_dir.join(DAEMON_RUNTIME_FILE);
    let json = serde_json::to_string_pretty(info).map_err(|e| CoreError::InvalidJson {
        file: DAEMON_RUNTIME_FILE.to_string(),
        message: e.to_string(),
    })?;
    write_string_safely(&path, &format!("{json}\n"))
}

pub fn remove_daemon_runtime_info(data_dir: &Path) {
    let path = data_dir.join(DAEMON_RUNTIME_FILE);
    if reject_symlink_or_reparse(&path).is_ok() {
        let _ = fs::remove_file(path);
    }
}

/// Removes `daemon.json` only if its recorded PID matches `expected_pid`.
pub fn remove_daemon_runtime_info_if_pid(data_dir: &Path, expected_pid: u32) {
    if let Some(info) = read_daemon_runtime_info(data_dir) {
        if info.pid == expected_pid {
            remove_daemon_runtime_info(data_dir);
        }
    }
}

pub fn read_daemon_token_file(data_dir: &Path) -> Result<Option<String>, CoreError> {
    let path = data_dir.join(DAEMON_TOKEN_FILE);
    reject_symlink_or_reparse(&path)?;

    #[cfg(unix)]
    if let Ok(meta) = fs::symlink_metadata(&path) {
        use std::os::unix::fs::PermissionsExt;
        if (meta.permissions().mode() & 0o077) != 0 {
            return Err(CoreError::Validation(format!(
                "Refusing to read '{DAEMON_TOKEN_FILE}' because permissions are too permissive (expected 0600)"
            )));
        }
    }

    let Some(raw) = read_optional_string_bounded(&path, 1024)? else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(validate_daemon_token(trimmed)?))
    }
}

/// Atomically writes `<data_dir>/daemon_token` creating the temporary file with `0o600`
/// permissions on Unix BEFORE writing any secret bytes (zero TOCTOU exposure window).
pub fn write_daemon_token_file(data_dir: &Path, token: &str) -> Result<(), CoreError> {
    let validated = validate_daemon_token(token)?;
    let path = data_dir.join(DAEMON_TOKEN_FILE);
    write_secret_string_safely(&path, &format!("{validated}\n"))
}

fn is_tailscale_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (octets[1] & 0xC0) == 64
}

fn is_private_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || is_tailscale_ipv4(v4),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Validates a remote `wiskbot-daemon` base URL.
/// Allows `https://` for remote hosts and `http://` only for loopback, RFC1918 LAN, or Tailscale IPs.
/// Rejects `0.0.0.0`, `::`, link-local/metadata ranges (`169.254.0.0/16`, `fe80::/10`), credentials,
/// query strings, and fragments. Preserves reverse-proxy base paths.
pub fn validate_remote_daemon_url(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Remote daemon URL cannot be empty".to_string(),
        ));
    }

    let parsed = Url::parse(trimmed).map_err(|_| {
        CoreError::Validation("Remote daemon URL is not a valid URL".to_string())
    })?;

    let scheme = parsed.scheme();
    if scheme != "https" && scheme != "http" {
        return Err(CoreError::Validation(
            "Remote daemon URL must start with https:// or http://".to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoreError::Validation(
            "Remote daemon URL must not contain embedded credentials".to_string(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(CoreError::Validation(
            "Remote daemon URL must not contain query parameters or fragments".to_string(),
        ));
    }

    let Some(raw_host) = parsed.host_str() else {
        return Err(CoreError::Validation(
            "Remote daemon URL must include a host".to_string(),
        ));
    };

    let host_unbracketed = raw_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw_host);

    let is_local_or_private = match host_unbracketed.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            if v4.is_unspecified() {
                return Err(CoreError::Validation(
                    "Remote daemon URL cannot target 0.0.0.0".to_string(),
                ));
            }
            if v4.is_link_local() {
                return Err(CoreError::Validation(
                    "Remote daemon URL cannot target link-local or cloud metadata addresses (169.254.0.0/16)".to_string(),
                ));
            }
            is_private_or_loopback_ip(IpAddr::V4(v4))
        }
        Ok(IpAddr::V6(v6)) => {
            if v6.is_unspecified() {
                return Err(CoreError::Validation(
                    "Remote daemon URL cannot target ::".to_string(),
                ));
            }
            if (v6.segments()[0] & 0xffc0) == 0xfe80 {
                return Err(CoreError::Validation(
                    "Remote daemon URL cannot target link-local IPv6 addresses (fe80::/10)".to_string(),
                ));
            }
            is_private_or_loopback_ip(IpAddr::V6(v6))
        }
        Err(_) => {
            let lower = host_unbracketed.to_ascii_lowercase();
            if lower == "0.0.0.0" {
                return Err(CoreError::Validation(
                    "Remote daemon URL cannot target 0.0.0.0".to_string(),
                ));
            }
            lower == "localhost" || lower.ends_with(".localhost")
        }
    };

    if scheme == "http" && !is_local_or_private {
        return Err(CoreError::Validation(
            "Remote daemon URLs over the public internet must use https:// (http:// is allowed only for localhost, LAN, or Tailscale IPs)".to_string(),
        ));
    }

    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

/// Computes lowercase hex SHA-256 without adding an external crate dependency (FIPS 180-4 / RFC 6234).
pub fn sha256_hex(input: &str) -> String {
    sha256_bytes_hex(input.as_bytes())
}

/// Computes lowercase hex SHA-256 over arbitrary bytes without an external dependency.
pub fn sha256_bytes_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((bytes.len() + 9 + 63) & !63);
    padded.extend_from_slice(bytes);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// Computes a stable SHA-256 hash of the syncable `BotConfig` fields (ignoring local-only
/// `permissions.allowed_root`, `schedule.last_run_at`, per-routine `last_run_at`, and `updated_at`)
/// so Windows ↔ Linux path differences and runtime timestamps do not trigger false sync conflicts.
pub fn bot_config_sync_hash(cfg: &BotConfig) -> String {
    let mut normalized = cfg.clone();
    normalized.permissions.allowed_root = None;
    normalized.schedule.last_run_at = None;
    for r in &mut normalized.schedule.routines {
        r.last_run_at = None;
    }
    normalized.updated_at.clear();
    let json = serde_json::to_string(&normalized).unwrap_or_default();
    sha256_hex(&json)
}

pub fn read_daemon_connection_config(data_dir: &Path) -> DaemonConnectionConfig {
    let path = data_dir.join(DAEMON_CONNECTION_FILE);
    let Some(raw) = read_optional_string_bounded(&path, 16 * 1024)
        .ok()
        .flatten()
    else {
        return DaemonConnectionConfig::default();
    };
    let Ok(mut cfg) = serde_json::from_str::<DaemonConnectionConfig>(&raw) else {
        return DaemonConnectionConfig::default();
    };
    if cfg.auto_sync_secs < 10 {
        cfg.auto_sync_secs = DEFAULT_AUTO_SYNC_SECS;
    }
    cfg
}

pub fn write_daemon_connection_config(
    data_dir: &Path,
    config: &DaemonConnectionConfig,
) -> Result<(), CoreError> {
    let mut normalized = config.clone();
    if let Some(ref url) = normalized.remote_url {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            normalized.remote_url = None;
        } else {
            normalized.remote_url = Some(validate_remote_daemon_url(trimmed)?);
        }
    }
    if normalized.mode == DaemonConnectionMode::Remote && normalized.remote_url.is_none() {
        return Err(CoreError::Validation(
            "Remote daemon URL is required when mode is set to 'remote'".to_string(),
        ));
    }
    if normalized.auto_sync_secs < 10 {
        normalized.auto_sync_secs = DEFAULT_AUTO_SYNC_SECS;
    }

    let path = data_dir.join(DAEMON_CONNECTION_FILE);
    let json = serde_json::to_string_pretty(&normalized).map_err(|e| CoreError::InvalidJson {
        file: DAEMON_CONNECTION_FILE.to_string(),
        message: e.to_string(),
    })?;
    write_string_safely(&path, &format!("{json}\n"))
}

pub fn read_sync_state(data_dir: &Path) -> SyncState {
    let path = data_dir.join(DAEMON_SYNC_STATE_FILE);
    let Some(raw) = read_optional_string_bounded(&path, 1024 * 1024)
        .ok()
        .flatten()
    else {
        return SyncState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn write_sync_state(data_dir: &Path, state: &SyncState) -> Result<(), CoreError> {
    let path = data_dir.join(DAEMON_SYNC_STATE_FILE);
    let json = serde_json::to_string_pretty(state).map_err(|e| CoreError::InvalidJson {
        file: DAEMON_SYNC_STATE_FILE.to_string(),
        message: e.to_string(),
    })?;
    write_string_safely(&path, &format!("{json}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn generates_unique_tokens_and_validates_bearer_headers() {
        let t1 = generate_daemon_token().expect("token 1");
        let t2 = generate_daemon_token().expect("token 2");
        assert_eq!(t1.len(), 64);
        assert_ne!(t1, t2);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));

        assert!(validate_bearer_header(Some(&format!("Bearer {t1}")), &t1));
        assert!(!validate_bearer_header(Some(&format!("Bearer {t2}")), &t1));
        assert!(!validate_bearer_header(Some(&t1), &t1));
        assert!(!validate_bearer_header(None, &t1));
        assert!(!validate_bearer_header(Some("Bearer "), &t1));
        assert!(!validate_bearer_header(Some("Bearer short"), "short"));

        assert!(validate_daemon_token("too-short").is_err());
        assert!(validate_daemon_token("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa ").is_err());
        assert!(validate_daemon_token(&t1).is_ok());
    }

    #[test]
    fn runtime_info_and_token_file_roundtrip_and_unix_mode() {
        let dir = tempdir().expect("tempdir");
        let info = DaemonRuntimeInfo {
            port: 47831,
            pid: 9999,
            started_at: "2026-12-18T12:00:00Z".to_string(),
        };
        write_daemon_runtime_info(dir.path(), &info).expect("write runtime");
        assert_eq!(read_daemon_runtime_info(dir.path()), Some(info));

        // Privileged ports (< 1024) are rejected on read.
        write_daemon_runtime_info(
            dir.path(),
            &DaemonRuntimeInfo {
                port: 80,
                pid: 9999,
                started_at: "2026-12-18T12:00:00Z".to_string(),
            },
        )
        .expect("write priv port");
        assert!(read_daemon_runtime_info(dir.path()).is_none());

        let token = generate_daemon_token().expect("token");
        write_daemon_token_file(dir.path(), &token).expect("write token");
        assert_eq!(
            read_daemon_token_file(dir.path()).expect("read token"),
            Some(token)
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let token_path = dir.path().join(DAEMON_TOKEN_FILE);
            let mode = fs::symlink_metadata(&token_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);

            // Overly permissive file must be refused on read.
            fs::set_permissions(&token_path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(read_daemon_token_file(dir.path()).is_err());
        }
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            sha256_hex(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn validates_remote_daemon_urls_strictly() {
        assert_eq!(
            validate_remote_daemon_url("https://vps.example.com/wiskbot/").unwrap(),
            "https://vps.example.com/wiskbot"
        );
        assert_eq!(
            validate_remote_daemon_url("http://127.0.0.1:47831/").unwrap(),
            "http://127.0.0.1:47831"
        );
        assert_eq!(
            validate_remote_daemon_url("http://100.101.102.103:47831").unwrap(),
            "http://100.101.102.103:47831"
        );
        assert_eq!(
            validate_remote_daemon_url("http://192.168.1.40:47831").unwrap(),
            "http://192.168.1.40:47831"
        );
        assert!(validate_remote_daemon_url("http://vps.example.com:47831").is_err());
        assert!(validate_remote_daemon_url("http://169.254.169.254/latest").is_err());
        assert!(validate_remote_daemon_url("https://169.254.169.254").is_err());
        assert!(validate_remote_daemon_url("http://0.0.0.0:47831").is_err());
        assert!(validate_remote_daemon_url("https://user:pass@vps.example.com").is_err());
        assert!(validate_remote_daemon_url("https://vps.example.com?foo=bar").is_err());
        assert!(validate_remote_daemon_url("ftp://vps.example.com").is_err());
    }

    #[test]
    fn daemon_connection_and_sync_state_roundtrip() {
        let dir = tempdir().expect("tempdir");
        assert_eq!(
            read_daemon_connection_config(dir.path()).mode,
            DaemonConnectionMode::Local
        );

        let cfg = DaemonConnectionConfig {
            mode: DaemonConnectionMode::Remote,
            remote_url: Some("https://bot.example.com/daemon/".to_string()),
            auto_sync_secs: 45,
        };
        write_daemon_connection_config(dir.path(), &cfg).expect("write conn");
        let loaded = read_daemon_connection_config(dir.path());
        assert_eq!(loaded.mode, DaemonConnectionMode::Remote);
        assert_eq!(
            loaded.remote_url.as_deref(),
            Some("https://bot.example.com/daemon")
        );
        assert_eq!(loaded.auto_sync_secs, 45);

        let mut state = SyncState::default();
        state.last_synced_at = Some("2026-12-26T03:00:00Z".to_string());
        state.bots.insert(
            "wisk".to_string(),
            BotSyncCursor {
                last_message_id: Some("msg_1".to_string()),
                last_audit_id: Some("aud_1".to_string()),
                skill_sha256: Some(sha256_hex("skill")),
                memory_sha256: Some(sha256_hex("memory")),
                config_sha256: Some(sha256_hex("cfg")),
            },
        );
        write_sync_state(dir.path(), &state).expect("write sync state");
        assert_eq!(read_sync_state(dir.path()), state);
    }
}
