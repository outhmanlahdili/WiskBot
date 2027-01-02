//! Opt-in, allowlisted Telegram approval and chat bridge types, security helpers,
//! config store, and token-redacting Bot API client (long-polling only).

use std::path::PathBuf;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::approvals::{validate_request_id, QueuedApproval};
use crate::daemon::{constant_time_eq, sha256_hex};
use crate::error::CoreError;
use crate::storage::{
    ensure_dir, read_optional_string_bounded, with_file_lock, write_string_safely,
};

pub const TELEGRAM_BRIDGE_FILE: &str = "telegram_bridge.json";
const TELEGRAM_LOCK_FILE: &str = ".telegram_bridge.lock";
pub const TELEGRAM_TOKEN_ENV: &str = "WISKBOT_TELEGRAM_BOT_TOKEN";
pub const TELEGRAM_KEYRING_ACCOUNT: &str = "bridge:telegram_bot_token";
pub const DEFAULT_TELEGRAM_API_BASE: &str = "https://api.telegram.org";

const MAX_CONFIG_BYTES: usize = 256 * 1024;
const MAX_TOKEN_LEN: usize = 128;
pub const MAX_ALLOWED_USERS: usize = 16;
pub const MAX_NOTIFIED_IDS: usize = 200;
const MAX_PREVIEW_CHARS: usize = 500;
pub const MAX_REPLY_CHARS: usize = 3500;

fn default_true() -> bool {
    true
}

/// Non-secret persisted Telegram bridge configuration (`telegram_bridge.json`).
/// Bot tokens are NEVER stored here — only in the OS keyring or `WISKBOT_TELEGRAM_BOT_TOKEN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramBridgeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_user_ids: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<i64>,
    #[serde(default = "default_true")]
    pub notify_approvals: bool,
    #[serde(default = "default_true")]
    pub notify_completions: bool,
    #[serde(default = "default_true")]
    pub allow_chat_trigger: bool,
    #[serde(default)]
    pub last_update_id: i64,
    #[serde(default)]
    pub notified_approval_ids: Vec<String>,
}

impl Default for TelegramBridgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allowed_user_ids: Vec::new(),
            chat_id: None,
            notify_approvals: true,
            notify_completions: true,
            allow_chat_trigger: true,
            last_update_id: 0,
            notified_approval_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramBridgeSummary {
    pub config: TelegramBridgeConfig,
    pub has_token: bool,
    pub token_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramBotInfo {
    pub id: i64,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub first_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramTestResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_username: Option<String>,
    pub message: String,
    pub ping_sent: bool,
}

/// Validates a Telegram BotFather token format without logging it.
pub fn validate_telegram_token(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Telegram bot token cannot be empty.".to_string(),
        ));
    }
    if trimmed.len() > MAX_TOKEN_LEN
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(CoreError::Validation(
            "Telegram bot token has an invalid format.".to_string(),
        ));
    }
    let Some((id_part, secret_part)) = trimmed.split_once(':') else {
        return Err(CoreError::Validation(
            "Telegram bot token must match the '<digits>:<secret>' format from @BotFather."
                .to_string(),
        ));
    };
    if id_part.is_empty() || !id_part.chars().all(|c| c.is_ascii_digit()) || secret_part.is_empty()
    {
        return Err(CoreError::Validation(
            "Telegram bot token must match the '<digits>:<secret>' format from @BotFather."
                .to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Validates and normalizes `TelegramBridgeConfig` (enforcing fail-closed allowlist rules).
pub fn validate_telegram_config(
    cfg: &TelegramBridgeConfig,
) -> Result<TelegramBridgeConfig, CoreError> {
    let mut users = Vec::new();
    for &id in &cfg.allowed_user_ids {
        if id <= 0 {
            return Err(CoreError::Validation(
                "Telegram User IDs must be positive integers.".to_string(),
            ));
        }
        if !users.contains(&id) {
            users.push(id);
        }
    }
    if users.len() > MAX_ALLOWED_USERS {
        return Err(CoreError::Validation(format!(
            "At most {MAX_ALLOWED_USERS} Telegram User IDs are allowed."
        )));
    }
    if cfg.enabled && users.is_empty() {
        return Err(CoreError::Validation(
            "Add at least one numeric Telegram User ID before enabling the Telegram bridge."
                .to_string(),
        ));
    }

    let mut notified = Vec::new();
    for id in &cfg.notified_approval_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !notified.iter().any(|existing| existing == trimmed) {
            notified.push(trimmed.to_string());
        }
    }
    if notified.len() > MAX_NOTIFIED_IDS {
        let drain_count = notified.len() - MAX_NOTIFIED_IDS;
        notified.drain(..drain_count);
    }

    Ok(TelegramBridgeConfig {
        enabled: cfg.enabled,
        allowed_user_ids: users,
        chat_id: cfg.chat_id,
        notify_approvals: cfg.notify_approvals,
        notify_completions: cfg.notify_completions,
        allow_chat_trigger: cfg.allow_chat_trigger,
        last_update_id: cfg.last_update_id.max(0),
        notified_approval_ids: notified,
    })
}

/// Strips `bot<token>` and raw `<token>` from any error text before logging or returning to UI.
pub fn sanitize_telegram_error(raw: &str, token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return raw.to_string();
    }
    raw.replace(&format!("bot{trimmed}"), "bot[REDACTED]")
        .replace(trimmed, "[REDACTED]")
}

/// Strictly allows only explicitly allowlisted users in private DM chats.
pub fn is_authorized_telegram_sender(
    cfg: &TelegramBridgeConfig,
    user_id: i64,
    chat_type: &str,
) -> bool {
    cfg.enabled && chat_type == "private" && cfg.allowed_user_ids.contains(&user_id)
}

/// Deterministic 8-hex-char tag binding a Telegram callback button to an exact pending approval.
pub fn approval_callback_tag(approval: &QueuedApproval) -> String {
    let payload = format!(
        "wiskbot-tg-v1:{}:{}:{}:{}",
        approval.request_id, approval.bot_id, approval.tool, approval.arguments_preview
    );
    sha256_hex(&payload)[..8].to_string()
}

pub fn build_approval_callback_data(approve: bool, approval: &QueuedApproval) -> String {
    let prefix = if approve { "a" } else { "r" };
    let data = format!(
        "{prefix}:{}:{}",
        approval.request_id,
        approval_callback_tag(approval)
    );
    debug_assert!(
        data.len() <= 64,
        "Telegram callback_data exceeds 64 bytes: {}",
        data.len()
    );
    data
}

pub fn parse_approval_callback_data(data: &str) -> Option<(bool, String, String)> {
    let mut parts = data.split(':');
    let action = parts.next()?;
    let request_id = parts.next()?;
    let tag = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let approve = match action {
        "a" => true,
        "r" => false,
        _ => return None,
    };
    validate_request_id(request_id).ok()?;
    if tag.len() != 8 || !tag.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some((approve, request_id.to_string(), tag.to_ascii_lowercase()))
}

pub fn verify_approval_callback_tag(approval: &QueuedApproval, tag: &str) -> bool {
    let expected = approval_callback_tag(approval);
    constant_time_eq(expected.as_bytes(), tag.to_ascii_lowercase().as_bytes())
}

fn sanitize_plain_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .take(max_chars)
        .collect();
    if raw.chars().count() > max_chars {
        format!("{cleaned}…")
    } else {
        cleaned
    }
}

pub fn truncate_telegram_text(raw: &str) -> String {
    sanitize_plain_text(raw, MAX_REPLY_CHARS)
}

pub fn format_approval_message(approval: &QueuedApproval) -> String {
    let context = approval
        .routine_name
        .as_deref()
        .or(approval.workflow_key.as_deref())
        .unwrap_or("Background run");
    let preview = sanitize_plain_text(&approval.arguments_preview, MAX_PREVIEW_CHARS);
    let risk = format!("{:?}", approval.risk_level).to_uppercase();
    format!(
        "Approval required [{risk}]\nBot: {}\nSource: {context}\nTool: {}\n\n{preview}",
        approval.bot_id, approval.tool
    )
}

pub fn build_approval_inline_keyboard(approval: &QueuedApproval) -> Value {
    json!({
        "inline_keyboard": [[
            {
                "text": "Approve",
                "callback_data": build_approval_callback_data(true, approval)
            },
            {
                "text": "Reject",
                "callback_data": build_approval_callback_data(false, approval)
            }
        ]]
    })
}

#[derive(Debug, Clone)]
pub struct TelegramBridgeStore {
    data_dir: PathBuf,
    file_path: PathBuf,
    lock_path: PathBuf,
}

impl TelegramBridgeStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let file_path = data_dir.join(TELEGRAM_BRIDGE_FILE);
        let lock_path = data_dir.join(TELEGRAM_LOCK_FILE);
        Self {
            data_dir,
            file_path,
            lock_path,
        }
    }

    pub fn load(&self) -> Result<TelegramBridgeConfig, CoreError> {
        let Some(raw) = read_optional_string_bounded(&self.file_path, MAX_CONFIG_BYTES)? else {
            return Ok(TelegramBridgeConfig::default());
        };
        if raw.trim().is_empty() {
            return Ok(TelegramBridgeConfig::default());
        }
        serde_json::from_str::<TelegramBridgeConfig>(&raw).map_err(|e| CoreError::InvalidJson {
            file: TELEGRAM_BRIDGE_FILE.to_string(),
            message: e.to_string(),
        })
    }

    pub fn save(&self, cfg: &TelegramBridgeConfig) -> Result<TelegramBridgeConfig, CoreError> {
        let validated = validate_telegram_config(cfg)?;
        with_file_lock(&self.lock_path, || {
            ensure_dir(&self.data_dir)?;
            let json =
                serde_json::to_string_pretty(&validated).map_err(|e| CoreError::InvalidJson {
                    file: TELEGRAM_BRIDGE_FILE.to_string(),
                    message: e.to_string(),
                })?;
            write_string_safely(&self.file_path, &format!("{json}\n"))?;
            Ok(validated)
        })
    }

    pub fn record_notified(&self, request_id: &str) -> Result<(), CoreError> {
        with_file_lock(&self.lock_path, || {
            let mut cfg = self.load()?;
            if !cfg.notified_approval_ids.iter().any(|x| x == request_id) {
                cfg.notified_approval_ids.push(request_id.to_string());
                if cfg.notified_approval_ids.len() > MAX_NOTIFIED_IDS {
                    let drop_n = cfg.notified_approval_ids.len() - MAX_NOTIFIED_IDS;
                    cfg.notified_approval_ids.drain(..drop_n);
                }
                ensure_dir(&self.data_dir)?;
                let json = serde_json::to_string_pretty(&cfg).map_err(|e| CoreError::InvalidJson {
                    file: TELEGRAM_BRIDGE_FILE.to_string(),
                    message: e.to_string(),
                })?;
                write_string_safely(&self.file_path, &format!("{json}\n"))?;
            }
            Ok(())
        })
    }

    pub fn update_cursor(
        &self,
        last_update_id: i64,
        chat_id: Option<i64>,
    ) -> Result<(), CoreError> {
        with_file_lock(&self.lock_path, || {
            let mut cfg = self.load()?;
            let mut changed = false;
            if last_update_id > cfg.last_update_id {
                cfg.last_update_id = last_update_id;
                changed = true;
            }
            if cfg.chat_id.is_none() && chat_id.is_some() {
                cfg.chat_id = chat_id;
                changed = true;
            }
            if changed {
                ensure_dir(&self.data_dir)?;
                let json = serde_json::to_string_pretty(&cfg).map_err(|e| CoreError::InvalidJson {
                    file: TELEGRAM_BRIDGE_FILE.to_string(),
                    message: e.to_string(),
                })?;
                write_string_safely(&self.file_path, &format!("{json}\n"))?;
            }
            Ok(())
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramUser {
    pub id: i64,
    #[serde(default)]
    pub username: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramChat {
    pub id: i64,
    #[serde(rename = "type", default)]
    pub chat_type: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramMessage {
    pub message_id: i64,
    #[serde(default)]
    pub from: Option<TelegramUser>,
    pub chat: TelegramChat,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramCallbackQuery {
    pub id: String,
    pub from: TelegramUser,
    #[serde(default)]
    pub message: Option<TelegramMessage>,
    #[serde(default)]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TelegramUpdate {
    pub update_id: i64,
    #[serde(default)]
    pub message: Option<TelegramMessage>,
    #[serde(default)]
    pub callback_query: Option<TelegramCallbackQuery>,
}

#[derive(Debug, Clone)]
pub struct TelegramClient {
    base_url: String,
    token: String,
    http: Client,
}

impl TelegramClient {
    pub fn new(token: String) -> Result<Self, CoreError> {
        Self::with_base_url(DEFAULT_TELEGRAM_API_BASE.to_string(), token)
    }

    pub fn with_base_url(base_url: String, token: String) -> Result<Self, CoreError> {
        let valid_token = validate_telegram_token(&token)?;
        let http = Client::builder()
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|e| CoreError::Provider {
                provider: "telegram".to_string(),
                message: format!("Failed to initialize HTTP client: {e}"),
            })?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token: valid_token,
            http,
        })
    }

    fn endpoint(&self, method: &str) -> String {
        format!("{}/bot{}/{method}", self.base_url, self.token)
    }

    async fn post_json(&self, method: &str, body: &Value) -> Result<Value, CoreError> {
        let url = self.endpoint(method);
        let resp = self
            .http
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| CoreError::Provider {
                provider: "telegram".to_string(),
                message: sanitize_telegram_error(&e.to_string(), &self.token),
            })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| CoreError::Provider {
            provider: "telegram".to_string(),
            message: sanitize_telegram_error(&e.to_string(), &self.token),
        })?;
        let parsed: Value = serde_json::from_str(&text).map_err(|e| CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!(
                "Telegram API ({status}) returned invalid JSON: {}",
                sanitize_telegram_error(&e.to_string(), &self.token)
            ),
        })?;
        if !status.is_success() || parsed.get("ok").and_then(Value::as_bool) != Some(true) {
            let desc = parsed
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Telegram API request failed");
            return Err(CoreError::Provider {
                provider: "telegram".to_string(),
                message: format!(
                    "Telegram API error ({status}): {}",
                    sanitize_telegram_error(desc, &self.token)
                ),
            });
        }
        Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn get_me(&self) -> Result<TelegramBotInfo, CoreError> {
        let result = self.post_json("getMe", &json!({})).await?;
        serde_json::from_value::<TelegramBotInfo>(result).map_err(|e| CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!("Unexpected getMe payload: {e}"),
        })
    }

    pub async fn get_updates(
        &self,
        offset: i64,
        timeout_secs: u64,
    ) -> Result<Vec<TelegramUpdate>, CoreError> {
        let result = self
            .post_json(
                "getUpdates",
                &json!({
                    "offset": offset,
                    "timeout": timeout_secs,
                    "allowed_updates": ["message", "callback_query"]
                }),
            )
            .await?;
        serde_json::from_value::<Vec<TelegramUpdate>>(result).map_err(|e| CoreError::Provider {
            provider: "telegram".to_string(),
            message: format!("Unexpected getUpdates payload: {e}"),
        })
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        reply_markup: Option<Value>,
    ) -> Result<i64, CoreError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "text": truncate_telegram_text(text),
        });
        if let Some(markup) = reply_markup {
            payload["reply_markup"] = markup;
        }
        let result = self.post_json("sendMessage", &payload).await?;
        Ok(result
            .get("message_id")
            .and_then(Value::as_i64)
            .unwrap_or(0))
    }

    pub async fn answer_callback_query(
        &self,
        callback_id: &str,
        text: &str,
    ) -> Result<(), CoreError> {
        let _ = self
            .post_json(
                "answerCallbackQuery",
                &json!({
                    "callback_query_id": callback_id,
                    "text": sanitize_plain_text(text, 180),
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
    ) -> Result<(), CoreError> {
        let _ = self
            .post_json(
                "editMessageText",
                &json!({
                    "chat_id": chat_id,
                    "message_id": message_id,
                    "text": truncate_telegram_text(text),
                }),
            )
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolCall;
    use tempfile::tempdir;

    #[test]
    fn config_rejects_enabled_without_allowlist_and_never_stores_token() {
        let dir = tempdir().unwrap();
        let store = TelegramBridgeStore::new(dir.path().to_path_buf());

        let bad = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![],
            ..TelegramBridgeConfig::default()
        };
        assert!(store.save(&bad).is_err());

        let ok = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![123456789, 123456789],
            ..TelegramBridgeConfig::default()
        };
        let saved = store.save(&ok).unwrap();
        assert_eq!(saved.allowed_user_ids, vec![123456789]);
        let raw = std::fs::read_to_string(dir.path().join(TELEGRAM_BRIDGE_FILE)).unwrap();
        assert!(!raw.contains("token"));
    }

    #[test]
    fn callback_tag_binds_exact_approval_and_rejects_tamper() {
        let approval = QueuedApproval::new(
            "wisk".to_string(),
            Some("r1".to_string()),
            Some("Daily".to_string()),
            ToolCall::WriteFile {
                path: "notes.md".to_string(),
                content: "hello".to_string(),
            },
        );
        let data = build_approval_callback_data(true, &approval);
        assert!(data.len() <= 64);
        let (approve, req_id, tag) = parse_approval_callback_data(&data).unwrap();
        assert!(approve);
        assert_eq!(req_id, approval.request_id);
        assert!(verify_approval_callback_tag(&approval, &tag));

        // Mutating the underlying tool preview invalidates the callback tag.
        let mut tampered = approval.clone();
        tampered.arguments_preview.push_str(" evil");
        assert!(!verify_approval_callback_tag(&tampered, &tag));
        assert!(parse_approval_callback_data("a:bad/id:deadbeef").is_none());
    }

    #[test]
    fn allowlist_requires_private_dm_and_authorized_user() {
        let cfg = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![42],
            ..TelegramBridgeConfig::default()
        };
        assert!(is_authorized_telegram_sender(&cfg, 42, "private"));
        assert!(!is_authorized_telegram_sender(&cfg, 42, "group"));
        assert!(!is_authorized_telegram_sender(&cfg, 99, "private"));
        let mut disabled = cfg.clone();
        disabled.enabled = false;
        assert!(!is_authorized_telegram_sender(&disabled, 42, "private"));
    }

    #[test]
    fn sanitize_error_redacts_bot_token() {
        let token = "123456:ABC-DEF_secret";
        let err = format!("error sending request for url (https://api.telegram.org/bot{token}/getMe)");
        let clean = sanitize_telegram_error(&err, token);
        assert!(!clean.contains(token));
        assert!(clean.contains("bot[REDACTED]"));
    }
}
