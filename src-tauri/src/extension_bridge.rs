use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use wiskbot_core::{constant_time_eq, validate_bot_id, BotStore, ErrorPayload};

use crate::secrets::{
    get_extension_bridge_token, get_or_create_extension_bridge_token,
    rotate_extension_bridge_token as secrets_rotate_extension_bridge_token,
};
use crate::AppState;

pub const EXTENSION_BRIDGE_FILE: &str = "extension_bridge.json";
pub const DEFAULT_EXTENSION_PORT: u16 = 47835;
pub const MAX_BODY_BYTES: usize = 64 * 1024;
pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_URL_CHARS: usize = 2048;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_SELECTION_CHARS: usize = 8_000;
pub const MAX_TEXT_CHARS: usize = 32_000;
pub const MAX_PROMPT_CHARS: usize = 4_000;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionBridgeConfig {
    pub enabled: bool,
    pub port: u16,
}

impl Default for ExtensionBridgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_EXTENSION_PORT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedBrowserTab {
    pub url: String,
    pub title: String,
    pub selection: String,
    pub text: String,
    pub received_at: String,
    pub prompt: Option<String>,
    pub bot_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionBridgeStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub has_token: bool,
    pub error: Option<String>,
    pub latest_tab: Option<SharedBrowserTab>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeBotEntry {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
struct IncomingContextPayload {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    selection: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    bot_id: Option<String>,
}

struct BridgeRuntime {
    config: ExtensionBridgeConfig,
    active_token: Option<String>,
    running_port: Option<u16>,
    shutdown: Option<CancellationToken>,
    latest_tab: Option<SharedBrowserTab>,
    last_error: Option<String>,
}

#[derive(Clone)]
pub struct ExtensionBridgeState {
    data_dir: PathBuf,
    runtime: Arc<Mutex<BridgeRuntime>>,
}

impl ExtensionBridgeState {
    pub fn new(data_dir: PathBuf) -> Self {
        let config = load_config(&data_dir);
        Self {
            data_dir,
            runtime: Arc::new(Mutex::new(BridgeRuntime {
                config,
                active_token: None,
                running_port: None,
                shutdown: None,
                latest_tab: None,
                last_error: None,
            })),
        }
    }

    pub fn auto_start_if_enabled(&self, app: AppHandle, store: Arc<Mutex<BotStore>>) {
        let cfg = {
            let guard = self.runtime.lock().ok();
            guard.map(|g| g.config.clone()).unwrap_or_default()
        };
        if !cfg.enabled {
            return;
        }
        let state = self.clone();
        tauri::async_runtime::spawn(async move {
            let token_res = tauri::async_runtime::spawn_blocking(get_or_create_extension_bridge_token).await;
            let token = match token_res {
                Ok(Ok(tok)) => tok,
                Ok(Err(e)) => {
                    state.set_error(Some(e.to_string()));
                    return;
                }
                Err(e) => {
                    state.set_error(Some(format!("Keyring task failed: {e}")));
                    return;
                }
            };
            let _ = state.start_listener(cfg.port, token, app, store).await;
        });
    }

    pub fn stop(&self) {
        if let Ok(mut rt) = self.runtime.lock() {
            if let Some(cancel) = rt.shutdown.take() {
                cancel.cancel();
            }
            rt.running_port = None;
        }
    }

    fn set_error(&self, err: Option<String>) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.last_error = err;
        }
    }

    async fn start_listener(
        &self,
        port: u16,
        token: String,
        app: AppHandle,
        store: Arc<Mutex<BotStore>>,
    ) -> Result<u16, String> {
        let valid_port = validate_port(port)?;
        self.stop();

        let runtime_ref = self.runtime.clone();
        let bots_fn: Arc<dyn Fn() -> Vec<BridgeBotEntry> + Send + Sync> = Arc::new(move || {
            store
                .lock()
                .ok()
                .and_then(|s| s.list_bots().ok())
                .map(|list| {
                    list.into_iter()
                        .map(|b| BridgeBotEntry {
                            id: b.id,
                            name: b.name,
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let on_tab: Arc<dyn Fn(SharedBrowserTab) + Send + Sync> = Arc::new(move |tab| {
            let _ = app.emit("extension-tab-shared", &tab);
        });

        let (bound_addr, cancel) =
            spawn_listener_on(valid_port, runtime_ref.clone(), bots_fn, on_tab)
                .await
                .map_err(|e| {
                    self.set_error(Some(e.clone()));
                    e
                })?;

        if let Ok(mut rt) = runtime_ref.lock() {
            rt.active_token = Some(token);
            rt.running_port = Some(bound_addr.port());
            rt.shutdown = Some(cancel);
            rt.last_error = None;
        }
        Ok(bound_addr.port())
    }

    fn status(&self) -> ExtensionBridgeStatus {
        let rt = self.runtime.lock().ok();
        match rt {
            Some(g) => {
                let has_token = g.active_token.is_some()
                    || get_extension_bridge_token()
                        .ok()
                        .flatten()
                        .is_some();
                ExtensionBridgeStatus {
                    enabled: g.config.enabled,
                    running: g.running_port.is_some(),
                    port: g.running_port.unwrap_or(g.config.port),
                    has_token,
                    error: g.last_error.clone(),
                    latest_tab: g.latest_tab.clone(),
                }
            }
            None => ExtensionBridgeStatus {
                enabled: false,
                running: false,
                port: DEFAULT_EXTENSION_PORT,
                has_token: false,
                error: Some("Extension bridge state unavailable.".to_string()),
                latest_tab: None,
            },
        }
    }
}

fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join(EXTENSION_BRIDGE_FILE)
}

fn load_config(data_dir: &Path) -> ExtensionBridgeConfig {
    let path = config_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return ExtensionBridgeConfig::default();
    };
    let Ok(mut cfg) = serde_json::from_str::<ExtensionBridgeConfig>(&raw) else {
        return ExtensionBridgeConfig::default();
    };
    if cfg.port < 1024 {
        cfg.port = DEFAULT_EXTENSION_PORT;
    }
    cfg
}

fn save_config(data_dir: &Path, cfg: &ExtensionBridgeConfig) -> Result<(), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("Failed to create data directory: {e}"))?;
    let path = config_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize extension bridge config: {e}"))?;
    std::fs::write(&tmp, json)
        .map_err(|e| format!("Failed to write extension bridge config: {e}"))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| format!("Failed to commit extension bridge config: {e}"))?;
    Ok(())
}

fn validate_port(port: u16) -> Result<u16, String> {
    if port < 1024 {
        return Err("Port must be between 1024 and 65535.".to_string());
    }
    Ok(port)
}

pub fn is_allowed_extension_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let rest = if let Some(r) = trimmed.strip_prefix("chrome-extension://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("extension://") {
        r
    } else {
        return false;
    };
    !rest.is_empty() && !rest.contains('/')
}

pub fn validate_shared_tab_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Tab URL is required.".to_string());
    }
    if trimmed.chars().count() > MAX_URL_CHARS {
        return Err("Tab URL is too long.".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("Tab URL contains invalid control characters.".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        return Err("Only http:// and https:// URLs can be shared.".to_string());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.starts_with(':') {
        return Err("Tab URL must include a valid hostname.".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn sanitize_shared_text(raw: &str, max_chars: usize) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len().min(max_chars.saturating_mul(2)));
    let mut count = 0usize;
    for ch in normalized.chars() {
        let is_bidi = matches!(
            ch,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        );
        if is_bidi {
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            continue;
        }
        out.push(ch);
        count += 1;
        if count >= max_chars {
            break;
        }
    }
    out.trim().to_string()
}

async fn spawn_listener_on(
    port: u16,
    runtime: Arc<Mutex<BridgeRuntime>>,
    bots_fn: Arc<dyn Fn() -> Vec<BridgeBotEntry> + Send + Sync>,
    on_tab: Arc<dyn Fn(SharedBrowserTab) + Send + Sync>,
) -> Result<(SocketAddr, CancellationToken), String> {
    let bind_addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("Failed to bind 127.0.0.1:{port}: {e}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("Failed to read bound port: {e}"))?;
    let cancel = CancellationToken::new();
    let cancel_task = cancel.clone();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_task.cancelled() => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _peer)) => {
                            let rt = runtime.clone();
                            let bf = bots_fn.clone();
                            let ot = on_tab.clone();
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, rt, bf, ot).await;
                            });
                        }
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                }
            }
        }
    });

    Ok((local_addr, cancel))
}

struct ParsedHttpHead {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body_prefix: Vec<u8>,
}

async fn read_http_head(stream: &mut TcpStream) -> Result<ParsedHttpHead, (u16, &'static str)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        let n = tokio::time::timeout(IO_TIMEOUT, stream.read(&mut chunk))
            .await
            .map_err(|_| (408, "Request timed out."))?
            .map_err(|_| (400, "Failed to read request."))?;
        if n == 0 {
            return Err((400, "Empty request."));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err((431, "Request headers too large."));
        }
    };

    let head_bytes = &buf[..header_end];
    let body_prefix = buf[header_end + 4..].to_vec();
    let head_str = std::str::from_utf8(head_bytes).map_err(|_| (400, "Invalid UTF-8 headers."))?;
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().ok_or((400, "Missing request line."))?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or((400, "Missing method."))?.to_string();
    let raw_target = parts.next().ok_or((400, "Missing target."))?;
    let path = raw_target.split('?').next().unwrap_or("/").to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    Ok(ParsedHttpHead {
        method,
        path,
        headers,
        body_prefix,
    })
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    cors_origin: Option<&str>,
    content_type: &str,
    body: &str,
) -> Result<(), std::io::Error> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
        body.len()
    );
    if let Some(origin) = cors_origin {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nVary: Origin\r\n"
        ));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body.as_bytes()).await?;
    }
    stream.flush().await?;
    let _ = stream.shutdown().await;
    Ok(())
}

fn json_err(msg: &str) -> String {
    serde_json::json!({ "ok": false, "error": msg }).to_string()
}

async fn handle_connection(
    mut stream: TcpStream,
    runtime: Arc<Mutex<BridgeRuntime>>,
    bots_fn: Arc<dyn Fn() -> Vec<BridgeBotEntry> + Send + Sync>,
    on_tab: Arc<dyn Fn(SharedBrowserTab) + Send + Sync>,
) -> Result<(), std::io::Error> {
    let head = match read_http_head(&mut stream).await {
        Ok(h) => h,
        Err((status, msg)) => {
            let reason = match status {
                408 => "Request Timeout",
                431 => "Request Header Fields Too Large",
                _ => "Bad Request",
            };
            return write_response(
                &mut stream,
                status,
                reason,
                None,
                "application/json",
                &json_err(msg),
            )
            .await;
        }
    };

    // Anti-CSRF Origin guard: reject any non-extension Origin before auth or CORS.
    let allowed_origin: Option<String> = match head.headers.get("origin") {
        Some(origin) => {
            if !is_allowed_extension_origin(origin) {
                return write_response(
                    &mut stream,
                    403,
                    "Forbidden",
                    None,
                    "application/json",
                    &json_err("Forbidden origin. Only browser extension origins are allowed."),
                )
                .await;
            }
            Some(origin.trim().to_string())
        }
        None => None,
    };
    let cors = allowed_origin.as_deref();

    if head.method.eq_ignore_ascii_case("OPTIONS") {
        return write_response(&mut stream, 204, "No Content", cors, "text/plain", "").await;
    }

    // Constant-time Bearer token check.
    let provided = head
        .headers
        .get("authorization")
        .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
        .map(str::trim)
        .unwrap_or("");
    let expected = runtime
        .lock()
        .ok()
        .and_then(|rt| rt.active_token.clone())
        .unwrap_or_default();
    if expected.is_empty()
        || provided.is_empty()
        || !constant_time_eq(provided.as_bytes(), expected.as_bytes())
    {
        return write_response(
            &mut stream,
            401,
            "Unauthorized",
            cors,
            "application/json",
            &json_err("Invalid or missing pairing token."),
        )
        .await;
    }

    match (head.method.as_str(), head.path.as_str()) {
        ("GET", "/health") => {
            let body = serde_json::json!({
                "ok": true,
                "version": env!("CARGO_PKG_VERSION"),
                "active_bots": bots_fn(),
            })
            .to_string();
            write_response(&mut stream, 200, "OK", cors, "application/json", &body).await
        }
        ("POST", "/context") => {
            if head
                .headers
                .get("transfer-encoding")
                .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
            {
                return write_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    cors,
                    "application/json",
                    &json_err("Chunked transfer encoding is not supported."),
                )
                .await;
            }
            let content_len: usize = match head
                .headers
                .get("content-length")
                .and_then(|v| v.parse::<usize>().ok())
            {
                Some(n) => n,
                None => {
                    return write_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        cors,
                        "application/json",
                        &json_err("Content-Length header is required."),
                    )
                    .await;
                }
            };
            if content_len > MAX_BODY_BYTES {
                return write_response(
                    &mut stream,
                    413,
                    "Payload Too Large",
                    cors,
                    "application/json",
                    &json_err("Shared tab payload exceeds the 64 KiB limit."),
                )
                .await;
            }

            let mut body = head.body_prefix;
            if body.len() > content_len {
                body.truncate(content_len);
            }
            while body.len() < content_len {
                let mut chunk = vec![0u8; (content_len - body.len()).min(8192)];
                let read = match tokio::time::timeout(IO_TIMEOUT, stream.read(&mut chunk)).await {
                    Ok(Ok(0)) => break,
                    Ok(Ok(n)) => n,
                    Ok(Err(_)) | Err(_) => {
                        return write_response(
                            &mut stream,
                            400,
                            "Bad Request",
                            cors,
                            "application/json",
                            &json_err("Incomplete request body."),
                        )
                        .await;
                    }
                };
                body.extend_from_slice(&chunk[..read]);
            }
            if body.len() < content_len {
                return write_response(
                    &mut stream,
                    400,
                    "Bad Request",
                    cors,
                    "application/json",
                    &json_err("Incomplete request body."),
                )
                .await;
            }

            let payload: IncomingContextPayload = match serde_json::from_slice(&body) {
                Ok(p) => p,
                Err(_) => {
                    return write_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        cors,
                        "application/json",
                        &json_err("Invalid JSON payload."),
                    )
                    .await;
                }
            };

            let url = match validate_shared_tab_url(&payload.url) {
                Ok(u) => u,
                Err(msg) => {
                    return write_response(
                        &mut stream,
                        400,
                        "Bad Request",
                        cors,
                        "application/json",
                        &json_err(&msg),
                    )
                    .await;
                }
            };

            let bot_id = match payload.bot_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) => match validate_bot_id(id) {
                    Ok(()) => Some(id.to_string()),
                    Err(_) => {
                        return write_response(
                            &mut stream,
                            400,
                            "Bad Request",
                            cors,
                            "application/json",
                            &json_err("Invalid bot_id."),
                        )
                        .await;
                    }
                },
                None => None,
            };

            let title = sanitize_shared_text(&payload.title, MAX_TITLE_CHARS);
            let selection = sanitize_shared_text(&payload.selection, MAX_SELECTION_CHARS);
            let text = sanitize_shared_text(&payload.text, MAX_TEXT_CHARS);
            let prompt = payload
                .prompt
                .as_deref()
                .map(|p| sanitize_shared_text(p, MAX_PROMPT_CHARS))
                .filter(|p| !p.is_empty());

            let tab = SharedBrowserTab {
                url,
                title,
                selection,
                text,
                received_at: Utc::now().to_rfc3339(),
                prompt,
                bot_id,
            };

            if let Ok(mut rt) = runtime.lock() {
                rt.latest_tab = Some(tab.clone());
            }
            on_tab(tab.clone());

            let res_body = serde_json::json!({
                "ok": true,
                "received_at": tab.received_at,
            })
            .to_string();
            write_response(&mut stream, 200, "OK", cors, "application/json", &res_body).await
        }
        _ => {
            write_response(
                &mut stream,
                404,
                "Not Found",
                cors,
                "application/json",
                &json_err("Endpoint not found."),
            )
            .await
        }
    }
}

fn err_payload(msg: impl Into<String>) -> ErrorPayload {
    ErrorPayload {
        code: "extension_bridge_error".to_string(),
        message: msg.into(),
        details: None,
    }
}

#[tauri::command]
pub async fn get_extension_bridge_status(
    ext_state: State<'_, ExtensionBridgeState>,
) -> Result<ExtensionBridgeStatus, ErrorPayload> {
    let state = ext_state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.status())
        .await
        .map_err(|e| err_payload(format!("Failed to read extension bridge status: {e}")))
}

#[tauri::command]
pub async fn set_extension_bridge_enabled(
    enabled: bool,
    port: Option<u16>,
    app: AppHandle,
    app_state: State<'_, AppState>,
    ext_state: State<'_, ExtensionBridgeState>,
) -> Result<ExtensionBridgeStatus, ErrorPayload> {
    let target_port = {
        let current = ext_state
            .runtime
            .lock()
            .map(|rt| rt.config.port)
            .unwrap_or(DEFAULT_EXTENSION_PORT);
        validate_port(port.unwrap_or(current)).map_err(err_payload)?
    };
    let cfg = ExtensionBridgeConfig {
        enabled,
        port: target_port,
    };
    let data_dir = ext_state.data_dir.clone();
    let cfg_save = cfg.clone();
    tauri::async_runtime::spawn_blocking(move || save_config(&data_dir, &cfg_save))
        .await
        .map_err(|e| err_payload(format!("Config save task failed: {e}")))?
        .map_err(err_payload)?;

    if let Ok(mut rt) = ext_state.runtime.lock() {
        rt.config = cfg;
    }

    if enabled {
        let token = tauri::async_runtime::spawn_blocking(get_or_create_extension_bridge_token)
            .await
            .map_err(|e| err_payload(format!("Keyring task failed: {e}")))?
            .map_err(|e| err_payload(e.to_string()))?;
        ext_state
            .start_listener(target_port, token, app, app_state.store.clone())
            .await
            .map_err(err_payload)?;
    } else {
        ext_state.stop();
        ext_state.set_error(None);
    }

    let state = ext_state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || state.status())
        .await
        .map_err(|e| err_payload(format!("Status task failed: {e}")))
}

#[tauri::command]
pub async fn reveal_extension_bridge_token(
    ext_state: State<'_, ExtensionBridgeState>,
) -> Result<String, ErrorPayload> {
    let token = tauri::async_runtime::spawn_blocking(get_or_create_extension_bridge_token)
        .await
        .map_err(|e| err_payload(format!("Keyring task failed: {e}")))?
        .map_err(|e| err_payload(e.to_string()))?;
    if let Ok(mut rt) = ext_state.runtime.lock() {
        if rt.running_port.is_some() {
            rt.active_token = Some(token.clone());
        }
    }
    Ok(token)
}

#[tauri::command]
pub async fn rotate_extension_bridge_token(
    ext_state: State<'_, ExtensionBridgeState>,
) -> Result<String, ErrorPayload> {
    let new_token = tauri::async_runtime::spawn_blocking(secrets_rotate_extension_bridge_token)
        .await
        .map_err(|e| err_payload(format!("Keyring task failed: {e}")))?
        .map_err(|e| err_payload(e.to_string()))?;
    if let Ok(mut rt) = ext_state.runtime.lock() {
        rt.active_token = Some(new_token.clone());
    }
    Ok(new_token)
}

#[tauri::command]
pub fn clear_shared_browser_tab(
    ext_state: State<'_, ExtensionBridgeState>,
) -> Result<(), ErrorPayload> {
    if let Ok(mut rt) = ext_state.runtime.lock() {
        rt.latest_tab = None;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn spawn_test_server(
        token: &str,
    ) -> (
        SocketAddr,
        Arc<Mutex<BridgeRuntime>>,
        Arc<Mutex<Vec<SharedBrowserTab>>>,
        CancellationToken,
    ) {
        let rt = Arc::new(Mutex::new(BridgeRuntime {
            config: ExtensionBridgeConfig {
                enabled: true,
                port: 0,
            },
            active_token: Some(token.to_string()),
            running_port: None,
            shutdown: None,
            latest_tab: None,
            last_error: None,
        }));
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_cb = captured.clone();
        let bots_fn: Arc<dyn Fn() -> Vec<BridgeBotEntry> + Send + Sync> = Arc::new(|| {
            vec![BridgeBotEntry {
                id: "wisk".to_string(),
                name: "Wisk".to_string(),
            }]
        });
        let on_tab: Arc<dyn Fn(SharedBrowserTab) + Send + Sync> = Arc::new(move |tab| {
            if let Ok(mut list) = captured_cb.lock() {
                list.push(tab);
            }
        });
        let (addr, cancel) = spawn_listener_on(0, rt.clone(), bots_fn, on_tab)
            .await
            .expect("bind test listener");
        (addr, rt, captured, cancel)
    }

    async fn send_raw(addr: SocketAddr, req: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).await.expect("connect");
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut resp = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => resp.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset && !resp.is_empty() => break,
                Err(e) => panic!("read: {e:?}"),
            }
        }
        let text = String::from_utf8_lossy(&resp).to_string();
        let status = text
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        (status, text)
    }

    #[tokio::test]
    async fn extension_bridge_rejects_missing_or_wrong_token_with_401() {
        let (addr, _rt, _captured, cancel) = spawn_test_server("secret-token-123").await;
        let (s1, _) = send_raw(addr, "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(s1, 401);

        let (s2, _) = send_raw(
            addr,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer wrong\r\n\r\n",
        )
        .await;
        assert_eq!(s2, 401);

        let (s3, body) = send_raw(
            addr,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer secret-token-123\r\n\r\n",
        )
        .await;
        assert_eq!(s3, 200);
        assert!(body.contains("\"active_bots\""));
        cancel.cancel();
    }

    #[tokio::test]
    async fn extension_bridge_blocks_web_origin_csrf_with_403() {
        let (addr, _rt, _captured, cancel) = spawn_test_server("secret-token-123").await;
        let (s1, _) = send_raw(
            addr,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nAuthorization: Bearer secret-token-123\r\n\r\n",
        )
        .await;
        assert_eq!(s1, 403);

        let (s2, _) = send_raw(
            addr,
            "OPTIONS /context HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://localhost:3000\r\n\r\n",
        )
        .await;
        assert_eq!(s2, 403);

        let (s3, opt_resp) = send_raw(
            addr,
            "OPTIONS /context HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abcdefghijklmnop\r\n\r\n",
        )
        .await;
        assert_eq!(s3, 204);
        assert!(opt_resp.contains("Access-Control-Allow-Origin: chrome-extension://abcdefghijklmnop"));
        cancel.cancel();
    }

    #[tokio::test]
    async fn extension_bridge_rejects_non_http_urls_and_oversized_body() {
        let (addr, _rt, captured, cancel) = spawn_test_server("secret-token-123").await;

        for bad_url in [
            "chrome://settings",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
        ] {
            let payload = serde_json::json!({
                "url": bad_url,
                "title": "Bad",
                "text": "hello",
            })
            .to_string();
            let req = format!(
                "POST /context HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://ext123\r\nAuthorization: Bearer secret-token-123\r\nContent-Length: {}\r\n\r\n{}",
                payload.len(),
                payload
            );
            let (status, _) = send_raw(addr, &req).await;
            assert_eq!(status, 400, "url should be rejected: {bad_url}");
        }

        // Send headers declaring an oversized body without flooding the loopback receive buffer.
        let req_big = format!(
            "POST /context HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://ext123\r\nAuthorization: Bearer secret-token-123\r\nContent-Length: {}\r\n\r\n{{}}",
            MAX_BODY_BYTES + 100
        );
        let (status_big, _) = send_raw(addr, &req_big).await;
        assert_eq!(status_big, 413);
        assert!(captured.lock().unwrap().is_empty());
        cancel.cancel();
    }

    #[tokio::test]
    async fn extension_bridge_accepts_valid_context_sanitizes_and_invalidates_rotated_token() {
        let (addr, rt, captured, cancel) = spawn_test_server("tok-v1").await;
        let payload = serde_json::json!({
            "url": "https://example.com/docs",
            "title": "Doc\u{202E} Title\u{0007}",
            "selection": "picked\u{2066} text",
            "text": "Line 1\r\nLine 2\u{0000}\u{202B}!",
            "prompt": "Summarize this",
            "bot_id": "wisk",
        })
        .to_string();
        let req = format!(
            "POST /context HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://ext123\r\nAuthorization: Bearer tok-v1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let (status, _) = send_raw(addr, &req).await;
        assert_eq!(status, 200);

        let tabs = captured.lock().unwrap().clone();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].title, "Doc Title");
        assert_eq!(tabs[0].selection, "picked text");
        assert_eq!(tabs[0].text, "Line 1\nLine 2!");
        assert_eq!(tabs[0].prompt.as_deref(), Some("Summarize this"));
        assert_eq!(tabs[0].bot_id.as_deref(), Some("wisk"));

        // Rotate in-memory token and confirm the old token stops working immediately.
        rt.lock().unwrap().active_token = Some("tok-v2".to_string());
        let (s_old, _) = send_raw(
            addr,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-v1\r\n\r\n",
        )
        .await;
        assert_eq!(s_old, 401);

        let (s_new, _) = send_raw(
            addr,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer tok-v2\r\n\r\n",
        )
        .await;
        assert_eq!(s_new, 200);
        cancel.cancel();
    }
}
