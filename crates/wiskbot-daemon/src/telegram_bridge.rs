//! Background Telegram long-polling approval and chat bridge for `wiskbot-daemon`.
//!
//! Security guarantees:
//! - Opt-in & fail-closed (disabled or missing allowlist/token -> zero network traffic).
//! - Private DM allowlist enforced on every incoming message and callback query.
//! - Callback buttons are bound via SHA-256 tag to the exact pending approval.
//! - Resolutions always run through `Scheduler::resolve` (preserving Sprint 1–3 gates & audits).

use std::sync::Arc;
use std::time::Duration;

use keyring::Entry;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use wiskbot_core::{
    build_approval_inline_keyboard, format_approval_message, is_authorized_telegram_sender,
    parse_approval_callback_data, truncate_telegram_text, validate_bot_id,
    validate_telegram_token, verify_approval_callback_tag, ApprovalDecision, ExecutionTarget,
    QueuedApprovalStatus, TelegramBridgeConfig, TelegramBridgeStore, TelegramClient,
    TelegramUpdate, DAEMON_KEYRING_SERVICE, TELEGRAM_KEYRING_ACCOUNT, TELEGRAM_TOKEN_ENV,
};

use crate::scheduler::build_daemon_status;
use crate::{with_store, DaemonState};

const IDLE_RECHECK_SECS: u64 = 15;
const POLL_TIMEOUT_SECS: u64 = 20;
const MAX_BACKOFF_SECS: u64 = 30;
const MAX_APPROVAL_CARDS_PER_LIST: usize = 5;

/// Resolves the Telegram bot token headlessly: env var first, then OS keyring.
pub fn resolve_telegram_token_headless() -> (Option<String>, &'static str) {
    if let Ok(env_val) = std::env::var(TELEGRAM_TOKEN_ENV) {
        if let Ok(valid) = validate_telegram_token(&env_val) {
            return (Some(valid), "env");
        }
    }
    if let Ok(entry) = Entry::new(DAEMON_KEYRING_SERVICE, TELEGRAM_KEYRING_ACCOUNT) {
        if let Ok(val) = entry.get_password() {
            if let Ok(valid) = validate_telegram_token(&val) {
                return (Some(valid), "keyring");
            }
        }
    }
    (None, "none")
}

fn is_daemon_approval(a: &wiskbot_core::QueuedApproval) -> bool {
    a.execution_target != Some(ExecutionTarget::Local) && a.status == QueuedApprovalStatus::Pending
}

/// Pushes newly queued daemon approvals to the configured private chat with inline Approve/Reject buttons.
pub async fn push_pending_approvals(
    state: &Arc<DaemonState>,
    tg_store: &TelegramBridgeStore,
    client: &TelegramClient,
    cfg: &mut TelegramBridgeConfig,
) {
    if !cfg.notify_approvals {
        return;
    }
    let Some(chat_id) = cfg.chat_id else {
        return;
    };
    let pending = match with_store(Arc::clone(&state.store), |s| s.load_pending_approvals(None)).await
    {
        Ok(items) => items,
        Err(err) => {
            warn!(error = %err, "Telegram bridge failed to load pending approvals");
            return;
        }
    };

    for approval in pending.into_iter().filter(is_daemon_approval) {
        if cfg
            .notified_approval_ids
            .iter()
            .any(|id| id == &approval.request_id)
        {
            continue;
        }
        let text = format_approval_message(&approval);
        let kb = build_approval_inline_keyboard(&approval);
        match client.send_message(chat_id, &text, Some(kb)).await {
            Ok(_) => {
                cfg.notified_approval_ids.push(approval.request_id.clone());
                if let Err(err) = tg_store.record_notified(&approval.request_id) {
                    warn!(error = %err, "Failed to persist notified Telegram approval ID");
                }
            }
            Err(err) => {
                warn!(error = %err, "Failed to send Telegram approval card");
                break;
            }
        }
    }
}

async fn handle_callback_query(
    state: &Arc<DaemonState>,
    client: &TelegramClient,
    cfg: &TelegramBridgeConfig,
    cb: wiskbot_core::TelegramCallbackQuery,
) {
    let chat_type = cb
        .message
        .as_ref()
        .map(|m| m.chat.chat_type.as_str())
        .unwrap_or("");
    if !is_authorized_telegram_sender(cfg, cb.from.id, chat_type) {
        // Silently ignore unauthorized users or non-private chats.
        return;
    }

    let raw_data = cb.data.as_deref().unwrap_or("");
    let Some((approve, request_id, tag)) = parse_approval_callback_data(raw_data) else {
        let _ = client
            .answer_callback_query(&cb.id, "Invalid approval payload.")
            .await;
        return;
    };

    let req_lookup = request_id.clone();
    let found = with_store(Arc::clone(&state.store), move |s| {
        let items = s.load_pending_approvals(None)?;
        Ok(items.into_iter().find(|a| a.request_id == req_lookup))
    })
    .await;

    let approval = match found {
        Ok(Some(item)) if is_daemon_approval(&item) => item,
        _ => {
            let _ = client
                .answer_callback_query(&cb.id, "Approval expired or already resolved.")
                .await;
            if let Some(msg) = cb.message.as_ref() {
                let _ = client
                    .edit_message_text(
                        msg.chat.id,
                        msg.message_id,
                        &format!("Approval {request_id} is no longer pending."),
                    )
                    .await;
            }
            return;
        }
    };

    if !verify_approval_callback_tag(&approval, &tag) {
        let _ = client
            .answer_callback_query(&cb.id, "Approval integrity check failed.")
            .await;
        return;
    }

    let decision = if approve {
        ApprovalDecision::ApproveOnce
    } else {
        ApprovalDecision::Deny
    };

    let outcome_text = match state
        .scheduler
        .resolve(&approval.bot_id, &approval.request_id, decision)
        .await
    {
        Ok(res) if approve && res.executed => {
            let out = res.output.trim();
            let detail = if out.is_empty() {
                "Action executed.".to_string()
            } else {
                truncate_telegram_text(out)
            };
            format!(
                "Approved & executed ({} · {})\n{}",
                approval.bot_id, approval.tool, detail
            )
        }
        Ok(res) if approve => {
            format!(
                "Approved but failed ({} · {})\n{}",
                approval.bot_id,
                approval.tool,
                truncate_telegram_text(&res.output)
            )
        }
        Ok(_) => {
            format!("Rejected ({} · {})", approval.bot_id, approval.tool)
        }
        Err(err) => {
            format!(
                "Could not resolve ({} · {}): {}",
                approval.bot_id, approval.tool, err
            )
        }
    };

    let toast = if approve {
        "Approval processed"
    } else {
        "Action rejected"
    };
    let _ = client.answer_callback_query(&cb.id, toast).await;
    if let Some(msg) = cb.message.as_ref() {
        let _ = client
            .edit_message_text(msg.chat.id, msg.message_id, &outcome_text)
            .await;
    }
}

async fn handle_text_message(
    state: &Arc<DaemonState>,
    tg_store: &TelegramBridgeStore,
    client: &TelegramClient,
    cfg: &mut TelegramBridgeConfig,
    msg: wiskbot_core::TelegramMessage,
) {
    let Some(from) = msg.from else {
        return;
    };
    if !is_authorized_telegram_sender(cfg, from.id, &msg.chat.chat_type) {
        return;
    }
    if cfg.chat_id.is_none() {
        cfg.chat_id = Some(msg.chat.id);
        let _ = tg_store.update_cursor(cfg.last_update_id, Some(msg.chat.id));
    }

    let text = msg.text.as_deref().unwrap_or("").trim();
    if text.is_empty() {
        return;
    }
    let chat_id = msg.chat.id;
    let first_token = text.split_whitespace().next().unwrap_or("");
    let cmd = first_token.split('@').next().unwrap_or(first_token);

    match cmd {
        "/start" | "/help" => {
            let reply = "WiskBot Telegram bridge connected.\n\nCommands:\n/status — daemon uptime & active bots\n/approvals — list pending approvals\n/run <bot_id> <prompt> — run a 24/7 bot";
            let _ = client.send_message(chat_id, reply, None).await;
        }
        "/status" => match build_daemon_status(state).await {
            Ok(status) => {
                let bot_names = if status.active_bots.is_empty() {
                    "none".to_string()
                } else {
                    status
                        .active_bots
                        .iter()
                        .map(|b| b.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let reply = format!(
                    "WiskBot daemon online\nUptime: {}s\n24/7 bots: {bot_names}\nPending approvals: {}",
                    status.uptime_secs, status.total_pending_approvals
                );
                let _ = client.send_message(chat_id, &reply, None).await;
            }
            Err(err) => {
                let _ = client
                    .send_message(chat_id, &format!("Status error: {err}"), None)
                    .await;
            }
        },
        "/approvals" => {
            let pending =
                match with_store(Arc::clone(&state.store), |s| s.load_pending_approvals(None)).await
                {
                    Ok(items) => items
                        .into_iter()
                        .filter(is_daemon_approval)
                        .collect::<Vec<_>>(),
                    Err(err) => {
                        let _ = client
                            .send_message(chat_id, &format!("Failed to load approvals: {err}"), None)
                            .await;
                        return;
                    }
                };
            if pending.is_empty() {
                let _ = client
                    .send_message(chat_id, "No pending approvals.", None)
                    .await;
                return;
            }
            for approval in pending.into_iter().take(MAX_APPROVAL_CARDS_PER_LIST) {
                let card = format_approval_message(&approval);
                let kb = build_approval_inline_keyboard(&approval);
                let _ = client.send_message(chat_id, &card, Some(kb)).await;
            }
        }
        "/run" => {
            if !cfg.allow_chat_trigger {
                let _ = client
                    .send_message(chat_id, "Remote /run commands are disabled in Settings.", None)
                    .await;
                return;
            }
            let rest = text
                .strip_prefix(first_token)
                .unwrap_or("")
                .trim();
            let mut parts = rest.splitn(2, char::is_whitespace);
            let bot_id = parts.next().unwrap_or("").trim();
            let prompt = parts.next().unwrap_or("").trim();
            if bot_id.is_empty() || prompt.is_empty() {
                let _ = client
                    .send_message(chat_id, "Usage: /run <bot_id> <prompt>", None)
                    .await;
                return;
            }
            if let Err(err) = validate_bot_id(bot_id) {
                let _ = client
                    .send_message(chat_id, &format!("Invalid bot ID: {err}"), None)
                    .await;
                return;
            }
            let _ = client
                .send_message(chat_id, &format!("Starting {bot_id}…"), None)
                .await;

            let state_bg = Arc::clone(state);
            let tg_store_bg = tg_store.clone();
            let client_bg = client.clone();
            let notify_completions = cfg.notify_completions;
            let bot_owned = bot_id.to_string();
            let prompt_owned = prompt.to_string();
            tokio::spawn(async move {
                match state_bg
                    .scheduler
                    .manual(&bot_owned, None, Some(prompt_owned))
                    .await
                {
                    Ok(res) => {
                        if notify_completions {
                            let reply_text = res
                                .assistant_message
                                .as_ref()
                                .map(|m| m.content.trim())
                                .unwrap_or("");
                            let body = if reply_text.is_empty() {
                                format!("{bot_owned} finished ({}).", res.status)
                            } else {
                                format!(
                                    "{bot_owned} ({}):\n{}",
                                    res.status,
                                    truncate_telegram_text(reply_text)
                                )
                            };
                            let _ = client_bg.send_message(chat_id, &body, None).await;
                        }
                        if let Ok(mut fresh_cfg) = tg_store_bg.load() {
                            push_pending_approvals(&state_bg, &tg_store_bg, &client_bg, &mut fresh_cfg)
                                .await;
                        }
                    }
                    Err(err) => {
                        let _ = client_bg
                            .send_message(chat_id, &format!("{bot_owned} failed: {err}"), None)
                            .await;
                    }
                }
            });
        }
        _ => {}
    }
}

pub async fn handle_telegram_update(
    state: &Arc<DaemonState>,
    tg_store: &TelegramBridgeStore,
    client: &TelegramClient,
    cfg: &mut TelegramBridgeConfig,
    update: TelegramUpdate,
) {
    let update_id = update.update_id;
    if let Some(cb) = update.callback_query {
        handle_callback_query(state, client, cfg, cb).await;
    } else if let Some(msg) = update.message {
        handle_text_message(state, tg_store, client, cfg, msg).await;
    }
    if update_id > cfg.last_update_id {
        cfg.last_update_id = update_id;
        if let Err(err) = tg_store.update_cursor(update_id, cfg.chat_id) {
            warn!(error = %err, "Failed to persist Telegram update cursor");
        }
    }
}

/// Spawns the long-polling Telegram bridge loop. Idles cleanly when disabled or unconfigured.
pub fn spawn_telegram_bridge_loop(
    state: Arc<DaemonState>,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let tg_store = TelegramBridgeStore::new(state.data_dir.clone());
        let mut logged_disabled = false;
        let mut logged_active = false;
        let mut backoff_secs = 5u64;

        loop {
            if shutdown.is_cancelled() {
                break;
            }
            let mut cfg = match tg_store.load() {
                Ok(c) => c,
                Err(err) => {
                    warn!(error = %err, "Failed to read telegram_bridge.json; retrying shortly");
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(IDLE_RECHECK_SECS)) => continue,
                    }
                }
            };
            if !cfg.enabled || cfg.allowed_user_ids.is_empty() {
                if !logged_disabled {
                    info!("Telegram bridge disabled or missing allowlist; idle");
                    logged_disabled = true;
                    logged_active = false;
                }
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(IDLE_RECHECK_SECS)) => continue,
                }
            }
            let (Some(token), token_source) = resolve_telegram_token_headless() else {
                if !logged_disabled {
                    info!(
                        "Telegram bridge enabled but no token found ({TELEGRAM_TOKEN_ENV} or OS keyring); idle"
                    );
                    logged_disabled = true;
                    logged_active = false;
                }
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(IDLE_RECHECK_SECS)) => continue,
                }
            };
            logged_disabled = false;
            if !logged_active {
                info!(token_source, "Telegram bridge active; polling for updates");
                logged_active = true;
            }
            let client = match TelegramClient::new(token) {
                Ok(c) => c,
                Err(err) => {
                    warn!(error = %err, token_source, "Invalid Telegram bridge token; idle");
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(IDLE_RECHECK_SECS)) => continue,
                    }
                }
            };

            push_pending_approvals(&state, &tg_store, &client, &mut cfg).await;

            let offset = if cfg.last_update_id > 0 {
                cfg.last_update_id + 1
            } else {
                0
            };
            let updates_res = tokio::select! {
                _ = shutdown.cancelled() => break,
                res = client.get_updates(offset, POLL_TIMEOUT_SECS) => res,
            };

            match updates_res {
                Ok(updates) => {
                    backoff_secs = 5;
                    for upd in updates {
                        handle_telegram_update(&state, &tg_store, &client, &mut cfg, upd).await;
                    }
                }
                Err(err) => {
                    warn!(error = %err, backoff_secs, "Telegram getUpdates failed");
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(MAX_BACKOFF_SECS);
                }
            }
        }
        info!("Telegram bridge loop stopped");
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State as AxState, routing::post, Json, Router};
    use serde_json::{json, Value};
    use std::sync::Mutex as StdMutex;
    use tempfile::tempdir;
    use wiskbot_core::{
        build_approval_callback_data, generate_daemon_token, BotStore, QueuedApproval,
        ScheduleConfig, ToolCall, UpdateBotConfigRequest,
    };

    #[derive(Default)]
    struct MockTelegramCalls {
        sent: Vec<Value>,
        answered: Vec<Value>,
        edited: Vec<Value>,
    }

    async fn spawn_mock_telegram() -> (String, Arc<StdMutex<MockTelegramCalls>>) {
        let calls = Arc::new(StdMutex::new(MockTelegramCalls::default()));
        let app = Router::new()
            .route(
                "/bot{token}/sendMessage",
                post(
                    |AxState(c): AxState<Arc<StdMutex<MockTelegramCalls>>>,
                     Json(body): Json<Value>| async move {
                        let id = {
                            let mut g = c.lock().unwrap();
                            g.sent.push(body);
                            g.sent.len() as i64
                        };
                        Json(json!({ "ok": true, "result": { "message_id": id } }))
                    },
                ),
            )
            .route(
                "/bot{token}/answerCallbackQuery",
                post(
                    |AxState(c): AxState<Arc<StdMutex<MockTelegramCalls>>>,
                     Json(body): Json<Value>| async move {
                        c.lock().unwrap().answered.push(body);
                        Json(json!({ "ok": true, "result": true }))
                    },
                ),
            )
            .route(
                "/bot{token}/editMessageText",
                post(
                    |AxState(c): AxState<Arc<StdMutex<MockTelegramCalls>>>,
                     Json(body): Json<Value>| async move {
                        c.lock().unwrap().edited.push(body);
                        Json(json!({ "ok": true, "result": true }))
                    },
                ),
            )
            .with_state(Arc::clone(&calls));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), calls)
    }

    fn setup_daemon() -> (tempfile::TempDir, tempfile::TempDir, Arc<DaemonState>) {
        let data_dir = tempdir().unwrap();
        let work_dir = tempdir().unwrap();
        let store = BotStore::new(data_dir.path().to_path_buf());
        store.init_and_seed().unwrap();
        let wisk = store.get_bot("wisk").unwrap();
        let mut cfg = wisk.config.unwrap();
        cfg.execution_target = ExecutionTarget::Remote;
        cfg.permissions.allowed_root = Some(work_dir.path().to_string_lossy().to_string());
        cfg.schedule = ScheduleConfig::default();
        store
            .update_bot_config(
                "wisk",
                UpdateBotConfigRequest {
                    name: cfg.name,
                    avatar_id: cfg.avatar_id,
                    description: cfg.description,
                    role: cfg.role,
                    execution_target: cfg.execution_target,
                    model: cfg.model,
                    permissions: cfg.permissions,
                    schedule: cfg.schedule,
                },
            )
            .unwrap();
        let token = generate_daemon_token().unwrap();
        let state = Arc::new(DaemonState::new(
            data_dir.path().to_path_buf(),
            store,
            token,
            47831,
        ));
        (data_dir, work_dir, state)
    }

    #[tokio::test]
    async fn telegram_bridge_ignores_unauthorized_user_and_group_chat() {
        let (data_dir, work_dir, state) = setup_daemon();
        let (base_url, calls) = spawn_mock_telegram().await;
        let client = TelegramClient::with_base_url(base_url, "123:test_token".into()).unwrap();
        let tg_store = TelegramBridgeStore::new(data_dir.path().to_path_buf());
        let mut cfg = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![777],
            chat_id: Some(777),
            ..TelegramBridgeConfig::default()
        };
        tg_store.save(&cfg).unwrap();

        let approval = state
            .store
            .lock()
            .unwrap()
            .enqueue_approval(QueuedApproval::new(
                "wisk".into(),
                Some("r1".into()),
                Some("Routine".into()),
                ToolCall::WriteFile {
                    path: "never.txt".into(),
                    content: "nope".into(),
                },
            ))
            .unwrap();
        let approve_data = build_approval_callback_data(true, &approval);

        // Unauthorized user in private DM
        let unauth: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 1,
            "callback_query": {
                "id": "cb1",
                "from": { "id": 999 },
                "message": { "message_id": 1, "chat": { "id": 999, "type": "private" } },
                "data": approve_data
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, unauth).await;

        // Authorized user inside a group chat (must be blocked!)
        let group: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 2,
            "callback_query": {
                "id": "cb2",
                "from": { "id": 777 },
                "message": { "message_id": 2, "chat": { "id": -100, "type": "group" } },
                "data": approve_data
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, group).await;

        assert!(!work_dir.path().join("never.txt").exists());
        assert_eq!(state.store.lock().unwrap().load_pending_approvals(None).unwrap().len(), 1);
        assert!(calls.lock().unwrap().answered.is_empty());
    }

    #[tokio::test]
    async fn telegram_bridge_approves_executes_audits_and_blocks_tamper_and_replay() {
        let (data_dir, work_dir, state) = setup_daemon();
        let (base_url, calls) = spawn_mock_telegram().await;
        let client = TelegramClient::with_base_url(base_url, "123:test_token".into()).unwrap();
        let tg_store = TelegramBridgeStore::new(data_dir.path().to_path_buf());
        let mut cfg = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![777],
            chat_id: Some(777),
            ..TelegramBridgeConfig::default()
        };
        tg_store.save(&cfg).unwrap();

        let approval = state
            .store
            .lock()
            .unwrap()
            .enqueue_approval(QueuedApproval::new(
                "wisk".into(),
                Some("r1".into()),
                Some("Routine".into()),
                ToolCall::WriteFile {
                    path: "approved.md".into(),
                    content: "ok from telegram".into(),
                },
            ))
            .unwrap();

        // Push card once -> dedup prevents duplicate send on second call.
        push_pending_approvals(&state, &tg_store, &client, &mut cfg).await;
        push_pending_approvals(&state, &tg_store, &client, &mut cfg).await;
        assert_eq!(calls.lock().unwrap().sent.len(), 1);

        // Tampered tag -> refused, file NOT created.
        let tampered: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 10,
            "callback_query": {
                "id": "cb_bad",
                "from": { "id": 777 },
                "message": { "message_id": 1, "chat": { "id": 777, "type": "private" } },
                "data": format!("a:{}:00000000", approval.request_id)
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, tampered).await;
        assert!(!work_dir.path().join("approved.md").exists());

        // Valid approve -> creates file, logs audit, edits message removing buttons.
        let valid_data = build_approval_callback_data(true, &approval);
        let ok_upd: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 11,
            "callback_query": {
                "id": "cb_ok",
                "from": { "id": 777 },
                "message": { "message_id": 1, "chat": { "id": 777, "type": "private" } },
                "data": valid_data
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, ok_upd).await;
        assert_eq!(
            std::fs::read_to_string(work_dir.path().join("approved.md")).unwrap(),
            "ok from telegram"
        );
        assert_eq!(state.store.lock().unwrap().load_audit_log("wisk").unwrap().len(), 1);
        assert_eq!(calls.lock().unwrap().edited.len(), 1);
        assert!(calls.lock().unwrap().edited[0].get("reply_markup").is_none());

        // Replay -> answered as expired/already resolved, audit count stays 1.
        let replay: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 12,
            "callback_query": {
                "id": "cb_replay",
                "from": { "id": 777 },
                "message": { "message_id": 1, "chat": { "id": 777, "type": "private" } },
                "data": valid_data
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, replay).await;
        assert_eq!(state.store.lock().unwrap().load_audit_log("wisk").unwrap().len(), 1);
    }

    #[tokio::test]
    async fn telegram_bridge_rejects_denies_without_executing_and_handles_commands() {
        let (data_dir, work_dir, state) = setup_daemon();
        let (base_url, calls) = spawn_mock_telegram().await;
        let client = TelegramClient::with_base_url(base_url, "123:test_token".into()).unwrap();
        let tg_store = TelegramBridgeStore::new(data_dir.path().to_path_buf());
        let mut cfg = TelegramBridgeConfig {
            enabled: true,
            allowed_user_ids: vec![777],
            chat_id: None,
            ..TelegramBridgeConfig::default()
        };
        tg_store.save(&cfg).unwrap();

        // /start learns private chat_id
        let start_upd: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 1,
            "message": {
                "message_id": 1,
                "from": { "id": 777 },
                "chat": { "id": 777, "type": "private" },
                "text": "/start"
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, start_upd).await;
        assert_eq!(tg_store.load().unwrap().chat_id, Some(777));

        // Enqueue approval, verify /status & /approvals, then Reject.
        let approval = state
            .store
            .lock()
            .unwrap()
            .enqueue_approval(QueuedApproval::new(
                "wisk".into(),
                Some("r1".into()),
                Some("Routine".into()),
                ToolCall::WriteFile {
                    path: "rejected.md".into(),
                    content: "must not exist".into(),
                },
            ))
            .unwrap();
        for (idx, cmd) in ["/status", "/approvals"].into_iter().enumerate() {
            let upd: TelegramUpdate = serde_json::from_value(json!({
                "update_id": (idx + 2) as i64,
                "message": {
                    "message_id": (idx + 2) as i64,
                    "from": { "id": 777 },
                    "chat": { "id": 777, "type": "private" },
                    "text": cmd
                }
            }))
            .unwrap();
            handle_telegram_update(&state, &tg_store, &client, &mut cfg, upd).await;
        }
        assert!(calls.lock().unwrap().sent.len() >= 3);

        let rej_data = build_approval_callback_data(false, &approval);
        let rej_upd: TelegramUpdate = serde_json::from_value(json!({
            "update_id": 4,
            "callback_query": {
                "id": "cb_rej",
                "from": { "id": 777 },
                "message": { "message_id": 4, "chat": { "id": 777, "type": "private" } },
                "data": rej_data
            }
        }))
        .unwrap();
        handle_telegram_update(&state, &tg_store, &client, &mut cfg, rej_upd).await;
        assert!(!work_dir.path().join("rejected.md").exists());
        assert!(state.store.lock().unwrap().load_pending_approvals(None).unwrap().is_empty());
    }
}
