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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderKind {
    #[default]
    Reminder,
    FollowUp,
}

impl ReminderKind {
    fn label(self) -> &'static str {
        match self {
            Self::Reminder => "Reminder",
            Self::FollowUp => "Follow-up",
        }
    }

    fn provider_tag(self) -> &'static str {
        match self {
            Self::Reminder => "reminder",
            Self::FollowUp => "follow_up",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: String,
    pub bot_id: String,
    #[serde(default)]
    pub kind: ReminderKind,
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
        item_kind: ReminderKind,
        title: String,
        candidate: ReminderCandidate,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remaining_draft: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        matched_text: Option<String>,
    },
    Ambiguous {
        item_kind: ReminderKind,
        title: String,
        question: String,
        options: Vec<ReminderCandidate>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remaining_draft: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        matched_text: Option<String>,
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

/// Matches verbs like `track this open follow-up: ...`, `add a follow up ...`, etc.
fn match_followup_verb_prefix(lower_body: &str) -> Option<usize> {
    const VERBS: &[&str] = &["track ", "add ", "schedule ", "create ", "log ", "note "];
    let mut pos = 0usize;
    let verb = VERBS.iter().find(|v| lower_body.starts_with(**v))?;
    pos += verb.len();
    let mut rest = &lower_body[pos..];

    for det in ["a ", "an ", "this ", "the "] {
        if rest.starts_with(det) {
            pos += det.len();
            rest = &lower_body[pos..];
            break;
        }
    }
    if rest.starts_with("open ") {
        pos += "open ".len();
        rest = &lower_body[pos..];
    }
    for noun in ["follow-up", "follow up"] {
        if let Some(after_noun) = rest.strip_prefix(noun) {
            pos += noun.len();
            if let Some(after_colon) = after_noun.strip_prefix(':') {
                let ws = after_colon.len() - after_colon.trim_start().len();
                return Some(pos + 1 + ws);
            }
            if after_noun.starts_with(char::is_whitespace) {
                let ws = after_noun.len() - after_noun.trim_start().len();
                return Some(pos + ws);
            }
        }
    }
    None
}

fn is_polite_command_question(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    let Some(after) = lower
        .strip_prefix("can you ")
        .or_else(|| lower.strip_prefix("could you "))
    else {
        return false;
    };
    let after = after.trim_start();
    [
        "remind me ",
        "set a reminder ",
        "set reminder ",
        "create a reminder ",
        "follow up ",
        "follow-up ",
    ]
    .iter()
    .any(|p| after.starts_with(p))
        || match_followup_verb_prefix(after).is_some()
}

/// Splits text into top-level sentence segments without splitting inside quotes or backticks.
/// Returns `(start_byte, end_byte, is_quoted_or_example)`.
fn split_top_level_sentences(raw: &str) -> Vec<(usize, usize, bool)> {
    let mut segments = Vec::new();
    let mut quote_char: Option<char> = None;
    let mut seg_start = 0usize;
    let bytes: Vec<(usize, char)> = raw.char_indices().collect();

    let push_seg = |segs: &mut Vec<(usize, usize, bool)>, start: usize, end: usize| {
        let slice = raw[start..end].trim();
        if slice.is_empty() {
            return;
        }
        let s_offset = raw[start..end].find(slice).unwrap_or(0);
        let actual_start = start + s_offset;
        let actual_end = actual_start + slice.len();
        let first = slice.chars().next().unwrap_or(' ');
        let quoted = matches!(first, '"' | '\'' | '\u{201C}' | '\u{2018}' | '`' | '>')
            || slice.contains(": \"")
            || slice.contains(": \u{201C}")
            || slice.contains(": `")
            || slice.contains(": '");
        segs.push((actual_start, actual_end, quoted));
    };

    for (idx, &(pos, ch)) in bytes.iter().enumerate() {
        if let Some(q) = quote_char {
            let closes = match q {
                '\u{201C}' => ch == '\u{201D}',
                '\u{2018}' => ch == '\u{2019}',
                _ => ch == q,
            };
            if closes {
                quote_char = None;
            }
            continue;
        }

        match ch {
            '"' | '\u{201C}' | '`' => {
                quote_char = Some(ch);
                continue;
            }
            '\'' | '\u{2018}' => {
                let prev_alnum = idx > 0 && bytes[idx - 1].1.is_alphanumeric();
                let next_alnum = idx + 1 < bytes.len() && bytes[idx + 1].1.is_alphanumeric();
                // Skip apostrophes inside contractions/possessives like `don't`.
                if !(prev_alnum && next_alnum) {
                    quote_char = Some(ch);
                    continue;
                }
            }
            '\n' => {
                push_seg(&mut segments, seg_start, pos);
                seg_start = pos + ch.len_utf8();
                continue;
            }
            '.' | '!' | '?' => {
                let next_is_boundary = idx + 1 >= bytes.len() || bytes[idx + 1].1.is_whitespace();
                if next_is_boundary {
                    push_seg(&mut segments, seg_start, pos + ch.len_utf8());
                    seg_start = pos + ch.len_utf8();
                    continue;
                }
            }
            _ => {}
        }
    }

    if seg_start < raw.len() {
        push_seg(&mut segments, seg_start, raw.len());
    }
    segments
}

fn strip_proactive_prefix(text: &str) -> Option<(ReminderKind, &str)> {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut body = trimmed;
    let mut lower_body = lower.as_str();
    let mut polite_request = false;
    for lead in ["please ", "could you ", "can you ", "help me "] {
        if lower_body.starts_with(lead) {
            polite_request = lead == "could you " || lead == "can you ";
            body = body[lead.len()..].trim();
            lower_body = &lower_body[lead.len()..];
            lower_body = lower_body.trim_start();
            break;
        }
    }
    // Reject ordinary questions unless phrased as a direct polite request ("Can you remind me...?").
    if trimmed.ends_with('?') && !polite_request {
        return None;
    }

    for prefix in [
        "remind me ",
        "set a reminder ",
        "set reminder ",
        "create a reminder ",
        "reminder: ",
    ] {
        if lower_body.starts_with(prefix) {
            return Some((ReminderKind::Reminder, body[prefix.len()..].trim()));
        }
    }

    if let Some(after_idx) = match_followup_verb_prefix(lower_body) {
        return Some((ReminderKind::FollowUp, body[after_idx..].trim()));
    }

    for prefix in [
        "follow-up: ",
        "follow up: ",
        "follow-up on ",
        "follow-up with ",
        "follow-up for ",
        "follow up on ",
        "follow up with ",
        "follow up for ",
    ] {
        if lower_body.starts_with(prefix) {
            let keep = if prefix.ends_with(" on ") || prefix.ends_with(" with ") {
                prefix.len() - 3
            } else {
                prefix.len()
            };
            return Some((ReminderKind::FollowUp, body[keep..].trim()));
        }
    }

    for prefix in ["follow up ", "follow-up "] {
        if let Some(rest) = lower_body.strip_prefix(prefix) {
            let first = rest.split_whitespace().next().unwrap_or("");
            let starts_with_date = matches!(
                first.trim_end_matches([',', '.', ';']),
                "today" | "tomorrow" | "next"
            ) || parse_weekday_token(first).is_some()
                || NaiveDate::parse_from_str(first.trim_end_matches([',', '.', ';']), "%Y-%m-%d")
                    .is_ok();
            if starts_with_date {
                return Some((ReminderKind::FollowUp, body[prefix.len()..].trim()));
            }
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

/// Deterministic, offline reminder & explicit follow-up parser. Never calls an LLM.
/// Recognizes standalone commands and clearly phrased commands after a short preamble,
/// preserving all other sentences as `remaining_draft`.
pub fn parse_reminder_text(raw: &str, now_local: DateTime<Local>) -> ReminderParseResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ReminderParseResult::None;
    }
    if trimmed.ends_with('?') && !is_polite_command_question(trimmed) {
        return ReminderParseResult::None;
    }

    let segments = split_top_level_sentences(trimmed);
    if segments.len() <= 1 {
        if segments.first().is_some_and(|s| s.2) {
            return ReminderParseResult::None;
        }
        return parse_single_segment(trimmed, now_local);
    }

    // Check segment 0, or segment 1 after one short unquoted non-question/non-colon preamble.
    let mut matched_idx: Option<usize> = None;
    for idx in 0..segments.len().min(2) {
        let (s, e, quoted) = segments[idx];
        if quoted {
            break;
        }
        let seg_text = trimmed[s..e].trim();
        if idx == 1 {
            let (ps, pe, prev_quoted) = segments[0];
            let prev_text = trimmed[ps..pe].trim();
            if prev_quoted
                || prev_text.chars().count() > 60
                || prev_text.ends_with('?')
                || prev_text.ends_with(':')
            {
                break;
            }
        }
        if strip_proactive_prefix(seg_text).is_some() {
            matched_idx = Some(idx);
            break;
        }
    }

    let Some(m_idx) = matched_idx else {
        return ReminderParseResult::None;
    };
    let (ms, me, _) = segments[m_idx];
    let matched_slice = trimmed[ms..me].trim();
    let parsed = parse_single_segment(matched_slice, now_local);
    if matches!(parsed, ReminderParseResult::None) {
        return ReminderParseResult::None;
    }

    let rest_parts: Vec<&str> = segments
        .iter()
        .enumerate()
        .filter_map(|(i, &(s, e, _))| {
            if i == m_idx {
                None
            } else {
                let part = trimmed[s..e].trim();
                (!part.is_empty()).then_some(part)
            }
        })
        .collect();
    let remaining_draft = if rest_parts.is_empty() {
        None
    } else {
        Some(rest_parts.join(" "))
    };
    let matched_text = Some(matched_slice.to_string());

    match parsed {
        ReminderParseResult::Resolved {
            item_kind,
            title,
            candidate,
            ..
        } => ReminderParseResult::Resolved {
            item_kind,
            title,
            candidate,
            remaining_draft,
            matched_text,
        },
        ReminderParseResult::Ambiguous {
            item_kind,
            title,
            question,
            options,
            ..
        } => ReminderParseResult::Ambiguous {
            item_kind,
            title,
            question,
            options,
            remaining_draft,
            matched_text,
        },
        ReminderParseResult::None => ReminderParseResult::None,
    }
}

fn parse_single_segment(raw: &str, now_local: DateTime<Local>) -> ReminderParseResult {
    let Some((item_kind, body)) = strip_proactive_prefix(raw) else {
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
                        item_kind,
                        title,
                        candidate: build_candidate_from_utc(due_utc),
                        remaining_draft: None,
                        matched_text: None,
                    };
                }
            }
        }
    }

    // 2. Date token: "today", "tomorrow", "[next] <weekday>", "on/for <date>", or ISO "YYYY-MM-DD"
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
            if i > 0 && (tokens[i - 1].eq_ignore_ascii_case("for") || tokens[i - 1].eq_ignore_ascii_case("on")) {
                consumed[i - 1] = true;
            }
            break;
        }
        if low == "tomorrow" {
            parsed_date = Some(today + Duration::days(1));
            date_label = "tomorrow".into();
            consumed[i] = true;
            if i > 0 && (tokens[i - 1].eq_ignore_ascii_case("for") || tokens[i - 1].eq_ignore_ascii_case("on")) {
                consumed[i - 1] = true;
            }
            break;
        }
        if low == "next" && i + 1 < tokens.len() {
            if let Some(wd) = parse_weekday_token(tokens[i + 1]) {
                parsed_date = Some(next_date_for_weekday(today, wd, true));
                explicit_weekday = true;
                date_label = tokens[i + 1].trim_end_matches([',', '.', ';']).to_string();
                consumed[i] = true;
                consumed[i + 1] = true;
                if i > 0 && (tokens[i - 1].eq_ignore_ascii_case("for") || tokens[i - 1].eq_ignore_ascii_case("on")) {
                    consumed[i - 1] = true;
                }
                break;
            }
        }
        if (low == "on" || low == "for") && i + 1 < tokens.len() {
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
            if i > 0 && (tokens[i - 1].eq_ignore_ascii_case("for") || tokens[i - 1].eq_ignore_ascii_case("on")) {
                consumed[i - 1] = true;
            }
            break;
        }
        if let Ok(d) = NaiveDate::parse_from_str(tokens[i].trim_end_matches([',', '.', ';']), "%Y-%m-%d") {
            parsed_date = Some(d);
            date_label = d.format("%a, %b %-d, %Y").to_string();
            consumed[i] = true;
            if i > 0 && (tokens[i - 1].eq_ignore_ascii_case("for") || tokens[i - 1].eq_ignore_ascii_case("on")) {
                consumed[i - 1] = true;
            }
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
                    item_kind,
                    title,
                    question: format!(
                        "Did you mean {:02}:{:02} AM or {:02}:{:02} PM on {display_date} ({tz})?",
                        pt.hour, pt.minute, pt.hour, pt.minute
                    ),
                    options,
                    remaining_draft: None,
                    matched_text: None,
                };
            }
            let Some(time) = NaiveTime::from_hms_opt(pt.hour, pt.minute, 0) else {
                return ReminderParseResult::None;
            };
            if explicit_weekday && date == today && time <= now_local.time() {
                date += Duration::days(7);
            }
            match build_candidate_from_local(date, time, now_local) {
                Some(candidate) => ReminderParseResult::Resolved {
                    item_kind,
                    title,
                    candidate,
                    remaining_draft: None,
                    matched_text: None,
                },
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
                    item_kind,
                    question: format!(
                        "Which time did you mean for \"{title}\" ({tz})?"
                    ),
                    title,
                    options,
                    remaining_draft: None,
                    matched_text: None,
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
                    Some(candidate) => ReminderParseResult::Resolved {
                        item_kind,
                        title,
                        candidate,
                        remaining_draft: None,
                        matched_text: None,
                    },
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
            let prompt = if item_kind == ReminderKind::FollowUp {
                format!("What time on {display_date} ({tz}) should I schedule this follow-up?")
            } else {
                format!("What time on {display_date} ({tz}) should I remind you?")
            };
            ReminderParseResult::Ambiguous {
                item_kind,
                title,
                question: prompt,
                options,
                remaining_draft: None,
                matched_text: None,
            }
        }
        (None, None) => {
            let mut options = vec![build_candidate_from_utc((now_local + Duration::hours(1)).with_timezone(&Utc))];
            if let Some(t) = NaiveTime::from_hms_opt(9, 0, 0) {
                if let Some(c) = build_candidate_from_local(today + Duration::days(1), t, now_local) {
                    options.push(c);
                }
            }
            let prompt = if item_kind == ReminderKind::FollowUp {
                format!("When should I follow up about \"{title}\"? Pick a time or edit it ({tz}).")
            } else {
                format!("When should I remind you about \"{title}\"? Pick a time or edit it ({tz}).")
            };
            ReminderParseResult::Ambiguous {
                item_kind,
                question: prompt,
                title,
                options,
                remaining_draft: None,
                matched_text: None,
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
            let heading = if r.kind == ReminderKind::FollowUp {
                "Follow-up due"
            } else {
                "Reminder"
            };
            let msg_text = format!(
                "{heading}: {}\nScheduled for {} at {} ({})",
                r.title,
                due_local.format("%a, %b %-d, %Y"),
                due_local.format("%H:%M"),
                r.timezone_label
            );
            let mut msg = ChatMessage::new(
                ChatRole::Assistant,
                msg_text,
                Some(r.kind.provider_tag().into()),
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
        let heading = if r.kind == ReminderKind::FollowUp {
            "Follow-up due"
        } else {
            "Reminder"
        };
        let text = format!("{heading} ({bot_name}): {}", r.title);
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

/// Persists a reminder or explicit follow-up FIRST, and appends a truthful confirmation
/// to `history.jsonl` ONLY after `reminders.json` succeeds. Deduplicates active matches.
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_reminder_for_bot(
    store: &BotStore,
    bot_id: &str,
    kind: ReminderKind,
    title: &str,
    due_utc: DateTime<Utc>,
    source_text: Option<&str>,
    source_message_id: Option<String>,
    now: DateTime<Utc>,
) -> Result<Reminder, CoreError> {
    let clean_title = sanitize_title(title);
    if clean_title.is_empty() {
        return Err(CoreError::Validation(format!(
            "{} text cannot be empty.",
            kind.label()
        )));
    }
    let dir = bot_dir(store, bot_id)?;
    let tz_label = format_tz_offset(&due_utc.with_timezone(&Local));
    with_file_lock(&dir.join(".wiskbot.lock"), || {
        let cfg = store.get_bot(bot_id)?.config.ok_or_else(|| {
            CoreError::Validation("Reminders require a valid local bot.".into())
        })?;
        if cfg.execution_target != ExecutionTarget::Local {
            return Err(CoreError::Validation(
                "Reminders currently run on local desktop bots.".into(),
            ));
        }
        let mut data = load_store(&dir)?;

        // Prevent duplicate active reminders/follow-ups for the same (kind, title, due_at).
        let norm_title = clean_title.to_ascii_lowercase();
        if let Some(existing) = data.reminders.iter().find(|r| {
            matches!(r.status, ReminderStatus::Scheduled | ReminderStatus::Snoozed)
                && r.kind == kind
                && r.due_at == due_utc
                && r.title.to_ascii_lowercase() == norm_title
        }) {
            return Ok(existing.clone());
        }

        let user_msg_opt = match (source_message_id.as_deref(), source_text.map(str::trim).filter(|s| !s.is_empty())) {
            (None, Some(src)) => Some(ChatMessage::new(
                ChatRole::User,
                src.to_string(),
                None,
                None,
            )),
            _ => None,
        };
        let resolved_source_id = source_message_id
            .filter(|s| !s.trim().is_empty())
            .or_else(|| user_msg_opt.as_ref().map(|m| m.id.clone()));

        let seq = REMINDER_SEQ.fetch_add(1, Ordering::Relaxed);
        let reminder = Reminder {
            id: format!("rem_{}_{}_{}", now.timestamp_millis(), std::process::id(), seq),
            bot_id: bot_id.to_string(),
            kind,
            title: clean_title.clone(),
            due_at: due_utc,
            timezone_label: tz_label.clone(),
            status: ReminderStatus::Scheduled,
            created_at: now,
            delivered_at: None,
            snoozed_until: None,
            source_message_id: resolved_source_id,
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

        // Persist FIRST — if this fails, never append a false chat confirmation.
        save_store(&dir, &data)?;

        if let Some(ref user_msg) = user_msg_opt {
            let _ = store.append_message(bot_id, user_msg);
        }
        let due_local = due_utc.with_timezone(&Local);
        let confirm_text = format!(
            "{} saved: {}\nDue {} at {} ({}). Manage, snooze, or mark done in the Proactive Inbox.",
            kind.label(),
            clean_title,
            due_local.format("%a, %b %-d, %Y"),
            due_local.format("%H:%M"),
            tz_label
        );
        let mut confirm_msg = ChatMessage::new(
            ChatRole::Assistant,
            confirm_text,
            Some(kind.provider_tag().into()),
            Some("local-scheduler".into()),
        );
        confirm_msg.id = format!("rem_confirm:{}", reminder.id);
        let _ = store.append_message(bot_id, &confirm_msg);

        Ok(reminder)
    })
}

#[tauri::command]
pub async fn create_reminder(
    bot: String,
    title: String,
    due_at: String,
    kind: Option<ReminderKind>,
    source_text: Option<String>,
    source_message_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Reminder, ErrorPayload> {
    let due_utc = parse_rfc3339_utc(&due_at)?;
    let bot_id = bot.clone();
    let item_kind = kind.unwrap_or(ReminderKind::Reminder);
    let created = with_store(state.store.clone(), move |store| {
        create_reminder_for_bot(
            store,
            &bot,
            item_kind,
            &title,
            due_utc,
            source_text.as_deref(),
            source_message_id,
            Utc::now(),
        )
    })
    .await?;
    let _ = app.emit("bot-history-updated", &bot_id);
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
            ReminderParseResult::Ambiguous { title, question, options, .. } => {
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
            ReminderParseResult::Resolved { title, candidate, .. } => {
                assert_eq!(title, "test the installer");
                assert_eq!(candidate.local_time, "10:00");
            }
            other => panic!("expected resolved 10am, got {other:?}"),
        }
        match parse_reminder_text("Remind me tomorrow at 14:30 to send release notes", base) {
            ReminderParseResult::Resolved { title, candidate, .. } => {
                assert_eq!(title, "send release notes");
                assert_eq!(candidate.local_time, "14:30");
            }
            other => panic!("expected resolved 14:30, got {other:?}"),
        }
        match parse_reminder_text("Remind me in 30 minutes to check CI", base) {
            ReminderParseResult::Resolved { title, candidate, .. } => {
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
                kind: ReminderKind::Reminder,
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
            kind: ReminderKind::Reminder,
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

    #[test]
    fn followup_parser_matches_explicit_requests_flags_ambiguous_and_ignores_ordinary_chat() {
        let base = Local.with_ymd_and_hms(2027, 1, 4, 8, 30, 0).unwrap();

        match parse_reminder_text("Track a follow-up for tomorrow to verify installers", base) {
            ReminderParseResult::Ambiguous { item_kind, title, options, question, .. } => {
                assert_eq!(item_kind, ReminderKind::FollowUp);
                assert_eq!(title, "verify installers");
                assert_eq!(options.len(), 2);
                assert_eq!(options[0].local_time, "09:00");
                assert_eq!(options[1].local_time, "14:00");
                assert!(question.to_ascii_lowercase().contains("follow-up"));
            }
            other => panic!("expected ambiguous follow-up, got {other:?}"),
        }

        match parse_reminder_text("Track a follow-up for tomorrow at 10am to verify installers", base) {
            ReminderParseResult::Resolved { item_kind, title, candidate, .. } => {
                assert_eq!(item_kind, ReminderKind::FollowUp);
                assert_eq!(title, "verify installers");
                assert_eq!(candidate.local_time, "10:00");
            }
            other => panic!("expected resolved follow-up, got {other:?}"),
        }

        match parse_reminder_text("Track a follow-up on the invoice", base) {
            ReminderParseResult::Ambiguous { item_kind, title, options, .. } => {
                assert_eq!(item_kind, ReminderKind::FollowUp);
                assert_eq!(title, "on the invoice");
                assert!(!options.is_empty());
            }
            other => panic!("expected ambiguous untimed follow-up, got {other:?}"),
        }

        for ordinary in [
            "What is a follow-up?",
            "Thanks for the follow-up!",
            "We had a follow-up call yesterday",
            "Can you explain how reminders work?",
        ] {
            assert_eq!(
                parse_reminder_text(ordinary, base),
                ReminderParseResult::None,
                "ordinary chat must not trigger parser: {ordinary}"
            );
        }
    }

    #[test]
    fn followup_persists_confirms_truthfully_surfaces_in_inbox_survives_restart_and_dedups() {
        let (root, store) = test_store();
        let now = Utc::now();
        let due_at = now + Duration::hours(24);

        let created = create_reminder_for_bot(
            &store,
            "rembot",
            ReminderKind::FollowUp,
            "Verify installers",
            due_at,
            Some("Track a follow-up for tomorrow at 10am to verify installers"),
            None,
            now,
        )
        .unwrap();
        assert_eq!(created.kind, ReminderKind::FollowUp);
        assert!(created.source_message_id.is_some());

        // Immediately visible in Inbox query.
        let inbox = list_active_for_inbox(&store, "rembot").unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].id, created.id);
        assert_eq!(inbox[0].kind, ReminderKind::FollowUp);

        // Chat has originating user prompt + truthful saved confirmation.
        let msgs = store.load_messages("rembot").unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].id, created.source_message_id.clone().unwrap());
        assert!(msgs[1].content.starts_with("Follow-up saved: Verify installers"));

        // Duplicate submission returns existing record without adding another Inbox/chat entry.
        let dup = create_reminder_for_bot(
            &store,
            "rembot",
            ReminderKind::FollowUp,
            "verify installers",
            due_at,
            Some("Track a follow-up for tomorrow at 10am to verify installers"),
            None,
            now + Duration::seconds(10),
        )
        .unwrap();
        assert_eq!(dup.id, created.id);
        assert_eq!(list_active_for_inbox(&store, "rembot").unwrap().len(), 1);
        assert_eq!(store.load_messages("rembot").unwrap().len(), 2);

        // Survives restart with fresh BotStore handle.
        let restarted = BotStore::new(root.clone());
        let after_restart = list_active_for_inbox(&restarted, "rembot").unwrap();
        assert_eq!(after_restart.len(), 1);
        assert_eq!(after_restart[0].id, created.id);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn followup_save_failure_never_writes_false_confirmation_or_inbox_item() {
        let (root, store) = test_store();
        let dir = bot_dir(&store, "rembot").unwrap();

        // Corrupt reminders.json so persistence fails closed.
        std::fs::write(dir.join(REMINDERS_FILE), "{ not valid json").unwrap();

        let err = create_reminder_for_bot(
            &store,
            "rembot",
            ReminderKind::FollowUp,
            "Verify installers",
            Utc::now() + Duration::hours(24),
            Some("Track a follow-up for tomorrow at 10am to verify installers"),
            None,
            Utc::now(),
        );
        assert!(err.is_err(), "corrupt store must fail closed");

        // ZERO chat messages written (no false confirmation!) and corrupt file preserved.
        assert!(store.load_messages("rembot").unwrap().is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.join(REMINDERS_FILE)).unwrap(),
            "{ not valid json"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compound_followup_after_preamble_extracts_subject_preserves_remaining_draft_and_saves_to_inbox() {
        let base = Local.with_ymd_and_hms(2027, 1, 4, 8, 30, 0).unwrap();
        let prompt = "Proactivity QA. Track this open follow-up: check whether the demo is complete tomorrow. Then propose a helpful local action.";

        let (item_kind, title, options, remaining_draft, matched_text) =
            match parse_reminder_text(prompt, base) {
                ReminderParseResult::Ambiguous {
                    item_kind,
                    title,
                    options,
                    remaining_draft,
                    matched_text,
                    ..
                } => (item_kind, title, options, remaining_draft, matched_text),
                other => panic!("expected ambiguous compound follow-up, got {other:?}"),
            };

        assert_eq!(item_kind, ReminderKind::FollowUp);
        assert_eq!(title, "check whether the demo is complete");
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].local_time, "09:00");
        assert_eq!(options[1].local_time, "14:00");
        assert_eq!(
            remaining_draft.as_deref(),
            Some("Proactivity QA. Then propose a helpful local action.")
        );
        assert_eq!(
            matched_text.as_deref(),
            Some("Track this open follow-up: check whether the demo is complete tomorrow.")
        );

        // Save selected option using matched_text only (never running the other action).
        let (root, store) = test_store();
        let created = create_reminder_for_bot(
            &store,
            "rembot",
            item_kind,
            &title,
            options[0].due_at,
            matched_text.as_deref(),
            None,
            base.with_timezone(&Utc),
        )
        .unwrap();
        assert_eq!(created.kind, ReminderKind::FollowUp);
        assert_eq!(created.title, "check whether the demo is complete");

        let inbox = list_active_for_inbox(&store, "rembot").unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].title, "check whether the demo is complete");

        let msgs = store.load_messages("rembot").unwrap();
        assert_eq!(msgs.len(), 2);
        assert!(msgs[1].content.starts_with("Follow-up saved: check whether the demo is complete"));
        assert!(!msgs.iter().any(|m| m.content.contains("Then propose a helpful local action.")));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compound_followup_with_explicit_time_resolves_and_preserves_draft() {
        let base = Local.with_ymd_and_hms(2027, 1, 4, 8, 30, 0).unwrap();
        let prompt = "Release prep. Track this open follow-up: verify Windows installer tomorrow at 10am. Then draft release notes.";

        match parse_reminder_text(prompt, base) {
            ReminderParseResult::Resolved {
                item_kind,
                title,
                candidate,
                remaining_draft,
                matched_text,
            } => {
                assert_eq!(item_kind, ReminderKind::FollowUp);
                assert_eq!(title, "verify Windows installer");
                assert_eq!(candidate.local_time, "10:00");
                assert_eq!(
                    remaining_draft.as_deref(),
                    Some("Release prep. Then draft release notes.")
                );
                assert_eq!(
                    matched_text.as_deref(),
                    Some("Track this open follow-up: verify Windows installer tomorrow at 10am.")
                );
            }
            other => panic!("expected resolved compound follow-up, got {other:?}"),
        }
    }

    #[test]
    fn quoted_followup_examples_and_ordinary_mentions_stay_on_normal_chat() {
        let base = Local.with_ymd_and_hms(2027, 1, 4, 8, 30, 0).unwrap();
        for msg in [
            "Please review this example: \"Track this open follow-up: check whether the demo is complete tomorrow.\"",
            "What does \"Track a follow-up for tomorrow\" do?",
            "Use `Track this open follow-up: check demo tomorrow.` as a test.",
            "Remember our team rule. \"Track this open follow-up: check demo tomorrow.\" is just an example.",
            "Thanks for checking in yesterday. We already closed that follow-up.",
        ] {
            assert_eq!(
                parse_reminder_text(msg, base),
                ReminderParseResult::None,
                "quoted/ordinary message must stay on normal chat: {msg}"
            );
        }
    }
}
