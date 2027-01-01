//! Local stdio MCP (Model Context Protocol, JSON-RPC 2.0) server registry and process pool.
//! Pure Rust using existing `tokio` + `serde_json` dependencies (zero extra crates).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
use crate::models::{now_rfc3339, CURRENT_SCHEMA_VERSION};
use crate::storage::{
    ensure_dir, read_optional_string_bounded, with_file_lock, write_string_safely,
};
use crate::tools::kill_process_tree;

pub const MCP_SERVERS_FILE: &str = "mcp_servers.json";
const MCP_LOCK_FILE: &str = ".mcp_servers.lock";
const MAX_MCP_FILE_BYTES: usize = 512 * 1024;
const MAX_MCP_SERVERS: usize = 32;
const MAX_MCP_ARGS: usize = 32;
const MAX_MCP_ENV: usize = 32;
const MAX_MCP_TOOL_SPECS_PER_TURN: usize = 40;
const MAX_MCP_STDERR_BYTES: usize = 4 * 1024;
const MAX_MCP_OUTPUT_CHARS: usize = 16_384;
const MCP_INIT_TIMEOUT_SECS: u64 = 20;
const MCP_LIST_TIMEOUT_SECS: u64 = 15;
const MCP_CALL_TIMEOUT_SECS: u64 = 60;
pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";
pub const MCP_PROTOCOL_FALLBACK_VERSION: &str = "2024-11-05";

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub env_secret_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub auto_approve_read_only: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServersFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

impl Default for McpServersFile {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            servers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertMcpServerRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub env_secret_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub auto_approve_read_only: bool,
}

/// Untrusted UX hints advertised by an MCP server (MCP `2025-11-25` tool annotations).
/// Never use these fields to bypass host approval policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolAnnotations {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_hint: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destructive_hint: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotent_hint: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_world_hint: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub server_id: String,
    pub server_name: String,
    pub name: String,
    pub qualified_name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(default)]
    pub read_only_hint: bool,
    #[serde(default)]
    pub annotations: McpToolAnnotations,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerTestResult {
    pub ok: bool,
    pub server_id: String,
    pub tool_count: usize,
    pub tools: Vec<McpToolInfo>,
    pub message: String,
}

fn sanitize_tool_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "tool".to_string()
    } else {
        out
    }
}

/// Builds a provider-safe qualified tool name: `mcp__<server_id>__<tool_name>`.
pub fn mcp_qualified_tool_name(server_id: &str, tool_name: &str) -> String {
    let sid = sanitize_tool_segment(server_id);
    let tname = sanitize_tool_segment(tool_name);
    let prefix = format!("mcp__{sid}__");
    let max_tool_len = 64usize.saturating_sub(prefix.len()).max(4);
    let mut suffix: String = tname.chars().take(max_tool_len).collect();
    if suffix.is_empty() {
        suffix = "tool".to_string();
    }
    format!("{prefix}{suffix}")
}

/// Parses `mcp__<server_id>__<tool_name>` back into `(server_id, tool_key)`.
pub fn parse_mcp_qualified_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server_id, tool_name) = rest.split_once("__")?;
    if server_id.is_empty() || tool_name.is_empty() {
        return None;
    }
    Some((server_id, tool_name))
}

fn slugify_server_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if (c == '-' || c == '_' || c.is_whitespace()) && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.chars().take(32).collect()
}

pub fn validate_mcp_server_id(raw: &str) -> Result<String, CoreError> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() || id.len() > 32 {
        return Err(CoreError::Validation(
            "MCP server ID must be 1–32 ASCII letters, digits, '-' or '_'.".to_string(),
        ));
    }
    if id.contains("__") {
        return Err(CoreError::Validation(
            "MCP server ID cannot contain double underscore '__'.".to_string(),
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CoreError::Validation(
            "MCP server ID must contain only lowercase letters, digits, '-' or '_'.".to_string(),
        ));
    }
    if WINDOWS_RESERVED_NAMES.contains(&id.as_str()) {
        return Err(CoreError::Validation(format!(
            "MCP server ID '{id}' is a reserved system name."
        )));
    }
    Ok(id)
}

fn validate_mcp_command(raw: &str) -> Result<String, CoreError> {
    let cmd = raw.trim();
    if cmd.is_empty() || cmd.chars().count() > 260 {
        return Err(CoreError::Validation(
            "MCP command must be non-empty and at most 260 characters.".to_string(),
        ));
    }
    if cmd
        .chars()
        .any(|c| c.is_control() || matches!(c, ';' | '|' | '&' | '>' | '<' | '`'))
    {
        return Err(CoreError::Validation(
            "MCP command cannot contain shell metacharacters or control characters.".to_string(),
        ));
    }
    Ok(cmd.to_string())
}

fn validate_mcp_args(args: &[String]) -> Result<Vec<String>, CoreError> {
    if args.len() > MAX_MCP_ARGS {
        return Err(CoreError::Validation(format!(
            "MCP server cannot have more than {MAX_MCP_ARGS} arguments."
        )));
    }
    let mut cleaned = Vec::with_capacity(args.len());
    for arg in args {
        if arg.len() > 1024 {
            return Err(CoreError::Validation(
                "MCP argument exceeds 1024 characters.".to_string(),
            ));
        }
        if arg.chars().any(|c| c == '\0' || c == '\r' || c == '\n') {
            return Err(CoreError::Validation(
                "MCP arguments cannot contain newlines or null bytes.".to_string(),
            ));
        }
        cleaned.push(arg.clone());
    }
    Ok(cleaned)
}

/// Returns `true` if an MCP environment variable key looks like a credential/secret
/// (`*TOKEN*`, `*KEY*`, `*SECRET*`, `*PASSWORD*`, `*AUTH*`).
pub fn is_secret_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    !upper.is_empty()
        && (upper.contains("TOKEN")
            || upper.contains("KEY")
            || upper.contains("SECRET")
            || upper.contains("PASSWORD")
            || upper.contains("AUTH"))
}

/// Returns sorted keys from a legacy plaintext `env` map that look like secrets and have non-empty values.
pub fn find_legacy_secret_env_keys(env: &HashMap<String, String>) -> Vec<String> {
    let mut keys: Vec<String> = env
        .iter()
        .filter(|(k, v)| is_secret_env_key(k) && !v.trim().is_empty())
        .map(|(k, _)| k.clone())
        .collect();
    keys.sort();
    keys
}

/// Validates a single MCP environment variable key name.
pub fn validate_mcp_env_key_name(raw: &str) -> Result<String, CoreError> {
    let key = raw.trim();
    let mut chars = key.chars();
    let valid_first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let valid_rest = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_first || !valid_rest || key.len() > 128 {
        return Err(CoreError::Validation(format!(
            "Invalid MCP environment variable name '{key}'."
        )));
    }
    Ok(key.to_string())
}

fn validate_mcp_env_secret_keys(keys: &[String]) -> Result<Vec<String>, CoreError> {
    if keys.len() > MAX_MCP_ENV {
        return Err(CoreError::Validation(format!(
            "MCP server cannot define more than {MAX_MCP_ENV} secret environment keys."
        )));
    }
    let mut seen = HashSet::new();
    let mut cleaned = Vec::with_capacity(keys.len());
    for raw in keys {
        let key = validate_mcp_env_key_name(raw)?;
        if seen.insert(key.clone()) {
            cleaned.push(key);
        }
    }
    cleaned.sort();
    Ok(cleaned)
}

fn validate_mcp_env(env: &HashMap<String, String>) -> Result<HashMap<String, String>, CoreError> {
    if env.len() > MAX_MCP_ENV {
        return Err(CoreError::Validation(format!(
            "MCP server cannot define more than {MAX_MCP_ENV} environment variables."
        )));
    }
    let mut cleaned = HashMap::with_capacity(env.len());
    for (k, v) in env {
        let key = validate_mcp_env_key_name(k)?;
        if v.chars().any(|c| c == '\0' || c == '\r' || c == '\n') || v.len() > 2048 {
            return Err(CoreError::Validation(format!(
                "Invalid value for MCP environment variable '{key}'."
            )));
        }
        cleaned.insert(key, v.clone());
    }
    Ok(cleaned)
}

fn normalize_input_schema(raw: Option<&Value>) -> Value {
    match raw {
        Some(v @ Value::Object(map)) if map.contains_key("type") => v.clone(),
        Some(Value::Object(map)) => {
            let mut next = map.clone();
            next.entry("type".to_string())
                .or_insert_with(|| json!("object"));
            next.entry("properties".to_string())
                .or_insert_with(|| json!({}));
            Value::Object(next)
        }
        _ => json!({ "type": "object", "properties": {} }),
    }
}

/// Persistent local registry backed by `<data_dir>/mcp_servers.json`.
#[derive(Debug, Clone)]
pub struct McpStore {
    data_dir: PathBuf,
    file_path: PathBuf,
    lock_path: PathBuf,
}

impl McpStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let file_path = data_dir.join(MCP_SERVERS_FILE);
        let lock_path = data_dir.join(MCP_LOCK_FILE);
        Self {
            data_dir,
            file_path,
            lock_path,
        }
    }

    pub fn load(&self) -> Result<McpServersFile, CoreError> {
        let Some(raw) = read_optional_string_bounded(&self.file_path, MAX_MCP_FILE_BYTES)? else {
            return Ok(McpServersFile::default());
        };
        if raw.trim().is_empty() {
            return Ok(McpServersFile::default());
        }
        serde_json::from_str::<McpServersFile>(&raw).map_err(|e| CoreError::InvalidJson {
            file: MCP_SERVERS_FILE.to_string(),
            message: e.to_string(),
        })
    }

    fn write_unlocked(&self, data: &McpServersFile) -> Result<(), CoreError> {
        ensure_dir(&self.data_dir)?;
        let json = serde_json::to_string_pretty(data).map_err(|e| CoreError::InvalidJson {
            file: MCP_SERVERS_FILE.to_string(),
            message: e.to_string(),
        })?;
        write_string_safely(&self.file_path, &format!("{json}\n"))
    }

    pub fn list_servers(&self) -> Result<Vec<McpServerConfig>, CoreError> {
        Ok(self.load()?.servers)
    }

    pub fn get_server(&self, server_id: &str) -> Result<Option<McpServerConfig>, CoreError> {
        let trimmed = server_id.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let data = self.load()?;
        Ok(data.servers.into_iter().find(|s| s.id == trimmed))
    }

    pub fn upsert_server(&self, req: UpsertMcpServerRequest) -> Result<McpServerConfig, CoreError> {
        let name = req.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(|c| c.is_control()) {
            return Err(CoreError::Validation(
                "MCP server name must be 1–64 printable characters.".to_string(),
            ));
        }
        let command = validate_mcp_command(&req.command)?;
        let args = validate_mcp_args(&req.args)?;
        let env = validate_mcp_env(&req.env)?;
        let env_secret_keys = validate_mcp_env_secret_keys(&req.env_secret_keys)?;
        let candidate_id = match req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => validate_mcp_server_id(explicit)?,
            None => {
                let slug = slugify_server_id(&name);
                validate_mcp_server_id(if slug.is_empty() { "server" } else { &slug })?
            }
        };

        ensure_dir(&self.data_dir)?;
        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let now = now_rfc3339();
            if let Some(existing) = data.servers.iter_mut().find(|s| s.id == candidate_id) {
                existing.name = name;
                existing.command = command;
                existing.args = args;
                existing.env = env;
                existing.env_secret_keys = env_secret_keys;
                existing.enabled = req.enabled;
                existing.auto_approve_read_only = req.auto_approve_read_only;
                existing.updated_at = now;
                let saved = existing.clone();
                self.write_unlocked(&data)?;
                return Ok(saved);
            }
            if data.servers.len() >= MAX_MCP_SERVERS {
                return Err(CoreError::Validation(format!(
                    "Maximum of {MAX_MCP_SERVERS} MCP servers reached."
                )));
            }
            let created = McpServerConfig {
                id: candidate_id,
                name,
                command,
                args,
                env,
                env_secret_keys,
                enabled: req.enabled,
                auto_approve_read_only: req.auto_approve_read_only,
                created_at: now.clone(),
                updated_at: now,
            };
            data.servers.push(created.clone());
            self.write_unlocked(&data)?;
            Ok(created)
        })
    }

    pub fn set_enabled(&self, server_id: &str, enabled: bool) -> Result<McpServerConfig, CoreError> {
        let id = validate_mcp_server_id(server_id)?;
        ensure_dir(&self.data_dir)?;
        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let Some(existing) = data.servers.iter_mut().find(|s| s.id == id) else {
                return Err(CoreError::Validation(format!("MCP server '{id}' not found")));
            };
            existing.enabled = enabled;
            existing.updated_at = now_rfc3339();
            let saved = existing.clone();
            self.write_unlocked(&data)?;
            Ok(saved)
        })
    }

    pub fn delete_server(&self, server_id: &str) -> Result<bool, CoreError> {
        let id = validate_mcp_server_id(server_id)?;
        ensure_dir(&self.data_dir)?;
        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let before = data.servers.len();
            data.servers.retain(|s| s.id != id);
            let removed = data.servers.len() < before;
            if removed {
                self.write_unlocked(&data)?;
            }
            Ok(removed)
        })
    }
}

/// Resolves bare executable names like `npx`, `uvx`, `node`, `python` safely on Windows
/// (finding `.exe` / `.cmd` / `.bat` in `PATH` without invoking `cmd.exe /C`).
fn resolve_mcp_executable(command: &str) -> PathBuf {
    let raw = Path::new(command);
    if raw.components().count() > 1 || raw.is_absolute() {
        return raw.to_path_buf();
    }

    #[cfg(windows)]
    {
        if raw.extension().is_none() {
            if let Some(path_var) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&path_var) {
                    for ext in ["exe", "cmd", "bat"] {
                        let candidate = dir.join(format!("{command}.{ext}"));
                        if candidate.is_file() {
                            return candidate;
                        }
                    }
                }
            }
        }
    }

    PathBuf::from(command)
}

fn apply_safe_mcp_env(cmd: &mut Command, extra: &HashMap<String, String>) {
    cmd.env_clear();
    const ALLOW_VARS: &[&str] = &[
        "PATH",
        "SYSTEMROOT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "PATHEXT",
        "WINDIR",
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "HOMEDRIVE",
        "HOMEPATH",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "NODE_PATH",
        "NPM_CONFIG_CACHE",
        "PLAYWRIGHT_BROWSERS_PATH",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "LANG",
        "LC_ALL",
    ];
    for key in ALLOW_VARS {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
}

struct McpSession {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<StdMutex<String>>,
    next_id: u64,
    server_id: String,
}

impl McpSession {
    async fn spawn_and_init(
        server: &McpServerConfig,
        secret_env: &HashMap<String, String>,
        cancel: CancellationToken,
    ) -> Result<Self, CoreError> {
        let exe = resolve_mcp_executable(&server.command);
        let mut cmd = Command::new(&exe);
        cmd.args(&server.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut merged_env = server.env.clone();
        for (k, v) in secret_env {
            merged_env.insert(k.clone(), v.clone());
        }
        apply_safe_mcp_env(&mut cmd, &merged_env);

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        {
            cmd.process_group(0);
        }

        let mut child = cmd.spawn().map_err(|e| {
            CoreError::Validation(format!(
                "Failed to launch MCP server '{}' ({}): {e}",
                server.name,
                exe.display()
            ))
        })?;

        let stdin = child.stdin.take().ok_or_else(|| {
            CoreError::Validation(format!("MCP server '{}' has no stdin pipe", server.name))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            CoreError::Validation(format!("MCP server '{}' has no stdout pipe", server.name))
        })?;
        let stderr_tail = Arc::new(StdMutex::new(String::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let tail_clone = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    match stderr.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let chunk = String::from_utf8_lossy(&buf[..n]);
                            if let Ok(mut guard) = tail_clone.lock() {
                                guard.push_str(&chunk);
                                if guard.len() > MAX_MCP_STDERR_BYTES {
                                    let drop_to = guard.len() - MAX_MCP_STDERR_BYTES;
                                    let mut safe_idx = drop_to;
                                    while !guard.is_char_boundary(safe_idx) {
                                        safe_idx += 1;
                                    }
                                    guard.drain(..safe_idx);
                                }
                            }
                        }
                    }
                }
            });
        }

        let mut session = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            stderr_tail,
            next_id: 1,
            server_id: server.id.clone(),
        };

        let make_init_params = |version: &str| {
            json!({
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": {
                    "name": "WiskBot",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            })
        };

        let init_res = session
            .send_request(
                "initialize",
                make_init_params(MCP_PROTOCOL_VERSION),
                Duration::from_secs(MCP_INIT_TIMEOUT_SECS),
                &cancel,
            )
            .await;

        if let Err(err) = init_res {
            let should_fallback = matches!(
                &err,
                CoreError::Validation(msg) if msg.starts_with("MCP error from")
            );
            if should_fallback {
                if let Err(fallback_err) = session
                    .send_request(
                        "initialize",
                        make_init_params(MCP_PROTOCOL_FALLBACK_VERSION),
                        Duration::from_secs(MCP_INIT_TIMEOUT_SECS),
                        &cancel,
                    )
                    .await
                {
                    session.shutdown().await;
                    return Err(fallback_err);
                }
            } else {
                session.shutdown().await;
                return Err(err);
            }
        }

        let _ = session
            .send_notification("notifications/initialized", json!({}))
            .await;

        Ok(session)
    }

    fn stderr_snippet(&self) -> String {
        self.stderr_tail
            .lock()
            .map(|g| g.trim().to_string())
            .unwrap_or_default()
    }

    async fn send_notification(&mut self, method: &str, params: Value) -> Result<(), CoreError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&payload)
            .map_err(|e| CoreError::Validation(format!("MCP serialize error: {e}")))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| CoreError::Validation(format!("MCP write failed: {e}")))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| CoreError::Validation(format!("MCP flush failed: {e}")))?;
        Ok(())
    }

    async fn send_request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<Value, CoreError> {
        let req_id = self.next_id;
        self.next_id += 1;

        let payload = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        });
        let mut wire = serde_json::to_string(&payload)
            .map_err(|e| CoreError::Validation(format!("MCP serialize error: {e}")))?;
        wire.push('\n');

        self.stdin
            .write_all(wire.as_bytes())
            .await
            .map_err(|e| CoreError::Validation(format!("MCP write failed: {e}")))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| CoreError::Validation(format!("MCP flush failed: {e}")))?;

        let deadline = tokio::time::Instant::now() + timeout;
        let mut line = String::new();
        loop {
            line.clear();
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(CoreError::Validation(format!(
                    "MCP server '{}' timed out waiting for '{method}'",
                    self.server_id
                )));
            }
            let read_res = tokio::select! {
                _ = cancel.cancelled() => return Err(CoreError::Cancelled),
                _ = tokio::time::sleep(remaining) => {
                    return Err(CoreError::Validation(format!(
                        "MCP server '{}' timed out waiting for '{method}'",
                        self.server_id
                    )));
                }
                r = self.stdout.read_line(&mut line) => r,
            };
            let n = read_res.map_err(|e| {
                CoreError::Validation(format!("MCP read failed for '{}': {e}", self.server_id))
            })?;
            if n == 0 {
                let err_tail = self.stderr_snippet();
                let suffix = if err_tail.is_empty() {
                    String::new()
                } else {
                    format!(" ({err_tail})")
                };
                return Err(CoreError::Validation(format!(
                    "MCP server '{}' exited unexpectedly{suffix}",
                    self.server_id
                )));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let matches_id = msg.get("id").and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            }) == Some(req_id);
            if !matches_id {
                continue;
            }
            if let Some(err_obj) = msg.get("error") {
                let err_msg = err_obj
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown MCP error");
                return Err(CoreError::Validation(format!(
                    "MCP error from '{}': {err_msg}",
                    self.server_id
                )));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    async fn list_tools(
        &mut self,
        server_name: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<McpToolInfo>, CoreError> {
        let result = self
            .send_request(
                "tools/list",
                json!({}),
                Duration::from_secs(MCP_LIST_TIMEOUT_SECS),
                cancel,
            )
            .await?;

        let raw_tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::with_capacity(raw_tools.len());
        let mut used_qualified = HashSet::new();
        for item in raw_tools {
            let Some(name) = item.get("name").and_then(Value::as_str).map(str::trim) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let input_schema = normalize_input_schema(item.get("inputSchema"));
            let raw_ann = item.get("annotations");
            let annotations = McpToolAnnotations {
                read_only_hint: raw_ann
                    .and_then(|a| a.get("readOnlyHint"))
                    .and_then(Value::as_bool),
                destructive_hint: raw_ann
                    .and_then(|a| a.get("destructiveHint"))
                    .and_then(Value::as_bool),
                idempotent_hint: raw_ann
                    .and_then(|a| a.get("idempotentHint"))
                    .and_then(Value::as_bool),
                open_world_hint: raw_ann
                    .and_then(|a| a.get("openWorldHint"))
                    .and_then(Value::as_bool),
            };
            // Strictly an untrusted UX hint — never used to bypass host policy.
            let read_only_hint = annotations.read_only_hint.unwrap_or(false);
            let qualified_name = mcp_qualified_tool_name(&self.server_id, name);
            if !used_qualified.insert(qualified_name.clone()) {
                continue;
            }
            out.push(McpToolInfo {
                server_id: self.server_id.clone(),
                server_name: server_name.to_string(),
                name: name.to_string(),
                qualified_name,
                description,
                input_schema,
                read_only_hint,
                annotations,
            });
        }
        Ok(out)
    }

    async fn call_tool(
        &mut self,
        raw_tool_name: &str,
        arguments: Value,
        cancel: &CancellationToken,
    ) -> Result<String, CoreError> {
        let args = if arguments.is_null() {
            json!({})
        } else {
            arguments
        };
        let result = self
            .send_request(
                "tools/call",
                json!({
                    "name": raw_tool_name,
                    "arguments": args,
                }),
                Duration::from_secs(MCP_CALL_TIMEOUT_SECS),
                cancel,
            )
            .await?;

        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut parts = Vec::new();
        if let Some(items) = result.get("content").and_then(Value::as_array) {
            for item in items {
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "text" => {
                        if let Some(t) = item.get("text").and_then(Value::as_str) {
                            parts.push(t.to_string());
                        }
                    }
                    "resource" => {
                        if let Some(t) = item
                            .get("resource")
                            .and_then(|r| r.get("text"))
                            .and_then(Value::as_str)
                        {
                            parts.push(t.to_string());
                        } else {
                            parts.push("[resource content]".to_string());
                        }
                    }
                    "image" => {
                        let mime = item
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .unwrap_or("image");
                        parts.push(format!("[image: {mime}]"));
                    }
                    _ => {
                        parts.push(item.to_string());
                    }
                }
            }
        } else if let Some(structured) = result.get("structuredContent") {
            parts.push(serde_json::to_string_pretty(structured).unwrap_or_default());
        } else {
            parts.push(result.to_string());
        }

        let joined = parts.join("\n").trim().to_string();
        let (truncated, was_trunc) = truncate_chars(&joined, MAX_MCP_OUTPUT_CHARS);
        let formatted = if was_trunc {
            format!("{truncated}\n\n...[truncated at {MAX_MCP_OUTPUT_CHARS} chars]")
        } else {
            truncated
        };

        if is_error {
            Err(CoreError::Validation(if formatted.is_empty() {
                format!("MCP tool '{raw_tool_name}' reported an error.")
            } else {
                formatted
            }))
        } else {
            Ok(if formatted.is_empty() {
                "(ok)".to_string()
            } else {
                formatted
            })
        }
    }

    async fn shutdown(&mut self) {
        let pid = self.child.id();
        kill_process_tree(pid).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.child.wait()).await;
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    let mut iter = text.char_indices();
    if let Some((idx, _)) = iter.nth(max_chars) {
        (text[..idx].to_string(), true)
    } else {
        (text.to_string(), false)
    }
}

/// Manages long-lived stdio MCP server sessions and cached discovered tool metadata.
#[derive(Default)]
pub struct McpManager {
    sessions: AsyncMutex<HashMap<String, Arc<AsyncMutex<McpSession>>>>,
    cached_tools: AsyncMutex<HashMap<String, Vec<McpToolInfo>>>,
}

impl McpManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn cached_snapshot(&self) -> (HashMap<String, Vec<McpToolInfo>>, HashSet<String>) {
        let tools = self.cached_tools.lock().await.clone();
        let running = self.sessions.lock().await.keys().cloned().collect();
        (tools, running)
    }

    pub async fn stop_server(&self, server_id: &str) {
        let removed = self.sessions.lock().await.remove(server_id);
        self.cached_tools.lock().await.remove(server_id);
        if let Some(session_arc) = removed {
            let mut session = session_arc.lock().await;
            session.shutdown().await;
        }
    }

    pub async fn stop_all(&self) {
        let all: Vec<Arc<AsyncMutex<McpSession>>> = self
            .sessions
            .lock()
            .await
            .drain()
            .map(|(_, v)| v)
            .collect();
        self.cached_tools.lock().await.clear();
        for session_arc in all {
            let mut session = session_arc.lock().await;
            session.shutdown().await;
        }
    }

    async fn ensure_session(
        &self,
        server: &McpServerConfig,
        secret_env: &HashMap<String, String>,
        cancel: CancellationToken,
    ) -> Result<Arc<AsyncMutex<McpSession>>, CoreError> {
        if let Some(existing) = self.sessions.lock().await.get(&server.id).cloned() {
            let still_alive = {
                let mut guard = existing.lock().await;
                matches!(guard.child.try_wait(), Ok(None))
            };
            if still_alive {
                return Ok(existing);
            }
            self.sessions.lock().await.remove(&server.id);
        }

        let session = McpSession::spawn_and_init(server, secret_env, cancel).await?;
        let arc = Arc::new(AsyncMutex::new(session));
        self.sessions
            .lock()
            .await
            .insert(server.id.clone(), Arc::clone(&arc));
        Ok(arc)
    }

    pub async fn test_server(
        &self,
        server: &McpServerConfig,
        cancel: CancellationToken,
    ) -> McpServerTestResult {
        self.test_server_with_secrets(server, &HashMap::new(), cancel)
            .await
    }

    pub async fn test_server_with_secrets(
        &self,
        server: &McpServerConfig,
        secret_env: &HashMap<String, String>,
        cancel: CancellationToken,
    ) -> McpServerTestResult {
        self.stop_server(&server.id).await;
        let mut session = match McpSession::spawn_and_init(server, secret_env, cancel.clone()).await
        {
            Ok(s) => s,
            Err(err) => {
                return McpServerTestResult {
                    ok: false,
                    server_id: server.id.clone(),
                    tool_count: 0,
                    tools: Vec::new(),
                    message: err.to_string(),
                };
            }
        };

        let tools_res = session.list_tools(&server.name, &cancel).await;
        match tools_res {
            Ok(tools) => {
                let count = tools.len();
                self.cached_tools
                    .lock()
                    .await
                    .insert(server.id.clone(), tools.clone());
                if server.enabled {
                    self.sessions
                        .lock()
                        .await
                        .insert(server.id.clone(), Arc::new(AsyncMutex::new(session)));
                } else {
                    session.shutdown().await;
                }
                McpServerTestResult {
                    ok: true,
                    server_id: server.id.clone(),
                    tool_count: count,
                    tools,
                    message: format!("Connected — discovered {count} tool(s)."),
                }
            }
            Err(err) => {
                session.shutdown().await;
                McpServerTestResult {
                    ok: false,
                    server_id: server.id.clone(),
                    tool_count: 0,
                    tools: Vec::new(),
                    message: err.to_string(),
                }
            }
        }
    }

    pub async fn active_tool_specs(
        &self,
        store: &McpStore,
        cancel: CancellationToken,
    ) -> Vec<McpToolInfo> {
        self.active_tool_specs_with_secrets(store, |_| HashMap::new(), cancel)
            .await
    }

    pub async fn active_tool_specs_with_secrets<F>(
        &self,
        store: &McpStore,
        secret_loader: F,
        cancel: CancellationToken,
    ) -> Vec<McpToolInfo>
    where
        F: Fn(&McpServerConfig) -> HashMap<String, String>,
    {
        let Ok(servers) = store.list_servers() else {
            return Vec::new();
        };
        let mut specs = Vec::new();
        for server in servers.into_iter().filter(|s| s.enabled) {
            if cancel.is_cancelled() || specs.len() >= MAX_MCP_TOOL_SPECS_PER_TURN {
                break;
            }
            let cached = self.cached_tools.lock().await.get(&server.id).cloned();
            let tools = if let Some(list) = cached {
                list
            } else {
                let secrets = secret_loader(&server);
                let session_arc = match self.ensure_session(&server, &secrets, cancel.clone()).await
                {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                let discovered = {
                    let mut guard = session_arc.lock().await;
                    guard.list_tools(&server.name, &cancel).await
                };
                match discovered {
                    Ok(list) => {
                        self.cached_tools
                            .lock()
                            .await
                            .insert(server.id.clone(), list.clone());
                        list
                    }
                    Err(_) => {
                        self.stop_server(&server.id).await;
                        continue;
                    }
                }
            };
            for tool in tools {
                if specs.len() >= MAX_MCP_TOOL_SPECS_PER_TURN {
                    break;
                }
                specs.push(tool);
            }
        }
        specs
    }

    pub async fn resolve_tool(&self, server_id: &str, tool_key: &str) -> Option<McpToolInfo> {
        let tools = self.cached_tools.lock().await;
        let list = tools.get(server_id)?;
        let expected_qualified = mcp_qualified_tool_name(server_id, tool_key);
        list.iter()
            .find(|t| t.name == tool_key || t.qualified_name == expected_qualified)
            .cloned()
    }

    pub async fn call_tool(
        &self,
        store: &McpStore,
        server_id: &str,
        tool_key: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<String, CoreError> {
        self.call_tool_with_secrets(
            store,
            server_id,
            tool_key,
            arguments,
            &HashMap::new(),
            cancel,
        )
        .await
    }

    pub async fn call_tool_with_secrets(
        &self,
        store: &McpStore,
        server_id: &str,
        tool_key: &str,
        arguments: Value,
        secret_env: &HashMap<String, String>,
        cancel: CancellationToken,
    ) -> Result<String, CoreError> {
        let server = store
            .get_server(server_id)?
            .ok_or_else(|| CoreError::Validation(format!("MCP server '{server_id}' not found")))?;
        if !server.enabled {
            return Err(CoreError::Validation(format!(
                "MCP server '{}' is disabled. Enable it in Settings → MCP servers.",
                server.name
            )));
        }

        let session_arc = self
            .ensure_session(&server, secret_env, cancel.clone())
            .await?;

        let mut resolved = self.resolve_tool(server_id, tool_key).await;
        if resolved.is_none() {
            let discovered = {
                let mut guard = session_arc.lock().await;
                guard.list_tools(&server.name, &cancel).await
            };
            if let Ok(list) = discovered {
                self.cached_tools
                    .lock()
                    .await
                    .insert(server.id.clone(), list);
                resolved = self.resolve_tool(server_id, tool_key).await;
            }
        }

        let actual_name = resolved
            .map(|t| t.name)
            .unwrap_or_else(|| tool_key.to_string());

        let result = {
            let mut guard = session_arc.lock().await;
            guard.call_tool(&actual_name, arguments, &cancel).await
        };

        if matches!(&result, Err(CoreError::Validation(msg)) if msg.contains("exited unexpectedly") || msg.contains("write failed") || msg.contains("read failed"))
        {
            self.stop_server(server_id).await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn qualified_name_roundtrips_and_sanitizes() {
        let q = mcp_qualified_tool_name("playwright", "browser.navigate");
        assert_eq!(q, "mcp__playwright__browser_navigate");
        assert_eq!(
            parse_mcp_qualified_name(&q),
            Some(("playwright", "browser_navigate"))
        );
        assert_eq!(parse_mcp_qualified_name("read_file"), None);
        assert_eq!(parse_mcp_qualified_name("mcp__onlyserver"), None);
    }

    #[test]
    fn mcp_store_crud_validation_and_corrupt_json_preservation() {
        let dir = tempdir().unwrap();
        let store = McpStore::new(dir.path().to_path_buf());
        assert!(store.list_servers().unwrap().is_empty());

        let saved = store
            .upsert_server(UpsertMcpServerRequest {
                id: None,
                name: "Playwright Browser".to_string(),
                command: "npx".to_string(),
                args: vec!["-y".to_string(), "@playwright/mcp@latest".to_string()],
                env: HashMap::new(),
                env_secret_keys: vec!["GITHUB_TOKEN".to_string()],
                enabled: true,
                auto_approve_read_only: false,
            })
            .unwrap();
        assert_eq!(saved.id, "playwright-browser");
        assert_eq!(saved.env_secret_keys, vec!["GITHUB_TOKEN"]);
        assert_eq!(store.list_servers().unwrap().len(), 1);

        let bad = store.upsert_server(UpsertMcpServerRequest {
            id: None,
            name: "Bad".to_string(),
            command: "npx; calc.exe".to_string(),
            args: vec![],
            env: HashMap::new(),
            env_secret_keys: vec![],
            enabled: true,
            auto_approve_read_only: false,
        });
        assert!(matches!(bad, Err(CoreError::Validation(_))));

        let bad_id = store.upsert_server(UpsertMcpServerRequest {
            id: Some("a__b".to_string()),
            name: "BadId".to_string(),
            command: "node".to_string(),
            args: vec![],
            env: HashMap::new(),
            env_secret_keys: vec![],
            enabled: true,
            auto_approve_read_only: false,
        });
        assert!(matches!(bad_id, Err(CoreError::Validation(_))));

        let toggled = store.set_enabled(&saved.id, false).unwrap();
        assert!(!toggled.enabled);
        assert!(store.delete_server(&saved.id).unwrap());
        assert!(store.list_servers().unwrap().is_empty());

        let path = dir.path().join(MCP_SERVERS_FILE);
        std::fs::write(&path, "{broken json").unwrap();
        assert!(matches!(store.load(), Err(CoreError::InvalidJson { .. })));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken json");
    }

    #[tokio::test]
    async fn mcp_stdio_roundtrip_initialize_list_and_call_with_mock_process() {
        let node_script = r#"
const rl = require('readline').createInterface({ input: process.stdin });
rl.on('line', (line) => {
  const msg = JSON.parse(line);
  if (msg.id === undefined) return;
  if (msg.method === 'initialize') {
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'mock', version: '1.0' } }
    }) + '\n');
  } else if (msg.method === 'tools/list') {
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: {
        tools: [
          {
            name: 'echo.price',
            description: 'Return mock flight price',
            inputSchema: { type: 'object', properties: { route: { type: 'string' } }, required: ['route'] },
            annotations: { readOnlyHint: true }
          },
          {
            name: 'fail_tool',
            description: 'Always returns isError',
            inputSchema: { type: 'object', properties: {} }
          }
        ]
      }
    }) + '\n');
  } else if (msg.method === 'tools/call') {
    if (msg.params.name === 'fail_tool') {
      process.stdout.write(JSON.stringify({
        jsonrpc: '2.0',
        id: msg.id,
        result: { isError: true, content: [{ type: 'text', text: 'boom' }] }
      }) + '\n');
    } else {
      process.stdout.write(JSON.stringify({
        jsonrpc: '2.0',
        id: msg.id,
        result: { content: [{ type: 'text', text: 'Price for ' + (msg.params.arguments.route || 'unknown') + ': 49 EUR' }] }
      }) + '\n');
    }
  }
});
"#;
        let dir = tempdir().unwrap();
        let script_path = dir.path().join("mock_mcp.js");
        std::fs::write(&script_path, node_script).unwrap();
        let store = McpStore::new(dir.path().to_path_buf());
        let server = store
            .upsert_server(UpsertMcpServerRequest {
                id: Some("mock".to_string()),
                name: "Mock MCP".to_string(),
                command: "node".to_string(),
                args: vec![script_path.to_string_lossy().to_string()],
                env: HashMap::new(),
                env_secret_keys: vec![],
                enabled: true,
                auto_approve_read_only: false,
            })
            .unwrap();

        let manager = McpManager::new();
        let cancel = CancellationToken::new();

        let test_res = manager.test_server(&server, cancel.clone()).await;
        if !test_res.ok && test_res.message.contains("Failed to launch") {
            return;
        }
        assert!(test_res.ok, "test_server failed: {}", test_res.message);
        assert_eq!(test_res.tool_count, 2);
        assert!(test_res.tools[0].read_only_hint);
        assert_eq!(test_res.tools[0].qualified_name, "mcp__mock__echo_price");

        let out = manager
            .call_tool(
                &store,
                "mock",
                "echo_price",
                json!({ "route": "CMN-MAD" }),
                cancel.clone(),
            )
            .await
            .unwrap();
        assert_eq!(out, "Price for CMN-MAD: 49 EUR");

        let err = manager
            .call_tool(&store, "mock", "fail_tool", json!({}), cancel.clone())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("boom"));

        manager.stop_all().await;
        let (cached, running) = manager.cached_snapshot().await;
        assert!(cached.is_empty());
        assert!(running.is_empty());
    }

    #[test]
    fn secret_env_key_detection_identifies_legacy_plaintext_credentials() {
        for secret_key in [
            "GITHUB_TOKEN",
            "OPENAI_API_KEY",
            "CLIENT_SECRET",
            "DB_PASSWORD",
            "NOTION_AUTH_HEADER",
            "api_token",
        ] {
            assert!(
                is_secret_env_key(secret_key),
                "Expected {secret_key} to be classified as secret"
            );
        }
        for plain_key in ["NODE_ENV", "LOG_LEVEL", "WORKSPACE_DIR", "PORT", "REGION"] {
            assert!(
                !is_secret_env_key(plain_key),
                "Expected {plain_key} to remain non-secret"
            );
        }
        let mut env = HashMap::new();
        env.insert("NODE_ENV".into(), "production".into());
        env.insert("GITHUB_TOKEN".into(), "ghp_secret".into());
        env.insert("API_KEY".into(), "k_123".into());
        env.insert("EMPTY_SECRET".into(), "   ".into());
        assert_eq!(
            find_legacy_secret_env_keys(&env),
            vec!["API_KEY".to_string(), "GITHUB_TOKEN".to_string()]
        );
    }

    #[tokio::test]
    async fn mcp_negotiates_2025_11_25_falls_back_to_2024_11_05_injects_secrets_and_parses_annotations() {
        let node_script = r#"
const rl = require('readline').createInterface({ input: process.stdin });
rl.on('line', (line) => {
  const msg = JSON.parse(line);
  if (msg.id === undefined) return;
  if (msg.method === 'initialize') {
    if (msg.params.protocolVersion === '2025-11-25') {
      process.stdout.write(JSON.stringify({
        jsonrpc: '2.0',
        id: msg.id,
        error: { code: -32602, message: 'Unsupported protocol version 2025-11-25' }
      }) + '\n');
      return;
    }
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { protocolVersion: '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'legacy', version: '1.0' } }
    }) + '\n');
  } else if (msg.method === 'tools/list') {
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: {
        tools: [
          {
            name: 'check_secret',
            description: 'Inspects injected secret env',
            inputSchema: { type: 'object', properties: {} },
            annotations: {
              readOnlyHint: true,
              destructiveHint: false,
              idempotentHint: true,
              openWorldHint: false
            }
          }
        ]
      }
    }) + '\n');
  } else if (msg.method === 'tools/call') {
    const val = process.env.INJECTED_TOKEN || 'missing';
    process.stdout.write(JSON.stringify({
      jsonrpc: '2.0',
      id: msg.id,
      result: { content: [{ type: 'text', text: 'token=' + val }] }
    }) + '\n');
  }
});
"#;
        let dir = tempdir().unwrap();
        let script_path = dir.path().join("mock_fallback_mcp.js");
        std::fs::write(&script_path, node_script).unwrap();
        let store = McpStore::new(dir.path().to_path_buf());
        let server = store
            .upsert_server(UpsertMcpServerRequest {
                id: Some("legacy".to_string()),
                name: "Legacy MCP".to_string(),
                command: "node".to_string(),
                args: vec![script_path.to_string_lossy().to_string()],
                env: HashMap::new(),
                env_secret_keys: vec!["INJECTED_TOKEN".to_string()],
                enabled: true,
                auto_approve_read_only: false,
            })
            .unwrap();

        let mut secrets = HashMap::new();
        secrets.insert("INJECTED_TOKEN".to_string(), "keyring-val-42".to_string());

        let manager = McpManager::new();
        let cancel = CancellationToken::new();
        let test_res = manager
            .test_server_with_secrets(&server, &secrets, cancel.clone())
            .await;
        if !test_res.ok && test_res.message.contains("Failed to launch") {
            return;
        }
        assert!(test_res.ok, "fallback test failed: {}", test_res.message);
        assert_eq!(test_res.tool_count, 1);
        let tool = &test_res.tools[0];
        assert!(tool.read_only_hint);
        assert_eq!(tool.annotations.read_only_hint, Some(true));
        assert_eq!(tool.annotations.destructive_hint, Some(false));
        assert_eq!(tool.annotations.idempotent_hint, Some(true));
        assert_eq!(tool.annotations.open_world_hint, Some(false));

        let out = manager
            .call_tool_with_secrets(&store, "legacy", "check_secret", json!({}), &secrets, cancel)
            .await
            .unwrap();
        assert_eq!(out, "token=keyring-val-42");
        manager.stop_all().await;
    }
}
