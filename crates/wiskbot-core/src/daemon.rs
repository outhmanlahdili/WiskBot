use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::approvals::QueuedApproval;
use crate::error::CoreError;
use crate::history::ChatMessage;
use crate::models::ExecutionTarget;
use crate::storage::{
    read_optional_string_bounded, write_secret_string_safely, write_string_safely,
};
use crate::tools::{ApprovalDecision, ToolCallRecord};
use crate::validation::reject_symlink_or_reparse;

pub const DEFAULT_DAEMON_HOST: &str = "127.0.0.1";
pub const DEFAULT_DAEMON_PORT: u16 = 47831;
pub const DAEMON_RUNTIME_FILE: &str = "daemon.json";
pub const DAEMON_TOKEN_FILE: &str = "daemon_token";
pub const DAEMON_KEYRING_SERVICE: &str = "com.wiskbot.desktop";
pub const DAEMON_KEYRING_ACCOUNT: &str = "daemon:auth_token";
pub const DAEMON_TOKEN_ENV: &str = "WISKBOT_DAEMON_TOKEN";
pub const DAEMON_PORT_ENV: &str = "WISKBOT_DAEMON_PORT";
const MIN_DAEMON_TOKEN_LEN: usize = 32;
const MAX_DAEMON_TOKEN_LEN: usize = 256;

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
}
