//! Agent Client Protocol (ACP, JSON-RPC 2.0 over stdio) client adapter.
//!
//! Lets WiskBot bots reuse existing CLI logins (Claude Code, Codex CLI, Gemini CLI,
//! OpenCode, or a custom ACP command) while keeping WiskBot's zero-trust approval gates,
//! workspace path containment, env hygiene, and `audit.jsonl` logging intact.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
use crate::history::ChatRole;
use crate::models::{PermissionMode, ToolPermissions};
use crate::providers::{ProviderErrorKind, ProviderHealth, ProviderMessage, StreamDelta};
use crate::storage::write_string_safely;
use crate::tools::{resolve_scoped_path, ApprovalOutcome, ToolCallRecord, ToolRiskLevel};

pub const ACP_PROTOCOL_VERSION: u32 = 1;
pub const ACP_CLAUDE_ID: &str = "acp_claude";
pub const ACP_CODEX_ID: &str = "acp_codex";
pub const ACP_GEMINI_ID: &str = "acp_gemini";
pub const ACP_OPENCODE_ID: &str = "acp_opencode";

const MAX_ACP_LINE_BYTES: usize = 1024 * 1024;
const MAX_ACP_STDERR_BYTES: usize = 4096;
const MAX_ACP_READ_BYTES: usize = 512 * 1024;
const MAX_ACP_WRITE_BYTES: usize = 1024 * 1024;
const MAX_ACP_ARGS: usize = 32;
const MAX_ACP_ARG_LEN: usize = 256;
const ACP_INIT_TIMEOUT: Duration = Duration::from_secs(12);
const ACP_SESSION_TIMEOUT: Duration = Duration::from_secs(30);
const ACP_TURN_TIMEOUT: Duration = Duration::from_secs(300);
const ACP_CANCEL_GRACE: Duration = Duration::from_millis(500);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy)]
pub struct AcpPresetSpec {
    pub provider_id: &'static str,
    pub display_name: &'static str,
    pub default_command: &'static str,
    pub default_args: &'static [&'static str],
    pub fallback_commands: &'static [(&'static str, &'static [&'static str])],
    pub login_hint: &'static str,
    pub install_hint: &'static str,
}

pub const ACP_PRESETS: &[AcpPresetSpec] = &[
    AcpPresetSpec {
        provider_id: ACP_CLAUDE_ID,
        display_name: "Claude Code (CLI)",
        default_command: "claude-agent-acp",
        default_args: &[],
        fallback_commands: &[("claude-acp", &[])],
        login_hint: "Run `claude` in your terminal to sign in with your Claude account, then retry.",
        install_hint: "Install `@agentclientprotocol/claude-agent-acp` (e.g. `npm i -g @agentclientprotocol/claude-agent-acp`) and sign in with `claude`.",
    },
    AcpPresetSpec {
        provider_id: ACP_CODEX_ID,
        display_name: "Codex CLI",
        default_command: "codex-acp",
        default_args: &[],
        fallback_commands: &[("codex", &["acp"])],
        login_hint: "Run `codex login` in your terminal to sign in with your OpenAI/ChatGPT account, then retry.",
        install_hint: "Install `@agentclientprotocol/codex-acp` (or `codex` with ACP support) and sign in with `codex login`.",
    },
    AcpPresetSpec {
        provider_id: ACP_GEMINI_ID,
        display_name: "Gemini CLI",
        default_command: "gemini",
        default_args: &["--acp"],
        fallback_commands: &[],
        login_hint: "Run `gemini` in your terminal to sign in with your Google account, then retry.",
        install_hint: "Install `@google/gemini-cli` (e.g. `npm i -g @google/gemini-cli`) and sign in with `gemini`.",
    },
    AcpPresetSpec {
        provider_id: ACP_OPENCODE_ID,
        display_name: "OpenCode CLI",
        default_command: "opencode",
        default_args: &["acp"],
        fallback_commands: &[],
        login_hint: "Run `opencode auth login` in your terminal to connect your provider, then retry.",
        install_hint: "Install OpenCode (e.g. `npm i -g opencode-ai`) and run `opencode auth login`.",
    },
];

pub fn acp_preset(provider: &str) -> Option<&'static AcpPresetSpec> {
    let trimmed = provider.trim();
    ACP_PRESETS.iter().find(|p| p.provider_id == trimmed)
}

pub fn is_acp_provider(provider: &str) -> bool {
    acp_preset(provider).is_some()
}

pub fn validate_acp_endpoint(provider: &str, custom: Option<&str>) -> Result<String, CoreError> {
    let trimmed = custom
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("acp://{}", provider.trim()));
    if !trimmed.starts_with("acp://") || trimmed.len() > 128 {
        return Err(CoreError::Validation(format!(
            "Invalid ACP endpoint '{trimmed}'. Expected 'acp://<provider>'."
        )));
    }
    let rest = &trimmed["acp://".len()..];
    if rest.is_empty()
        || !rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(CoreError::Validation(format!(
            "Invalid ACP endpoint '{trimmed}'. Only ASCII letters, digits, '_', '-', and '.' are allowed."
        )));
    }
    Ok(trimmed)
}

/// Optional user override for an ACP CLI executable and arguments (stored in `providers.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpAgentOverride {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

pub fn validate_acp_override(cfg: &AcpAgentOverride) -> Result<AcpAgentOverride, CoreError> {
    let cmd = cfg.command.trim();
    if cmd.is_empty() {
        return Err(CoreError::Validation(
            "ACP command cannot be empty.".to_string(),
        ));
    }
    if cmd.len() > MAX_ACP_ARG_LEN || cmd.chars().any(|c| c.is_control() || c == '\0') {
        return Err(CoreError::Validation(
            "ACP command contains invalid control characters or exceeds length limit.".to_string(),
        ));
    }
    if cfg.args.len() > MAX_ACP_ARGS {
        return Err(CoreError::Validation(format!(
            "ACP command accepts at most {MAX_ACP_ARGS} arguments."
        )));
    }
    let mut clean_args = Vec::with_capacity(cfg.args.len());
    for raw in &cfg.args {
        if raw.len() > MAX_ACP_ARG_LEN || raw.chars().any(|c| c == '\0' || c == '\r' || c == '\n') {
            return Err(CoreError::Validation(
                "ACP argument contains invalid characters or exceeds length limit.".to_string(),
            ));
        }
        clean_args.push(raw.clone());
    }
    Ok(AcpAgentOverride {
        command: cmd.to_string(),
        args: clean_args,
    })
}

/// Non-secret detection status exposed to Settings and Onboarding UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpAgentStatus {
    pub provider: String,
    pub name: String,
    pub installed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_command: Option<String>,
    pub command: String,
    pub args: Vec<String>,
    pub using_override: bool,
    pub login_hint: String,
    pub install_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpPermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpPermissionRequest {
    pub tool_call_id: String,
    pub title: String,
    pub kind: String,
    pub raw_input: Value,
    pub locations: Vec<String>,
    pub options: Vec<AcpPermissionOption>,
}

impl AcpPermissionRequest {
    /// Builds a concise, human-readable preview for inline ApprovalCard display.
    pub fn preview(&self) -> String {
        let mut lines = Vec::new();
        if !self.title.trim().is_empty() {
            lines.push(self.title.trim().to_string());
        } else {
            lines.push(format!("ACP tool action ({})", self.kind));
        }
        if !self.locations.is_empty() {
            let joined: Vec<&str> = self.locations.iter().take(6).map(String::as_str).collect();
            lines.push(format!("Path: {}", joined.join(", ")));
        }
        if !self.raw_input.is_null() {
            let serialized = serde_json::to_string_pretty(&self.raw_input).unwrap_or_default();
            if !serialized.is_empty() && serialized != "{}" {
                let capped: String = serialized.chars().take(600).collect();
                lines.push(capped);
            }
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpPermissionDecision {
    AllowOnce,
    RejectOnce { reason: Option<String> },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpPolicyVerdict {
    AllowWorkspaceRead,
    RequireApproval,
    PolicyDeny(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpToolEvent {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub status: String,
    pub preview: String,
}

pub struct AcpRunResult {
    pub text: String,
    pub tool_records: Vec<ToolCallRecord>,
    pub stop_reason: String,
}

pub type AcpApprovalFuture =
    Pin<Box<dyn Future<Output = AcpPermissionDecision> + Send + 'static>>;

pub trait AcpTurnCallbacks: Send + Sync {
    fn on_delta(&self, delta: StreamDelta);
    fn on_tool_event(&self, event: AcpToolEvent);
    fn on_policy_deny(&self, req: &AcpPermissionRequest, reason: &str);
    fn request_approval(&self, req: AcpPermissionRequest) -> AcpApprovalFuture;
}

/// Searches explicit path or `PATH` (honoring `PATHEXT` on Windows) without executing anything.
pub fn resolve_executable(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    let as_path = Path::new(trimmed);
    if trimmed.contains('/') || trimmed.contains('\\') || as_path.is_absolute() {
        return as_path.is_file().then(|| as_path.to_path_buf());
    }
    let path_var = std::env::var_os("PATH")?;
    let candidates: Vec<String> = {
        #[cfg(windows)]
        {
            if as_path.extension().is_some() {
                vec![trimmed.to_string()]
            } else {
                let mut exts = vec![
                    ".exe".to_string(),
                    ".cmd".to_string(),
                    ".bat".to_string(),
                    ".com".to_string(),
                ];
                if let Some(pathext) = std::env::var_os("PATHEXT") {
                    for ext in pathext.to_string_lossy().split(';') {
                        let clean = ext.trim().to_ascii_lowercase();
                        if !clean.is_empty() && !exts.contains(&clean) {
                            exts.push(clean);
                        }
                    }
                }
                let mut out = Vec::with_capacity(exts.len() + 1);
                for ext in exts {
                    out.push(format!("{trimmed}{ext}"));
                }
                out.push(trimmed.to_string());
                out
            }
        }
        #[cfg(not(windows))]
        {
            vec![trimmed.to_string()]
        }
    };

    for dir in std::env::split_paths(&path_var) {
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(meta) = full.metadata() {
                        if meta.permissions().mode() & 0o111 == 0 {
                            continue;
                        }
                    }
                }
                return Some(full);
            }
        }
    }
    None
}

fn resolve_preset_command(
    preset: &AcpPresetSpec,
    override_cfg: Option<&AcpAgentOverride>,
) -> (String, Vec<String>, bool, Option<PathBuf>) {
    if let Some(ov) = override_cfg {
        let resolved = resolve_executable(&ov.command);
        return (ov.command.clone(), ov.args.clone(), true, resolved);
    }
    if let Some(found) = resolve_executable(preset.default_command) {
        return (
            preset.default_command.to_string(),
            preset.default_args.iter().map(|s| (*s).to_string()).collect(),
            false,
            Some(found),
        );
    }
    for (fb_cmd, fb_args) in preset.fallback_commands {
        if let Some(found) = resolve_executable(fb_cmd) {
            return (
                (*fb_cmd).to_string(),
                fb_args.iter().map(|s| (*s).to_string()).collect(),
                false,
                Some(found),
            );
        }
    }
    (
        preset.default_command.to_string(),
        preset.default_args.iter().map(|s| (*s).to_string()).collect(),
        false,
        None,
    )
}

pub fn detect_acp_agents(overrides: &HashMap<String, AcpAgentOverride>) -> Vec<AcpAgentStatus> {
    ACP_PRESETS
        .iter()
        .map(|preset| {
            let ov = overrides.get(preset.provider_id);
            let (command, args, using_override, resolved) = resolve_preset_command(preset, ov);
            AcpAgentStatus {
                provider: preset.provider_id.to_string(),
                name: preset.display_name.to_string(),
                installed: resolved.is_some(),
                resolved_command: resolved.map(|p| p.display().to_string()),
                command,
                args,
                using_override,
                login_hint: preset.login_hint.to_string(),
                install_hint: preset.install_hint.to_string(),
            }
        })
        .collect()
}

#[cfg(windows)]
fn has_cmd_metachars(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | '\r' | '\n' | '\0'))
}

fn build_acp_command(
    resolved_exe: &Path,
    args: &[String],
    cwd: &Path,
) -> Result<Command, CoreError> {
    #[cfg(windows)]
    let mut cmd = {
        let is_shim = resolved_exe
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "cmd" | "bat"));
        if is_shim {
            let exe_str = resolved_exe.to_string_lossy();
            if has_cmd_metachars(&exe_str) {
                return Err(CoreError::Validation(
                    "ACP shim path contains unsupported shell characters.".to_string(),
                ));
            }
            for arg in args {
                if has_cmd_metachars(arg) {
                    return Err(CoreError::Validation(
                        "ACP argument contains unsupported shell characters for .cmd/.bat shims."
                            .to_string(),
                    ));
                }
            }
            let mut c = Command::new("cmd.exe");
            c.arg("/d").arg("/s").arg("/c").arg(resolved_exe).args(args);
            c
        } else {
            let mut c = Command::new(resolved_exe);
            c.args(args);
            c
        }
    };

    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(resolved_exe);
        c.args(args);
        c
    };

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        // Strip WiskBot internal tokens so child CLIs never see them.
        .env_remove("WISKBOT_DAEMON_TOKEN")
        .env_remove("WISKBOT_KEYRING_SECRET");

    Ok(cmd)
}

fn format_acp_init_params() -> Value {
    json!({
        "protocolVersion": ACP_PROTOCOL_VERSION,
        "clientCapabilities": {
            "fs": {
                "readTextFile": true,
                "writeTextFile": true
            },
            "terminal": false
        },
        "clientInfo": {
            "name": "wiskbot",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

fn is_auth_error(err: &Value) -> bool {
    let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    code == -32000
        || msg.contains("auth")
        || msg.contains("login")
        || msg.contains("log in")
        || msg.contains("unauthenticated")
        || msg.contains("unauthorized")
        || msg.contains("sign in")
}

fn extract_rpc_error_message(err: &Value) -> String {
    err.get("message")
        .and_then(Value::as_str)
        .unwrap_or("ACP agent returned an error.")
        .to_string()
}

/// Strictly selects `allow_once` on approval (NEVER `allow_always`).
pub fn select_acp_option_id(
    options: &[AcpPermissionOption],
    decision: &AcpPermissionDecision,
) -> Option<String> {
    match decision {
        AcpPermissionDecision::AllowOnce => options
            .iter()
            .find(|o| o.kind == "allow_once")
            .map(|o| o.option_id.clone()),
        AcpPermissionDecision::RejectOnce { .. } => options
            .iter()
            .find(|o| o.kind == "reject_once")
            .or_else(|| options.iter().find(|o| o.kind == "reject_always"))
            .map(|o| o.option_id.clone()),
        AcpPermissionDecision::Cancelled => None,
    }
}

fn build_permission_response_result(
    options: &[AcpPermissionOption],
    decision: &AcpPermissionDecision,
) -> Value {
    if let Some(option_id) = select_acp_option_id(options, decision) {
        json!({
            "outcome": {
                "outcome": "selected",
                "optionId": option_id
            }
        })
    } else {
        json!({
            "outcome": {
                "outcome": "cancelled"
            }
        })
    }
}

fn location_inside_workspace(workspace_root: &Path, raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    resolve_scoped_path(workspace_root, trimmed, false, false).is_ok()
}

/// Evaluates an ACP permission request against WiskBot's bot permissions and workspace containment.
pub fn classify_acp_permission_request(
    req: &AcpPermissionRequest,
    perms: &ToolPermissions,
    workspace_root: &Path,
) -> AcpPolicyVerdict {
    let kind = req.kind.trim().to_ascii_lowercase();
    let is_write_kind = matches!(kind.as_str(), "edit" | "delete" | "move");
    let is_read_kind = matches!(kind.as_str(), "read" | "search" | "think");

    if kind == "execute" && perms.shell_exec == PermissionMode::Deny {
        return AcpPolicyVerdict::PolicyDeny("Shell commands are disabled for this bot.".into());
    }
    if is_write_kind && perms.write_files == PermissionMode::Deny {
        return AcpPolicyVerdict::PolicyDeny("File writes are disabled for this bot.".into());
    }
    if kind == "fetch" && !perms.network {
        return AcpPolicyVerdict::PolicyDeny("Web access is disabled for this bot.".into());
    }

    for loc in &req.locations {
        if !location_inside_workspace(workspace_root, loc) {
            return AcpPolicyVerdict::PolicyDeny(format!(
                "Requested path '{loc}' is outside this bot's approved workspace."
            ));
        }
    }

    if is_read_kind {
        if kind != "think" && !perms.read_files {
            return AcpPolicyVerdict::PolicyDeny("File reads are disabled for this bot.".into());
        }
        return AcpPolicyVerdict::AllowWorkspaceRead;
    }

    AcpPolicyVerdict::RequireApproval
}

fn parse_permission_request(params: &Value) -> AcpPermissionRequest {
    let tool_call = params.get("toolCall").unwrap_or(params);
    let tool_call_id = tool_call
        .get("toolCallId")
        .or_else(|| params.get("toolCallId"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = tool_call
        .get("title")
        .or_else(|| tool_call.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let kind = tool_call
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("other")
        .to_string();
    let raw_input = tool_call
        .get("rawInput")
        .or_else(|| tool_call.get("arguments"))
        .cloned()
        .unwrap_or(Value::Null);

    let mut locations = Vec::new();
    if let Some(arr) = tool_call.get("locations").and_then(Value::as_array) {
        for item in arr {
            if let Some(p) = item.get("path").and_then(Value::as_str) {
                locations.push(p.to_string());
            } else if let Some(p) = item.as_str() {
                locations.push(p.to_string());
            }
        }
    }

    let mut options = Vec::new();
    if let Some(arr) = params.get("options").and_then(Value::as_array) {
        for item in arr {
            let option_id = item
                .get("optionId")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let opt_kind = item
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !option_id.is_empty() {
                options.push(AcpPermissionOption {
                    option_id,
                    name,
                    kind: opt_kind,
                });
            }
        }
    }

    AcpPermissionRequest {
        tool_call_id,
        title,
        kind,
        raw_input,
        locations,
        options,
    }
}

fn spawn_stderr_collector(stderr: Option<tokio::process::ChildStderr>) -> Arc<Mutex<String>> {
    let buf = Arc::new(Mutex::new(String::new()));
    if let Some(mut err) = stderr {
        let buf_bg = Arc::clone(&buf);
        tokio::spawn(async move {
            let mut chunk = [0u8; 1024];
            while let Ok(n) = err.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&chunk[..n]);
                let mut guard = buf_bg.lock().await;
                guard.push_str(&text);
                if guard.len() > MAX_ACP_STDERR_BYTES {
                    let drop_at = guard.len() - MAX_ACP_STDERR_BYTES;
                    let safe_at = guard
                        .char_indices()
                        .find(|(i, _)| *i >= drop_at)
                        .map(|(i, _)| i)
                        .unwrap_or(guard.len());
                    guard.drain(..safe_at);
                }
            }
        });
    }
    buf
}

async fn write_json_line(
    stdin: &mut tokio::process::ChildStdin,
    payload: &Value,
) -> Result<(), CoreError> {
    let mut line = serde_json::to_vec(payload)
        .map_err(|e| CoreError::Validation(format!("Failed to serialize ACP message: {e}")))?;
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|e| CoreError::Provider {
            provider: "acp".to_string(),
            message: format!("Failed writing to ACP CLI process: {e}"),
        })?;
    stdin.flush().await.map_err(|e| CoreError::Provider {
        provider: "acp".to_string(),
        message: format!("Failed flushing ACP CLI stdin: {e}"),
    })
}

async fn read_json_line_bounded(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    line_buf: &mut Vec<u8>,
) -> Result<Option<Value>, CoreError> {
    line_buf.clear();
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf().await.map_err(|e| CoreError::Provider {
            provider: "acp".to_string(),
            message: format!("Failed reading ACP CLI output: {e}"),
        })?;
        if available.is_empty() {
            if line_buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            total += take;
            if total > MAX_ACP_LINE_BYTES {
                return Err(CoreError::Provider {
                    provider: "acp".to_string(),
                    message: "ACP CLI emitted an oversized JSON-RPC line.".to_string(),
                });
            }
            line_buf.extend_from_slice(&available[..take]);
            reader.consume(take);
            break;
        } else {
            let len = available.len();
            total += len;
            if total > MAX_ACP_LINE_BYTES {
                return Err(CoreError::Provider {
                    provider: "acp".to_string(),
                    message: "ACP CLI emitted an oversized JSON-RPC line.".to_string(),
                });
            }
            line_buf.extend_from_slice(available);
            reader.consume(len);
        }
    }

    let trimmed = String::from_utf8_lossy(line_buf).trim().to_string();
    if trimmed.is_empty() {
        return Ok(Some(Value::Null));
    }
    serde_json::from_str::<Value>(&trimmed)
        .map(Some)
        .map_err(|e| CoreError::Provider {
            provider: "acp".to_string(),
            message: format!("ACP CLI emitted invalid JSON-RPC: {e}"),
        })
}

async fn read_rpc_response(
    target_id: i64,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    line_buf: &mut Vec<u8>,
    stderr_buf: &Arc<Mutex<String>>,
    provider: &str,
) -> Result<Value, CoreError> {
    loop {
        let Some(msg) = read_json_line_bounded(reader, line_buf).await? else {
            let err_tail = stderr_buf.lock().await.trim().to_string();
            let detail = if err_tail.is_empty() {
                "ACP CLI exited before responding.".to_string()
            } else {
                format!("ACP CLI exited before responding: {err_tail}")
            };
            return Err(CoreError::Provider {
                provider: provider.to_string(),
                message: detail,
            });
        };
        if msg.is_null() {
            continue;
        }
        if msg.get("id").and_then(Value::as_i64) == Some(target_id)
            && msg.get("method").is_none()
        {
            return Ok(msg);
        }
    }
}

/// Checks whether an ACP CLI binary is installed and responds to `initialize`.
pub async fn check_acp_health(
    provider: &str,
    override_cfg: Option<&AcpAgentOverride>,
    configured_models: &[String],
) -> Result<ProviderHealth, CoreError> {
    let preset = acp_preset(provider).ok_or_else(|| {
        CoreError::Validation(format!("Unsupported ACP provider '{provider}'."))
    })?;
    let base_url = format!("acp://{}", preset.provider_id);
    let (_cmd, args, _is_ov, resolved) = resolve_preset_command(preset, override_cfg);
    let models = if configured_models.is_empty() {
        vec!["default".to_string()]
    } else {
        configured_models.to_vec()
    };

    let Some(exe) = resolved else {
        return Ok(ProviderHealth {
            provider: preset.provider_id.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: format!("{} is not installed or not in PATH.", preset.display_name),
            models,
            requires_api_key: false,
            has_api_key: false,
            key_source: "cli".to_string(),
            error_kind: Some(ProviderErrorKind::NotReachable),
            recovery_hint: Some(preset.install_hint.to_string()),
        });
    };

    let cwd = std::env::temp_dir();
    let mut command = build_acp_command(&exe, &args, &cwd)?;
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Ok(ProviderHealth {
                provider: preset.provider_id.to_string(),
                base_url,
                available: false,
                auth_error: false,
                status_message: format!("Could not start '{}': {e}", exe.display()),
                models,
                requires_api_key: false,
                has_api_key: false,
                key_source: "cli".to_string(),
                error_kind: Some(ProviderErrorKind::NotReachable),
                recovery_hint: Some(preset.install_hint.to_string()),
            });
        }
    };

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: "ACP CLI stdin unavailable.".to_string(),
        });
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: "ACP CLI stdout unavailable.".to_string(),
        });
    };
    let stderr_buf = spawn_stderr_collector(child.stderr.take());
    let mut reader = BufReader::new(stdout);
    let mut line_buf = Vec::new();

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": format_acp_init_params()
    });
    if let Err(e) = write_json_line(&mut stdin, &init_req).await {
        let _ = child.kill().await;
        return Ok(ProviderHealth {
            provider: preset.provider_id.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: e.to_string(),
            models,
            requires_api_key: false,
            has_api_key: false,
            key_source: "cli".to_string(),
            error_kind: Some(ProviderErrorKind::NotReachable),
            recovery_hint: Some(preset.install_hint.to_string()),
        });
    }

    let resp = tokio::time::timeout(
        ACP_INIT_TIMEOUT,
        read_rpc_response(1, &mut reader, &mut line_buf, &stderr_buf, preset.provider_id),
    )
    .await;
    drop(stdin);
    let _ = child.kill().await;

    match resp {
        Ok(Ok(msg)) => {
            if let Some(err) = msg.get("error") {
                let auth_err = is_auth_error(err);
                return Ok(ProviderHealth {
                    provider: preset.provider_id.to_string(),
                    base_url,
                    available: false,
                    auth_error: auth_err,
                    status_message: extract_rpc_error_message(err),
                    models,
                    requires_api_key: false,
                    has_api_key: false,
                    key_source: "cli".to_string(),
                    error_kind: Some(if auth_err {
                        ProviderErrorKind::InvalidKey
                    } else {
                        ProviderErrorKind::ServerError
                    }),
                    recovery_hint: Some(if auth_err {
                        preset.login_hint.to_string()
                    } else {
                        preset.install_hint.to_string()
                    }),
                });
            }
            let result = msg.get("result").unwrap_or(&Value::Null);
            let agent_name = result
                .pointer("/agentInfo/name")
                .or_else(|| result.pointer("/serverInfo/name"))
                .and_then(Value::as_str)
                .unwrap_or(preset.display_name);
            let agent_ver = result
                .pointer("/agentInfo/version")
                .or_else(|| result.pointer("/serverInfo/version"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let suffix = if agent_ver.is_empty() {
                String::new()
            } else {
                format!(" v{agent_ver}")
            };
            Ok(ProviderHealth {
                provider: preset.provider_id.to_string(),
                base_url,
                available: true,
                auth_error: false,
                status_message: format!(
                    "CLI ready ({agent_name}{suffix}) — uses your local CLI login"
                ),
                models,
                requires_api_key: false,
                has_api_key: false,
                key_source: "cli".to_string(),
                error_kind: None,
                recovery_hint: None,
            })
        }
        Ok(Err(err)) => Ok(ProviderHealth {
            provider: preset.provider_id.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: err.to_string(),
            models,
            requires_api_key: false,
            has_api_key: false,
            key_source: "cli".to_string(),
            error_kind: Some(ProviderErrorKind::NotReachable),
            recovery_hint: Some(preset.install_hint.to_string()),
        }),
        Err(_) => Ok(ProviderHealth {
            provider: preset.provider_id.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: format!("{} timed out during ACP initialize.", preset.display_name),
            models,
            requires_api_key: false,
            has_api_key: false,
            key_source: "cli".to_string(),
            error_kind: Some(ProviderErrorKind::Timeout),
            recovery_hint: Some(preset.install_hint.to_string()),
        }),
    }
}

/// Formats WiskBot's prepared context messages into one self-contained prompt string
/// for a clean per-turn ACP session, preserving room isolation from `prepare_chat` / `begin_room_turn`.
pub fn format_acp_prompt_text(messages: &[ProviderMessage]) -> String {
    let mut system_parts = Vec::new();
    let mut history_parts = Vec::new();
    let mut last_user = String::new();

    for (idx, msg) in messages.iter().enumerate() {
        let is_last = idx + 1 == messages.len();
        match msg.role {
            ChatRole::System => {
                if !msg.content.trim().is_empty() {
                    system_parts.push(msg.content.trim().to_string());
                }
            }
            ChatRole::User if is_last => {
                last_user = msg.content.trim().to_string();
            }
            ChatRole::User => {
                if !msg.content.trim().is_empty() {
                    history_parts.push(format!("User: {}", msg.content.trim()));
                }
            }
            ChatRole::Assistant => {
                if !msg.content.trim().is_empty() {
                    history_parts.push(format!("Assistant: {}", msg.content.trim()));
                }
            }
        }
    }

    let mut sections = Vec::new();
    if !system_parts.is_empty() {
        sections.push(format!(
            "[System Instructions]\n{}",
            system_parts.join("\n\n")
        ));
    }
    if !history_parts.is_empty() {
        sections.push(format!(
            "[Conversation History]\n{}",
            history_parts.join("\n\n")
        ));
    }
    if !last_user.is_empty() {
        sections.push(format!("[Current Request]\n{last_user}"));
    }
    sections.join("\n\n")
}

async fn handle_client_fs_read(
    params: &Value,
    perms: &ToolPermissions,
    workspace_root: &Path,
) -> Result<Value, (i64, String)> {
    if !perms.read_files {
        return Err((-32001, "File reads are disabled for this bot.".to_string()));
    }
    let raw_path = params
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let scoped = resolve_scoped_path(workspace_root, raw_path, true, false)
        .map_err(|e| (-32001, e.to_string()))?;
    let meta = tokio::fs::metadata(&scoped)
        .await
        .map_err(|e| (-32002, format!("Cannot access file: {e}")))?;
    if meta.len() > MAX_ACP_READ_BYTES as u64 {
        return Err((
            -32002,
            format!("File exceeds ACP read limit ({MAX_ACP_READ_BYTES} bytes)."),
        ));
    }
    let bytes = tokio::fs::read(&scoped)
        .await
        .map_err(|e| (-32002, format!("Failed to read file: {e}")))?;
    let content = String::from_utf8_lossy(&bytes).to_string();
    Ok(json!({ "content": content }))
}

#[allow(clippy::too_many_arguments)]
async fn handle_client_fs_write(
    params: &Value,
    perms: &ToolPermissions,
    workspace_root: &Path,
    callbacks: &dyn AcpTurnCallbacks,
    tool_records: &mut Vec<ToolCallRecord>,
) -> Result<Value, (i64, String)> {
    if perms.write_files == PermissionMode::Deny {
        return Err((-32001, "File writes are disabled for this bot.".to_string()));
    }
    let raw_path = params
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let content = params
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, "fs/write_text_file requires string 'content'.".to_string()))?;
    if content.len() > MAX_ACP_WRITE_BYTES {
        return Err((
            -32002,
            format!("Content exceeds ACP write limit ({MAX_ACP_WRITE_BYTES} bytes)."),
        ));
    }

    let scoped = match resolve_scoped_path(workspace_root, raw_path, false, true) {
        Ok(p) => p,
        Err(e) => {
            let req = AcpPermissionRequest {
                tool_call_id: format!("fs_write_{}", tool_records.len() + 1),
                title: format!("Write {raw_path}"),
                kind: "edit".to_string(),
                raw_input: json!({ "path": raw_path, "bytes": content.len() }),
                locations: vec![raw_path.to_string()],
                options: Vec::new(),
            };
            callbacks.on_policy_deny(&req, &e.to_string());
            return Err((-32001, e.to_string()));
        }
    };

    let req = AcpPermissionRequest {
        tool_call_id: format!("fs_write_{}", tool_records.len() + 1),
        title: format!("Write {} ({} bytes)", scoped.display(), content.len()),
        kind: "edit".to_string(),
        raw_input: json!({
            "path": scoped.display().to_string(),
            "bytes": content.len(),
            "preview": content.chars().take(300).collect::<String>(),
        }),
        locations: vec![scoped.display().to_string()],
        options: Vec::new(),
    };
    let decision = callbacks.request_approval(req.clone()).await;
    match decision {
        AcpPermissionDecision::AllowOnce => {
            write_string_safely(&scoped, content).map_err(|e| (-32002, e.to_string()))?;
            let preview = req.preview();
            tool_records.push(ToolCallRecord {
                id: req.tool_call_id,
                tool: "acp:edit".to_string(),
                arguments_preview: preview,
                risk_level: ToolRiskLevel::Medium,
                decision: ApprovalOutcome::ApprovedOnce,
                ok: true,
                output: format!("Wrote {} bytes to {}", content.len(), scoped.display()),
            });
            Ok(json!({}))
        }
        AcpPermissionDecision::RejectOnce { reason } => {
            let msg = reason.unwrap_or_else(|| "User rejected file write.".to_string());
            let preview = req.preview();
            tool_records.push(ToolCallRecord {
                id: req.tool_call_id,
                tool: "acp:edit".to_string(),
                arguments_preview: preview,
                risk_level: ToolRiskLevel::Medium,
                decision: ApprovalOutcome::Denied,
                ok: false,
                output: msg.clone(),
            });
            Err((-32001, msg))
        }
        AcpPermissionDecision::Cancelled => Err((-32001, "Cancelled.".to_string())),
    }
}

/// Executes a single clean per-turn ACP prompt subprocess against `workspace_root`.
pub async fn run_acp_prompt(
    provider: &str,
    override_cfg: Option<&AcpAgentOverride>,
    workspace_root: &Path,
    perms: &ToolPermissions,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    callbacks: &dyn AcpTurnCallbacks,
) -> Result<AcpRunResult, CoreError> {
    let preset = acp_preset(provider).ok_or_else(|| {
        CoreError::Validation(format!("Unsupported ACP provider '{provider}'."))
    })?;
    let (_cmd, args, _is_ov, resolved) = resolve_preset_command(preset, override_cfg);
    let Some(exe) = resolved else {
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: format!(
                "{} is not installed or not in PATH. {}",
                preset.display_name, preset.install_hint
            ),
        });
    };

    if !workspace_root.is_dir() {
        return Err(CoreError::Validation(format!(
            "Bot workspace directory does not exist: {}",
            workspace_root.display()
        )));
    }

    let mut command = build_acp_command(&exe, &args, workspace_root)?;
    let mut child = command.spawn().map_err(|e| CoreError::Provider {
        provider: preset.provider_id.to_string(),
        message: format!("Failed to start '{}': {e}", exe.display()),
    })?;

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: "ACP CLI stdin unavailable.".to_string(),
        });
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: "ACP CLI stdout unavailable.".to_string(),
        });
    };
    let stderr_buf = spawn_stderr_collector(child.stderr.take());
    let mut reader = BufReader::new(stdout);
    let mut line_buf = Vec::new();

    // 1. initialize
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": format_acp_init_params()
    });
    if let Err(e) = write_json_line(&mut stdin, &init_req).await {
        let _ = child.kill().await;
        return Err(e);
    }
    let init_resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            return Err(CoreError::Cancelled);
        }
        res = tokio::time::timeout(
            ACP_INIT_TIMEOUT,
            read_rpc_response(1, &mut reader, &mut line_buf, &stderr_buf, preset.provider_id),
        ) => res,
    };
    let init_msg = match init_resp {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => {
            let _ = child.kill().await;
            return Err(e);
        }
        Err(_) => {
            let _ = child.kill().await;
            return Err(CoreError::Provider {
                provider: preset.provider_id.to_string(),
                message: format!("{} timed out during ACP initialize.", preset.display_name),
            });
        }
    };
    if let Some(err) = init_msg.get("error") {
        let _ = child.kill().await;
        let msg = extract_rpc_error_message(err);
        let hint = if is_auth_error(err) {
            format!(" {}", preset.login_hint)
        } else {
            String::new()
        };
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: format!("{msg}{hint}"),
        });
    }

    // 2. session/new
    let session_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "session/new",
        "params": {
            "cwd": workspace_root.display().to_string(),
            "mcpServers": []
        }
    });
    if let Err(e) = write_json_line(&mut stdin, &session_req).await {
        let _ = child.kill().await;
        return Err(e);
    }
    let sess_resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            return Err(CoreError::Cancelled);
        }
        res = tokio::time::timeout(
            ACP_SESSION_TIMEOUT,
            read_rpc_response(2, &mut reader, &mut line_buf, &stderr_buf, preset.provider_id),
        ) => res,
    };
    let sess_msg = match sess_resp {
        Ok(Ok(m)) => m,
        Ok(Err(e)) => {
            let _ = child.kill().await;
            return Err(e);
        }
        Err(_) => {
            let _ = child.kill().await;
            return Err(CoreError::Provider {
                provider: preset.provider_id.to_string(),
                message: format!("{} timed out creating ACP session.", preset.display_name),
            });
        }
    };
    if let Some(err) = sess_msg.get("error") {
        let _ = child.kill().await;
        let msg = extract_rpc_error_message(err);
        let hint = if is_auth_error(err) {
            format!(" {}", preset.login_hint)
        } else {
            String::new()
        };
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: format!("{msg}{hint}"),
        });
    }
    let Some(session_id) = sess_msg
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    else {
        let _ = child.kill().await;
        return Err(CoreError::Provider {
            provider: preset.provider_id.to_string(),
            message: "ACP CLI did not return a sessionId.".to_string(),
        });
    };

    // 3. session/prompt
    let prompt_text = format_acp_prompt_text(messages);
    let prompt_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "session/prompt",
        "params": {
            "sessionId": session_id,
            "prompt": [{ "type": "text", "text": prompt_text }]
        }
    });
    if let Err(e) = write_json_line(&mut stdin, &prompt_req).await {
        let _ = child.kill().await;
        return Err(e);
    }

    let mut final_text = String::new();
    let mut tool_records: Vec<ToolCallRecord> = Vec::new();
    let mut tool_order: HashMap<String, usize> = HashMap::new();
    let deadline = tokio::time::Instant::now() + ACP_TURN_TIMEOUT;

    let stop_reason = loop {
        let msg = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = write_json_line(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/cancel",
                        "params": { "sessionId": session_id }
                    }),
                ).await;
                let _ = tokio::time::timeout(ACP_CANCEL_GRACE, child.wait()).await;
                let _ = child.kill().await;
                return Err(CoreError::Cancelled);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.kill().await;
                return Err(CoreError::Provider {
                    provider: preset.provider_id.to_string(),
                    message: format!("{} timed out waiting for a response.", preset.display_name),
                });
            }
            line = read_json_line_bounded(&mut reader, &mut line_buf) => {
                match line {
                    Ok(Some(v)) => v,
                    Ok(None) => {
                        let tail = stderr_buf.lock().await.trim().to_string();
                        let _ = child.kill().await;
                        let detail = if tail.is_empty() {
                            "ACP CLI exited before finishing the turn.".to_string()
                        } else {
                            format!("ACP CLI exited before finishing the turn: {tail}")
                        };
                        return Err(CoreError::Provider {
                            provider: preset.provider_id.to_string(),
                            message: detail,
                        });
                    }
                    Err(e) => {
                        let _ = child.kill().await;
                        return Err(e);
                    }
                }
            }
        };

        if msg.is_null() {
            continue;
        }

        // Response to our session/prompt request
        if msg.get("id").and_then(Value::as_i64) == Some(3) && msg.get("method").is_none() {
            if let Some(err) = msg.get("error") {
                let _ = child.kill().await;
                let text = extract_rpc_error_message(err);
                let hint = if is_auth_error(err) {
                    format!(" {}", preset.login_hint)
                } else {
                    String::new()
                };
                return Err(CoreError::Provider {
                    provider: preset.provider_id.to_string(),
                    message: format!("{text}{hint}"),
                });
            }
            let sr = msg
                .pointer("/result/stopReason")
                .and_then(Value::as_str)
                .unwrap_or("end_turn")
                .to_string();
            break sr;
        }

        // Incoming server-to-client request or notification
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            continue;
        };
        let params = msg.get("params").unwrap_or(&Value::Null);
        let req_id = msg.get("id").cloned();

        match method {
            "session/update" => {
                let update = params.get("update").unwrap_or(params);
                let kind = update
                    .get("sessionUpdate")
                    .or_else(|| update.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match kind {
                    "agent_message_chunk" => {
                        let chunk = update
                            .pointer("/content/text")
                            .or_else(|| update.get("text"))
                            .or_else(|| update.get("delta"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !chunk.is_empty() {
                            final_text.push_str(chunk);
                            callbacks.on_delta(StreamDelta::Text(chunk.to_string()));
                        }
                    }
                    "agent_thought_chunk" => {
                        let chunk = update
                            .pointer("/content/text")
                            .or_else(|| update.get("text"))
                            .or_else(|| update.get("delta"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !chunk.is_empty() {
                            callbacks.on_delta(StreamDelta::Reasoning(chunk.to_string()));
                        }
                    }
                    "tool_call" | "tool_call_update" => {
                        let id = update
                            .get("toolCallId")
                            .or_else(|| update.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("acp_tool")
                            .to_string();
                        let title = update
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Tool call")
                            .to_string();
                        let tkind = update
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("other")
                            .to_string();
                        let status = update
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("running")
                            .to_string();
                        let preview = update
                            .get("rawInput")
                            .map(|v| {
                                serde_json::to_string(v)
                                    .unwrap_or_default()
                                    .chars()
                                    .take(240)
                                    .collect::<String>()
                            })
                            .unwrap_or_default();
                        callbacks.on_tool_event(AcpToolEvent {
                            id: id.clone(),
                            title: title.clone(),
                            kind: tkind.clone(),
                            status: status.clone(),
                            preview: preview.clone(),
                        });
                        if let Some(&idx) = tool_order.get(&id) {
                            let rec = &mut tool_records[idx];
                            if !title.is_empty() && title != "Tool call" {
                                rec.arguments_preview = title;
                            }
                            rec.ok = status != "failed" && status != "error";
                        } else {
                            tool_order.insert(id.clone(), tool_records.len());
                            let risk_level = if matches!(tkind.as_str(), "execute" | "delete") {
                                ToolRiskLevel::High
                            } else if matches!(tkind.as_str(), "edit" | "move" | "fetch") {
                                ToolRiskLevel::Medium
                            } else {
                                ToolRiskLevel::Low
                            };
                            tool_records.push(ToolCallRecord {
                                id,
                                tool: format!("acp:{tkind}"),
                                arguments_preview: if preview.is_empty() {
                                    title
                                } else {
                                    format!("{title}\n{preview}")
                                },
                                risk_level,
                                decision: ApprovalOutcome::AutoAllowed,
                                ok: status != "failed" && status != "error",
                                output: status,
                            });
                        }
                    }
                    _ => {}
                }
            }
            "session/request_permission" => {
                if let Some(id) = req_id {
                    let parsed = parse_permission_request(params);
                    let decision = match classify_acp_permission_request(
                        &parsed,
                        perms,
                        workspace_root,
                    ) {
                        AcpPolicyVerdict::AllowWorkspaceRead => AcpPermissionDecision::AllowOnce,
                        AcpPolicyVerdict::PolicyDeny(reason) => {
                            callbacks.on_policy_deny(&parsed, &reason);
                            tool_records.push(ToolCallRecord {
                                id: if parsed.tool_call_id.is_empty() {
                                    format!("acp_deny_{}", tool_records.len() + 1)
                                } else {
                                    parsed.tool_call_id.clone()
                                },
                                tool: format!("acp:{}", parsed.kind),
                                arguments_preview: parsed.preview(),
                                risk_level: ToolRiskLevel::High,
                                decision: ApprovalOutcome::Blocked,
                                ok: false,
                                output: reason.clone(),
                            });
                            AcpPermissionDecision::RejectOnce {
                                reason: Some(reason),
                            }
                        }
                        AcpPolicyVerdict::RequireApproval => {
                            let dec = tokio::select! {
                                biased;
                                _ = cancel.cancelled() => AcpPermissionDecision::Cancelled,
                                d = callbacks.request_approval(parsed.clone()) => d,
                            };
                            if let AcpPermissionDecision::AllowOnce = &dec {
                                if let Some(&idx) = tool_order.get(&parsed.tool_call_id) {
                                    tool_records[idx].decision = ApprovalOutcome::ApprovedOnce;
                                }
                            } else if let AcpPermissionDecision::RejectOnce { reason } = &dec {
                                tool_records.push(ToolCallRecord {
                                    id: if parsed.tool_call_id.is_empty() {
                                        format!("acp_rej_{}", tool_records.len() + 1)
                                    } else {
                                        parsed.tool_call_id.clone()
                                    },
                                    tool: format!("acp:{}", parsed.kind),
                                    arguments_preview: parsed.preview(),
                                    risk_level: ToolRiskLevel::Medium,
                                    decision: ApprovalOutcome::Denied,
                                    ok: false,
                                    output: reason
                                        .clone()
                                        .unwrap_or_else(|| "Rejected by user.".to_string()),
                                });
                            }
                            dec
                        }
                    };
                    let result = build_permission_response_result(&parsed.options, &decision);
                    let reply = json!({ "jsonrpc": "2.0", "id": id, "result": result });
                    let _ = write_json_line(&mut stdin, &reply).await;
                }
            }
            "fs/read_text_file" => {
                if let Some(id) = req_id {
                    let reply = match handle_client_fs_read(params, perms, workspace_root).await {
                        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                        Err((code, message)) => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": code, "message": message }
                        }),
                    };
                    let _ = write_json_line(&mut stdin, &reply).await;
                }
            }
            "fs/write_text_file" => {
                if let Some(id) = req_id {
                    let reply = match handle_client_fs_write(
                        params,
                        perms,
                        workspace_root,
                        callbacks,
                        &mut tool_records,
                    )
                    .await
                    {
                        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                        Err((code, message)) => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": code, "message": message }
                        }),
                    };
                    let _ = write_json_line(&mut stdin, &reply).await;
                }
            }
            _ => {
                // Reply with Method Not Found so unsupported requests (e.g., terminal/*) never hang.
                if let Some(id) = req_id {
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": format!("Unsupported ACP client method '{method}'.") }
                    });
                    let _ = write_json_line(&mut stdin, &reply).await;
                }
            }
        }
    };

    drop(stdin);
    let _ = child.kill().await;

    Ok(AcpRunResult {
        text: final_text,
        tool_records,
        stop_reason,
    })
}

/// Fail-closed callbacks used by headless scheduler/workflow/daemon runs.
/// Never auto-approves sensitive actions or writes.
pub struct HeadlessAcpCallbacks {
    pub deny_reason: String,
}

impl Default for HeadlessAcpCallbacks {
    fn default() -> Self {
        Self {
            deny_reason: "Sensitive ACP actions require interactive approval in WiskBot desktop."
                .to_string(),
        }
    }
}

impl AcpTurnCallbacks for HeadlessAcpCallbacks {
    fn on_delta(&self, _delta: StreamDelta) {}
    fn on_tool_event(&self, _event: AcpToolEvent) {}
    fn on_policy_deny(&self, _req: &AcpPermissionRequest, _reason: &str) {}
    fn request_approval(&self, _req: AcpPermissionRequest) -> AcpApprovalFuture {
        let reason = self.deny_reason.clone();
        Box::pin(async move { AcpPermissionDecision::RejectOnce { reason: Some(reason) } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;

    struct TestCallbacks {
        deltas: Arc<StdMutex<Vec<StreamDelta>>>,
        denials: Arc<StdMutex<Vec<String>>>,
        approve: bool,
    }

    impl AcpTurnCallbacks for TestCallbacks {
        fn on_delta(&self, delta: StreamDelta) {
            self.deltas.lock().unwrap().push(delta);
        }
        fn on_tool_event(&self, _event: AcpToolEvent) {}
        fn on_policy_deny(&self, _req: &AcpPermissionRequest, reason: &str) {
            self.denials.lock().unwrap().push(reason.to_string());
        }
        fn request_approval(&self, _req: AcpPermissionRequest) -> AcpApprovalFuture {
            let approve = self.approve;
            Box::pin(async move {
                if approve {
                    AcpPermissionDecision::AllowOnce
                } else {
                    AcpPermissionDecision::RejectOnce {
                        reason: Some("denied by test".into()),
                    }
                }
            })
        }
    }

    fn write_mock_acp_script(dir: &Path, js: &str) -> AcpAgentOverride {
        let script = dir.join("mock_acp.js");
        std::fs::write(&script, js).unwrap();
        AcpAgentOverride {
            command: "node".to_string(),
            args: vec![script.display().to_string()],
        }
    }

    #[tokio::test]
    async fn acp_happy_path_streams_text_and_thinking_and_exits_cleanly() {
        let dir = tempdir().unwrap();
        let ov = write_mock_acp_script(
            dir.path(),
            r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (o) => process.stdout.write(JSON.stringify(o) + '\n');
rl.on('line', (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') {
    send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: 1, agentInfo: { name: 'MockCLI', version: '1.2.3' } } });
  } else if (m.method === 'session/new') {
    send({ jsonrpc: '2.0', id: m.id, result: { sessionId: 'sess_1' } });
  } else if (m.method === 'session/prompt') {
    send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'sess_1', update: { sessionUpdate: 'agent_thought_chunk', content: { text: 'thinking...' } } } });
    send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'sess_1', update: { sessionUpdate: 'agent_message_chunk', content: { text: 'Hello ' } } } });
    send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'sess_1', update: { sessionUpdate: 'agent_message_chunk', content: { text: 'from ACP!' } } } });
    send({ jsonrpc: '2.0', id: m.id, result: { stopReason: 'end_turn' } });
  }
});
"#,
        );
        let health = check_acp_health(ACP_CLAUDE_ID, Some(&ov), &[]).await.unwrap();
        assert!(health.available, "expected healthy mock ACP CLI");
        assert!(health.status_message.contains("MockCLI v1.2.3"));

        let deltas = Arc::new(StdMutex::new(Vec::new()));
        let cb = TestCallbacks {
            deltas: Arc::clone(&deltas),
            denials: Arc::new(StdMutex::new(Vec::new())),
            approve: false,
        };
        let perms = ToolPermissions::default();
        let msgs = vec![
            ProviderMessage::text(ChatRole::System, "Be helpful.".into()),
            ProviderMessage::text(ChatRole::User, "Say hi".into()),
        ];
        let res = run_acp_prompt(
            ACP_CLAUDE_ID,
            Some(&ov),
            dir.path(),
            &perms,
            &msgs,
            CancellationToken::new(),
            &cb,
        )
        .await
        .unwrap();
        assert_eq!(res.text, "Hello from ACP!");
        assert_eq!(res.stop_reason, "end_turn");
        assert!(deltas.lock().unwrap().iter().any(|d| matches!(d, StreamDelta::Reasoning(_))));
    }

    #[tokio::test]
    async fn acp_permission_gate_approves_once_never_always_and_rejects_cleanly() {
        let dir = tempdir().unwrap();
        let ov = write_mock_acp_script(
            dir.path(),
            r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (o) => process.stdout.write(JSON.stringify(o) + '\n');
let promptId = null;
rl.on('line', (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') {
    send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: 1 } });
  } else if (m.method === 'session/new') {
    send({ jsonrpc: '2.0', id: m.id, result: { sessionId: 's1' } });
  } else if (m.method === 'session/prompt') {
    promptId = m.id;
    send({
      jsonrpc: '2.0',
      id: 99,
      method: 'session/request_permission',
      params: {
        sessionId: 's1',
        toolCall: { toolCallId: 'tc1', title: 'Write notes.txt', kind: 'edit', locations: [{ path: 'notes.txt' }] },
        options: [
          { optionId: 'opt_always', name: 'Allow always', kind: 'allow_always' },
          { optionId: 'opt_once', name: 'Allow once', kind: 'allow_once' },
          { optionId: 'opt_reject', name: 'Reject', kind: 'reject_once' }
        ]
      }
    });
  } else if (m.id === 99) {
    const picked = m.result && m.result.outcome && m.result.outcome.optionId;
    send({ jsonrpc: '2.0', method: 'session/update', params: { update: { sessionUpdate: 'agent_message_chunk', content: { text: 'picked=' + picked } } } });
    send({ jsonrpc: '2.0', id: promptId, result: { stopReason: 'end_turn' } });
  }
});
"#,
        );
        let perms = ToolPermissions {
            write_files: PermissionMode::Ask,
            ..ToolPermissions::default()
        };
        let msgs = vec![ProviderMessage::text(ChatRole::User, "write file".into())];

        let approve_cb = TestCallbacks {
            deltas: Arc::new(StdMutex::new(Vec::new())),
            denials: Arc::new(StdMutex::new(Vec::new())),
            approve: true,
        };
        let ok_res = run_acp_prompt(
            ACP_GEMINI_ID,
            Some(&ov),
            dir.path(),
            &perms,
            &msgs,
            CancellationToken::new(),
            &approve_cb,
        )
        .await
        .unwrap();
        assert_eq!(ok_res.text, "picked=opt_once");

        let reject_cb = TestCallbacks {
            deltas: Arc::new(StdMutex::new(Vec::new())),
            denials: Arc::new(StdMutex::new(Vec::new())),
            approve: false,
        };
        let rej_res = run_acp_prompt(
            ACP_GEMINI_ID,
            Some(&ov),
            dir.path(),
            &perms,
            &msgs,
            CancellationToken::new(),
            &reject_cb,
        )
        .await
        .unwrap();
        assert_eq!(rej_res.text, "picked=opt_reject");
    }

    #[tokio::test]
    async fn acp_policy_denies_shell_and_outside_workspace_paths_without_prompting() {
        let dir = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let escape_target = outside.path().join("escape.txt");
        let escape_json = serde_json::to_string(&escape_target.display().to_string()).unwrap();

        let ov = write_mock_acp_script(
            dir.path(),
            &format!(
                r#"
const rl = require('readline').createInterface({{ input: process.stdin }});
const send = (o) => process.stdout.write(JSON.stringify(o) + '\n');
let promptId = null;
let results = [];
rl.on('line', (line) => {{
  const m = JSON.parse(line);
  if (m.method === 'initialize') {{
    send({{ jsonrpc: '2.0', id: m.id, result: {{ protocolVersion: 1 }} }});
  }} else if (m.method === 'session/new') {{
    send({{ jsonrpc: '2.0', id: m.id, result: {{ sessionId: 's1' }} }});
  }} else if (m.method === 'session/prompt') {{
    promptId = m.id;
    send({{
      jsonrpc: '2.0', id: 10, method: 'session/request_permission',
      params: {{
        toolCall: {{ toolCallId: 'tc_sh', title: 'Run shell', kind: 'execute' }},
        options: [{{ optionId: 'a', name: 'Allow', kind: 'allow_once' }}, {{ optionId: 'r', name: 'Reject', kind: 'reject_once' }}]
      }}
    }});
  }} else if (m.id === 10) {{
    results.push('sh=' + m.result.outcome.optionId);
    send({{
      jsonrpc: '2.0', id: 11, method: 'fs/write_text_file',
      params: {{ path: {escape_json}, content: 'pwned' }}
    }});
  }} else if (m.id === 11) {{
    results.push('fs_err=' + Boolean(m.error));
    send({{ jsonrpc: '2.0', method: 'session/update', params: {{ update: {{ sessionUpdate: 'agent_message_chunk', content: {{ text: results.join(',') }} }} }} }});
    send({{ jsonrpc: '2.0', id: promptId, result: {{ stopReason: 'end_turn' }} }});
  }}
}});
"#
            ),
        );

        let perms = ToolPermissions {
            shell_exec: PermissionMode::Deny,
            write_files: PermissionMode::Ask,
            ..ToolPermissions::default()
        };
        let denials = Arc::new(StdMutex::new(Vec::new()));
        let cb = TestCallbacks {
            deltas: Arc::new(StdMutex::new(Vec::new())),
            denials: Arc::clone(&denials),
            approve: true, // Even if callback would approve, policy must deny first!
        };
        let res = run_acp_prompt(
            ACP_OPENCODE_ID,
            Some(&ov),
            dir.path(),
            &perms,
            &[ProviderMessage::text(ChatRole::User, "test".into())],
            CancellationToken::new(),
            &cb,
        )
        .await
        .unwrap();
        assert_eq!(res.text, "sh=r,fs_err=true");
        assert!(!escape_target.exists(), "outside file must never be created");
        assert!(denials.lock().unwrap().len() >= 2);
    }

    #[tokio::test]
    async fn acp_cancellation_sends_cancel_and_terminates_child() {
        let dir = tempdir().unwrap();
        let ov = write_mock_acp_script(
            dir.path(),
            r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (o) => process.stdout.write(JSON.stringify(o) + '\n');
rl.on('line', (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') {
    send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: 1 } });
  } else if (m.method === 'session/new') {
    send({ jsonrpc: '2.0', id: m.id, result: { sessionId: 's1' } });
  } else if (m.method === 'session/cancel') {
    process.exit(0);
  }
});
"#,
        );
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            cancel_bg.cancel();
        });
        let cb = HeadlessAcpCallbacks::default();
        let err = run_acp_prompt(
            ACP_CLAUDE_ID,
            Some(&ov),
            dir.path(),
            &ToolPermissions::default(),
            &[ProviderMessage::text(ChatRole::User, "hang".into())],
            cancel,
            &cb,
        )
        .await
        .err()
        .unwrap();
        assert!(matches!(err, CoreError::Cancelled));
    }

    #[tokio::test]
    async fn acp_missing_binary_and_auth_required_return_actionable_errors() {
        let dir = tempdir().unwrap();
        let missing = AcpAgentOverride {
            command: "definitely_nonexistent_wiskbot_acp_binary_xyz".to_string(),
            args: vec![],
        };
        let health = check_acp_health(ACP_CLAUDE_ID, Some(&missing), &[])
            .await
            .unwrap();
        assert!(!health.available);
        assert_eq!(health.error_kind, Some(ProviderErrorKind::NotReachable));
        assert!(health.recovery_hint.unwrap().contains("claude-agent-acp"));

        let auth_ov = write_mock_acp_script(
            dir.path(),
            r#"
const rl = require('readline').createInterface({ input: process.stdin });
const send = (o) => process.stdout.write(JSON.stringify(o) + '\n');
rl.on('line', (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') {
    send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: 1 } });
  } else if (m.method === 'session/new') {
    send({ jsonrpc: '2.0', id: m.id, error: { code: -32000, message: 'Authentication required' } });
  }
});
"#,
        );
        let err = run_acp_prompt(
            ACP_CODEX_ID,
            Some(&auth_ov),
            dir.path(),
            &ToolPermissions::default(),
            &[ProviderMessage::text(ChatRole::User, "hi".into())],
            CancellationToken::new(),
            &HeadlessAcpCallbacks::default(),
        )
        .await
        .err()
        .unwrap();
        assert!(err.to_string().contains("codex login"), "got: {err}");
    }

    #[test]
    fn select_option_never_picks_allow_always() {
        let opts = vec![AcpPermissionOption {
            option_id: "always".into(),
            name: "Allow always".into(),
            kind: "allow_always".into(),
        }];
        assert_eq!(
            select_acp_option_id(&opts, &AcpPermissionDecision::AllowOnce),
            None
        );
    }

    #[tokio::test]
    async fn acp_routing_cloud_default_and_headless_fail_closed() {
        let dir = tempdir().unwrap();
        let pstore = crate::provider_store::ProviderStore::new(dir.path().to_path_buf());
        let saved = pstore
            .set_default_model(Some(crate::provider_store::WorkspaceDefaultModel {
                provider: ACP_CLAUDE_ID.to_string(),
                model_id: "default".to_string(),
                base_url: None,
            }))
            .unwrap()
            .unwrap();
        assert_eq!(saved.provider, ACP_CLAUDE_ID);

        let mut cfg: crate::models::BotConfig = serde_json::from_str(
            r#"{"id":"wisk","name":"Wisk","role":"Assistant","avatar_id":"wisk","model":{"inherit_workspace_default":true,"provider":"","model_id":"","temperature":0.2}}"#,
        )
        .unwrap();
        cfg.model = crate::models::ModelSettings::inherit_default(0.2);
        let route = crate::routing::resolve_model_route(
            dir.path(),
            &cfg,
            crate::models::ExecutionTarget::Local,
            None,
            None,
        )
        .unwrap();
        assert_eq!(route.provider, ACP_CLAUDE_ID);
        assert_eq!(route.api_format, Some(crate::providers::ProviderApiFormat::Acp));
        assert_eq!(route.transport, crate::routing::RouteTransport::Cloud);
        assert!(!route.requires_api_key);
        assert_eq!(route.base_url, "acp://acp_claude");

        let req_cfg = crate::routing::resolve_provider_request(
            &route,
            0.2,
            crate::models::ExecutionTarget::Local,
            |_| Ok(None),
        )
        .unwrap();
        assert_eq!(req_cfg.api_format, Some(crate::providers::ProviderApiFormat::Acp));

        // Headless callbacks must fail closed on approval requests.
        let headless_cb = HeadlessAcpCallbacks::default();
        let dec = headless_cb
            .request_approval(AcpPermissionRequest {
                tool_call_id: "t1".into(),
                title: "Delete file".into(),
                kind: "delete".into(),
                raw_input: Value::Null,
                locations: vec![],
                options: vec![],
            })
            .await;
        assert!(matches!(dec, AcpPermissionDecision::RejectOnce { .. }));
    }
}
