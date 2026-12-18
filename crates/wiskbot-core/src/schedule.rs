use chrono::{DateTime, Datelike, Duration, Timelike, Utc};

use crate::error::CoreError;
use crate::models::RoutineConfig;

const MAX_INTERVAL_MINUTES: u64 = 60 * 24 * 365; // 1 year
const MAX_CATCHUP_SCAN_MINUTES: i64 = 60 * 24 * 7; // 7 days catch-up window
const MAX_NEXT_RUN_YEARS: i64 = 8; // Covers leap-year cycles (e.g. Feb 29)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSpec {
    pub minutes: Vec<bool>,  // 0..=59
    pub hours: Vec<bool>,    // 0..=23
    pub days: Vec<bool>,     // 1..=31 (index 0 unused)
    pub months: Vec<bool>,   // 1..=12 (index 0 unused)
    pub weekdays: Vec<bool>, // 0..=6 (0 = Sunday)
    pub dom_wildcard: bool,
    pub dow_wildcard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedSchedule {
    IntervalMinutes(u64),
    Cron(CronSpec),
}

impl CronSpec {
    pub fn matches_day(&self, dt: DateTime<Utc>) -> bool {
        let dom = dt.day() as usize;
        let dow = dt.weekday().num_days_from_sunday() as usize;
        let dom_match = self.days.get(dom).copied().unwrap_or(false);
        let dow_match = self.weekdays.get(dow).copied().unwrap_or(false);

        match (self.dom_wildcard, self.dow_wildcard) {
            (true, true) => true,
            (true, false) => dow_match,
            (false, true) => dom_match,
            // Standard Vixie cron: if both DOM and DOW are restricted, either matching triggers.
            (false, false) => dom_match || dow_match,
        }
    }

    pub fn matches(&self, dt: DateTime<Utc>) -> bool {
        let min = dt.minute() as usize;
        let hour = dt.hour() as usize;
        let month = dt.month() as usize;

        if !self.months.get(month).copied().unwrap_or(false)
            || !self.hours.get(hour).copied().unwrap_or(false)
            || !self.minutes.get(min).copied().unwrap_or(false)
        {
            return false;
        }

        self.matches_day(dt)
    }
}

/// Parses either a friendly interval (`@every 15m`, `@every 2h`, `@hourly`, `@daily`, `@weekly`)
/// or a standard 5-field UTC cron expression (`min hour dom month dow`).
pub fn parse_schedule_expr(expr: &str) -> Result<ParsedSchedule, CoreError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Schedule expression cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > 120 || trimmed.chars().any(|c| c.is_control()) {
        return Err(CoreError::Validation(
            "Schedule expression is too long or contains control characters".to_string(),
        ));
    }

    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "@hourly" => return Ok(ParsedSchedule::IntervalMinutes(60)),
        "@daily" | "@midnight" => return parse_five_field_cron("0 0 * * *"),
        "@weekly" => return parse_five_field_cron("0 0 * * 0"),
        _ => {}
    }

    if let Some(rest) = lower.strip_prefix("@every") {
        if !rest.starts_with(char::is_whitespace) {
            return Err(CoreError::Validation(
                "Interval schedule must have a space after '@every' (e.g. '@every 15m')".to_string(),
            ));
        }
        let spec = rest.trim();
        let mins = parse_interval_spec(spec)?;
        return Ok(ParsedSchedule::IntervalMinutes(mins));
    }

    parse_five_field_cron(trimmed)
}

fn parse_interval_spec(spec: &str) -> Result<u64, CoreError> {
    if spec.is_empty() {
        return Err(CoreError::Validation(
            "Interval schedule must specify a duration (e.g. '@every 15m' or '@every 2h')"
                .to_string(),
        ));
    }

    let (num_str, multiplier) = if let Some(n) = spec.strip_suffix('m') {
        (n.trim(), 1u64)
    } else if let Some(n) = spec.strip_suffix('h') {
        (n.trim(), 60u64)
    } else if let Some(n) = spec.strip_suffix('d') {
        (n.trim(), 60u64 * 24)
    } else {
        return Err(CoreError::Validation(format!(
            "Unsupported interval '{spec}'. Use minutes ('m'), hours ('h'), or days ('d'), e.g. '@every 30m'"
        )));
    };

    let amount: u64 = num_str.parse().map_err(|_| {
        CoreError::Validation(format!(
            "Invalid interval number in '@every {spec}' — expected a positive integer"
        ))
    })?;

    if amount == 0 {
        return Err(CoreError::Validation(
            "Interval schedule must be at least 1 minute".to_string(),
        ));
    }

    let minutes = amount.checked_mul(multiplier).ok_or_else(|| {
        CoreError::Validation("Interval schedule duration is too large".to_string())
    })?;

    if minutes > MAX_INTERVAL_MINUTES {
        return Err(CoreError::Validation(
            "Interval schedule cannot exceed 365 days".to_string(),
        ));
    }

    Ok(minutes)
}

fn parse_five_field_cron(expr: &str) -> Result<ParsedSchedule, CoreError> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 {
        return Err(CoreError::Validation(format!(
            "Invalid schedule '{expr}'. Use '@every 15m', '@hourly', '@daily', or a 5-field cron (min hour dom month dow)"
        )));
    }

    let minutes = parse_cron_field(parts[0], 0, 59, false, "minute")?;
    let hours = parse_cron_field(parts[1], 0, 23, false, "hour")?;
    let days = parse_cron_field(parts[2], 1, 31, false, "day-of-month")?;
    let months = parse_cron_field(parts[3], 1, 12, false, "month")?;
    let weekdays = parse_cron_field(parts[4], 0, 6, true, "day-of-week")?;

    Ok(ParsedSchedule::Cron(CronSpec {
        minutes,
        hours,
        days,
        months,
        weekdays,
        dom_wildcard: parts[2] == "*",
        dow_wildcard: parts[4] == "*",
    }))
}

fn parse_cron_field(
    field: &str,
    min: usize,
    max: usize,
    allow_seven_as_sunday: bool,
    label: &str,
) -> Result<Vec<bool>, CoreError> {
    let mut allowed = vec![false; max + 1];

    for segment in field.split(',') {
        let seg = segment.trim();
        if seg.is_empty() {
            return Err(CoreError::Validation(format!(
                "Empty segment in cron {label} field '{field}'"
            )));
        }

        let (range_part, step) = match seg.split_once('/') {
            Some((left, step_str)) => {
                let s: usize = step_str.parse().map_err(|_| {
                    CoreError::Validation(format!(
                        "Invalid step '{step_str}' in cron {label} field"
                    ))
                })?;
                if s == 0 || s > max + 1 {
                    return Err(CoreError::Validation(format!(
                        "Step '{s}' out of range in cron {label} field"
                    )));
                }
                (left, s)
            }
            None => (seg, 1usize),
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a_str, b_str)) = range_part.split_once('-') {
            // Keep raw `7` until after the range check so `5-7`, `1-7`, and `0-7` work cleanly.
            let a = parse_cron_number(a_str, min, max, allow_seven_as_sunday, label)?;
            let b = parse_cron_number(b_str, min, max, allow_seven_as_sunday, label)?;
            if a > b {
                return Err(CoreError::Validation(format!(
                    "Range '{range_part}' is inverted in cron {label} field"
                )));
            }
            (a, b)
        } else {
            let val = parse_cron_number(range_part, min, max, allow_seven_as_sunday, label)?;
            if seg.contains('/') {
                let effective_max = if allow_seven_as_sunday && val == 7 {
                    7
                } else {
                    max
                };
                (val, effective_max)
            } else {
                (val, val)
            }
        };

        let mut cur = start;
        while cur <= end {
            let idx = if allow_seven_as_sunday && cur == 7 {
                0
            } else {
                cur
            };
            if idx <= max {
                allowed[idx] = true;
            }
            cur = cur.saturating_add(step);
        }
    }

    if !allowed.iter().any(|&v| v) {
        return Err(CoreError::Validation(format!(
            "Cron {label} field '{field}' matches no values"
        )));
    }

    Ok(allowed)
}

fn parse_cron_number(
    raw: &str,
    min: usize,
    max: usize,
    allow_seven_as_sunday: bool,
    label: &str,
) -> Result<usize, CoreError> {
    let val: usize = raw.parse().map_err(|_| {
        CoreError::Validation(format!("Invalid number '{raw}' in cron {label} field"))
    })?;
    let effective_max = if allow_seven_as_sunday { 7 } else { max };
    if val < min || val > effective_max {
        return Err(CoreError::Validation(format!(
            "Value {val} out of range ({min}..={effective_max}) in cron {label} field"
        )));
    }
    Ok(val)
}

/// Validates a `RoutineConfig` before saving or executing.
pub fn validate_routine(routine: &RoutineConfig) -> Result<(), CoreError> {
    let id = routine.id.as_str();
    if id.is_empty()
        || id.len() > 64
        || id.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::Validation(
            "Routine ID must be 1..=64 non-whitespace characters".to_string(),
        ));
    }
    let name = routine.name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(|c| c.is_control()) {
        return Err(CoreError::Validation(
            "Routine name must be 1..=120 single-line characters".to_string(),
        ));
    }
    let prompt = routine.prompt.trim();
    if prompt.is_empty() || prompt.len() > 16 * 1024 || prompt.contains('\0') {
        return Err(CoreError::Validation(
            "Routine prompt must be non-empty and at most 16 KiB".to_string(),
        ));
    }
    parse_schedule_expr(&routine.cron)?;
    Ok(())
}

fn truncate_to_minute(dt: DateTime<Utc>) -> DateTime<Utc> {
    dt.with_second(0)
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(dt)
}

fn parse_rfc3339_utc(raw: Option<&str>) -> Option<DateTime<Utc>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

/// Evaluates whether an enabled routine should run as of `now` (UTC).
pub fn is_routine_due(
    routine: &RoutineConfig,
    now: DateTime<Utc>,
    catch_up_missed: bool,
) -> Result<bool, CoreError> {
    if !routine.enabled {
        return Ok(false);
    }

    let parsed = parse_schedule_expr(&routine.cron)?;
    let last_run = parse_rfc3339_utc(routine.last_run_at.as_deref());
    let now_min = truncate_to_minute(now);

    match parsed {
        ParsedSchedule::IntervalMinutes(mins) => match last_run {
            None => Ok(true),
            Some(prev) => Ok(now.signed_duration_since(prev) >= Duration::minutes(mins as i64)),
        },
        ParsedSchedule::Cron(spec) => match last_run {
            None => Ok(spec.matches(now_min)),
            Some(prev) => {
                let prev_min = truncate_to_minute(prev);
                if prev_min >= now_min {
                    return Ok(false);
                }
                if !catch_up_missed {
                    return Ok(spec.matches(now_min));
                }

                // Startup/wake catch-up: check whether any scheduled minute occurred in (prev_min, now_min],
                // bounded to the last 7 days so scan cost is strictly bounded.
                let earliest = (prev_min + Duration::minutes(1))
                    .max(now_min - Duration::minutes(MAX_CATCHUP_SCAN_MINUTES));
                let mut cursor = now_min;
                while cursor >= earliest {
                    if spec.matches(cursor) {
                        return Ok(true);
                    }
                    cursor -= Duration::minutes(1);
                }
                Ok(false)
            }
        },
    }
}

fn advance_to_next_month(dt: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let (next_year, next_month) = if dt.month() == 12 {
        (dt.year() + 1, 1)
    } else {
        (dt.year(), dt.month() + 1)
    };
    chrono::NaiveDate::from_ymd_opt(next_year, next_month, 1)?
        .and_hms_opt(0, 0, 0)
        .map(|naive| DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc))
}

fn advance_to_next_day(dt: DateTime<Utc>) -> DateTime<Utc> {
    let next = dt + Duration::days(1);
    next.with_hour(0)
        .and_then(|d| d.with_minute(0))
        .and_then(|d| d.with_second(0))
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(next)
}

fn advance_to_next_hour(dt: DateTime<Utc>) -> DateTime<Utc> {
    let next = dt + Duration::hours(1);
    next.with_minute(0)
        .and_then(|d| d.with_second(0))
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(next)
}

/// Computes the next scheduled UTC timestamp after `after` for UI display and `/status`.
/// Skips non-matching months, days, and hours in O(1) jumps and spans up to 8 years for leap years.
pub fn next_run_after(
    expr: &str,
    after: DateTime<Utc>,
    last_run_at: Option<&str>,
) -> Result<Option<DateTime<Utc>>, CoreError> {
    let parsed = parse_schedule_expr(expr)?;
    match parsed {
        ParsedSchedule::IntervalMinutes(mins) => {
            if let Some(prev) = parse_rfc3339_utc(last_run_at) {
                let target = prev + Duration::minutes(mins as i64);
                Ok(Some(target.max(after)))
            } else {
                Ok(Some(after))
            }
        }
        ParsedSchedule::Cron(spec) => {
            let mut cursor = truncate_to_minute(after) + Duration::minutes(1);
            let limit = cursor + Duration::days(366 * MAX_NEXT_RUN_YEARS);

            while cursor <= limit {
                if !spec
                    .months
                    .get(cursor.month() as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    let Some(next_m) = advance_to_next_month(cursor) else {
                        break;
                    };
                    cursor = next_m;
                    continue;
                }
                if !spec.matches_day(cursor) {
                    cursor = advance_to_next_day(cursor);
                    continue;
                }
                if !spec
                    .hours
                    .get(cursor.hour() as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    cursor = advance_to_next_hour(cursor);
                    continue;
                }
                if !spec
                    .minutes
                    .get(cursor.minute() as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    cursor += Duration::minutes(1);
                    continue;
                }
                return Ok(Some(cursor));
            }
            Ok(None)
        }
    }
}

/// Produces a concise human-readable description for a schedule expression.
pub fn describe_schedule(expr: &str) -> String {
    let trimmed = expr.trim();
    match parse_schedule_expr(trimmed) {
        Ok(ParsedSchedule::IntervalMinutes(mins)) => {
            if mins % (60 * 24) == 0 {
                let days = mins / (60 * 24);
                if days == 1 {
                    "Every day".to_string()
                } else {
                    format!("Every {days} days")
                }
            } else if mins % 60 == 0 {
                let hrs = mins / 60;
                if hrs == 1 {
                    "Every hour".to_string()
                } else {
                    format!("Every {hrs} hours")
                }
            } else if mins == 1 {
                "Every minute".to_string()
            } else {
                format!("Every {mins} minutes")
            }
        }
        Ok(ParsedSchedule::Cron(_)) => {
            let lower = trimmed.to_ascii_lowercase();
            match lower.as_str() {
                "@daily" | "@midnight" => "Daily at 00:00 UTC".to_string(),
                "@weekly" => "Weekly on Sunday 00:00 UTC".to_string(),
                _ => format!("Cron (UTC): {trimmed}"),
            }
        }
        Err(_) => trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample_routine(cron: &str, last_run_at: Option<&str>) -> RoutineConfig {
        RoutineConfig {
            id: "r1".to_string(),
            name: "Daily Digest".to_string(),
            prompt: "Summarize workspace status".to_string(),
            cron: cron.to_string(),
            enabled: true,
            last_run_at: last_run_at.map(str::to_string),
        }
    }

    #[test]
    fn parses_interval_shorthands_and_rejects_invalid_expressions() {
        assert_eq!(
            parse_schedule_expr("@every 15m").expect("15m"),
            ParsedSchedule::IntervalMinutes(15)
        );
        assert_eq!(
            parse_schedule_expr("@every 2h").expect("2h"),
            ParsedSchedule::IntervalMinutes(120)
        );
        assert_eq!(
            parse_schedule_expr("@hourly").expect("hourly"),
            ParsedSchedule::IntervalMinutes(60)
        );
        assert!(matches!(
            parse_schedule_expr("@daily").expect("daily"),
            ParsedSchedule::Cron(_)
        ));
        assert!(matches!(
            parse_schedule_expr("*/10 9-17 * * 1-5").expect("cron"),
            ParsedSchedule::Cron(_)
        ));

        for bad in [
            "",
            "@every15m",
            "@every 0m",
            "@every 5s",
            "60 * * * *",
            "* * *",
            "0 25 * * *",
            "0 9 * * 5-3",
        ] {
            assert!(
                parse_schedule_expr(bad).is_err(),
                "expected error for schedule {bad:?}"
            );
        }
    }

    #[test]
    fn parses_dow_seven_ranges_and_vixie_dom_dow_or_semantics() {
        // 5-7 = Fri(5), Sat(6), Sun(0)
        let ParsedSchedule::Cron(fri_sun) = parse_schedule_expr("0 9 * * 5-7").expect("5-7")
        else {
            panic!("expected cron");
        };
        assert!(fri_sun.weekdays[5] && fri_sun.weekdays[6] && fri_sun.weekdays[0]);
        assert!(!fri_sun.weekdays[1] && !fri_sun.weekdays[4]);

        // 0-7 = all 7 days of week
        let ParsedSchedule::Cron(all_week) = parse_schedule_expr("0 9 * * 0-7").expect("0-7")
        else {
            panic!("expected cron");
        };
        assert!(all_week.weekdays.iter().all(|&v| v));

        // 1-7 = Mon..Sun (all 7 days)
        let ParsedSchedule::Cron(mon_sun) = parse_schedule_expr("0 9 * * 1-7").expect("1-7")
        else {
            panic!("expected cron");
        };
        assert!(mon_sun.weekdays.iter().all(|&v| v));

        // Vixie DOM + DOW OR semantics: 15th of month OR Mondays
        let ParsedSchedule::Cron(both) = parse_schedule_expr("0 9 15 * 1").expect("both") else {
            panic!("expected cron");
        };
        // 2026-12-14 is Monday (matches DOW), 2026-12-15 is Tuesday (matches DOM), 2026-12-16 is Wed (neither)
        assert!(both.matches(Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap()));
        assert!(both.matches(Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap()));
        assert!(!both.matches(Utc.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap()));
    }

    #[test]
    fn evaluates_interval_and_cron_due_with_catch_up_and_first_run() {
        let t0 = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let t_later = Utc.with_ymd_and_hms(2026, 12, 18, 10, 30, 0).unwrap();

        // First-run behavior: interval due immediately; cron due only on matching minute.
        assert!(is_routine_due(&sample_routine("@every 30m", None), t_later, true).unwrap());
        assert!(!is_routine_due(&sample_routine("0 9 * * *", None), t_later, true).unwrap());
        assert!(is_routine_due(&sample_routine("0 9 * * *", None), t0, true).unwrap());

        // Interval due check
        let interval_r = sample_routine("@every 30m", Some("2026-12-18T09:00:00Z"));
        assert!(!is_routine_due(&interval_r, t0 + Duration::minutes(15), true).unwrap());
        assert!(is_routine_due(&interval_r, t0 + Duration::minutes(30), true).unwrap());

        // Cron missed at 09:00 UTC, laptop wakes at 10:30 UTC:
        let cron_r = sample_routine("0 9 * * *", Some("2026-12-17T09:00:00Z"));
        assert!(is_routine_due(&cron_r, t_later, true).unwrap());
        assert!(!is_routine_due(&cron_r, t_later, false).unwrap());

        // Already ran at 09:00 today -> not due again at 09:00 or 10:30.
        let ran_today = sample_routine("0 9 * * *", Some("2026-12-18T09:00:05Z"));
        assert!(!is_routine_due(&ran_today, t0, true).unwrap());
        assert!(!is_routine_due(&ran_today, t_later, true).unwrap());
    }

    #[test]
    fn computes_next_run_for_cron_interval_leap_year_and_impossible_date() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 8, 15, 0).unwrap();
        let next = next_run_after("0 9 * * *", now, None)
            .expect("next")
            .expect("some");
        assert_eq!(next, Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap());

        let next_int = next_run_after("@every 45m", now, Some("2026-12-18T08:00:00Z"))
            .expect("next int")
            .expect("some");
        assert_eq!(
            next_int,
            Utc.with_ymd_and_hms(2026, 12, 18, 8, 45, 0).unwrap()
        );

        // Leap day (Feb 29, 2028) found cleanly from 2026.
        let leap = next_run_after("0 0 29 2 *", now, None)
            .expect("leap")
            .expect("2028-02-29");
        assert_eq!(leap, Utc.with_ymd_and_hms(2028, 2, 29, 0, 0, 0).unwrap());

        // Impossible date (Feb 31) returns Ok(None) quickly without hanging.
        let impossible = next_run_after("0 0 31 2 *", now, None).expect("impossible");
        assert!(impossible.is_none());

        // Routine ID with leading/trailing whitespace is rejected.
        let mut bad_routine = sample_routine("@every 15m", None);
        bad_routine.id = " r1 ".to_string();
        assert!(validate_routine(&bad_routine).is_err());
    }
}
