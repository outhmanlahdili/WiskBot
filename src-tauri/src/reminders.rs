//! Persistent one-time reminders with deterministic local parsing (zero model calls).
//! Explicit reminders always deliver on startup, 30s ticks, and Windows wake catch-up,
//! even when Daily Check-in or Teammate Initiative is disabled.
use crate::proactive::bot_dir;
use crate::AppState;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};
use wiskbot_core::{
    scheduler::with_store,
    storage::{read_optional_string_bounded, with_file_lock, write_string_safely},
    BotStore, ChatMessage, ChatRole, CoreError, ErrorPayload, ExecutionTarget,
};

pub const REMINDERS_FILE: &str = "reminders.json";
const LIMIT: usize = 128 * 1024;
const MAX_REMINDERS: usize = 128;
const MAX_TITLE_CHARS: usize = 200;

static REMINDER_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderStatus {
    Scheduled,
    Delivered,
    Snoozed,
    Dismissed,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: String,
    pub bot_id: String,
    pub title: String,
    pub due_at: DateTime<Utc>,
    pub timezone_label: String,
    pub status: ReminderStatus,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_message_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderCandidate {
    pub due_at: DateTime<Utc>,
    pub local_date: String,
    pub local_time: String,
    pub timezone: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReminderParseResult {
    None,
    Resolved {
        title: String,
        candidate: ReminderCandidate,
    },
    Ambiguous {
        title: String,
        question: String,
        options: Vec<ReminderCandidate>,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ReminderStore {
    #[serde(default)]
    reminders: Vec<Reminder>,
}

fn load_store(dir: &Path) -> Result<ReminderStore, CoreError> {
    let Some(raw) = read_optional_string_bounded(&dir.join(REMINDERS_FILE), LIMIT)? else {
        return Ok(ReminderStore::default());
    };
    serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
        file: REMINDERS_FILE.into(),
        message: e.to_string(),
    })
}

fn save_store(dir: &Path, store: &ReminderStore) -> Result<(), CoreError> {
    let raw = serde_json::to_string_pretty(store)
        .map_err(|e| CoreError::Validation(e.to_string()))?;
    write_string_safely(&dir.join(REMINDERS_FILE), &raw)
}

fn sanitize_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = trimmed.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | ':' | '-')).trim();
    trimmed.chars().take(MAX_TITLE_CHARS).collect()
}

pub(crate) fn format_tz_offset(dt: &DateTime<Local>) -> String {
    let secs = dt.offset().fix().local_minus_utc();
    if secs == 0 {
        return "UTC".into();
    }
    let sign = if secs >= 0 { '+' } else { '-' };
    let abs = secs.unsigned_abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    format!("UTC{sign}{hours:02}:{mins:02}")
}

fn build_candidate_from_utc(due_utc: DateTime<Utc>) -> ReminderCandidate {
    let local = due_utc.with_timezone(&Local);
    let local_date = local.format("%a, %b %-d, %Y").to_string();
    let local_time = local.format("%H:%M").to_string();
    let timezone = format_tz_offset(&local);
    let label = format!("{local_date} at {local_time} ({timezone})");
    ReminderCandidate {
        due_at: due_utc,
        local_date,
        local_time,
        timezone,
        label,
    }
}

fn build_candidate_from_local(
    date: NaiveDate,
    time: NaiveTime,
    now_local: DateTime<Local>,
) -> Option<ReminderCandidate> {
    let naive = NaiveDateTime::new(date, time);
    let local_dt = match now_local.timezone().from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => dt,
        chrono::LocalResult::Ambiguous(first, _) => first,
        chrono::LocalResult::None => {
            // DST gap fallback: step forward 1 hour.
            let shifted = naive + Duration::hours(1);
            now_local.timezone().from_local_datetime(&shifted).earliest()?
        }
    };
    let utc = local_dt.with_timezone(&Utc);
    let local_date = local_dt.format("%a, %b %-d, %Y").to_string();
    let local_time = local_dt.format("%H:%M").to_string();
    let timezone = format_tz_offset(&local_dt);
    let label = format!("{local_date} at {local_time} ({timezone})");
    Some(ReminderCandidate {
        due_at: utc,
        local_date,
        local_time,
        timezone,
        label,
    })
}

fn parse_weekday_token(tok: &str) -> Option<Weekday> {
    match tok.trim_end_matches([',', '.', ';']).to_ascii_lowercase().as_str() {
        "monday" | "mon" => Some(Weekday::Mon),
        "tuesday" | "tue" | "tues" => Some(Weekday::Tue),
        "wednesday" | "wed" => Some(Weekday::Wed),
        "thursday" | "thu" | "thur" | "thurs" => Some(Weekday::Thu),
        "friday" | "fri" => Some(Weekday::Fri),
        "saturday" | "sat" => Some(Weekday::Sat),
        "sunday" | "sun" => Some(Weekday::Sun),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
struct ParsedTime {
    hour: u32,
    minute: u32,
    ambiguous_ampm: bool,
}

fn parse_time_token(raw: &str) -> Option<ParsedTime> {
    let lower = raw
        .trim_end_matches([',', '.', ';'])
        .to_ascii_lowercase();
    if lower == "noon" {
        return Some(ParsedTime { hour: 12, minute: 0, ambiguous_ampm: false });
    }
    if lower == "midnight" {
        return Some(ParsedTime { hour: 0, minute: 0, ambiguous_ampm: false });
    }

    let (core, meridiem) = if let Some(s) = lower.strip_suffix("am") {
        (s, Some("am"))
    } else if let Some(s) = lower.strip_suffix("pm") {
        (s, Some("pm"))
    } else {
        (lower.as_str(), None)
    };

    let (h_str, m_str) = match core.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        None => (core, None),
    };
    if h_str.is_empty() || !h_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut hour: u32 = h_str.parse().ok()?;
    let minute: u32 = match m_str {
        Some(m) if m.len() == 2 && m.bytes().all(|b| b.is_ascii_digit()) => m.parse().ok()?,
        Some(_) => return None,
        None => 0,
    };
    if minute >= 60 {
        return None;
    }

    if let Some(mer) = meridiem {
        if !(1..=12).contains(&hour) {
            return None;
        }
        if mer == "am" {
            hour = if hour == 12 { 0 } else { hour };
        } else {
            hour = if hour == 12 { 12 } else { hour + 12 };
        }
        return Some(ParsedTime {
            hour,
            minute,
            ambiguous_ampm: false,
        });
    }

    if hour > 23 {
        return None;
    }

    // 24h explicit (e.g. `14:30`, `00:15`, or leading-zero `09:00`) resolves directly.
    // Bare `1..=12` without AM/PM (e.g. `at 10` or `at 3:30`) is treated as ambiguous.
    let explicit_24h = hour == 0 || hour >= 13 || (m_str.is_some() && h_str.len() == 2 && h_str.starts_with('0'));
    let ambiguous_ampm = !explicit_24h && (1..=12).contains(&hour);
    Some(ParsedTime {
        hour,
        minute,
        ambiguous_ampm,
    })
}

fn next_date_for_weekday(today: NaiveDate, target: Weekday, force_next_week: bool) -> NaiveDate {
    let cur = today.weekday().num_days_from_monday() as i64;
    let tgt = target.num_days_from_monday() as i64;
    let mut delta = (tgt - cur).rem_euclid(7);
    if delta == 0 && force_next_week {
        delta = 7;
    }
    today + Duration::days(delta)
}

fn strip_reminder_prefix(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "remind me ",
        "set a reminder ",
        "set reminder ",
        "create a reminder ",
        "reminder: ",
    ] {
        if lower.starts_with(prefix) {
            return Some(trimmed[prefix.len()..].trim());
        }
    }
    None
}

fn clean_extracted_title(tokens: &[&str], consumed: &[bool]) -> String {
    let kept: Vec<&str> = tokens
        .iter()
        .enumerate()
        .filter_map(|(i, tok)| (!consumed[i]).then_some(*tok))
        .collect();
    let mut joined = kept.join(" ");
    let lower = joined.to_ascii_lowercase();
    for lead in ["to ", "about ", "that "] {
        if lower.starts_with(lead) {
            joined = joined[lead.len()..].to_string();
            break;
        }
    }
    let cleaned = sanitize_title(&joined);
    if cleaned.is_empty() {
        "Reminder".into()
    } else {
        cleaned
    }
}

/// Deterministic, offline reminder parser. Never calls an LLM.
pub fn parse_reminder_text(raw: &str, now_local: DateTime<Local>) -> ReminderParseResult {
    let Some(body) = strip_reminder_prefix(raw) else {
        return ReminderParseResult::None;
    };
    if body.is_empty() {
        return ReminderParseResult::None;
    }

    let tokens: Vec<&str> = body.split_whitespace().collect();
    let mut consumed = vec![false; tokens.len()];
    let today = now_local.date_naive();

    // 1. Relative form: "in <N> minute(s)/hour(s)/day(s)"
    for i in 0..tokens.len() {
        if tokens[i].eq_ignore_ascii_case("in") && i + 2 < tokens.len() {
            let num_str = tokens[i + 1];
            let unit_raw = tokens[i + 2].trim_end_matches([',', '.', ';']).to_ascii_lowercase();
            let amount: Option<i64> = if num_str.eq_ignore_ascii_case("a") || num_str.eq_ignore_ascii_case("an") {
                Some(1)
            } else {
                num_str.parse::<i64>().ok().filter(|n| *n > 0 && *n <= 365 * 24)
            };
            if let Some(n) = amount {
                let dur = match unit_raw.as_str() {
                    "min" | "mins" | "minute" | "minutes" => Some(Duration::minutes(n)),
                    "hr" | "hrs" | "hour" | "hours" => Some(Duration::hours(n)),
                    "day" | "days" => Some(Duration::days(n)),
                    _ => None,
                };
                if let Some(d) = dur {
                    consumed[i] = true;
                    consumed[i + 1] = true;
                    consumed[i + 2] = true;
                    let title = clean_extracted_title(&tokens, &consumed);
                    let due_utc = (now_local + d).with_timezone(&Utc);
                    return ReminderParseResult::Resolved {
                        title,
                        candidate: build_candidate_from_utc(due_utc),
                    };
                }
            }
        }
    }

    // 2. Date token: "today", "tomorrow", "[next] <weekday>", "on <weekday>", or ISO "YYYY-MM-DD"
    let mut parsed_date: Option<NaiveDate> = None;
    let mut explicit_weekday = false;
    let mut date_label = String::new();
    let mut i = 0;
    while i < tokens.len() {
        let low = tokens[i].trim_end_matches([',', '.', ';']).to_ascii_lowercase();
        if low == "today" {
            parsed_date = Some(today);
            date_label = "today".into();
            consumed[i] = true;
            break;
        }
        if low == "tomorrow" {
            parsed_date = Some(today + Duration::days(1));
            date_label = "tomorrow".into();
            consumed[i] = true;
            break;
        }
        if low == "next" && i + 1 < tokens.len() {
            if let Some(wd) = parse_weekday_token(tokens[i + 1]) {
                parsed_date = Some(next_date_for_weekday(today, wd, true));
                explicit_weekday = true;
                date_label = tokens[i + 1].trim_end_matches([',', '.', ';']).to_string();
                consumed[i] = true;
                consumed[i + 1] = true;
                break;
            }
        }
        if low == "on" && i + 1 < tokens.len() {
            let next_clean = tokens[i + 1].trim_end_matches([',', '.', ';']);
            if let Some(wd) = parse_weekday_token(next_clean) {
                parsed_date = Some(next_date_for_weekday(today, wd, false));
                explicit_weekday = true;
                date_label = next_clean.to_string();
                consumed[i] = true;
                consumed[i + 1] = true;
                break;
            }
            if let Ok(d) = NaiveDate::parse_from_str(next_clean, "%Y-%m-%d") {
                parsed_date = Some(d);
                date_label = d.format("%a, %b %-d, %Y").to_string();
                consumed[i] = true;
                consumed[i + 1] = true;
                break;
            }
        }
        if let Some(wd) = parse_weekday_token(&low) {
            parsed_date = Some(next_date_for_weekday(today, wd, false));
            explicit_weekday = true;
            date_label = tokens[i].trim_end_matches([',', '.', ';']).to_string();
            consumed[i] = true;
            break;
        }
        if let Ok(d) = NaiveDate::parse_from_str(tokens[i].trim_end_matches([',', '.', ';']), "%Y-%m-%d") {
            parsed_date = Some(d);
            date_label = d.format("%a, %b %-d, %Y").to_string();
            consumed[i] = true;
            break;
        }
        i += 1;
    }

    // 3. Time token: "at <time>" (supporting "at 10 pm" split across two tokens)
    let mut parsed_time: Option<ParsedTime> = None;
    for j in 0..tokens.len() {
        if consumed[j] {
            continue;
        }
        if tokens[j].eq_ignore_ascii_case("at") && j + 1 < tokens.len() && !consumed[j + 1] {
            let combined_two = if j + 2 < tokens.len() && !consumed[j + 2] {
                let third = tokens[j + 2].trim_end_matches([',', '.', ';']).to_ascii_lowercase();
                if third == "am" || third == "pm" {
                    Some(format!("{}{third}", tokens[j + 1]))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(ref comb) = combined_two {
                if let Some(pt) = parse_time_token(comb) {
                    consumed[j] = true;
                    consumed[j + 1] = true;
                    consumed[j + 2] = true;
                    parsed_time = Some(pt);
                    break;
                }
            }
            if let Some(pt) = parse_time_token(tokens[j + 1]) {
                consumed[j] = true;
                consumed[j + 1] = true;
                parsed_time = Some(pt);
                break;
            }
        }
    }

    // Also consume trailing vague timing word "later" so the title stays clean.
    if parsed_date.is_none() && parsed_time.is_none() {
        for j in 0..tokens.len() {
            if tokens[j].eq_ignore_ascii_case("later") {
                consumed[j] = true;
            }
        }
    }

    let title = clean_extracted_title(&tokens, &consumed);
    let tz = format_tz_offset(&now_local);

    match (parsed_date, parsed_time) {
        (Some(mut date), Some(pt)) => {
            if pt.ambiguous_ampm {
                let am_hour = if pt.hour == 12 { 0 } else { pt.hour };
                let pm_hour = if pt.hour == 12 { 12 } else { pt.hour + 12 };
                let am_time = NaiveTime::from_hms_opt(am_hour, pt.minute, 0);
                let pm_time = NaiveTime::from_hms_opt(pm_hour, pt.minute, 0);
                let mut options = Vec::new();
                if let Some(t) = am_time {
                    let am_date = if explicit_weekday && date == today && t <= now_local.time() {
                        date + Duration::days(7)
                    } else {
                        date
                    };
                    if let Some(c) = build_candidate_from_local(am_date, t, now_local) {
                        options.push(c);
                    }
                }
                if let Some(t) = pm_time {
                    let pm_date = if explicit_weekday && date == today && t <= now_local.time() {
                        date + Duration::days(7)
                    } else {
                        date
                    };
                    if let Some(c) = build_candidate_from_local(pm_date, t, now_local) {
                        options.push(c);
                    }
                }
                let display_date = if date_label.is_empty() {
                    date.format("%a, %b %-d, %Y").to_string()
                } else {
                    date_label
                };
                return ReminderParseResult::Ambiguous {
                    title,
                    question: format!(
                        "Did you mean {:02}:{:02} AM or {:02}:{:02} PM on {display_date} ({tz})?",
                        pt.hour, pt.minute, pt.hour, pt.minute
                    ),
                    options,
                };
            }
            let Some(time) = NaiveTime::from_hms_opt(pt.hour, pt.minute, 0) else {
                return ReminderParseResult::None;
            };
            if explicit_weekday && date == today && time <= now_local.time() {
                date += Duration::days(7);
            }
            match build_candidate_from_local(date, time, now_local) {
                Some(candidate) => ReminderParseResult::Resolved { title, candidate },
                None => ReminderParseResult::None,
            }
        }
        (None, Some(pt)) => {
            if pt.ambiguous_ampm {
                let am_hour = if pt.hour == 12 { 0 } else { pt.hour };
                let pm_hour = if pt.hour == 12 { 12 } else { pt.hour + 12 };
                let mut options = Vec::new();
                for h in [am_hour, pm_hour] {
                    if let Some(t) = NaiveTime::from_hms_opt(h, pt.minute, 0) {
                        let d = if t <= now_local.time() {
                            today + Duration::days(1)
                        } else {
                            today
                        };
                        if let Some(c) = build_candidate_from_local(d, t, now_local) {
                            options.push(c);
                        }
                    }
                }
                ReminderParseResult::Ambiguous {
                    question: format!(
                        "Which time did you mean for \"{title}\" ({tz})?"
                    ),
                    title,
                    options,
                }
            } else {
                let Some(time) = NaiveTime::from_hms_opt(pt.hour, pt.minute, 0) else {
                    return ReminderParseResult::None;
                };
                let date = if time <= now_local.time() {
                    today + Duration::days(1)
                } else {
                    today
                };
                match build_candidate_from_local(date, time, now_local) {
                    Some(candidate) => ReminderParseResult::Resolved { title, candidate },
                    None => ReminderParseResult::None,
                }
            }
        }
        (Some(date), None) => {
            let mut options = Vec::new();
            for h in [9, 14] {
                if let Some(t) = NaiveTime::from_hms_opt(h, 0, 0) {
                    if let Some(c) = build_candidate_from_local(date, t, now_local) {
                        options.push(c);
                    }
                }
            }
            let display_date = date.format("%a, %b %-d, %Y").to_string();
            ReminderParseResult::Ambiguous {
                title,
                question: format!("What time on {display_date} ({tz}) should I remind you?"),
                options,
            }
        }
        (None, None) => {
            let mut options = vec![build_candidate_from_utc((now_local + Duration::hours(1)).with_timezone(&Utc))];
            if let Some(t) = NaiveTime::from_hms_opt(9, 0, 0) {
                if let Some(c) = build_candidate_from_local(today + Duration::days(1), t, now_local) {
                    options.push(c);
                }
            }
            ReminderParseResult::Ambiguous {
                question: format!("When should I remind you about \"{title}\"? Pick a time or edit it ({tz})."),
                title,
                options,
            }
        }
    }
}

pub(crate) fn list_for_bot(store: &BotStore, bot_id: &str) -> Result<Vec<Reminder>, CoreError> {
    let dir = bot_dir(store, bot_id)?;
    let mut items = load_store(&dir)?.reminders;
    items.sort_by_key(|r| r.due_at);
    Ok(items)
}

pub(crate) fn list_active_for_inbox(store: &BotStore, bot_id: &str) -> Result<Vec<Reminder>, CoreError> {
    let mut items = list_for_bot(store, bot_id)?;
    items.retain(|r| {
        matches!(
            r.status,
            ReminderStatus::Scheduled | ReminderStatus::Snoozed | ReminderStatus::Delivered
        )
    });
    Ok(items)
}

fn occurrence_message_id(r: &Reminder) -> String {
    let target_due = if r.status == ReminderStatus::Snoozed {
        r.snoozed_until.unwrap_or(r.due_at)
    } else {
        r.due_at
    };
    format!("rem_delivery:{}:{}", r.id, target_due.timestamp_millis())
}

/// Checks and delivers due reminders for one bot with ZERO model calls.
/// Uses a stable per-occurrence message ID so a crash between `append_message`
/// and `save_store` reconciles cleanly on the next poll without duplicating messages.
pub(crate) fn deliver_due_for_bot(
    store: &BotStore,
    bot_id: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Reminder>, CoreError> {
    let dir = bot_dir(store, bot_id)?;
    with_file_lock(&dir.join(".wiskbot.lock"), || {
        let Some(cfg) = store.get_bot(bot_id)?.config else {
            return Ok(Vec::new());
        };
        if cfg.execution_target != ExecutionTarget::Local {
            return Ok(Vec::new());
        }
        let mut data = load_store(&dir)?;
        let mut delivered = Vec::new();
        let mut changed = false;
        let mut existing_msgs: Option<std::collections::HashMap<String, Option<DateTime<Utc>>>> =
            None;

        for r in &mut data.reminders {
            let is_due = match r.status {
                ReminderStatus::Scheduled => r.delivered_at.is_none() && r.due_at <= now,
                ReminderStatus::Snoozed => {
                    r.delivered_at.is_none()
                        && r.snoozed_until.unwrap_or(r.due_at) <= now
                }
                _ => false,
            };
            if !is_due {
                continue;
            }

            let map = match &mut existing_msgs {
                Some(m) => m,
                None => {
                    let loaded = store
                        .load_messages(bot_id)?
                        .into_iter()
                        .map(|m| {
                            let ts = DateTime::parse_from_rfc3339(&m.created_at)
                                .ok()
                                .map(|dt| dt.with_timezone(&Utc));
                            (m.id, ts)
                        })
                        .collect();
                    existing_msgs.insert(loaded)
                }
            };

            let delivery_id = occurrence_message_id(r);
            if let Some(existing_ts) = map.get(&delivery_id) {
                // Previous attempt appended the chat entry but stopped before saving reminders.json.
                r.status = ReminderStatus::Delivered;
                r.delivered_at = Some(existing_ts.unwrap_or(now));
                r.delivery_message_id = Some(delivery_id);
                changed = true;
                continue;
            }

            let due_local = r.due_at.with_timezone(&Local);
            let msg_text = format!(
                "Reminder: {}\nScheduled for {} at {} ({})",
                r.title,
                due_local.format("%a, %b %-d, %Y"),
                due_local.format("%H:%M"),
                r.timezone_label
            );
            let mut msg = ChatMessage::new(
                ChatRole::Assistant,
                msg_text,
                Some("reminder".into()),
                Some("local-scheduler".into()),
            );
            msg.id = delivery_id.clone();
            store.append_message(bot_id, &msg)?;
            map.insert(delivery_id.clone(), Some(now));
            r.status = ReminderStatus::Delivered;
            r.delivered_at = Some(now);
            r.delivery_message_id = Some(delivery_id);
            delivered.push(r.clone());
            changed = true;
        }

        if changed {
            save_store(&dir, &data)?;
        }
        Ok(delivered)
    })
}

pub async fn poll(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let now = Utc::now();
    let result = with_store(state.store.clone(), move |store| {
        let mut delivered = Vec::new();
        for bot in store.list_bots()? {
            if bot.execution_target != ExecutionTarget::Local {
                continue;
            }
            if let Ok(items) = deliver_due_for_bot(store, &bot.id, now) {
                for r in items {
                    delivered.push((bot.name.clone(), r));
                }
            }
        }
        Ok(delivered)
    })
    .await;

    let Ok(items) = result else {
        return;
    };
    if items.is_empty() {
        return;
    }

    let mut notified_bots = std::collections::HashSet::new();
    for (bot_name, r) in items {
        if notified_bots.insert(r.bot_id.clone()) {
            let _ = app.emit("bot-history-updated", &r.bot_id);
        }
        let key = format!("reminder:{}:{}", r.id, r.due_at.timestamp());
        let text = format!("Reminder ({bot_name}): {}", r.title);
        crate::tray::notify_once(app, &key, &text);
    }
    let _ = app.emit("proactive-inbox-changed", ());
}

fn parse_rfc3339_utc(raw: &str) -> Result<DateTime<Utc>, CoreError> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| CoreError::Validation("Invalid reminder date/time.".into()))
}

#[tauri::command]
pub fn parse_chat_reminder(text: String) -> ReminderParseResult {
    parse_reminder_text(&text, Local::now())
}

#[tauri::command]
pub async fn list_reminders(
    bot: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<Reminder>, ErrorPayload> {
    Ok(with_store(state.store.clone(), move |store| {
        if let Some(bot_id) = bot {
            list_for_bot(store, &bot_id)
        } else {
            let mut all = Vec::new();
            for summary in store.list_bots()? {
                if summary.execution_target == ExecutionTarget::Local {
                    if let Ok(items) = list_for_bot(store, &summary.id) {
                        all.extend(items);
                    }
                }
            }
            all.sort_by_key(|r| r.due_at);
            Ok(all)
        }
    })
    .await?)
}

#[tauri::command]
pub async fn create_reminder(
    bot: String,
    title: String,
    due_at: String,
    source_message_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Reminder, ErrorPayload> {
    let clean_title = sanitize_title(&title);
    if clean_title.is_empty() {
        return Err(CoreError::Validation("Reminder text cannot be empty.".into()).into());
    }
    let due_utc = parse_rfc3339_utc(&due_at)?;
    let tz_label = format_tz_offset(&due_utc.with_timezone(&Local));
    let created = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let cfg = store.get_bot(&bot)?.config.ok_or_else(|| {
                CoreError::Validation("Reminders require a valid local bot.".into())
            })?;
            if cfg.execution_target != ExecutionTarget::Local {
                return Err(CoreError::Validation(
                    "Reminders currently run on local desktop bots.".into(),
                ));
            }
            let mut data = load_store(&dir)?;
            let now = Utc::now();
            let seq = REMINDER_SEQ.fetch_add(1, Ordering::Relaxed);
            let reminder = Reminder {
                id: format!("rem_{}_{}_{}", now.timestamp_millis(), std::process::id(), seq),
                bot_id: bot,
                title: clean_title,
                due_at: due_utc,
                timezone_label: tz_label,
                status: ReminderStatus::Scheduled,
                created_at: now,
                delivered_at: None,
                snoozed_until: None,
                source_message_id: source_message_id.filter(|s| !s.trim().is_empty()),
                delivery_message_id: None,
            };
            data.reminders.push(reminder.clone());
            if data.reminders.len() > MAX_REMINDERS {
                data.reminders.sort_by_key(|r| {
                    let active = matches!(r.status, ReminderStatus::Scheduled | ReminderStatus::Snoozed);
                    (!active, std::cmp::Reverse(r.due_at))
                });
                data.reminders.truncate(MAX_REMINDERS);
            }
            save_store(&dir, &data)?;
            Ok(reminder)
        })
    })
    .await?;
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(created)
}

#[tauri::command]
pub async fn update_reminder(
    bot: String,
    id: String,
    title: String,
    due_at: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Reminder, ErrorPayload> {
    let clean_title = sanitize_title(&title);
    if clean_title.is_empty() {
        return Err(CoreError::Validation("Reminder text cannot be empty.".into()).into());
    }
    let due_utc = parse_rfc3339_utc(&due_at)?;
    let tz_label = format_tz_offset(&due_utc.with_timezone(&Local));
    let updated = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let mut data = load_store(&dir)?;
            let r = data
                .reminders
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| CoreError::Validation("Reminder not found.".into()))?;
            r.title = clean_title;
            r.due_at = due_utc;
            r.timezone_label = tz_label;
            r.status = ReminderStatus::Scheduled;
            r.delivered_at = None;
            r.snoozed_until = None;
            let out = r.clone();
            save_store(&dir, &data)?;
            Ok(out)
        })
    })
    .await?;
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(updated)
}

#[tauri::command]
pub async fn snooze_reminder(
    bot: String,
    id: String,
    until: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Reminder, ErrorPayload> {
    let until_utc = parse_rfc3339_utc(&until)?;
    let tz_label = format_tz_offset(&until_utc.with_timezone(&Local));
    let updated = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let mut data = load_store(&dir)?;
            let r = data
                .reminders
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| CoreError::Validation("Reminder not found.".into()))?;
            r.status = ReminderStatus::Snoozed;
            r.due_at = until_utc;
            r.snoozed_until = Some(until_utc);
            r.timezone_label = tz_label;
            r.delivered_at = None;
            let out = r.clone();
            save_store(&dir, &data)?;
            Ok(out)
        })
    })
    .await?;
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(updated)
}

#[tauri::command]
pub async fn dismiss_reminder(
    bot: String,
    id: String,
    status: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Reminder, ErrorPayload> {
    let target = match status.as_deref() {
        Some("done") => ReminderStatus::Done,
        _ => ReminderStatus::Dismissed,
    };
    let updated = with_store(state.store.clone(), move |store| {
        let dir = bot_dir(store, &bot)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let mut data = load_store(&dir)?;
            let r = data
                .reminders
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| CoreError::Validation("Reminder not found.".into()))?;
            r.status = target;
            let out = r.clone();
            save_store(&dir, &data)?;
            Ok(out)
        })
    })
    .await?;
    let _ = app.emit("proactive-inbox-changed", ());
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiskbot_core::models::CreateBotRequest;

    fn test_store() -> (std::path::PathBuf, BotStore) {
        let dir = std::env::temp_dir().join(format!(
            "wiskbot-reminders-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = BotStore::new(dir.clone());
        store.init_and_seed().unwrap();
        let req = CreateBotRequest {
            id: Some("rembot".into()),
            name: "RemBot".into(),
            role: Some("Assistant".into()),
            description: None,
            avatar_id: None,
            execution_target: Some(ExecutionTarget::Local),
            model: None,
        };
        store.create_bot(req).unwrap();
        (dir, store)
    }

    #[test]
    fn reminder_parser_resolves_explicit_times_and_flags_ambiguous_bare_hour() {
        let base = Local.with_ymd_and_hms(2027, 1, 4, 8, 30, 0).unwrap(); // Monday

        // Bare "Friday at 10" asks AM vs PM with exact local date/time/timezone.
        match parse_reminder_text("Remind me Friday at 10 to test the installer", base) {
            ReminderParseResult::Ambiguous { title, question, options } => {
                assert_eq!(title, "test the installer");
                assert!(question.contains("10:00 AM") && question.contains("10:00 PM"));
                assert_eq!(options.len(), 2);
                assert_eq!(options[0].local_time, "10:00");
                assert_eq!(options[1].local_time, "22:00");
                assert!(!options[0].timezone.is_empty());
            }
            other => panic!("expected ambiguous bare hour, got {other:?}"),
        }

        // Explicit AM/PM and 24h resolve immediately.
        match parse_reminder_text("Remind me Friday at 10am to test the installer", base) {
            ReminderParseResult::Resolved { title, candidate } => {
                assert_eq!(title, "test the installer");
                assert_eq!(candidate.local_time, "10:00");
            }
            other => panic!("expected resolved 10am, got {other:?}"),
        }
        match parse_reminder_text("Remind me tomorrow at 14:30 to send release notes", base) {
            ReminderParseResult::Resolved { title, candidate } => {
                assert_eq!(title, "send release notes");
                assert_eq!(candidate.local_time, "14:30");
            }
            other => panic!("expected resolved 14:30, got {other:?}"),
        }
        match parse_reminder_text("Remind me in 30 minutes to check CI", base) {
            ReminderParseResult::Resolved { title, candidate } => {
                assert_eq!(title, "check CI");
                assert_eq!(candidate.local_time, "09:00");
            }
            other => panic!("expected resolved relative, got {other:?}"),
        }
        assert_eq!(parse_reminder_text("Can you check the installer?", base), ReminderParseResult::None);
    }

    #[test]
    fn reminder_survives_restart_catches_up_after_wake_and_delivers_once() {
        let (root, store) = test_store();
        let dir = bot_dir(&store, "rembot").unwrap();
        // Initiative & check-in remain completely disabled by default!
        assert!(!crate::proactive::initiative_enabled(&dir).unwrap_or(false));

        let created_at = Utc::now() - Duration::hours(2);
        let due_at = Utc::now() - Duration::hours(1); // missed while PC slept
        let data = ReminderStore {
            reminders: vec![Reminder {
                id: "rem_1".into(),
                bot_id: "rembot".into(),
                title: "Test the installer".into(),
                due_at,
                timezone_label: "UTC".into(),
                status: ReminderStatus::Scheduled,
                created_at,
                delivered_at: None,
                snoozed_until: None,
                source_message_id: None,
                delivery_message_id: None,
            }],
        };
        save_store(&dir, &data).unwrap();

        // Simulate app restart with a fresh BotStore handle.
        let restarted = BotStore::new(root.clone());
        let first = deliver_due_for_bot(&restarted, "rembot", Utc::now()).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].status, ReminderStatus::Delivered);
        assert!(first[0].delivery_message_id.is_some());

        // Second wake/poll must NOT deliver again.
        let second = deliver_due_for_bot(&restarted, "rembot", Utc::now() + Duration::minutes(5)).unwrap();
        assert!(second.is_empty());

        let msgs = restarted.load_messages("rembot").unwrap();
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].content.contains("Test the installer"));
        assert_eq!(msgs[0].provider.as_deref(), Some("reminder"));

        // Snoozing resets delivery for the new time and delivers once again when due.
        let mut loaded = load_store(&dir).unwrap();
        let new_due = Utc::now() + Duration::minutes(15);
        loaded.reminders[0].status = ReminderStatus::Snoozed;
        loaded.reminders[0].due_at = new_due;
        loaded.reminders[0].snoozed_until = Some(new_due);
        loaded.reminders[0].delivered_at = None;
        save_store(&dir, &loaded).unwrap();

        assert!(deliver_due_for_bot(&restarted, "rembot", Utc::now()).unwrap().is_empty());
        let third = deliver_due_for_bot(&restarted, "rembot", new_due + Duration::seconds(1)).unwrap();
        assert_eq!(third.len(), 1);
        assert!(deliver_due_for_bot(&restarted, "rembot", new_due + Duration::minutes(1)).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reminder_reconciles_crash_between_chat_append_and_state_save_without_duplicate() {
        let (root, store) = test_store();
        let dir = bot_dir(&store, "rembot").unwrap();

        let created_at = Utc::now() - Duration::hours(2);
        let due_at = Utc::now() - Duration::minutes(30);
        let rem = Reminder {
            id: "rem_crash_1".into(),
            bot_id: "rembot".into(),
            title: "Verify crash recovery".into(),
            due_at,
            timezone_label: "UTC".into(),
            status: ReminderStatus::Scheduled,
            created_at,
            delivered_at: None,
            snoozed_until: None,
            source_message_id: None,
            delivery_message_id: None,
        };
        let expected_id = occurrence_message_id(&rem);
        save_store(
            &dir,
            &ReminderStore {
                reminders: vec![rem],
            },
        )
        .unwrap();

        // Simulate crash right after appending chat message, before saving reminders.json.
        let mut msg = ChatMessage::new(
            ChatRole::Assistant,
            "Reminder: Verify crash recovery".into(),
            Some("reminder".into()),
            Some("local-scheduler".into()),
        );
        msg.id = expected_id.clone();
        store.append_message("rembot", &msg).unwrap();

        // Restart with a fresh BotStore handle and poll.
        let restarted = BotStore::new(root.clone());
        let newly_delivered = deliver_due_for_bot(&restarted, "rembot", Utc::now()).unwrap();
        assert!(newly_delivered.is_empty(), "reconciled entry must not re-notify");

        // Exactly 1 chat message exists (no duplicate).
        let msgs = restarted.load_messages("rembot").unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].id, expected_id);

        // reminders.json is reconciled to Delivered with the stable ID and delivered_at.
        let reconciled = load_store(&dir).unwrap();
        assert_eq!(reconciled.reminders[0].status, ReminderStatus::Delivered);
        assert!(reconciled.reminders[0].delivered_at.is_some());
        assert_eq!(
            reconciled.reminders[0].delivery_message_id.as_deref(),
            Some(expected_id.as_str())
        );

        // Polling again is a no-op.
        let again = deliver_due_for_bot(&restarted, "rembot", Utc::now() + Duration::minutes(5)).unwrap();
        assert!(again.is_empty());
        assert_eq!(restarted.load_messages("rembot").unwrap().len(), 1);

        // Snoozing to a new due_at uses a distinct occurrence ID and delivers once when due.
        let mut loaded = load_store(&dir).unwrap();
        let new_due = Utc::now() + Duration::minutes(15);
        loaded.reminders[0].status = ReminderStatus::Snoozed;
        loaded.reminders[0].due_at = new_due;
        loaded.reminders[0].snoozed_until = Some(new_due);
        loaded.reminders[0].delivered_at = None;
        let snooze_expected_id = occurrence_message_id(&loaded.reminders[0]);
        assert_ne!(snooze_expected_id, expected_id);
        save_store(&dir, &loaded).unwrap();

        let delivered_snooze =
            deliver_due_for_bot(&restarted, "rembot", new_due + Duration::seconds(1)).unwrap();
        assert_eq!(delivered_snooze.len(), 1);
        assert_eq!(
            delivered_snooze[0].delivery_message_id.as_deref(),
            Some(snooze_expected_id.as_str())
        );
        assert_eq!(restarted.load_messages("rembot").unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }
}
