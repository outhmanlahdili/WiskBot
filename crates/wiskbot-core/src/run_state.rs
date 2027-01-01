//! Durable per-bot routine progress. The bot's configuration remains user-owned.
use crate::storage::{read_optional_string_bounded, with_file_lock, write_string_safely};
use crate::validation::{ensure_contained_bot_dir, reject_symlink_or_reparse, safe_bot_dir};
use crate::{BotConfig, BotStore, CoreError, ExecutionTarget, ProviderMessage, RoutineConfig};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    path::PathBuf,
};

const STATE: &str = "routine_state.json";
const LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Idle,
    Queued,
    Running,
    AwaitingApproval,
    Completed,
    Failed,
    Denied,
    Cancelled,
    Interrupted,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    Scheduled,
    CatchUp,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Progress {
    pub cron: String,
    pub enabled: bool,
    pub activated_at: DateTime<Utc>,
    pub last_processed_slot: Option<DateTime<Utc>>,
    pub queued_for: Option<DateTime<Utc>>,
    pub scheduled_for: Option<DateTime<Utc>>,
    pub run_id: Option<String>,
    pub status: Status,
    pub trigger: Trigger,
    pub execution_target: ExecutionTarget,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_completed_at: Option<DateTime<Utc>>,
    pub pending_approval_id: Option<String>,
    pub retry_after: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub remaining_tool_turns: usize,
    pub trigger_message_id: Option<String>,
    pub paused_message_id: Option<String>,
    pub context_tag: Option<String>,
    #[serde(default)]
    pub retries: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resume_context: Vec<ProviderMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_deliverables: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_note: Option<String>,
    /// Non-secret model route pinned before the first provider request for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_route: Option<crate::routing::PinnedModelRoute>,
}

impl Progress {
    pub(crate) fn new(cfg: &BotConfig, r: &RoutineConfig, now: DateTime<Utc>) -> Self {
        let last = r.last_run_at.as_ref().and_then(|s| s.parse().ok());
        Self {
            cron: r.cron.clone(),
            enabled: cfg.schedule.enabled && r.enabled,
            activated_at: now,
            last_processed_slot: None,
            queued_for: None,
            scheduled_for: None,
            run_id: None,
            status: Status::Idle,
            trigger: Trigger::Scheduled,
            execution_target: cfg.execution_target,
            last_attempt_at: None,
            last_completed_at: last,
            pending_approval_id: None,
            retry_after: None,
            last_error: None,
            remaining_tool_turns: 0,
            trigger_message_id: None,
            paused_message_id: None,
            context_tag: None,
            retries: 0,
            resume_context: Vec::new(),
            missing_deliverables: Vec::new(),
            verification_note: None,
            pinned_route: None,
        }
    }

    pub fn cursor(&self) -> DateTime<Utc> {
        self.last_processed_slot.unwrap_or(self.activated_at)
    }

    pub fn next(&self, now: DateTime<Utc>) -> Option<String> {
        if !self.enabled || matches!(self.status, Status::AwaitingApproval | Status::Interrupted) {
            return None;
        }
        if let Some(t) = self.retry_after {
            return Some(t.to_rfc3339());
        }
        if let Some(t) = self.queued_for {
            return Some(t.to_rfc3339());
        }
        crate::next_run_after(&self.cron, now, Some(&self.cursor().to_rfc3339()))
            .ok()
            .flatten()
            .map(|v| v.to_rfc3339())
    }

    pub(crate) fn queue(&mut self, now: DateTime<Utc>, catch_up: bool) -> Result<(), CoreError> {
        if !self.enabled
            || matches!(
                self.status,
                Status::Interrupted | Status::AwaitingApproval | Status::Running
            )
        {
            return Ok(());
        }
        if let Some(until) = self.retry_after {
            if until <= now {
                self.status = Status::Queued;
                self.queued_for = self.scheduled_for;
                self.retry_after = None;
            }
            return Ok(());
        }
        if self.queued_for.is_some() {
            return Ok(());
        }
        if let Some(slot) = crate::schedule::latest_slot(&self.cron, self.cursor(), now, catch_up)?
        {
            self.queued_for = Some(slot);
            self.status = Status::Queued;
            self.trigger = if now - slot >= Duration::minutes(1) {
                Trigger::CatchUp
            } else {
                Trigger::Scheduled
            };
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    pub version: u8,
    pub local_confirmed: bool,
    pub routines: BTreeMap<String, Progress>,
}

impl State {
    pub fn sync(&mut self, cfg: &BotConfig, now: DateTime<Utc>) {
        self.routines.retain(|id, p| {
            p.status == Status::AwaitingApproval
                || cfg.schedule.routines.iter().any(|r| r.id == *id)
        });
        for r in &cfg.schedule.routines {
            let p = self
                .routines
                .entry(r.id.clone())
                .or_insert_with(|| Progress::new(cfg, r, now));
            let enabled = cfg.schedule.enabled && r.enabled;
            if p.cron != r.cron
                || p.enabled != enabled
                || p.execution_target != cfg.execution_target
            {
                if matches!(
                    p.status,
                    Status::AwaitingApproval | Status::Interrupted | Status::Running
                ) {
                    continue;
                }
                *p = Progress::new(cfg, r, now);
            }
        }
    }

    pub fn needs_activation(&self, cfg: &BotConfig) -> bool {
        cfg.execution_target == ExecutionTarget::Local
            && !self.local_confirmed
            && cfg.schedule.enabled
            && cfg.schedule.routines.iter().any(|r| r.enabled)
    }
}

impl BotStore {
    fn runtime_dir(&self, id: &str) -> Result<PathBuf, CoreError> {
        let dir = safe_bot_dir(self.bots_dir(), id)?;
        ensure_contained_bot_dir(self.bots_dir(), &dir, id)?;
        Ok(dir)
    }

    /// Keep the OS handle alive for the execution, never the data-store mutex.
    pub fn try_run_lock(&self, id: &str) -> Result<File, CoreError> {
        self.available_lock(id)?.ok_or_else(|| {
            CoreError::Validation("Bot is busy. Wait for the active run to finish.".into())
        })
    }

    pub(crate) fn available_lock(&self, id: &str) -> Result<Option<File>, CoreError> {
        let path = self.runtime_dir(id)?.join(".routine.lock");
        Self::try_file_lock(&path)
    }

    pub(crate) fn try_file_lock(path: &std::path::Path) -> Result<Option<File>, CoreError> {
        reject_symlink_or_reparse(path)?;
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|source| CoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(source)) => Err(CoreError::Io {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    pub fn routine_state(&self, cfg: &BotConfig) -> Result<State, CoreError> {
        crate::validation::validate_bot_config(cfg)?;
        let path = self.runtime_dir(&cfg.id)?.join(STATE);
        reject_symlink_or_reparse(&path)?;
        let Some(raw) = read_optional_string_bounded(&path, LIMIT)? else {
            let mut state = State {
                version: 1,
                local_confirmed: false,
                routines: BTreeMap::new(),
            };
            state.sync(cfg, Utc::now());
            if cfg.execution_target == ExecutionTarget::Remote {
                for p in state.routines.values_mut() {
                    p.last_processed_slot = p.last_completed_at;
                }
            }
            return Ok(state);
        };
        let state: State = serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
            file: STATE.into(),
            message: e.to_string(),
        })?;
        if state.version != 1
            || state.routines.values().any(|p| {
                p.remaining_tool_turns > crate::runner::MAX_HEADLESS_TOOL_TURNS
                    || p.status == Status::Queued && p.queued_for.is_none()
                    || p.status == Status::Running && p.run_id.is_none()
                    || p.retry_after.is_some() && (p.scheduled_for.is_none() || p.retries > 2)
                    || (p.status == Status::AwaitingApproval
                        && (p.pending_approval_id.is_none() || p.run_id.is_none()))
            })
        {
            return Err(CoreError::Validation(
                "Invalid or unsupported routine_state.json".into(),
            ));
        }
        Ok(state)
    }

    pub(crate) fn save_state(&self, id: &str, state: &State) -> Result<(), CoreError> {
        let data = serde_json::to_string_pretty(state)
            .map_err(|e| CoreError::Validation(e.to_string()))?;
        if data.len() > LIMIT {
            return Err(CoreError::Validation(
                "Routine state exceeds size limit".into(),
            ));
        }
        write_string_safely(&self.runtime_dir(id)?.join(STATE), &data)
    }

    /// All runtime mutations use this same short config lock. Execution locks are separate.
    pub(crate) fn edit_state<T>(
        &self,
        id: &str,
        op: impl FnOnce(&BotConfig, &mut State) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let dir = self.runtime_dir(id)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let cfg = self
                .get_bot(id)?
                .config
                .ok_or_else(|| CoreError::Validation("Repair invalid bot configuration".into()))?;
            let mut state = self.routine_state(&cfg)?;
            let before = state.clone();
            let value = op(&cfg, &mut state)?;
            if state != before || !dir.join(STATE).exists() {
                self.save_state(id, &state)?;
            }
            Ok(value)
        })
    }

    pub fn activate_local(&self, id: &str) -> Result<(), CoreError> {
        let _lock = self.try_run_lock(id)?;
        self.edit_state(id, |cfg, state| {
            if !state.needs_activation(cfg) {
                return Err(CoreError::Validation(
                    "No Local schedules require activation".into(),
                ));
            }
            let now = Utc::now();
            state.sync(cfg, now);
            for p in state.routines.values_mut() {
                p.activated_at = now;
                p.last_processed_slot = None;
                p.queued_for = None;
            }
            state.local_confirmed = true;
            Ok(())
        })
    }
}
