//! Per-bot isolated Docker Linux desktop container (`wiskbot-desktop:v1`) with
//! Xvfb + XFCE + x11vnc + noVNC + xdotool + scrot + Chromium.
//! All commands use strict argv arrays (no shell string interpolation) and all
//! egress flows through the bot's authenticated filtered HTTPS proxy.

use std::path::Path;

use crate::computer::{normalize_x11_key_combo, ComputerAction};
use crate::error::CoreError;
use crate::sandbox::{decode_base64, docker_with_limit, identity};

pub const DESKTOP_IMAGE: &str = "wiskbot-desktop:v1";
pub const DESKTOP_DOCKERFILE: &str = include_str!("../docker/desktop.Dockerfile");
const SCREENSHOT_LIMIT_BYTES: usize = 6 * 1024 * 1024;
const SMALL_LIMIT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopContainerInfo {
    pub container_name: String,
    pub container_id: String,
    pub novnc_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopExecOutput {
    pub summary: String,
    pub active_window: String,
    pub screenshot_base64: Option<String>,
}

fn err(msg: impl Into<String>) -> CoreError {
    CoreError::Validation(msg.into())
}

/// Derives the desktop container name (`wisk-desktop-<bot_id>-<key>`) from the bot's
/// verified `sandbox.id` name (`wisk-<bot_id>-<key>`).
pub fn desktop_container_name_from_sandbox(sandbox_name: &str) -> Result<String, CoreError> {
    let suffix = sandbox_name
        .strip_prefix("wisk-")
        .ok_or_else(|| err("Invalid sandbox identity prefix."))?;
    Ok(format!("wisk-desktop-{suffix}"))
}

pub fn desktop_home_volume_name(desktop_name: &str) -> String {
    format!("{desktop_name}-home")
}

pub fn work_volume_name(sandbox_name: &str) -> String {
    format!("{sandbox_name}-work")
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Builds the authenticated loopback noVNC URL.
/// `view_only = true` while the bot drives; `false` when the user clicks Take over.
pub fn build_novnc_url(port: u16, password: &str, view_only: bool) -> String {
    let pw = percent_encode_query(password);
    let vo = if view_only { "true" } else { "false" };
    format!(
        "http://127.0.0.1:{port}/vnc.html?autoconnect=true&resize=scale&reconnect=true&view_only={vo}&password={pw}"
    )
}

/// Builds the strict argv array for `xdotool`/`chromium` inside the container.
/// Never passes bot-supplied text or URLs through `/bin/sh -c`.
pub fn build_action_argv(action: &ComputerAction) -> Result<Option<Vec<String>>, CoreError> {
    action.validate()?;
    let args = match action {
        ComputerAction::Screenshot {} | ComputerAction::Wait { .. } => return Ok(None),
        ComputerAction::Click {
            x,
            y,
            button,
            double,
        } => {
            let btn = match button
                .as_deref()
                .unwrap_or("left")
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "right" => "3",
                "middle" => "2",
                _ => "1",
            };
            let repeat = if double.unwrap_or(false) { "2" } else { "1" };
            vec![
                "xdotool".into(),
                "mousemove".into(),
                "--sync".into(),
                x.to_string(),
                y.to_string(),
                "click".into(),
                "--repeat".into(),
                repeat.into(),
                btn.into(),
            ]
        }
        ComputerAction::Move { x, y } => vec![
            "xdotool".into(),
            "mousemove".into(),
            "--sync".into(),
            x.to_string(),
            y.to_string(),
        ],
        ComputerAction::Type { text } => vec![
            "xdotool".into(),
            "type".into(),
            "--delay".into(),
            "12".into(),
            "--clearmodifiers".into(),
            "--".into(),
            text.clone(),
        ],
        ComputerAction::Key { key } => {
            let combo = normalize_x11_key_combo(key)?;
            vec![
                "xdotool".into(),
                "key".into(),
                "--clearmodifiers".into(),
                "--".into(),
                combo,
            ]
        }
        ComputerAction::Scroll {
            x,
            y,
            direction,
            amount,
        } => {
            let btn = if direction.trim().eq_ignore_ascii_case("up") {
                "4"
            } else {
                "5"
            };
            let repeat = amount.unwrap_or(3).clamp(1, 10);
            vec![
                "xdotool".into(),
                "mousemove".into(),
                "--sync".into(),
                x.to_string(),
                y.to_string(),
                "click".into(),
                "--repeat".into(),
                repeat.to_string(),
                btn.into(),
            ]
        }
        ComputerAction::OpenUrl { url } => vec![
            "chromium".into(),
            "--no-sandbox".into(),
            "--no-first-run".into(),
            "--disable-dev-shm-usage".into(),
            "--disable-gpu".into(),
            "--disable-extensions".into(),
            "--disable-sync".into(),
            "--new-tab".into(),
            url.trim().to_string(),
        ],
    };
    Ok(Some(args))
}

/// Checks whether local Docker daemon with Linux containers is reachable.
pub async fn docker_available() -> bool {
    docker_with_limit(
        &["info", "--format", "{{.OSType}}"],
        &[],
        8,
        SMALL_LIMIT_BYTES,
    )
    .await
    .is_ok_and(|out| out.to_ascii_lowercase().contains("linux"))
}

async fn ensure_desktop_image() -> Result<(), CoreError> {
    let exists = docker_with_limit(
        &["image", "inspect", "--format", "{{.Id}}", DESKTOP_IMAGE],
        &[],
        10,
        SMALL_LIMIT_BYTES,
    )
    .await
    .is_ok();
    if exists {
        return Ok(());
    }
    docker_with_limit(
        &["build", "-t", DESKTOP_IMAGE, "-"],
        DESKTOP_DOCKERFILE.as_bytes(),
        600,
        256 * 1024,
    )
    .await?;
    Ok(())
}

async fn lookup_desktop(name: &str) -> Result<Option<(String, bool)>, CoreError> {
    let out = docker_with_limit(
        &[
            "container",
            "ls",
            "-a",
            "--no-trunc",
            "--filter",
            &format!("label=wiskbot.desktop={name}"),
            "--format",
            "{{.ID}} {{.Names}} {{.State}}",
        ],
        &[],
        12,
        SMALL_LIMIT_BYTES,
    )
    .await?;
    for line in out.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(id), Some(found), Some(state)) = (parts.next(), parts.next(), parts.next()) {
            if found == name && id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Ok(Some((id.to_string(), state == "running")));
            }
        }
    }
    Ok(None)
}

fn parse_published_port(raw: &str) -> Result<u16, CoreError> {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| err("Could not determine noVNC port from Docker."))?;
    let port_str = line
        .rsplit_once(':')
        .map(|(_, p)| p)
        .ok_or_else(|| err(format!("Unexpected Docker port mapping: {line}")))?;
    port_str
        .parse::<u16>()
        .map_err(|_| err(format!("Invalid noVNC port '{port_str}'.")))
}

/// Ensures the bot's isolated Linux desktop container is created and running with the
/// given VNC password and authenticated filtered HTTPS proxy URL.
/// Always recreates the container if stopped/stale so proxy credentials stay fresh while
/// preserving `/work` and `/home/wisk` persistent volumes.
pub async fn start_desktop_container(
    data_dir: &Path,
    bot_id: &str,
    vnc_password: &str,
    proxy_port: u16,
    proxy_token: &str,
) -> Result<DesktopContainerInfo, CoreError> {
    if vnc_password.len() < 8 {
        return Err(err("VNC password must be at least 8 characters."));
    }
    let sandbox_name = identity(data_dir, bot_id, true)?
        .ok_or_else(|| err("Could not create bot computer identity."))?;
    let desktop_name = desktop_container_name_from_sandbox(&sandbox_name)?;

    ensure_desktop_image().await?;

    // Remove any previous container so updated VNC password & ephemeral proxy port apply.
    if let Some((old_id, _)) = lookup_desktop(&desktop_name).await? {
        let _ = docker_with_limit(&["rm", "-f", &old_id], &[], 20, SMALL_LIMIT_BYTES).await;
    }

    let work_vol = work_volume_name(&sandbox_name);
    let home_vol = desktop_home_volume_name(&desktop_name);
    let mount_work = format!("type=volume,src={work_vol},dst=/work");
    let mount_home = format!("type=volume,src={home_vol},dst=/home/wisk");
    let label = format!("wiskbot.desktop={desktop_name}");
    let proxy_url = format!("http://wisk:{proxy_token}@host.docker.internal:{proxy_port}");
    let env_vnc = format!("WISK_VNC_PASSWORD={vnc_password}");
    let env_http = format!("HTTP_PROXY={proxy_url}");
    let env_https = format!("HTTPS_PROXY={proxy_url}");
    let env_http_lo = format!("http_proxy={proxy_url}");
    let env_https_lo = format!("https_proxy={proxy_url}");

    let args = vec![
        "run",
        "-d",
        "--name",
        &desktop_name,
        "--label",
        &label,
        "--mount",
        &mount_work,
        "--mount",
        &mount_home,
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=256",
        "--memory=1536m",
        "--memory-swap=1536m",
        "--cpus=2",
        "--shm-size=512m",
        "--log-driver=none",
        "--add-host=host.docker.internal:host-gateway",
        "-p",
        "127.0.0.1:0:6080",
        "-e",
        &env_vnc,
        "-e",
        &env_http,
        "-e",
        &env_https,
        "-e",
        &env_http_lo,
        "-e",
        &env_https_lo,
        "-e",
        "NO_PROXY=localhost,127.0.0.1",
        "-e",
        "no_proxy=localhost,127.0.0.1",
        DESKTOP_IMAGE,
    ];

    let cid_raw = docker_with_limit(&args, &[], 45, SMALL_LIMIT_BYTES).await?;
    let container_id = cid_raw
        .lines()
        .map(str::trim)
        .find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| err("Docker did not return a valid desktop container ID."))?
        .to_string();

    let port_raw = docker_with_limit(
        &["port", &container_id, "6080/tcp"],
        &[],
        10,
        SMALL_LIMIT_BYTES,
    )
    .await?;
    let novnc_port = parse_published_port(&port_raw)?;

    // Give Xvfb + x11vnc + websockify a brief startup window before first action.
    for _ in 0..20 {
        let ready = docker_with_limit(
            &[
                "exec",
                "-e",
                "DISPLAY=:99",
                &container_id,
                "xdotool",
                "getdisplaygeometry",
            ],
            &[],
            5,
            SMALL_LIMIT_BYTES,
        )
        .await;
        if ready.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    Ok(DesktopContainerInfo {
        container_name: desktop_name,
        container_id,
        novnc_port,
    })
}

pub async fn stop_desktop_container(data_dir: &Path, bot_id: &str) -> Result<(), CoreError> {
    let Some(sandbox_name) = identity(data_dir, bot_id, false)? else {
        return Ok(());
    };
    let desktop_name = desktop_container_name_from_sandbox(&sandbox_name)?;
    if let Some((id, _)) = lookup_desktop(&desktop_name).await? {
        let _ = docker_with_limit(&["rm", "-f", &id], &[], 20, SMALL_LIMIT_BYTES).await;
    }
    Ok(())
}

/// Removes the desktop container and its persistent `/home/wisk` volume (called on bot deletion).
pub async fn remove_desktop_resources(data_dir: &Path, bot_id: &str) -> Result<(), CoreError> {
    let Some(sandbox_name) = identity(data_dir, bot_id, false)? else {
        return Ok(());
    };
    let desktop_name = desktop_container_name_from_sandbox(&sandbox_name)?;
    if let Some((id, _)) = lookup_desktop(&desktop_name).await? {
        docker_with_limit(&["rm", "-f", &id], &[], 25, SMALL_LIMIT_BYTES).await?;
    }
    let home_vol = desktop_home_volume_name(&desktop_name);
    if let Err(e) = docker_with_limit(&["volume", "rm", &home_vol], &[], 25, SMALL_LIMIT_BYTES).await
    {
        let msg = e.to_string();
        if !msg.contains("No such volume") && !msg.contains("no such volume") {
            return Err(e);
        }
    }
    Ok(())
}

/// Captures the active X11 window title inside the running desktop container.
pub async fn active_window_title(container_id: &str) -> String {
    docker_with_limit(
        &[
            "exec",
            "-e",
            "DISPLAY=:99",
            container_id,
            "xdotool",
            "getactivewindow",
            "getwindowname",
        ],
        &[],
        5,
        4096,
    )
    .await
    .map(|s| s.trim().chars().take(200).collect())
    .unwrap_or_default()
}

/// Captures a PNG screenshot from the desktop container and returns it as clean base64.
pub async fn capture_screenshot_base64(container_id: &str) -> Result<String, CoreError> {
    docker_with_limit(
        &[
            "exec",
            "-e",
            "DISPLAY=:99",
            container_id,
            "scrot",
            "-o",
            "-z",
            "/tmp/wisk_shot.png",
        ],
        &[],
        12,
        SMALL_LIMIT_BYTES,
    )
    .await?;
    let raw = docker_with_limit(
        &[
            "exec",
            container_id,
            "python3",
            "-I",
            "-c",
            "import base64; print(base64.b64encode(open('/tmp/wisk_shot.png','rb').read()).decode())",
        ],
        &[],
        12,
        SCREENSHOT_LIMIT_BYTES,
    )
    .await?;
    let cleaned: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(err("Screenshot capture returned empty image."));
    }
    // Sanity check valid base64 header (PNG magic starts with iVBORw0KGgo).
    let decoded = decode_base64(&cleaned)?;
    if !decoded.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(err("Screenshot capture did not return a valid PNG image."));
    }
    Ok(cleaned)
}

/// Executes a single validated `ComputerAction` inside the desktop container,
/// waits briefly for UI settle, and returns the updated active window + screenshot.
pub async fn execute_action(
    container_id: &str,
    action: &ComputerAction,
) -> Result<DesktopExecOutput, CoreError> {
    if let ComputerAction::OpenUrl { .. } = action {
        // Launch Chromium detached so docker exec returns immediately.
        let argv = build_action_argv(action)?.unwrap_or_default();
        let mut exec_args: Vec<&str> = vec!["exec", "-d", "-e", "DISPLAY=:99", container_id];
        exec_args.extend(argv.iter().map(String::as_str));
        docker_with_limit(&exec_args, &[], 15, SMALL_LIMIT_BYTES).await?;
        tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
    } else if let ComputerAction::Wait { seconds } = action {
        let secs = seconds.unwrap_or(2).clamp(1, 5);
        tokio::time::sleep(std::time::Duration::from_secs(secs as u64)).await;
    } else if let Some(argv) = build_action_argv(action)? {
        let mut exec_args: Vec<&str> = vec!["exec", "-e", "DISPLAY=:99", container_id];
        exec_args.extend(argv.iter().map(String::as_str));
        docker_with_limit(&exec_args, &[], 20, SMALL_LIMIT_BYTES).await?;
        tokio::time::sleep(std::time::Duration::from_millis(450)).await;
    }

    let window = active_window_title(container_id).await;
    let shot = capture_screenshot_base64(container_id).await?;
    let summary = format!(
        "{}\nActive window: {}",
        action.arguments_preview(),
        if window.is_empty() {
            "(desktop)"
        } else {
            &window
        }
    );

    Ok(DesktopExecOutput {
        summary,
        active_window: window,
        screenshot_base64: Some(shot),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_novnc_urls_are_scoped_and_encoded() {
        let sname = "wisk-code-0123456789abcdef0123456789abcdef";
        let dname = desktop_container_name_from_sandbox(sname).unwrap();
        assert_eq!(dname, "wisk-desktop-code-0123456789abcdef0123456789abcdef");
        assert_eq!(
            desktop_home_volume_name(&dname),
            "wisk-desktop-code-0123456789abcdef0123456789abcdef-home"
        );
        assert_eq!(
            work_volume_name(sname),
            "wisk-code-0123456789abcdef0123456789abcdef-work"
        );

        let ro = build_novnc_url(45123, "ab+cd&ef", true);
        assert!(ro.starts_with("http://127.0.0.1:45123/vnc.html?"));
        assert!(ro.contains("view_only=true"));
        assert!(ro.contains("password=ab%2Bcd%26ef"));

        let rw = build_novnc_url(45123, "secret123", false);
        assert!(rw.contains("view_only=false"));
    }

    #[test]
    fn argv_uses_direct_exec_without_shell() {
        let click = build_action_argv(&ComputerAction::Click {
            x: 120,
            y: 340,
            button: Some("right".into()),
            double: Some(true),
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            click,
            vec!["xdotool", "mousemove", "--sync", "120", "340", "click", "--repeat", "2", "3"]
        );

        let typed = build_action_argv(&ComputerAction::Type {
            text: "hello $(whoami)".into(),
        })
        .unwrap()
        .unwrap();
        assert_eq!(typed[0], "xdotool");
        assert_eq!(typed[5], "--");
        assert_eq!(typed[6], "hello $(whoami)");

        assert!(build_action_argv(&ComputerAction::Screenshot {}).unwrap().is_none());
        assert_eq!(parse_published_port("127.0.0.1:52144\n").unwrap(), 52144);
    }

    #[test]
    fn dockerfile_runs_non_root_with_required_desktop_stack() {
        for needle in [
            "USER 1000:1000",
            "xvfb",
            "xfce4",
            "x11vnc",
            "novnc",
            "websockify",
            "xdotool",
            "scrot",
            "chromium",
            "-localhost",
            "1280x800x24",
        ] {
            assert!(
                DESKTOP_DOCKERFILE.contains(needle),
                "missing '{needle}' in desktop.Dockerfile"
            );
        }
    }
}
