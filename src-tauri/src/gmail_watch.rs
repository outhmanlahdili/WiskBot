//! Read-only Gmail arrivals with explicit, digest-bound send approval.
//! Cursor, backlog and local drafts commit together.
use super::{
    authorized, build_gmail_raw_message, client, draft_reply, header, load_meta, message_id,
    oauth, read, read_optional, reply_excerpt, update_meta, AppState, Result, Service, GMAIL,
};
use crate::local_inference::resolve_effective_model;
use crate::proactive::bot_dir;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::VecDeque, path::Path};
use tauri::{AppHandle, Emitter, Manager, State};
use wiskbot_core::{
    models::ReadConnector,
    scheduler::with_store,
    sha256_hex,
    storage::{read_optional_string_bounded, with_file_lock, write_string_safely},
    ApprovalOutcome, AuditEntry, BotStore, CoreError, ExecutionTarget, ToolRiskLevel,
};

const FILE: &str = "gmail_watch.json";
const LIMIT: usize = 2 * 1024 * 1024;
const MAX_DRAFTS: usize = 10;
const RESYNC_BASELINE_MAX: usize = 5;
static POLL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Draft {
    pub(crate) account: String,
    pub(crate) message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) thread_id: Option<String>,
    pub(crate) subject: String,
    pub(crate) from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reply_to: Option<String>,
    pub(crate) body: String,
    #[serde(default)]
    pub(crate) sending: bool,
    #[serde(default)]
    pub(crate) digest_sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) can_send: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct GmailSendDraftResult {
    pub sent_id: String,
    pub to: String,
    pub subject: String,
    pub thread_id: Option<String>,
    pub message: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchStatus {
    enabled: bool,
    subject: String,
    account: String,
    checked_at: Option<DateTime<Utc>>,
    error: Option<String>,
    #[serde(default)]
    pub draft_count: usize,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Watch {
    #[serde(flatten)]
    status: WatchStatus,
    cursor: String,
    pending: VecDeque<String>,
    drafts: Vec<Draft>,
}

pub(crate) fn extract_email_addr(raw: &str) -> Option<String> {
    let candidate = if let (Some(open), Some(close)) = (raw.rfind('<'), raw.rfind('>')) {
        if open < close {
            &raw[(open + 1)..close]
        } else {
            raw
        }
    } else {
        raw.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .find(|tok| tok.contains('@'))
            .unwrap_or("")
    };
    let trimmed = candidate
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ','));
    let (local, domain) = trimmed.split_once('@')?;
    if !local.is_empty()
        && !domain.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        Some(trimmed.to_ascii_lowercase())
    } else {
        None
    }
}

pub(crate) fn compute_draft_digest(
    account: &str,
    message: &str,
    thread_id: Option<&str>,
    recipient: &str,
    subject: &str,
    body: &str,
) -> String {
    let canonical = serde_json::json!({
        "account": account.trim(),
        "message": message.trim(),
        "thread_id": thread_id.map(str::trim).unwrap_or(""),
        "recipient": recipient.trim().to_ascii_lowercase(),
        "subject": subject.trim(),
        "body": body.trim(),
    })
    .to_string();
    sha256_hex(&canonical)
}

impl Draft {
    fn resolved_recipient(&self) -> Option<String> {
        self.reply_to
            .as_deref()
            .and_then(extract_email_addr)
            .or_else(|| extract_email_addr(&self.from))
    }

    fn effective_digest(&self) -> String {
        let recipient = self.resolved_recipient().unwrap_or_default();
        compute_draft_digest(
            &self.account,
            &self.message,
            self.thread_id.as_deref(),
            &recipient,
            &self.subject,
            &self.body,
        )
    }

    fn normalize_for_storage(&mut self) {
        if self.reply_to.is_none() {
            self.reply_to = extract_email_addr(&self.from);
        }
        self.can_send = false;
        self.digest_sha256 = self.effective_digest();
    }
}

fn load(dir: &Path) -> std::result::Result<Watch, CoreError> {
    let Some(raw) = read_optional_string_bounded(&dir.join(FILE), LIMIT)? else {
        return Ok(Watch::default());
    };
    serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
        file: FILE.into(),
        message: e.to_string(),
    })
}

pub(crate) fn inbox(dir: &Path) -> std::result::Result<(Vec<Draft>, Option<String>), CoreError> {
    let watch = load(dir)?;
    let can_send = dir
        .parent()
        .and_then(Path::parent)
        .and_then(|data_dir| load_meta(data_dir).ok())
        .is_some_and(|meta| meta.gmail.can_send);
    let drafts = watch
        .drafts
        .into_iter()
        .map(|mut d| {
            if d.reply_to.is_none() {
                d.reply_to = extract_email_addr(&d.from);
            }
            if d.digest_sha256.is_empty() {
                d.digest_sha256 = d.effective_digest();
            }
            d.can_send = can_send;
            d
        })
        .collect();
    Ok((drafts, watch.status.error))
}

/// Queues a local reviewable Gmail reply draft produced by an approved Initiative proposal.
/// Never sends any email — sending requires explicit `gmail_watch_send_draft` approval.
pub(crate) async fn queue_initiative_draft(
    state: &AppState,
    bot: &str,
    subject: String,
    from: String,
    thread_id: Option<String>,
    body: String,
) -> Result<String> {
    let meta = load_meta(&state.data_dir)?;
    let account = meta
        .gmail
        .email
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "primary".to_string());
    let msg_id = format!(
        "init_{}",
        sha256_hex(&format!("{bot}:{subject}:{body}:{}", Utc::now().timestamp_nanos_opt().unwrap_or(0)))
            .chars()
            .take(16)
            .collect::<String>()
    );
    let old = snapshot(state, bot).await?;
    if old.drafts.len() >= MAX_DRAFTS {
        return Err("Pending Gmail draft queue is full. Review existing drafts first.".into());
    }
    let mut next = old.clone();
    let mut draft = Draft {
        account,
        message: msg_id.clone(),
        thread_id,
        subject,
        from: from.clone(),
        reply_to: extract_email_addr(&from),
        body,
        sending: false,
        digest_sha256: String::new(),
        can_send: false,
    };
    draft.normalize_for_storage();
    next.drafts.push(draft);
    commit(state, bot, old, next, false).await?;
    Ok(msg_id)
}

fn validate_filter(subject: &str) -> Result<()> {
    if subject.trim().is_empty()
        || subject.chars().count() > 120
        || subject.chars().any(char::is_control)
    {
        return Err("Enter a subject filter between 1 and 120 characters.".into());
    }
    Ok(())
}

fn replace(
    store: &BotStore,
    bot: &str,
    old: &Watch,
    next: &Watch,
    require_access: bool,
) -> std::result::Result<(), CoreError> {
    let dir = bot_dir(store, bot)?;
    with_file_lock(&dir.join(".wiskbot.lock"), || {
        if load(&dir)? != *old {
            return Err(CoreError::Validation(
                "Gmail watcher changed. Refresh and try again.".into(),
            ));
        }
        if require_access
            && !store
                .get_bot(bot)?
                .config
                .is_some_and(|cfg| ReadConnector::Gmail.enabled_for(&cfg))
        {
            return Err(CoreError::Validation(
                "Gmail access changed. Check the bot’s connectors.".into(),
            ));
        }
        let json =
            serde_json::to_string_pretty(next).map_err(|e| CoreError::Validation(e.to_string()))?;
        if json.len() > LIMIT {
            return Err(CoreError::Validation(
                "Gmail watcher storage is full. Review pending drafts.".into(),
            ));
        }
        write_string_safely(&dir.join(FILE), &json)
    })
}

async fn snapshot(state: &AppState, bot: &str) -> Result<Watch> {
    let id = bot.to_owned();
    with_store(state.store.clone(), move |store| {
        load(&bot_dir(store, &id)?)
    })
    .await
    .map_err(|e| e.to_string())
}

async fn commit(
    state: &AppState,
    bot: &str,
    old: Watch,
    next: Watch,
    require_access: bool,
) -> Result<WatchStatus> {
    let id = bot.to_owned();
    with_store(state.store.clone(), move |store| {
        replace(store, &id, &old, &next, require_access)?;
        Ok(next.status_with_counts())
    })
    .await
    .map_err(|e| e.to_string())
}

struct Mailbox {
    http: reqwest::Client,
    token: String,
    account: String,
    cursor: String,
}

async fn mailbox(state: &AppState, bot: &str) -> Result<Mailbox> {
    authorized(state, bot, Service::Gmail)?;
    let http = client()?;
    let token = oauth::access_token(&http, Service::Gmail, &state.data_dir).await?;
    let profile = read(
        http.get(format!("{GMAIL}/profile"))
            .query(&[("fields", "emailAddress,historyId")]),
        &token,
    )
    .await?;
    let account = profile["emailAddress"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Could not verify the Gmail account.")?;
    let cursor = history_id(&profile["historyId"])?;
    Ok(Mailbox {
        http,
        token,
        account: account.into(),
        cursor: cursor.into(),
    })
}

fn history_id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| s.parse::<u64>().is_ok())
        .ok_or_else(|| "Invalid Gmail history ID.".into())
}

impl Watch {
    fn status_with_counts(&self) -> WatchStatus {
        let mut status = self.status.clone();
        status.draft_count = self.drafts.len();
        status
    }

    fn check_account(&self, account: &str) -> Result<()> {
        if self.status.account != account {
            return Err(
                "Gmail account changed. Pause and enable the watcher to use the new account."
                    .into(),
            );
        }
        Ok(())
    }

    fn start(&mut self, subject: String, account: String, cursor: String) {
        self.status = WatchStatus {
            enabled: true,
            subject,
            account,
            checked_at: Some(Utc::now()),
            error: None,
            draft_count: 0,
        };
        self.cursor = cursor;
        self.pending.clear();
    }

    fn add_page(&mut self, page: &Value) -> Result<()> {
        if page
            .get("history")
            .is_some_and(|history| !history.is_array())
        {
            return Err("Invalid Gmail history page.".into());
        }
        let start = self
            .cursor
            .parse::<u64>()
            .map_err(|_| "Invalid saved Gmail history ID.")?;
        let mut last = None;
        let mut pending = VecDeque::new();
        for record in page["history"].as_array().into_iter().flatten() {
            let record_id = history_id(&record["id"])?;
            if record_id.parse::<u64>().is_ok_and(|id| id <= start) {
                continue;
            }
            last = Some(record_id);
            let additions = record["messagesAdded"]
                .as_array()
                .ok_or("Missing Gmail additions.")?;
            for item in additions {
                let id = message_id(item["message"]["id"].as_str().unwrap_or(""))?;
                if !pending.iter().any(|seen| seen == id)
                    && !self
                        .drafts
                        .iter()
                        .any(|d| d.account == self.status.account && d.message == id)
                {
                    pending.push_back(id.to_owned());
                }
            }
        }
        // A paginated response's historyId is the mailbox head, past the unprocessed pages.
        let cursor = if page["nextPageToken"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        {
            last.ok_or("Gmail returned an empty history page. Try again.")?
        } else {
            history_id(&page["historyId"])?
        };
        if cursor.parse::<u64>().is_ok_and(|id| id < start) {
            return Err("Gmail history moved backwards. Check the connected account.".into());
        }
        self.cursor = cursor.into();
        self.pending = pending;
        Ok(())
    }
}

fn matches(mail: &Value, subject: &str) -> bool {
    let Some(labels) = mail["labelIds"].as_array() else {
        return false;
    };
    labels.iter().any(|label| label == "INBOX")
        && !labels
            .iter()
            .any(|label| label == "SENT" || label == "DRAFT")
        && header(mail, "Subject")
            .to_lowercase()
            .contains(&subject.to_lowercase())
}

async fn next_message(
    mailbox: &Mailbox,
    base: &str,
    watch: &mut Watch,
    ensure_access: impl Fn() -> Result<()>,
) -> Result<(Option<(String, Value, String)>, Option<String>)> {
    watch.check_account(&mailbox.account)?;
    let mut resync_notice: Option<String> = None;
    if watch.pending.is_empty() && mailbox.cursor != watch.cursor {
        ensure_access()?;
        let request = mailbox.http.get(format!("{base}/history")).query(&[
            ("startHistoryId", watch.cursor.as_str()),
            ("historyTypes", "messageAdded"),
            ("labelId", "INBOX"),
            ("maxResults", "20"),
            (
                "fields",
                "history(id,messagesAdded(message(id))),nextPageToken,historyId",
            ),
        ]);
        match read_optional(request, &mailbox.token).await? {
            Some(page) => {
                watch.add_page(&page)?;
            }
            None => {
                // Gmail returned 404 for expired historyId: clear stale cursor, perform bounded
                // baseline resync of recent inbox mail (without flooding old mail), and record notice.
                watch.pending.clear();
                watch.cursor = mailbox.cursor.clone();
                ensure_access()?;
                let limit_str = RESYNC_BASELINE_MAX.to_string();
                let list_req = mailbox.http.get(format!("{base}/messages")).query(&[
                    ("labelIds", "INBOX"),
                    ("q", "newer_than:1d"),
                    ("maxResults", limit_str.as_str()),
                    ("fields", "messages(id)"),
                ]);
                let mut baseline_count = 0usize;
                if let Some(list) = read_optional(list_req, &mailbox.token).await? {
                    for row in list["messages"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(RESYNC_BASELINE_MAX)
                    {
                        let Ok(id) = message_id(row["id"].as_str().unwrap_or("")) else {
                            continue;
                        };
                        if !watch.pending.iter().any(|seen| seen == id)
                            && !watch
                                .drafts
                                .iter()
                                .any(|d| d.account == watch.status.account && d.message == id)
                        {
                            watch.pending.push_back(id.to_owned());
                            baseline_count += 1;
                        }
                    }
                }
                resync_notice = Some(format!(
                    "Gmail history cursor expired (404). Cursor reset and resynced {baseline_count} recent inbox message{}.",
                    if baseline_count == 1 { "" } else { "s" }
                ));
            }
        }
    }
    // Limit work per pass so a busy mailbox cannot monopolize the connector.
    for _ in 0..10 {
        let Some(id) = watch.pending.pop_front() else {
            break;
        };
        message_id(&id)?;
        ensure_access()?;
        let url = format!("{base}/messages/{id}");
        let request = mailbox.http.get(&url).query(&[
            ("format", "metadata"),
            ("metadataHeaders", "Subject"),
            ("fields", "labelIds,payload(headers(name,value))"),
        ]);
        let Some(metadata) = read_optional(request, &mailbox.token).await? else {
            continue;
        };
        if !matches(&metadata, &watch.status.subject) {
            continue;
        }
        ensure_access()?;
        let request = mailbox.http.get(url).query(&[
            ("format", "full"),
            ("fields", "id,threadId,labelIds,snippet,payload"),
        ]);
        let Some(mail) = read_optional(request, &mailbox.token).await? else {
            continue;
        };
        if !matches(&mail, &watch.status.subject) {
            continue;
        }
        let Some(excerpt) = reply_excerpt(&mail) else {
            continue;
        };
        return Ok((Some((id, mail, excerpt)), resync_notice));
    }
    Ok((None, resync_notice))
}

async fn check(state: &AppState, bot: &str, watch: &mut Watch) -> Result<()> {
    validate_filter(&watch.status.subject)?;
    let (message, resync_notice) = {
        let _operation = Service::Gmail.operation().await?;
        let mailbox = mailbox(state, bot).await?;
        next_message(&mailbox, GMAIL, watch, || {
            authorized(state, bot, Service::Gmail).map(|_| ())
        })
        .await?
    };
    if let Some((id, mail, excerpt)) = message {
        let config = authorized(state, bot, Service::Gmail)?;
        let model = resolve_effective_model(state, &config, true).await?;
        authorized(state, bot, Service::Gmail)?;
        let current = snapshot(state, bot).await?;
        if current.status != watch.status {
            return Err("Gmail watcher changed during the check.".into());
        }
        let body = draft_reply(&model, &mail, excerpt).await?;
        let from = header(&mail, "From");
        let reply_to_hdr = header(&mail, "Reply-To");
        let reply_to = extract_email_addr(&reply_to_hdr).or_else(|| extract_email_addr(&from));
        let thread_id = mail["threadId"]
            .as_str()
            .and_then(|s| message_id(s).ok())
            .map(str::to_owned);
        let mut draft = Draft {
            account: watch.status.account.clone(),
            message: id,
            thread_id,
            from,
            reply_to,
            subject: header(&mail, "Subject"),
            body,
            sending: false,
            digest_sha256: String::new(),
            can_send: false,
        };
        draft.normalize_for_storage();
        watch.drafts.push(draft);
    }
    watch.status.checked_at = Some(Utc::now());
    watch.status.error = resync_notice;
    Ok(())
}

async fn run(app: &AppHandle, state: &AppState, bot: &str, old: Watch) -> Result<WatchStatus> {
    if !old.status.enabled {
        return Err("Gmail watcher is paused.".into());
    }
    if old.drafts.len() >= MAX_DRAFTS {
        return Err("Review pending Gmail drafts to resume checks.".into());
    }
    let mut next = old.clone();
    let result = check(state, bot, &mut next).await;
    if let Err(error) = &result {
        // Retry from the original cursor if a read or generation failed.
        if old.status.error.as_ref() == Some(error) {
            return Ok(old.status_with_counts());
        }
        next = old.clone();
        next.status.error = Some(error.clone());
    }
    let new_draft = next.drafts.len() > old.drafts.len();
    if next.drafts.len() >= MAX_DRAFTS {
        next.status.error = Some("Review pending Gmail drafts to resume checks.".into());
    }
    let notice_changed = next.status.error != old.status.error;
    let status = commit(state, bot, old, next, result.is_ok()).await?;
    let _ = app.emit("gmail-watch-changed", bot);
    if new_draft || notice_changed {
        let _ = app.emit("proactive-inbox-changed", ());
    }
    if new_draft {
        crate::tray::notify_text(
            app,
            "A Gmail reply is ready for review in the WiskBot Inbox.",
        );
    }
    Ok(status)
}

pub fn poll(app: AppHandle) {
    let Ok(guard) = POLL.try_lock() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let Ok(bots) = with_store(state.store.clone(), BotStore::list_bots).await else {
            return;
        };
        for bot in bots {
            if bot.execution_target != ExecutionTarget::Local {
                continue;
            }
            let Ok(watch) = snapshot(&state, &bot.id).await else {
                continue;
            };
            if !watch.status.enabled || watch.drafts.len() >= MAX_DRAFTS {
                continue;
            }
            tokio::select! {
                _ = state.scheduler.shutdown.cancelled() => break,
                result = run(&app, &state, &bot.id, watch) => {
                    if let Err(e) = result { eprintln!("Gmail watcher: {e}"); }
                }
            }
        }
    });
}

#[tauri::command]
pub async fn gmail_watch_status(state: State<'_, AppState>, bot: String) -> Result<WatchStatus> {
    Ok(snapshot(&state, &bot).await?.status_with_counts())
}

#[tauri::command]
pub async fn gmail_watch_save(
    app: AppHandle,
    state: State<'_, AppState>,
    bot: String,
    enabled: bool,
    subject: String,
) -> Result<WatchStatus> {
    let old = snapshot(&state, &bot).await?;
    let mut next = old.clone();
    if enabled {
        if old.status.enabled {
            return Err("Pause the watcher before changing its filter.".into());
        }
        let subject = subject.trim().to_owned();
        validate_filter(&subject)?;
        let config = authorized(&state, &bot, Service::Gmail)?;
        resolve_effective_model(&state, &config, true).await?;
        let _operation = Service::Gmail.operation().await?;
        let mailbox = mailbox(&state, &bot).await?;
        next.start(subject, mailbox.account, mailbox.cursor);
    } else {
        next.status.enabled = false;
        next.status.error = None;
    }
    let status = commit(&state, &bot, old, next, enabled).await?;
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(status)
}

#[tauri::command]
pub async fn gmail_watch_check(
    app: AppHandle,
    state: State<'_, AppState>,
    bot: String,
) -> Result<WatchStatus> {
    let _guard = POLL
        .try_lock()
        .map_err(|_| "Already checking Gmail. Try again shortly.")?;
    let old = snapshot(&state, &bot).await?;
    run(&app, &state, &bot, old).await
}

fn audit_gmail_send(
    state: &AppState,
    bot: &str,
    target: &str,
    decision: ApprovalOutcome,
    status: &str,
    output: &str,
) -> Result<()> {
    let entry = AuditEntry::new(
        bot.to_string(),
        "gmail_watch_send_draft".into(),
        target.to_string(),
        ToolRiskLevel::High,
        decision,
        status.into(),
        output.to_string(),
    );
    state
        .store
        .lock()
        .map_err(|_| "Bot store unavailable.")?
        .append_audit_entry(bot, &entry)
        .map_err(|e| e.to_string())
}

fn verify_draft_send_binding(
    draft: &Draft,
    to: &str,
    subject: &str,
    body: &str,
    expected_digest: &str,
) -> Result<String> {
    if draft.sending {
        return Err(
            "This draft is already sending or its result is unconfirmed. Check Gmail Sent before dismissing."
                .into(),
        );
    }
    let recipient = draft
        .resolved_recipient()
        .ok_or("Could not determine a valid recipient email address for this draft.")?;
    let to_clean = extract_email_addr(to)
        .ok_or("Enter a valid recipient email address.")?;
    if !to_clean.eq_ignore_ascii_case(&recipient) {
        return Err("Recipient does not match the approved draft. Refresh and review again.".into());
    }
    let subj_clean = subject.trim();
    let expected_subj = draft.subject.trim();
    let re_subj = format!("Re: {expected_subj}");
    if subj_clean.is_empty()
        || (!subj_clean.eq_ignore_ascii_case(expected_subj)
            && !subj_clean.eq_ignore_ascii_case(&re_subj))
    {
        return Err("Subject does not match the approved draft. Refresh and review again.".into());
    }
    let body_clean = body.trim();
    if body_clean.is_empty() || body_clean != draft.body.trim() {
        return Err(
            "Draft text changed since review. Save your edit before approving and sending.".into(),
        );
    }
    let actual_digest = draft.effective_digest();
    if expected_digest.trim().is_empty() || expected_digest.trim() != actual_digest {
        return Err("Draft digest mismatch. Refresh and re-approve before sending.".into());
    }
    Ok(recipient)
}

#[tauri::command]
pub async fn gmail_watch_update_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    bot: String,
    account: String,
    message: String,
    body: String,
) -> Result<Draft> {
    let trimmed = body.trim();
    if trimmed.is_empty() || trimmed.len() > 16_000 {
        return Err("Reply draft must be between 1 and 16,000 characters.".into());
    }
    let old = snapshot(&state, &bot).await?;
    let mut next = old.clone();
    let draft = next
        .drafts
        .iter_mut()
        .find(|d| d.account == account && d.message == message)
        .ok_or("This draft is no longer pending.")?;
    if draft.sending {
        return Err("Cannot edit a draft while sending or unconfirmed.".into());
    }
    draft.body = trimmed.to_string();
    draft.normalize_for_storage();
    let mut returned = draft.clone();
    commit(&state, &bot, old, next, false).await?;
    let can_send = load_meta(&state.data_dir)
        .map(|m| m.gmail.can_send)
        .unwrap_or(false);
    returned.can_send = can_send;
    let _ = app.emit("gmail-watch-changed", bot);
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(returned)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn gmail_watch_send_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    bot: String,
    account: String,
    message: String,
    to: String,
    subject: String,
    body: String,
    expected_digest: String,
) -> Result<GmailSendDraftResult> {
    let config = authorized(&state, &bot, Service::Gmail)?;
    resolve_effective_model(&state, &config, true).await?;
    let meta = load_meta(&state.data_dir)?;
    if !meta.gmail.can_send {
        return Err(
            "Gmail needs send permission. Click Reconnect Google in Settings → Connectors → Gmail."
                .into(),
        );
    }

    let old = snapshot(&state, &bot).await?;
    let idx = old
        .drafts
        .iter()
        .position(|d| d.account == account && d.message == message)
        .ok_or("This draft is no longer pending.")?;
    let target_draft = old.drafts[idx].clone();
    let recipient =
        verify_draft_send_binding(&target_draft, &to, &subject, &body, &expected_digest)?;
    let send_subject = subject.trim().to_string();
    let thread_id = target_draft.thread_id.clone();

    // Crash-guard: persist `sending = true` under CAS lock BEFORE issuing HTTP POST.
    let mut claimed = old.clone();
    claimed.drafts[idx].sending = true;
    commit(&state, &bot, old.clone(), claimed.clone(), true).await?;

    let audit_target = format!(
        "to:{recipient} | subject:{send_subject}{}",
        thread_id
            .as_deref()
            .map(|t| format!(" | thread:{t}"))
            .unwrap_or_default()
    );
    if let Err(err) = audit_gmail_send(
        &state,
        &bot,
        &audit_target,
        ApprovalOutcome::ApprovedOnce,
        "approved",
        "",
    ) {
        let _ = commit(&state, &bot, claimed, old, false).await;
        return Err(err);
    }

    let raw = match build_gmail_raw_message(&recipient, &send_subject, body.trim()) {
        Ok(r) => r,
        Err(err) => {
            let _ = commit(&state, &bot, claimed, old, false).await;
            return Err(err);
        }
    };

    let _operation = Service::Gmail.operation().await?;
    let http = client()?;
    let token = match oauth::access_token(&http, Service::Gmail, &state.data_dir).await {
        Ok(t) => t,
        Err(err) => {
            let _ = commit(&state, &bot, claimed, old, false).await;
            return Err(err);
        }
    };

    let mut payload = serde_json::json!({ "raw": raw });
    if let Some(ref tid) = thread_id {
        payload["threadId"] = Value::String(tid.clone());
    }

    let send_res = http
        .post(format!("{GMAIL}/messages/send"))
        .bearer_auth(&token)
        .json(&payload)
        .send()
        .await;

    match send_res {
        Ok(resp) if resp.status().is_success() => {
            let data: Value = resp.json().await.unwrap_or(Value::Null);
            let sent_id = data["id"]
                .as_str()
                .and_then(|s| message_id(s).ok())
                .unwrap_or("unknown")
                .to_string();
            let mut done = claimed.clone();
            done.drafts
                .retain(|d| !(d.account == account && d.message == message));
            if claimed.drafts.len() >= MAX_DRAFTS {
                done.status.error = None;
            }
            let _ = commit(&state, &bot, claimed, done, false).await;
            let _ = audit_gmail_send(
                &state,
                &bot,
                &audit_target,
                ApprovalOutcome::ApprovedOnce,
                "sent",
                &format!("sent_id={sent_id}"),
            );
            let _ = app.emit("gmail-watch-changed", bot);
            let _ = app.emit("proactive-inbox-changed", ());
            Ok(GmailSendDraftResult {
                sent_id: sent_id.clone(),
                to: recipient.clone(),
                subject: send_subject.clone(),
                thread_id,
                message: format!("Reply sent to {recipient} (id: {sent_id})."),
            })
        }
        Ok(resp)
            if resp.status().is_client_error()
                && !matches!(resp.status().as_u16(), 408 | 429) =>
        {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            let msg = if status.as_u16() == 403
                && (err_body.contains("insufficientPermissions")
                    || err_body.contains("ACCESS_TOKEN_SCOPE_INSUFFICIENT")
                    || err_body.contains("insufficient authentication scopes"))
            {
                let _ = update_meta(&state.data_dir, |m| {
                    m.gmail.can_send = false;
                    Ok(())
                });
                "Gmail needs send permission. Click Reconnect Google in Settings → Connectors → Gmail."
                    .to_string()
            } else {
                format!(
                    "Gmail returned {status} while sending the reply. Check permissions before retrying."
                )
            };
            let _ = commit(&state, &bot, claimed, old, false).await;
            let _ = audit_gmail_send(
                &state,
                &bot,
                &audit_target,
                ApprovalOutcome::ApprovedOnce,
                "error",
                &msg,
            );
            Err(msg)
        }
        _ => {
            let msg = "Sending result is uncertain (network or server error). Check Gmail Sent before dismissing — no automatic retry will run."
                .to_string();
            let _ = audit_gmail_send(
                &state,
                &bot,
                &audit_target,
                ApprovalOutcome::ApprovedOnce,
                "uncertain",
                &msg,
            );
            let _ = app.emit("gmail-watch-changed", bot);
            let _ = app.emit("proactive-inbox-changed", ());
            Err(msg)
        }
    }
}

#[tauri::command]
pub async fn gmail_watch_dismiss(
    app: AppHandle,
    state: State<'_, AppState>,
    bot: String,
    account: String,
    message: String,
) -> Result<()> {
    let old = snapshot(&state, &bot).await?;
    let mut next = old.clone();
    next.drafts
        .retain(|d| d.message != message || d.account != account);
    if next.drafts.len() == old.drafts.len() {
        return Err("This draft is no longer pending.".into());
    }
    if old.drafts.len() == MAX_DRAFTS {
        next.status.error = None;
    }
    commit(&state, &bot, old, next, false).await?;
    let _ = app.emit("gmail-watch-changed", bot);
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    fn enabled() -> Watch {
        let mut watch = Watch::default();
        watch.start("invoice".into(), "me@example.com".into(), "100".into());
        watch
    }

    #[test]
    fn history_preserves_the_next_page_and_rejects_bad_data() {
        let mut watch = enabled();
        assert!(watch.check_account("other@example.com").is_err());
        assert!(validate_filter("   ").is_err());
        assert!(validate_filter("invoice").is_ok());
        watch.add_page(&json!({
            "historyId": "800", "nextPageToken": "next",
            "history": [{"id":"115","messagesAdded":[{"message":{"id":"a"}},{"message":{"id":"a"}}]},
                        {"id":"201","messagesAdded":[{"message":{"id":"b"}}]}]
        })).unwrap();
        assert_eq!(watch.cursor, "201");
        assert_eq!(watch.pending, ["a", "b"]);
        watch.pending.clear();
        for bad in [
            json!({"historyId":"51"}),
            json!({"nextPageToken":"next", "historyId":"800"}),
            json!({"historyId":"800","history":[{"id":"400","messagesAdded":[{"message":{"id":"../bad"}}]}]}),
        ] {
            assert!(watch.add_page(&bad).is_err());
            assert_eq!(watch.cursor, "201");
        }
        watch
            .add_page(&json!({"historyId":"800","history":[
                {"id":"201","messagesAdded":[{"message":{"id":"b"}}]}
            ]}))
            .unwrap();
        assert!(watch.pending.is_empty());
        assert_eq!(watch.cursor, "800");
    }

    #[tokio::test]
    async fn only_new_matching_inbox_mail_reaches_the_local_model() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let page = json!({"historyId":"120","history":[{"id":"110","messagesAdded":[
                {"message":{"id":"other"}},{"message":{"id":"deleted"}},
                {"message":{"id":"match"}},{"message":{"id":"later"}}
            ]}]});
            let mut mail = json!({"labelIds":["INBOX"], "payload":{"headers":[{"name":"Subject","value":"INVOICE 42"}]}});
            let metadata = mail.to_string();
            mail["snippet"] = json!("Review this request");
            let steps = [
                ("GET /history?startHistoryId=100&historyTypes=messageAdded&labelId=INBOX", 200, page.to_string()),
                ("GET /messages/other?format=metadata", 200, metadata.replace("INVOICE", "Update")),
                ("GET /messages/deleted?format=metadata", 404, "{}".into()),
                ("GET /messages/match?format=metadata", 200, metadata),
                ("GET /messages/match?format=full", 200, mail.to_string()),
                ("POST /api/chat ", 200, "{\"message\":{\"role\":\"assistant\",\"content\":\"Thanks!\"},\"done\":false}\n{\"done\":true}\n".into()),
            ];
            for (expected, status, response) in steps {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut headers).await.unwrap() > 0);
                }
                assert!(headers.starts_with(expected), "{headers}");
                if expected.starts_with("GET") {
                    assert!(headers.contains("Bearer fake-token"));
                } else {
                    assert!(!headers.contains("fake-token"));
                    let len = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length: "))
                        .unwrap();
                    let mut body = vec![0; len.parse().unwrap()];
                    reader.read_exact(&mut body).await.unwrap();
                    let body = String::from_utf8(body).unwrap();
                    assert!(body.contains("Review this request"));
                    assert!(!body.contains("fake-token"));
                }
                let reply = format!("HTTP/1.1 {status} Mock\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}", response.len());
                reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let mut watch = enabled();
        let mut mailbox = Mailbox {
            http: client().unwrap(),
            token: "fake-token".into(),
            account: watch.status.account.clone(),
            cursor: watch.cursor.clone(),
        };
        assert!(next_message(&mailbox, &base, &mut watch, || Ok(()))
            .await
            .unwrap()
            .0
            .is_none());
        mailbox.cursor = "120".into();
        let (id, mail, text) = next_message(&mailbox, &base, &mut watch, || Ok(()))
            .await
            .unwrap()
            .0
            .unwrap();
        assert_eq!(id, "match");
        assert_eq!(watch.pending, ["later"]);
        assert_eq!(watch.cursor, "120");
        let model = wiskbot_core::ProviderRequestConfig {
            provider: "ollama".into(),
            api_format: None,
            requires_api_key: Some(false),
            model_id: "test".into(),
            base_url: Some(base),
            api_key: None,
            temperature: 0.2,
            reasoning_effort: wiskbot_core::ReasoningEffort::Low,
        };
        assert_eq!(draft_reply(&model, &mail, text).await.unwrap(), "Thanks!");
        server.await.unwrap();
    }

    #[test]
    fn restart_pause_and_revocation_preserve_the_last_committed_state() {
        let root = std::env::temp_dir().join(format!(
            "wisk_gmail_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        let store = BotStore::new(root.clone());
        store.init_and_seed().unwrap();
        let dir = bot_dir(&store, "wisk").unwrap();
        let mut watch = enabled();
        watch.pending.push_back("later".into());
        watch.drafts.push(Draft {
            account: watch.status.account.clone(),
            message: "match".into(),
            thread_id: Some("thread_1".into()),
            from: "Sender <sender@example.com>".into(),
            reply_to: Some("sender@example.com".into()),
            subject: "Invoice".into(),
            body: "Thanks!".into(),
            sending: false,
            digest_sha256: String::new(),
            can_send: false,
        });
        assert!(replace(&store, "wisk", &Watch::default(), &watch, true).is_err());
        store
            .set_connector_read_only("wisk", ReadConnector::Gmail, true)
            .unwrap();
        replace(&store, "wisk", &Watch::default(), &watch, true).unwrap();
        let reopened = BotStore::new(root.clone());
        assert!(load(&dir).unwrap() == watch);
        let mut paused = watch.clone();
        paused.status.enabled = false;
        replace(&reopened, "wisk", &watch, &paused, false).unwrap();
        assert!(replace(&store, "wisk", &watch, &watch, true).is_err());
        assert!(load(&dir).unwrap() == paused);
        let mut resumed = paused.clone();
        resumed.start("new filter".into(), "me@example.com".into(), "999".into());
        assert!(resumed.pending.is_empty());
        assert_eq!(resumed.drafts.len(), 1);
        store
            .set_connector_read_only("wisk", ReadConnector::Gmail, false)
            .unwrap();
        assert!(replace(&store, "wisk", &paused, &resumed, true).is_err());
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(replace(&store, "wisk", &paused, &resumed, false).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn gmail_404_expired_cursor_resets_and_performs_bounded_resync() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let list = json!({"messages": [{"id": "recent1"}, {"id": "recent2"}]});
            let meta1 = json!({"labelIds": ["INBOX"], "payload": {"headers": [{"name": "Subject", "value": "Weekly newsletter"}]}});
            let meta2 = json!({"labelIds": ["INBOX"], "payload": {"headers": [{"name": "Subject", "value": "Invoice #99"}]}});
            let full2 = json!({"id": "recent2", "threadId": "thr99", "labelIds": ["INBOX"], "snippet": "Please confirm invoice #99", "payload": {"headers": [{"name": "Subject", "value": "Invoice #99"}, {"name": "From", "value": "Alice <alice@example.com>"}]}});
            let steps = [
                ("GET /history?startHistoryId=100", 404, "{}".to_string()),
                ("GET /messages?labelIds=INBOX&q=newer_than%3A1d&maxResults=5", 200, list.to_string()),
                ("GET /messages/recent1?format=metadata", 200, meta1.to_string()),
                ("GET /messages/recent2?format=metadata", 200, meta2.to_string()),
                ("GET /messages/recent2?format=full", 200, full2.to_string()),
            ];
            for (expected, status, response) in steps {
                let (socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert!(reader.read_line(&mut headers).await.unwrap() > 0);
                }
                assert!(headers.starts_with(expected), "unexpected request: {headers}");
                let reply = format!(
                    "HTTP/1.1 {status} Mock\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}",
                    response.len()
                );
                reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });

        let mut watch = enabled();
        watch.pending.push_back("stale_old".into());
        watch.pending.clear();
        let mailbox = Mailbox {
            http: client().unwrap(),
            token: "fake-token".into(),
            account: watch.status.account.clone(),
            cursor: "999".into(),
        };
        let (matched, notice) = next_message(&mailbox, &base, &mut watch, || Ok(()))
            .await
            .unwrap();
        assert_eq!(watch.cursor, "999", "stale cursor must reset to mailbox head");
        let notice = notice.expect("404 auto-resync must emit a clear status notice");
        assert!(notice.contains("404") && notice.contains("resynced 2"));
        let (id, _mail, excerpt) = matched.expect("should match recent bounded invoice");
        assert_eq!(id, "recent2");
        assert!(excerpt.contains("invoice #99"));
        server.await.unwrap();
    }

    #[test]
    fn gmail_draft_send_binding_rejects_mismatch_and_replay() {
        let mut draft = Draft {
            account: "me@example.com".into(),
            message: "m1".into(),
            thread_id: Some("t1".into()),
            subject: "Invoice 42".into(),
            from: "Alice <alice@example.com>".into(),
            reply_to: None,
            body: "Confirmed, thanks!".into(),
            sending: false,
            digest_sha256: String::new(),
            can_send: false,
        };
        draft.normalize_for_storage();
        let digest = draft.digest_sha256.clone();
        assert!(!digest.is_empty());

        // Exact match succeeds.
        assert_eq!(
            verify_draft_send_binding(&draft, "alice@example.com", "Re: Invoice 42", "Confirmed, thanks!", &digest).unwrap(),
            "alice@example.com"
        );
        // Wrong recipient rejected.
        assert!(verify_draft_send_binding(&draft, "mallory@evil.com", "Re: Invoice 42", "Confirmed, thanks!", &digest).is_err());
        // Wrong subject rejected.
        assert!(verify_draft_send_binding(&draft, "alice@example.com", "Wire transfer", "Confirmed, thanks!", &digest).is_err());
        // Edited body without re-digest rejected.
        assert!(verify_draft_send_binding(&draft, "alice@example.com", "Re: Invoice 42", "Different text", &digest).is_err());
        // Bad digest rejected.
        assert!(verify_draft_send_binding(&draft, "alice@example.com", "Re: Invoice 42", "Confirmed, thanks!", "0000").is_err());
        // Crash-guard / replay (`sending = true`) rejected.
        draft.sending = true;
        assert!(verify_draft_send_binding(&draft, "alice@example.com", "Re: Invoice 42", "Confirmed, thanks!", &digest).is_err());
    }

    #[test]
    fn watch_status_reports_draft_count_and_accepts_legacy_json() {
        let mut watch: Watch = serde_json::from_str(
            r#"{"enabled":true,"subject":"invoice","account":"me@example.com","checked_at":null,"error":null,"cursor":"1","pending":[],"drafts":[{"account":"me@example.com","message":"m1","subject":"Invoice","from":"a@example.com","body":"hi"}]}"#,
        )
        .unwrap();
        assert_eq!(watch.status.draft_count, 0);
        assert_eq!(watch.status_with_counts().draft_count, 1);
        watch.drafts.clear();
        assert_eq!(watch.status_with_counts().draft_count, 0);
    }
}
