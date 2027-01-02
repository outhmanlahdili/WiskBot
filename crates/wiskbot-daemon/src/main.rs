use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tracing::{error, info, warn};
use wiskbot_core::{
    now_rfc3339, remove_daemon_runtime_info_if_pid, write_daemon_runtime_info, BotStore,
    DaemonRuntimeInfo, DAEMON_BIND_ENV, DAEMON_PORT_ENV, DEFAULT_DAEMON_PORT,
};
use wiskbot_daemon::api::build_router;
use wiskbot_daemon::auth::load_or_create_daemon_token;
use wiskbot_daemon::scheduler::{run_scheduler_tick, spawn_scheduler_loop};
use wiskbot_daemon::telegram_bridge::spawn_telegram_bridge_loop;
use wiskbot_daemon::DaemonState;

const APP_IDENTIFIER: &str = "com.wiskbot.desktop";
const DEFAULT_TICK_SECS: u64 = 30;

struct CliArgs {
    data_dir: Option<PathBuf>,
    bind: IpAddr,
    port: u16,
    tick_secs: u64,
    allow_remote_shutdown: bool,
    once: bool,
}

fn parse_cli_args() -> Result<CliArgs, String> {
    let mut data_dir = std::env::var("WISKBOT_DATA_DIR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let mut bind = match std::env::var(DAEMON_BIND_ENV) {
        Ok(val) if !val.trim().is_empty() => val
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| format!("Invalid {DAEMON_BIND_ENV} IP address '{}'", val.trim()))?,
        _ => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    let mut port = std::env::var(DAEMON_PORT_ENV)
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(DEFAULT_DAEMON_PORT);
    let mut tick_secs = DEFAULT_TICK_SECS;
    let mut allow_remote_shutdown = false;
    let mut once = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--data-dir requires a path argument".to_string())?;
                data_dir = Some(PathBuf::from(val));
            }
            "--bind" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--bind requires an IP address (e.g. 127.0.0.1 or 0.0.0.0)".to_string())?;
                bind = val
                    .trim()
                    .parse::<IpAddr>()
                    .map_err(|_| format!("Invalid --bind IP address '{val}'"))?;
            }
            "--port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--port requires a port number".to_string())?;
                port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid --port value '{val}'"))?;
                if port == 0 {
                    return Err("--port must be between 1 and 65535".to_string());
                }
            }
            "--tick-secs" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--tick-secs requires a positive integer".to_string())?;
                tick_secs = val
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --tick-secs value '{val}'"))?
                    .max(5);
            }
            "--allow-remote-shutdown" => {
                allow_remote_shutdown = true;
            }
            "--once" => {
                once = true;
            }
            "-h" | "--help" => {
                println!(
                    "wiskbot-daemon {}\n\nUSAGE:\n  wiskbot-daemon [--data-dir <PATH>] [--bind <IP>] [--port <PORT>] [--tick-secs <SECS>] [--allow-remote-shutdown] [--once]\n\nDefaults:\n  --bind      127.0.0.1 (or set {DAEMON_BIND_ENV})\n  --port      {DEFAULT_DAEMON_PORT}\n  --tick-secs {DEFAULT_TICK_SECS}\n\nNote: POST /shutdown is disabled when --bind is non-loopback unless --allow-remote-shutdown is passed.",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                return Err(format!("Unknown argument '{other}' (use --help for usage)"));
            }
        }
    }

    Ok(CliArgs {
        data_dir,
        bind,
        port,
        tick_secs,
        allow_remote_shutdown,
        once,
    })
}

/// Resolves the default WiskBot local app data directory matching Tauri v2's `app_local_data_dir()`.
fn default_data_dir() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let trimmed = local_app_data.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER));
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let trimmed = home.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed)
                    .join("Library")
                    .join("Application Support")
                    .join(APP_IDENTIFIER));
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let trimmed = home.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed)
                    .join(".local")
                    .join("share")
                    .join(APP_IDENTIFIER));
            }
        }
    }

    Err("Could not determine default data directory; pass --data-dir <PATH>".to_string())
}

async fn wait_for_shutdown_signal(shutdown: tokio_util::sync::CancellationToken) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            info!("Received Ctrl+C; shutting down wiskbot-daemon");
            shutdown.cancel();
        }
        _ = terminate => {
            info!("Received SIGTERM; shutting down wiskbot-daemon");
            shutdown.cancel();
        }
        _ = shutdown.cancelled() => {
            info!("Shutdown requested via control API");
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let cli = match parse_cli_args() {
        Ok(args) => args,
        Err(msg) => {
            error!("{msg}");
            std::process::exit(2);
        }
    };

    let data_dir = match cli.data_dir {
        Some(dir) => dir,
        None => match default_data_dir() {
            Ok(dir) => dir,
            Err(msg) => {
                error!("{msg}");
                std::process::exit(2);
            }
        },
    };

    let store = BotStore::new(data_dir.clone());
    if let Err(err) = store.init_and_seed() {
        error!("Failed to initialize WiskBot workspace at '{}': {err}", data_dir.display());
        std::process::exit(1);
    }

    let (auth_token, token_source) = match load_or_create_daemon_token(&data_dir) {
        Ok(res) => res,
        Err(err) => {
            error!("Failed to load or generate daemon auth token: {err}");
            std::process::exit(1);
        }
    };

    let allow_shutdown = cli.bind.is_loopback() || cli.allow_remote_shutdown;
    let state = Arc::new(DaemonState::new_with_shutdown(
        data_dir.clone(),
        store,
        auth_token,
        cli.port,
        allow_shutdown,
    ));

    if cli.once {
        info!(data_dir = %data_dir.display(), "Running single scheduler tick (--once)");
        run_scheduler_tick(Arc::clone(&state)).await;
        state.wait_for_in_flight_tasks(Duration::from_secs(180)).await;
        return;
    }

    let addr = SocketAddr::new(cli.bind, cli.port);
    if !cli.bind.is_loopback() {
        warn!(
            bind = %cli.bind,
            allow_remote_shutdown = allow_shutdown,
            "wiskbot-daemon bound to a non-loopback address — keep behind HTTPS reverse proxy, Tailscale, or firewall"
        );
    }
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(err) => {
            error!("Failed to bind wiskbot-daemon on {addr}: {err}");
            std::process::exit(1);
        }
    };

    let current_pid = std::process::id();
    let runtime_info = DaemonRuntimeInfo {
        port: cli.port,
        pid: current_pid,
        started_at: now_rfc3339(),
    };
    if let Err(err) = write_daemon_runtime_info(&data_dir, &runtime_info) {
        warn!("Could not write daemon runtime metadata: {err}");
    }

    info!(
        addr = %addr,
        data_dir = %data_dir.display(),
        token_source = %token_source,
        tick_secs = cli.tick_secs,
        "wiskbot-daemon started"
    );

    let scheduler_handle =
        spawn_scheduler_loop(Arc::clone(&state), cli.tick_secs, state.shutdown.clone());
    let telegram_handle = spawn_telegram_bridge_loop(Arc::clone(&state), state.shutdown.clone());
    let router = build_router(Arc::clone(&state));
    let shutdown_token = state.shutdown.clone();

    let server_result = axum::serve(listener, router)
        .with_graceful_shutdown(wait_for_shutdown_signal(shutdown_token))
        .await;

    state.shutdown.cancel();
    let _ = scheduler_handle.await;
    let _ = telegram_handle.await;
    state.wait_for_in_flight_tasks(Duration::from_secs(15)).await;
    remove_daemon_runtime_info_if_pid(&data_dir, current_pid);

    if let Err(err) = server_result {
        error!("HTTP server exited with error: {err}");
        std::process::exit(1);
    }

    info!("wiskbot-daemon stopped cleanly");
}
