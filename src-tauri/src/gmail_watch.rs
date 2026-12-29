//! Read-only Gmail arrivals. Cursor, backlog and local drafts commit together.
use super::{
    authorized, client, draft_reply, header, local_model, message_id, oauth, read, read_optional,
    reply_excerpt, AppState, Result, Service, GMAIL,
};
use crate::proactive::bot_dir;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::VecDeque, path::Path};
use tauri::{AppHandle, Emitter, Manager, State};
use wiskbot_core::{
    models::ReadConnector,
    scheduler::with_store,
    storage::{read_optional_string_bounded, with_file_lock, write_string_safely},
    BotStore, CoreError, ExecutionTarget,
};

const FILE: &str = "gmail_watch.json";
const LIMIT: usize = 2 * 1024 * 1024;
const MAX_DRAFTS: usize = 10;
static POLL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Draft {
    account: String,
    message: String,
    subject: String,
    from: String,
    body: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchStatus {
    enabled: bool,
    subject: String,
    account: String,
    checked_at: Option<DateTime<Utc>>,
    error: Option<String>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Watch {
    #[serde(flatten)]
    status: WatchStatus,
    cursor: String,
    pending: VecDeque<String>,
    drafts: Vec<Draft>,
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
    Ok((watch.drafts, watch.status.error))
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
        Ok(next.status)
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
) -> Result<Option<(String, Value, String)>> {
    watch.check_account(&mailbox.account)?;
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
        let page = read_optional(request, &mailbox.token).await?.ok_or(
            "Gmail history expired. Check missed mail in Gmail, then pause and re-enable for new arrivals.",
        )?;
        watch.add_page(&page)?;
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
        let request = mailbox
            .http
            .get(url)
            .query(&[("format", "full"), ("fields", "labelIds,snippet,payload")]);
        let Some(mail) = read_optional(request, &mailbox.token).await? else {
            continue;
        };
        if !matches(&mail, &watch.status.subject) {
            continue;
        }
        let Some(excerpt) = reply_excerpt(&mail) else {
            continue;
        };
        return Ok(Some((id, mail, excerpt)));
    }
    Ok(None)
}

async fn check(state: &AppState, bot: &str, watch: &mut Watch) -> Result<()> {
    validate_filter(&watch.status.subject)?;
    let message = {
        let _operation = Service::Gmail.operation().await?;
        let mailbox = mailbox(state, bot).await?;
        next_message(&mailbox, GMAIL, watch, || {
            authorized(state, bot, Service::Gmail).map(|_| ())
        })
        .await?
    };
    if let Some((id, mail, excerpt)) = message {
        let config = authorized(state, bot, Service::Gmail)?;
        let model = local_model(state, config).await?;
        authorized(state, bot, Service::Gmail)?;
        let current = snapshot(state, bot).await?;
        if current.status != watch.status {
            return Err("Gmail watcher changed during the check.".into());
        }
        let body = draft_reply(&model, &mail, excerpt).await?;
        watch.drafts.push(Draft {
            account: watch.status.account.clone(),
            message: id,
            from: header(&mail, "From"),
            subject: header(&mail, "Subject"),
            body,
        });
    }
    watch.status.checked_at = Some(Utc::now());
    watch.status.error = None;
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
            return Ok(old.status);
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
    Ok(snapshot(&state, &bot).await?.status)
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
        local_model(&state, config).await?;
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
            .is_none());
        mailbox.cursor = "120".into();
        let (id, mail, text) = next_message(&mailbox, &base, &mut watch, || Ok(()))
            .await
            .unwrap()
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
            from: "sender".into(),
            subject: "Invoice".into(),
            body: "Thanks!".into(),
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
}
