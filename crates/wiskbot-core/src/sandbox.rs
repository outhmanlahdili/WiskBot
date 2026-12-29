//! The only host program used by the computer is the local Docker CLI.
//! Bot arguments travel to an existing container, never to a host shell.
use crate::{validate_bot_id, CoreError, ToolCall};
use std::{fs, io::Write, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

const IMAGE: &str = "python:3.13-alpine";
const LIMIT: usize = 128 * 1024;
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
fn identity(data: &Path, bot: &str, create: bool) -> Result<Option<String>, CoreError> {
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

async fn capture(mut pipe: impl AsyncRead + Unpin) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    (&mut pipe)
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > LIMIT {
        tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
        bytes.truncate(LIMIT);
        bytes.extend_from_slice(b"\n[truncated]");
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn docker(args: &[&str], input: &[u8], seconds: u64) -> Result<String, CoreError> {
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
        tokio::join!(child.wait(), capture(stdout), capture(stderr), async move {
            stdin.write_all(input).await?;
            stdin.shutdown().await
        })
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
