//! Local, read-only daily check-ins. The inbox links to the original approval and chat surfaces.
use crate::AppState;
use chrono::{DateTime, Local, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager, State};
use wiskbot_core::{
    run_state::Status,
    scheduler::with_store,
    storage::{read_optional_string_bounded, with_file_lock, write_string_safely},
    validation::{ensure_contained_bot_dir, safe_bot_dir},
    BotConfig, BotStore, CoreError, ErrorPayload, ExecutionTarget,
};

const FILE: &str = "proactive.json";
const LIMIT: usize = 64 * 1024;

fn default_quiet_start() -> String {
    "22:00".into()
}

fn default_quiet_end() -> String {
    "08:00".into()
}

fn default_max_nudges_per_day() -> u32 {
    3
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Settings {
    enabled: bool,
    local_time: String,
    #[serde(default)]
    initiative: bool,
    #[serde(default)]
    pub(crate) initiative_paused: bool,
    #[serde(default)]
    pub(crate) quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub(crate) quiet_start: String,
    #[serde(default = "default_quiet_end")]
    pub(crate) quiet_end: String,
    #[serde(default = "default_max_nudges_per_day")]
    pub(crate) max_nudges_per_day: u32,
}

#[derive(Deserialize, Serialize)]
struct Brief {
    created_at: DateTime<Utc>,
    approvals: usize,
    github_review: bool,
    failed: usize,
    completed: usize,
    sources_unavailable: bool,
}

#[derive(Deserialize, Serialize)]
struct CheckIn {
    #[serde(flatten)]
    settings: Settings,
    last_delivered_date: Option<NaiveDate>,
    latest_brief: Option<Brief>,
}

impl Default for CheckIn {
    fn default() -> Self {
        Self {
            settings: Settings {
                enabled: false,
                local_time: "09:00".into(),
                initiative: false,
                initiative_paused: false,
                quiet_hours_enabled: false,
                quiet_start: default_quiet_start(),
                quiet_end: default_quiet_end(),
                max_nudges_per_day: default_max_nudges_per_day(),
            },
            last_delivered_date: None,
            latest_brief: None,
        }
    }
}

impl CheckIn {
    fn due(&self, date: NaiveDate, time: NaiveTime) -> Result<bool, CoreError> {
        Ok(self.settings.enabled
            && self.last_delivered_date.is_none_or(|last| last < date)
            && time >= parse_time(&self.settings.local_time)?)
    }
}

fn parse_time(value: &str) -> Result<NaiveTime, CoreError> {
    NaiveTime::parse_from_str(value, "%H:%M")
        .ok()
        .filter(|time| time.format("%H:%M").to_string() == value)
        .ok_or_else(|| CoreError::Validation("Choose a check-in time in HH:MM format.".into()))
}

fn load(dir: &Path) -> Result<CheckIn, CoreError> {
    let Some(raw) = read_optional_string_bounded(&dir.join(FILE), LIMIT)? else {
        return Ok(CheckIn::default());
    };
    serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
        file: FILE.into(),
        message: e.to_string(),
    })
}

fn save(dir: &Path, check_in: &CheckIn) -> Result<(), CoreError> {
    let raw =
        serde_json::to_string_pretty(check_in).map_err(|e| CoreError::Validation(e.to_string()))?;
    write_string_safely(&dir.join(FILE), &raw)
}

pub(crate) fn load_settings(dir: &Path) -> Result<Settings, CoreError> {
    Ok(load(dir)?.settings)
}

pub(crate) fn is_in_quiet_hours(settings: &Settings, now_time: NaiveTime) -> bool {
    if !settings.quiet_hours_enabled {
        return false;
    }
    let (Ok(start), Ok(end)) = (
        parse_time(&settings.quiet_start),
        parse_time(&settings.quiet_end),
    ) else {
        return false;
    };
    if start == end {
        return false;
    }
    if start < end {
        now_time >= start && now_time < end
    } else {
        // Overnight window, e.g. 22:00 -> 08:00
        now_time >= start || now_time < end
    }
}

pub(crate) fn initiative_enabled(dir: &Path) -> Result<bool, CoreError> {
    let check_in = load(dir)?;
    Ok(check_in.settings.enabled
        && check_in.settings.initiative
        && !check_in.settings.initiative_paused)
}

pub(crate) fn bot_dir(store: &BotStore, id: &str) -> Result<std::path::PathBuf, CoreError> {
    let dir = safe_bot_dir(store.bots_dir(), id)?;
    ensure_contained_bot_dir(store.bots_dir(), &dir, id)?;
    Ok(dir)
}

fn local_config(store: &BotStore, id: &str) -> Result<BotConfig, CoreError> {
    store
        .get_bot(id)?
        .config
        .filter(|cfg| cfg.execution_target == ExecutionTarget::Local)
        .ok_or_else(|| {
            CoreError::Validation("Daily check-ins require a local bot with a valid config.".into())
        })
}

#[tauri::command]
pub async fn get_check_in(
    bot: String,
    state: State<'_, AppState>,
) -> Result<Settings, ErrorPayload> {
    Ok(with_store(state.store.clone(), move |store| {
        local_config(store, &bot)?;
        Ok(load(&bot_dir(store, &bot)?)?.settings)
    })
    .await?)
}

#[tauri::command]
pub async fn save_check_in(
    bot: String,
    mut settings: Settings,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Settings, ErrorPayload> {
    parse_time(&settings.local_time)?;
    parse_time(&settings.quiet_start)?;
    parse_time(&settings.quiet_end)?;
    settings.max_nudges_per_day = settings.max_nudges_per_day.clamp(1, 10);
    if !settings.enabled {
        settings.initiative = false;
        settings.initiative_paused = false;
    }
    let trigger_bot = (settings.enabled && settings.initiative && !settings.initiative_paused)
        .then(|| bot.clone());
    let saved = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            local_config(store, &bot)?;
            let mut check_in = load(&dir)?;
            check_in.settings = settings;
            save(&dir, &check_in)?;
            Ok(check_in.settings)
        })
    })
    .await?;
    if let Some(bot_id) = trigger_bot {
        tauri::async_runtime::spawn(async move {
            crate::initiative::poll(&app, &[bot_id]).await;
        });
    }
    Ok(saved)
}

#[derive(Clone, Debug, Serialize)]
pub struct WatchedSource {
    pub id: String,
    pub label: String,
    pub status: String, // "active" | "off" | "privacy_blocked"
    pub detail: String,
}

#[tauri::command]
pub async fn get_proactive_sources(
    bot: String,
    state: State<'_, AppState>,
) -> Result<Vec<WatchedSource>, ErrorPayload> {
    let data_dir = state.data_dir.clone();
    let bot_owned = bot.clone();
    let (cfg, dir, check_in, has_github, folder_enabled) =
        with_store(state.store.clone(), move |store| {
            let cfg = local_config(store, &bot_owned)?;
            let dir = bot_dir(store, &bot_owned)?;
            let check_in = load(&dir)?;
            let has_github = matches!(
                crate::github::pending_review_for_bot(&data_dir, &bot_owned),
                Ok(Some(_))
            ) || dir.join("github_watch.json").exists();
            let folder_enabled = read_optional_string_bounded(&dir.join("folder_watch.json"), 16 * 1024)
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|v| v.get("enabled").and_then(|e| e.as_bool()))
                .unwrap_or(false);
            Ok((cfg, dir, check_in, has_github, folder_enabled))
        })
        .await?;

    let initiative_active = check_in.settings.enabled
        && check_in.settings.initiative
        && !check_in.settings.initiative_paused;
    let private_allowed = crate::initiative::can_read_private_connectors(&state, &cfg).await;
    let _ = dir;

    let enabled_routines = cfg.schedule.routines.iter().filter(|r| r.enabled).count();
    let gmail_on = wiskbot_core::models::ReadConnector::Gmail.enabled_for(&cfg);
    let cal_on = wiskbot_core::models::ReadConnector::GoogleCalendar.enabled_for(&cfg);
    let notion_on = wiskbot_core::models::ReadConnector::Notion.enabled_for(&cfg);

    let private_status = |enabled: bool| -> (&'static str, String) {
        if !enabled {
            ("off", "Connector off for this bot".into())
        } else if !initiative_active {
            ("off", "Paused while initiative is off".into())
        } else if !private_allowed {
            (
                "privacy_blocked",
                "Blocked on cloud model — enable Allow cloud models or switch to a local model".into(),
            )
        } else {
            ("active", "Read-only signal checks enabled".into())
        }
    };

    let (gmail_st, gmail_dt) = private_status(gmail_on);
    let (cal_st, cal_dt) = private_status(cal_on);
    let (notion_st, notion_dt) = private_status(notion_on);

    Ok(vec![
        WatchedSource {
            id: "reminders".into(),
            label: "Explicit reminders".into(),
            status: "active".into(),
            detail: "Always active on this desktop (no model call)".into(),
        },
        WatchedSource {
            id: "open_loops".into(),
            label: "Chat & MEMORY.md".into(),
            status: if initiative_active { "active".into() } else { "off".into() },
            detail: if initiative_active {
                "Tracks unfinished commitments in this bot's own memory and private chat".into()
            } else {
                "Off until Teammate initiative is active".into()
            },
        },
        WatchedSource {
            id: "routines".into(),
            label: "Scheduled routines".into(),
            status: if enabled_routines > 0 && initiative_active {
                "active".into()
            } else {
                "off".into()
            },
            detail: if enabled_routines > 0 {
                format!("{enabled_routines} enabled routine(s) monitored for failures")
            } else {
                "No enabled routines".into()
            },
        },
        WatchedSource {
            id: "folder_watch".into(),
            label: "Folder watcher".into(),
            status: if folder_enabled && initiative_active { "active".into() } else { "off".into() },
            detail: if folder_enabled {
                "Watches configured local folder for changes".into()
            } else {
                "Off".into()
            },
        },
        WatchedSource {
            id: "github".into(),
            label: "GitHub watch".into(),
            status: if has_github && initiative_active { "active".into() } else { "off".into() },
            detail: if has_github {
                "Pending draft reviews surfaced in Inbox".into()
            } else {
                "Not configured".into()
            },
        },
        WatchedSource {
            id: "gmail".into(),
            label: "Gmail".into(),
            status: gmail_st.into(),
            detail: gmail_dt,
        },
        WatchedSource {
            id: "calendar".into(),
            label: "Google Calendar".into(),
            status: cal_st.into(),
            detail: cal_dt,
        },
        WatchedSource {
            id: "notion".into(),
            label: "Notion".into(),
            status: notion_st.into(),
            detail: notion_dt,
        },
    ])
}

#[derive(Default, Serialize)]
pub struct Inbox {
    briefs: Vec<(String, Brief)>,
    gmail_drafts: Vec<(String, crate::gmail_watch::Draft)>,
    gmail_issues: Vec<(String, String)>,
    github_review: Option<crate::github::ReviewSummary>,
    github_reviews: Vec<crate::github::ReviewSummary>,
    initiatives: Vec<(String, crate::initiative::InboxView)>,
    reminders: Vec<crate::reminders::Reminder>,
    unavailable: Vec<String>,
    any_enabled: bool,
    any_initiative_enabled: bool,
}

#[tauri::command]
pub async fn get_proactive_inbox(state: State<'_, AppState>) -> Result<Inbox, ErrorPayload> {
    let data_dir = state.data_dir.clone();
    Ok(with_store(state.store.clone(), move |store| {
        let mut inbox = Inbox::default();
        let bots = store.list_bots()?;
        for bot in bots {
            if bot.execution_target == ExecutionTarget::Local {
                match crate::github::pending_review_for_bot(&data_dir, &bot.id) {
                    Ok(Some(review)) => {
                        if inbox.github_review.is_none() {
                            inbox.github_review = Some(review.clone());
                        }
                        inbox.github_reviews.push(review);
                    }
                    Ok(None) => {}
                    Err(_) => inbox.unavailable.push(format!("{} GitHub review", bot.name)),
                }
                match bot_dir(store, &bot.id).and_then(|dir| crate::gmail_watch::inbox(&dir)) {
                    Ok((drafts, issue)) => {
                        inbox
                            .gmail_drafts
                            .extend(drafts.into_iter().map(|draft| (bot.id.clone(), draft)));
                        if let Some(error) = issue {
                            inbox.gmail_issues.push((bot.id.clone(), error));
                        }
                    }
                    Err(_) => inbox.unavailable.push(format!("{} Gmail drafts", bot.name)),
                }
                match bot_dir(store, &bot.id).and_then(|dir| crate::initiative::inbox_view(&dir)) {
                    Ok(Some(view)) => inbox.initiatives.push((bot.id.clone(), view)),
                    Ok(None) => {}
                    Err(_) => inbox.unavailable.push(format!("{} initiative", bot.name)),
                }
                if let Ok(items) = crate::reminders::list_active_for_inbox(store, &bot.id) {
                    inbox.reminders.extend(items);
                }
            }
            match bot_dir(store, &bot.id).and_then(|dir| load(&dir)) {
                Ok(check_in) => {
                    if bot.execution_target == ExecutionTarget::Local && check_in.settings.enabled {
                        inbox.any_enabled = true;
                        if check_in.settings.initiative && !check_in.settings.initiative_paused {
                            inbox.any_initiative_enabled = true;
                        }
                    }
                    if let Some(brief) = check_in.latest_brief {
                        inbox.briefs.push((bot.id, brief));
                    }
                }
                Err(_) => inbox.unavailable.push(bot.name),
            }
        }
        inbox.reminders.sort_by_key(|r| r.due_at);
        inbox
            .briefs
            .sort_by_key(|(_, brief)| std::cmp::Reverse(brief.created_at));
        Ok(inbox)
    })
    .await?)
}

fn build_brief(store: &BotStore, data_dir: &Path, id: &str, config: &BotConfig, created_at: DateTime<Utc>) -> Brief {
    let approvals = store.load_pending_approvals(Some(id));
    let review = crate::github::pending_review_for_bot(data_dir, id);
    let runtime = store.routine_state(config);
    let mut brief = Brief {
        created_at,
        approvals: approvals.as_ref().map_or(0, Vec::len),
        github_review: matches!(&review, Ok(Some(item)) if item.bot_id == id),
        failed: 0,
        completed: 0,
        sources_unavailable: approvals.is_err() || review.is_err() || runtime.is_err(),
    };
    if let Ok(mut runtime) = runtime {
        runtime.sync(config, created_at);
        for run in runtime.routines.values() {
            if matches!(run.status, Status::Failed | Status::Interrupted) {
                brief.failed += 1;
            } else if run.status == Status::Completed
                && run.last_completed_at.is_some_and(|at| {
                    at <= created_at && at > created_at - chrono::Duration::hours(24)
                })
            {
                brief.completed += 1;
            }
        }
    }
    brief
}

#[tauri::command]
pub async fn check_in_now(
    bot: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, ErrorPayload> {
    let data_dir = state.data_dir.clone();
    let bot_id = bot.clone();
    let run_initiative = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot_id)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let config = local_config(store, &bot_id)?;
            let mut check_in = load(&dir)?;
            if !check_in.settings.enabled {
                return Err(CoreError::Validation(
                    "Turn on Daily check-in first.".into(),
                ));
            }
            let now = Local::now();
            let brief = build_brief(store, &data_dir, &bot_id, &config, now.with_timezone(&Utc));
            check_in.last_delivered_date = Some(now.date_naive());
            check_in.latest_brief = Some(brief);
            save(&dir, &check_in)?;
            Ok(check_in.settings.initiative)
        })
    })
    .await?;
    let _ = app.emit("proactive-inbox-changed", ());
    if run_initiative {
        crate::initiative::poll(&app, &[bot]).await;
    }
    Ok(if run_initiative {
        "Brief & initiative checked — open Inbox.".into()
    } else {
        "Brief updated — open Inbox.".into()
    })
}

fn deliver(
    store: &BotStore,
    data_dir: &Path,
    id: &str,
    now: DateTime<Local>,
) -> Result<Option<Brief>, CoreError> {
    let dir = bot_dir(store, id)?;
    let date = now.date_naive();
    let time = now.time();
    if !load(&dir)?.due(date, time)? {
        return Ok(None);
    }
    with_file_lock(&dir.join(".wiskbot.lock"), || {
        let Some(config) = store
            .get_bot(id)?
            .config
            .filter(|cfg| cfg.execution_target == ExecutionTarget::Local)
        else {
            return Ok(None);
        };
        let mut check_in = load(&dir)?;
        if !check_in.due(date, time)? {
            return Ok(None);
        }
        let brief = build_brief(store, data_dir, id, &config, now.with_timezone(&Utc));
        check_in.last_delivered_date = Some(date);
        check_in.latest_brief = Some(brief);
        save(&dir, &check_in)?;
        Ok(check_in.latest_brief)
    })
}

pub async fn poll(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let data_dir = state.data_dir.clone();
    let result = with_store(state.store.clone(), move |store| {
        let now = Local::now();
        let mut delivered = false;
        let mut needs_attention = false;
        let mut delivered_bots = Vec::new();
        for bot in store.list_bots()? {
            if let Ok(Some(brief)) = deliver(store, &data_dir, &bot.id, now) {
                delivered = true;
                delivered_bots.push(bot.id);
                needs_attention |= brief.approvals > 0
                    || brief.github_review
                    || brief.failed > 0
                    || brief.sources_unavailable;
            }
        }
        Ok((delivered, needs_attention, now.date_naive(), delivered_bots))
    })
    .await;
    let forced_bots = match result {
        Ok((true, needs_attention, date, bots)) => {
            let _ = app.emit("proactive-inbox-changed", ());
            if needs_attention {
                if let Some(first_bot) = bots.first() {
                    crate::tray::notify_once(
                        app,
                        &format!("brief:{first_bot}:{date}"),
                        "A bot check-in needs your attention. Review it in the WiskBot Inbox.",
                    );
                }
            }
            bots
        }
        Ok((false, _, _, bots)) => bots,
        Err(_) => Vec::new(),
    };
    crate::initiative::poll(app, &forced_bots).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn quiet_hours_handles_overnight_and_daytime_windows() {
        let mut s = CheckIn::default().settings;
        assert!(!is_in_quiet_hours(&s, NaiveTime::from_hms_opt(23, 0, 0).unwrap()));

        s.quiet_hours_enabled = true;
        s.quiet_start = "22:00".into();
        s.quiet_end = "08:00".into();
        assert!(is_in_quiet_hours(&s, NaiveTime::from_hms_opt(23, 30, 0).unwrap()));
        assert!(is_in_quiet_hours(&s, NaiveTime::from_hms_opt(7, 59, 0).unwrap()));
        assert!(!is_in_quiet_hours(&s, NaiveTime::from_hms_opt(8, 0, 0).unwrap()));
        assert!(!is_in_quiet_hours(&s, NaiveTime::from_hms_opt(14, 0, 0).unwrap()));

        s.quiet_start = "13:00".into();
        s.quiet_end = "15:00".into();
        assert!(is_in_quiet_hours(&s, NaiveTime::from_hms_opt(13, 30, 0).unwrap()));
        assert!(!is_in_quiet_hours(&s, NaiveTime::from_hms_opt(15, 0, 0).unwrap()));
    }

    #[test]
    fn daily_check_in_catches_up_once_and_ignores_clock_rollback() {
        let mut check_in = CheckIn::default();
        let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let before = parse_time("08:59").unwrap();
        let scheduled = parse_time("09:00").unwrap();
        let after = parse_time("11:30").unwrap();
        assert!(!check_in.due(today, after).unwrap());
        check_in.settings.enabled = true;
        assert!(!check_in.due(today, before).unwrap());
        assert!(check_in.due(today, scheduled).unwrap());
        assert!(check_in.due(today, after).unwrap());
        check_in.last_delivered_date = Some(today);
        assert!(!check_in.due(today, after).unwrap());
        assert!(!check_in.due(today.pred_opt().unwrap(), after).unwrap());
        assert!(check_in.due(today.succ_opt().unwrap(), after).unwrap());
        assert!(parse_time("9:00").is_err());
        assert!(parse_time("24:00").is_err());
    }

    #[test]
    fn delivery_persists_the_brief_before_the_next_poll() {
        struct Workspace(std::path::PathBuf);
        impl Drop for Workspace {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let path = std::env::temp_dir().join(format!(
            "wisk_check_in_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&path).unwrap();
        let workspace = Workspace(path);
        let store = BotStore::new(workspace.0.clone());
        store.init_and_seed().unwrap();
        let dir = bot_dir(&store, "wisk").unwrap();
        let now = Local.with_ymd_and_hms(2026, 12, 28, 11, 30, 0).unwrap();
        assert!(deliver(&store, &workspace.0, "wisk", now)
            .unwrap()
            .is_none());
        assert!(!dir.join(FILE).exists());

        let mut check_in = CheckIn::default();
        check_in.settings.enabled = true;
        save(&dir, &check_in).unwrap();
        let brief = deliver(&store, &workspace.0, "wisk", now).unwrap().unwrap();
        assert!(!brief.sources_unavailable);
        let reopened = BotStore::new(workspace.0.clone());
        assert!(deliver(&reopened, &workspace.0, "wisk", now)
            .unwrap()
            .is_none());
        let saved = load(&dir).unwrap();
        assert_eq!(saved.last_delivered_date, Some(now.date_naive()));
        assert_eq!(saved.latest_brief.unwrap().created_at, brief.created_at);

        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(deliver(&reopened, &workspace.0, "wisk", now).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{");
    }

    #[test]
    fn build_brief_detects_second_bots_per_bot_github_draft() {
        let root = std::env::temp_dir().join(format!(
            "wisk_brief_gh_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let store = BotStore::new(root.clone());
        store.init_and_seed().unwrap();

        // Both `code` (1st alphabetically) and `wisk` (2nd alphabetically) have pending GitHub drafts.
        for (bot_id, repo, num) in [("code", "org/alpha", 10u64), ("wisk", "org/beta", 20u64)] {
            let watch_json = serde_json::json!({
                "bot": bot_id,
                "access": "writes_ask_first",
                "repo": repo,
                "since": "2026-12-30T00:00:00Z",
                "cursor": num,
                "notice": "",
                "draft": {
                    "number": num,
                    "title": format!("Issue #{num}"),
                    "body": "Draft reply",
                    "sending": false
                }
            });
            let dir = bot_dir(&store, bot_id).unwrap();
            std::fs::write(
                dir.join("github_watch.json"),
                serde_json::to_string_pretty(&watch_json).unwrap(),
            )
            .unwrap();
        }

        let now = Utc::now();
        let code_cfg = store.get_bot("code").unwrap().config.unwrap();
        let wisk_cfg = store.get_bot("wisk").unwrap().config.unwrap();
        let research_cfg = store.get_bot("research").unwrap().config.unwrap();

        let code_brief = build_brief(&store, &root, "code", &code_cfg, now);
        let wisk_brief = build_brief(&store, &root, "wisk", &wisk_cfg, now);
        let research_brief = build_brief(&store, &root, "research", &research_cfg, now);

        assert!(code_brief.github_review, "1st bot should see its pending draft");
        assert!(
            wisk_brief.github_review,
            "2nd bot must also see its own per-bot pending GitHub draft"
        );
        assert!(
            !research_brief.github_review,
            "bot without a draft should not report github_review"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
