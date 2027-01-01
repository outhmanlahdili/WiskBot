//! The only host program used by the computer is the local Docker CLI.
//! Bot arguments travel to an existing container, never to a host shell.
use crate::{validate_bot_id, CoreError, ToolCall};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Component, Path},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

const IMAGE: &str = "python:3.13-alpine";
const LIMIT: usize = 128 * 1024;
pub const DEFAULT_SANDBOX_PREVIEW_BYTES: usize = 128 * 1024;
pub const MAX_SANDBOX_READ_BYTES: usize = 2 * 1024 * 1024;
const MAX_JSON_CAPTURE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxFileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxDirListing {
    pub path: String,
    pub entries: Vec<SandboxFileEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxFileContent {
    pub path: String,
    pub size: u64,
    pub bytes_read: usize,
    pub truncated: bool,
    pub is_binary: bool,
    pub text: Option<String>,
    pub content_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxRemovalReport {
    pub bot_id: String,
    pub container_name: Option<String>,
    pub container_removed: bool,
    pub volume_removed: bool,
}
const LIMITS: &[&str] = &[
    "--network=none",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
    "--read-only",
    "--pids-limit=64",
    "--memory=256m",
    "--memory-swap=256m",
    "--cpus=1",
    "--log-driver=none",
    "-e",
    "HTTP_PROXY=",
    "-e",
    "HTTPS_PROXY=",
    "-e",
    "ALL_PROXY=",
    "-e",
    "FTP_PROXY=",
    "-e",
    "NO_PROXY=",
    "-e",
    "http_proxy=",
    "-e",
    "https_proxy=",
    "-e",
    "all_proxy=",
    "-e",
    "ftp_proxy=",
    "-e",
    "no_proxy=",
];

pub fn handles(call: &ToolCall) -> bool {
    matches!(
        call,
        ToolCall::ReadFile { .. }
            | ToolCall::ListDir { .. }
            | ToolCall::FindFiles { .. }
            | ToolCall::SearchFiles { .. }
            | ToolCall::WriteFile { .. }
            | ToolCall::EditFile { .. }
            | ToolCall::RunCommand { .. }
    )
}

fn error(msg: impl Into<String>) -> CoreError {
    CoreError::Validation(msg.into())
}

// Never adopt a previous bot's computer just because the same ID was reused.
pub(crate) fn identity(data: &Path, bot: &str, create: bool) -> Result<Option<String>, CoreError> {
    validate_bot_id(bot)?;
    let path = data.join("bots").join(bot).join("sandbox.id");
    let key = match fs::read_to_string(&path) {
        Ok(key) => key,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            let mut bytes = [0u8; 16];
            getrandom::getrandom(&mut bytes).map_err(|e| error(e.to_string()))?;
            let key = format!("{:032x}", u128::from_le_bytes(bytes));
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut f| f.write_all(key.as_bytes()))
                .map_err(|e| error(format!("Cannot create computer identity: {e}")))?;
            key
        }
        Err(e) => return Err(error(format!("Cannot read computer identity: {e}"))),
    };
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("Invalid sandbox.id; restore it from backup."));
    }
    Ok(Some(format!("wisk-{bot}-{key}")))
}

async fn capture(mut pipe: impl AsyncRead + Unpin, limit: usize) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    (&mut pipe)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > limit {
        tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
        bytes.truncate(limit);
        bytes.extend_from_slice(b"\n[truncated]");
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn docker(args: &[&str], input: &[u8], seconds: u64) -> Result<String, CoreError> {
    docker_with_limit(args, input, seconds, LIMIT).await
}

pub(crate) async fn docker_with_limit(
    args: &[&str],
    input: &[u8],
    seconds: u64,
    limit: usize,
) -> Result<String, CoreError> {
    // An inherited Docker context must not silently route a PC bot to a remote machine.
    let socket = if cfg!(windows) {
        "npipe:////./pipe/docker_engine"
    } else {
        "unix:///var/run/docker.sock"
    };
    let mut cmd = Command::new("docker");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd.env_remove("DOCKER_CONTEXT")
        .env_remove("DOCKER_HOST")
        .env_remove("DOCKER_TLS_VERIFY")
        .args(["--host", socket])
        .args(args)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        error(format!(
            "Docker unavailable. Install and start Docker with Linux containers. {e}"
        ))
    })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| error("Missing Docker stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| error("Missing Docker stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| error("Missing Docker stderr"))?;
    let result = tokio::time::timeout(Duration::from_secs(seconds), async {
        tokio::join!(
            child.wait(),
            capture(stdout, limit),
            capture(stderr, LIMIT),
            async move {
                stdin.write_all(input).await?;
                stdin.shutdown().await
            }
        )
    })
    .await
    .map_err(|_| error("Docker timed out."))?;
    let io = |e: std::io::Error| error(e.to_string());
    let (status, out, err, written) = result;
    let status = status.map_err(io)?;
    let (out, err) = (out.map_err(io)?, err.map_err(io)?);
    if !status.success() {
        return Err(error(format!("Docker {status}: {err}{out}")));
    }
    written.map_err(io)?;
    Ok(format!("{out}{err}"))
}

// Resolve the full immutable ID before acting. A conflicting unlabelled name is never adopted.
async fn lookup(name: &str) -> Result<Option<(String, bool)>, CoreError> {
    let list = docker(
        &[
            "container",
            "ls",
            "-a",
            "--no-trunc",
            "--filter",
            &format!("label=wiskbot.computer={name}"),
            "--format",
            "{{.ID}} {{.Names}} {{.State}}",
        ],
        &[],
        12,
    )
    .await?;
    for line in list.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(id), Some(found), Some(state)) = (parts.next(), parts.next(), parts.next()) {
            if found == name && id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Ok(Some((id.into(), state == "running")));
            }
        }
    }
    Ok(None)
}

async fn create(name: &str) -> Result<(), CoreError> {
    let mount = format!("type=volume,src={name}-work,dst=/work");
    // Only the one-shot initializer can chown the empty volume. No user code runs here.
    let mut init = vec!["run", "--rm"];
    init.extend_from_slice(LIMITS);
    init.extend_from_slice(&[
        "--cap-add=CHOWN",
        "--mount",
        &mount,
        IMAGE,
        "chown",
        "65534:65534",
        "/work",
    ]);
    docker(&init, &[], 240).await?;
    let label = format!("wiskbot.computer={name}");
    let mut args = vec![
        "run", "-d", "--name", name, "--label", &label, "--mount", &mount,
    ];
    args.extend_from_slice(LIMITS);
    args.extend_from_slice(&[
        "--user=65534:65534",
        "--workdir=/work",
        "--env=HOME=/work",
        "--tmpfs=/tmp:rw,nosuid,nodev,size=64m",
        "--init",
        "--restart=unless-stopped",
        IMAGE,
        "python3",
        "-I",
        "-S",
        "-c",
        "import signal; signal.pause()",
    ]);
    docker(&args, &[], 30).await?;
    Ok(())
}

pub async fn control(data_dir: &Path, bot_id: &str, action: &str) -> Result<String, CoreError> {
    if !matches!(action, "status" | "start" | "stop" | "restart" | "files") {
        return Err(error("Unknown computer action."));
    }
    let Some(name) = identity(data_dir, bot_id, action == "start")? else {
        return if action == "status" {
            Ok("not created".into())
        } else {
            Err(error("Start the computer first."))
        };
    };
    let Some((id, running)) = lookup(&name).await? else {
        return match action {
            "start" => {
                create(&name).await?;
                Ok("running".into())
            }
            "status" => Ok("not created".into()),
            _ => Err(error("Start the computer first.")),
        };
    };
    match action {
        "status" => Ok(if running { "running" } else { "stopped" }.into()),
        "files" => {
            execute(
                data_dir,
                bot_id,
                &ToolCall::ListDir { path: ".".into() },
                CancellationToken::new(),
            )
            .await
        }
        "start" | "stop" | "restart" => {
            docker(&[action, &id], &[], 30).await?;
            Ok(if action == "stop" {
                "stopped"
            } else {
                "running"
            }
            .into())
        }
        _ => Err(error("Unknown computer action.")),
    }
}

pub async fn execute(
    data_dir: &Path,
    bot_id: &str,
    call: &ToolCall,
    cancel: CancellationToken,
) -> Result<String, CoreError> {
    if !handles(call) {
        return Err(error("Not a computer tool."));
    }
    call.validate()?;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let name = identity(data_dir, bot_id, false)?
        .ok_or_else(|| error("Start this bot's computer first."))?;
    let Some((id, true)) = lookup(&name).await? else {
        return Err(error("Computer stopped. Start it in Details."));
    };
    let mut args = vec!["exec", "-i", &id, "timeout", "-s", "KILL", "65"];
    let mut input = Vec::new();
    if let ToolCall::RunCommand { command } = call {
        args.extend_from_slice(&["/bin/sh", "-c", command]);
    } else {
        args.extend_from_slice(&[
            "python3",
            "-I",
            "-S",
            "-c",
            include_str!("sandbox_files.py"),
        ]);
        input = serde_json::to_vec(call).map_err(|e| error(e.to_string()))?;
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            // Disconnecting docker exec alone would leave the command running.
            docker(&["stop","-t","1",&id],&[],10).await?;
            Err(CoreError::Cancelled)
        }
        _ = tokio::time::sleep(Duration::from_secs(60)) => {
            docker(&["stop","-t","1",&id],&[],10).await?;
            Err(error("Computer stopped after the 60-second tool timeout."))
        }
        result = docker(&args,&input,70) => result,
    }
}

/// Strictly validates a relative path inside the sandbox `/work` directory.
/// Rejects absolute paths, `..`, backslashes, drive prefixes, NUL/control/BiDi characters,
/// and excessive nesting depth.
pub fn validate_sandbox_rel_path(rel_path: &str, allow_root: bool) -> Result<String, CoreError> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() || trimmed == "." {
        return if allow_root {
            Ok(".".to_string())
        } else {
            Err(error("A relative file path inside /work is required."))
        };
    }
    if trimmed.len() > 1024
        || trimmed.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{200E}'
                        | '\u{200F}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                )
        })
    {
        return Err(error("Invalid characters in sandbox path."));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.contains('\\') || trimmed.contains(':') {
        return Err(error("Sandbox path must be a clean POSIX relative path inside /work."));
    }

    let mut clean_parts: Vec<String> = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(part) => {
                let seg = part.to_string_lossy();
                if seg == ".." || seg.is_empty() {
                    return Err(error("Path traversal ('..') is not allowed in /work."));
                }
                clean_parts.push(seg.into_owned());
                if clean_parts.len() > 24 {
                    return Err(error("Sandbox path nesting exceeds maximum depth (24)."));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(error("Path traversal or absolute paths are not allowed in /work."));
            }
        }
    }

    if clean_parts.is_empty() {
        return if allow_root {
            Ok(".".to_string())
        } else {
            Err(error("A relative file path inside /work is required."))
        };
    }
    Ok(clean_parts.join("/"))
}

/// Validates and builds `sandbox.id`-scoped Docker removal command arguments
/// (`docker rm -f <64-hex-id>` and `docker volume rm <wisk-<bot_id>-<32-hex>-work>`).
pub fn validate_removal_args(
    bot_id: &str,
    container_name: &str,
    container_id: Option<&str>,
) -> Result<(Option<Vec<String>>, Vec<String>), CoreError> {
    validate_bot_id(bot_id)?;
    let prefix = format!("wisk-{bot_id}-");
    let Some(hex_key) = container_name.strip_prefix(&prefix) else {
        return Err(error("Container name does not match bot sandbox.id prefix."));
    };
    if hex_key.len() != 32 || !hex_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("Container name has an invalid 32-hex sandbox.id suffix."));
    }
    let rm_container = match container_id {
        Some(id) => {
            if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(error("Container ID must be a full 64-character hex Docker ID."));
            }
            Some(vec!["rm".to_string(), "-f".to_string(), id.to_string()])
        }
        None => None,
    };
    let rm_volume = vec![
        "volume".to_string(),
        "rm".to_string(),
        format!("{container_name}-work"),
    ];
    Ok((rm_container, rm_volume))
}

/// Decodes standard Base64 (used to materialize `SandboxFileContent::content_base64` on Export).
pub fn decode_base64(input: &str) -> Result<Vec<u8>, CoreError> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if bytes.len() % 4 != 0 {
        return Err(error("Invalid base64 payload length."));
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let a = val(chunk[0]).ok_or_else(|| error("Invalid base64 byte."))?;
        let b = val(chunk[1]).ok_or_else(|| error("Invalid base64 byte."))?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or_else(|| error("Invalid base64 byte."))?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or_else(|| error("Invalid base64 byte."))?;
                out.push((c << 6) | d);
            }
        } else if chunk[3] != b'=' {
            return Err(error("Invalid base64 padding."));
        }
    }
    Ok(out)
}

async fn run_sandbox_file_op(
    data_dir: &Path,
    bot_id: &str,
    payload: serde_json::Value,
    cancel: CancellationToken,
    capture_limit: usize,
) -> Result<String, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let name = identity(data_dir, bot_id, false)?
        .ok_or_else(|| error("Start this bot's computer first."))?;
    let Some((id, true)) = lookup(&name).await? else {
        return Err(error("Computer stopped. Start it in Details."));
    };
    let args = [
        "exec",
        "-i",
        &id,
        "timeout",
        "-s",
        "KILL",
        "30",
        "python3",
        "-I",
        "-S",
        "-c",
        include_str!("sandbox_files.py"),
    ];
    let input = serde_json::to_vec(&payload).map_err(|e| error(e.to_string()))?;
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CoreError::Cancelled),
        res = docker_with_limit(&args, &input, 35, capture_limit) => res,
    }
}

/// Lists entries inside a relative subdirectory of the bot's `/work` volume.
pub async fn list_dir(
    data_dir: &Path,
    bot_id: &str,
    rel_path: &str,
    cancel: CancellationToken,
) -> Result<SandboxDirListing, CoreError> {
    validate_bot_id(bot_id)?;
    let clean_path = validate_sandbox_rel_path(rel_path, true)?;
    let payload = serde_json::json!({
        "tool": "list_dir_json",
        "arguments": { "path": clean_path }
    });
    let raw = run_sandbox_file_op(data_dir, bot_id, payload, cancel, LIMIT).await?;
    serde_json::from_str::<SandboxDirListing>(raw.trim())
        .map_err(|e| error(format!("Invalid sandbox directory listing response: {e}")))
}

/// Reads a bounded preview or export payload for a file inside the bot's `/work` volume.
pub async fn read_file(
    data_dir: &Path,
    bot_id: &str,
    rel_path: &str,
    max_bytes: Option<usize>,
    cancel: CancellationToken,
) -> Result<SandboxFileContent, CoreError> {
    validate_bot_id(bot_id)?;
    let clean_path = validate_sandbox_rel_path(rel_path, false)?;
    let cap = max_bytes
        .unwrap_or(DEFAULT_SANDBOX_PREVIEW_BYTES)
        .clamp(1, MAX_SANDBOX_READ_BYTES);
    let payload = serde_json::json!({
        "tool": "read_file_bounded",
        "arguments": {
            "path": clean_path,
            "max_bytes": cap,
        }
    });
    let raw = run_sandbox_file_op(data_dir, bot_id, payload, cancel, MAX_JSON_CAPTURE_BYTES).await?;
    serde_json::from_str::<SandboxFileContent>(raw.trim())
        .map_err(|e| error(format!("Invalid sandbox file read response: {e}")))
}

/// Removes a bot's Docker container and named `/work` volume strictly scoped to its verified `sandbox.id`.
/// Fails closed if Docker is unreachable when a `sandbox.id` exists.
pub async fn remove_bot_resources(
    data_dir: &Path,
    bot_id: &str,
) -> Result<SandboxRemovalReport, CoreError> {
    validate_bot_id(bot_id)?;
    let Some(name) = identity(data_dir, bot_id, false)? else {
        return Ok(SandboxRemovalReport {
            bot_id: bot_id.to_string(),
            container_name: None,
            container_removed: false,
            volume_removed: false,
        });
    };
    let found = lookup(&name).await?;
    let found_id = found.map(|(id, _)| id);
    let (rm_container_args, rm_volume_args) =
        validate_removal_args(bot_id, &name, found_id.as_deref())?;

    let mut container_removed = false;
    if let Some(args) = rm_container_args {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        docker(&refs, &[], 30).await?;
        container_removed = true;
    }

    let vol_refs: Vec<&str> = rm_volume_args.iter().map(String::as_str).collect();
    let volume_removed = match docker(&vol_refs, &[], 30).await {
        Ok(_) => true,
        Err(CoreError::Validation(msg))
            if msg.contains("No such volume") || msg.contains("no such volume") =>
        {
            false
        }
        Err(e) => return Err(e),
    };

    // Best-effort cleanup of the optional graphical desktop container & /home/wisk volume.
    if let Err(err) = crate::desktop_sandbox::remove_desktop_resources(data_dir, bot_id).await {
        eprintln!("Could not confirm desktop sandbox cleanup for {bot_id}: {err}");
    }

    Ok(SandboxRemovalReport {
        bot_id: bot_id.to_string(),
        container_name: Some(name),
        container_removed,
        volume_removed,
    })
}
