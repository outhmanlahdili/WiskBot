//! Shared local and daemon scheduling. Disk state is authoritative across processes.
use crate::{
    run_state::{Progress, Status, Trigger},
    runner::{execute_headless_run, resolve_and_execute_queued_approval, MAX_HEADLESS_TOOL_TURNS},
    *,
};
use chrono::{DateTime, Duration, Utc};
use std::{
    collections::HashMap,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Offloads blocking `BotStore` disk/lock operations onto Tokio's blocking thread pool.
pub async fn with_store<T, F>(store: Arc<Mutex<BotStore>>, op: F) -> Result<T, CoreError>
where
    T: Send + 'static,
    F: FnOnce(&BotStore) -> Result<T, CoreError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let guard = store
            .lock()
            .map_err(|_| CoreError::Validation("Internal BotStore lock poisoned".to_string()))?;
        op(&guard)
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Background workspace task failed: {e}")))?
}

type Secret = fn(&str) -> Result<Option<String>, CoreError>;
type TavilySecretLoader = Arc<dyn Fn() -> Result<Option<String>, CoreError> + Send + Sync>;
type ClaimEvent = Box<dyn FnOnce(&BotStore) -> Result<(), CoreError> + Send>;

pub struct Scheduler {
    pub store: Arc<Mutex<BotStore>>,
    pub data_dir: PathBuf,
    pub target: ExecutionTarget,
    pub shutdown: CancellationToken,
    pub(crate) secret: Secret,
    tavily_secret: RwLock<Option<TavilySecretLoader>>,
    active: Mutex<HashMap<String, (String, CancellationToken)>>,
    tasks: tokio::sync::Mutex<HashMap<String, JoinHandle<()>>>,
    slots: Semaphore,
    changed: Box<dyn Fn(&str, Status) + Send + Sync>,
}

struct Active<'a> {
    host: &'a Scheduler,
    id: String,
    _lock: File,
    cancel: CancellationToken,
    outcome: Status,
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.host.active.lock() {
            active.remove(&self.id);
        }
        (self.host.changed)(&self.id, self.outcome);
    }
}

fn invalid(msg: &str) -> CoreError {
    CoreError::Validation(msg.into())
}

pub(crate) const CONTEXT_TAG_PREFIX: &str = "sha256:";

/// Returns `true` if a persisted approval `context_tag` uses the legacy non-deterministic
/// `DefaultHasher` format (unprefixed hex) rather than `sha256:<hex>`.
pub(crate) fn is_legacy_context_tag(tag: Option<&str>) -> bool {
    tag.is_some_and(|t| !t.starts_with(CONTEXT_TAG_PREFIX))
}

pub(crate) fn context_tag(
    bot: &BotDetails,
    r: &RoutineConfig,
    call: &ToolCall,
) -> Result<String, CoreError> {
    let cfg = bot
        .config
        .as_ref()
        .ok_or_else(|| invalid("Invalid bot configuration"))?;
    // Deterministic cross-process change detection. Tool validation and permission checks remain mandatory.
    let canonical = serde_json::to_string(&(
        &r.name,
        &r.prompt,
        &r.cron,
        &cfg.model,
        &cfg.permissions.allowed_root,
        &bot.skill_md,
        &bot.memory_md,
        call,
    ))
    .map_err(|e| invalid(&e.to_string()))?;
    Ok(format!("{CONTEXT_TAG_PREFIX}{}", sha256_hex(&canonical)))
}

fn collect_due(
    s: &BotStore,
    id: &str,
    target: ExecutionTarget,
) -> Result<Vec<(DateTime<Utc>, String)>, CoreError> {
    let Some(cfg) = s.get_bot(id)?.config else {
        return Ok(vec![]);
    };
    let has_state = s.bots_dir().join(id).join("routine_state.json").exists();
    if cfg.schedule.routines.is_empty() && !has_state {
        return Ok(vec![]);
    }
    let lock = s.available_lock(id)?;
    s.edit_state(id, |cfg, state| {
        let now = Utc::now();
        if cfg.execution_target != target {
            return Ok(vec![]);
        }
        state.sync(cfg, now);
        let mut due = vec![];
        let needs_activation = state.needs_activation(cfg);
        let pending = if lock.is_some()
            && state
                .routines
                .values()
                .any(|p| p.status == Status::AwaitingApproval)
        {
            s.load_pending_approvals(Some(id))?
        } else {
            Vec::new()
        };
        for (rid, p) in &mut state.routines {
            if lock.is_some() {
                let orphan = match p.status {
                    Status::Running => true,
                    Status::AwaitingApproval => !pending.iter().any(|a| {
                        Some(&a.request_id) == p.pending_approval_id.as_ref()
                            && a.run_id == p.run_id
                    }),
                    _ => false,
                };
                if orphan {
                    p.status = Status::Interrupted;
                    let message =
                        "Interrupted. Review history and audit before starting a new run.";
                    p.last_error = Some(message.into());
                }
            }
            if needs_activation {
                continue;
            }
            p.queue(now, cfg.schedule.catch_up_missed)?;
            if let Some(slot) = p.queued_for {
                if p.status == Status::Queued && lock.is_some() {
                    due.push((slot, rid.clone()));
                }
            }
        }
        state.routines.retain(|rid, p| {
            p.status == Status::AwaitingApproval
                || cfg.schedule.routines.iter().any(|r| r.id == *rid)
        });
        due.sort();
        Ok(due)
    })
}

impl Scheduler {
    pub fn new(
        store: Arc<Mutex<BotStore>>,
        data_dir: PathBuf,
        target: ExecutionTarget,
        secret: Secret,
        changed: impl Fn(&str, Status) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            data_dir,
            target,
            secret,
            tavily_secret: RwLock::new(None),
            shutdown: CancellationToken::new(),
            active: Mutex::default(),
            tasks: tokio::sync::Mutex::default(),
            slots: Semaphore::new(3),
            changed: Box::new(changed),
        })
    }

    /// Registers an optional Tavily API key lookup callback (e.g. OS keyring) used by headless
    /// `web_search` runs before falling back to the `TAVILY_API_KEY` environment variable.
    pub fn set_tavily_secret_loader(
        &self,
        loader: impl Fn() -> Result<Option<String>, CoreError> + Send + Sync + 'static,
    ) {
        if let Ok(mut guard) = self.tavily_secret.write() {
            *guard = Some(Arc::new(loader));
        }
    }

    pub(crate) fn resolve_tavily_secret(&self) -> Option<String> {
        if let Ok(guard) = self.tavily_secret.read() {
            if let Some(loader) = guard.as_ref() {
                if let Ok(Some(val)) = loader() {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
        if let Ok(Some(val)) = (self.secret)("tavily") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        std::env::var("TAVILY_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    pub fn cancel(&self, bot: &str, routine: &str) -> Result<(), CoreError> {
        let active = self
            .active
            .lock()
            .map_err(|_| invalid("Cannot access active runs"))?;
        let (_, token) = active
            .get(bot)
            .filter(|(id, _)| id == routine)
            .ok_or_else(|| invalid("Routine is no longer running"))?;
        token.cancel();
        Ok(())
    }

    pub async fn drain(&self, limit: std::time::Duration) {
        let tasks = std::mem::take(&mut *self.tasks.lock().await);
        let _ = tokio::time::timeout(limit, async {
            for task in tasks.into_values() {
                let _ = task.await;
            }
            while self.active.lock().is_ok_and(|a| !a.is_empty()) {
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
        })
        .await;
    }

    fn track(&self, id: &str, rid: &str, lock: File) -> Result<Active<'_>, CoreError> {
        let cancel = self.shutdown.child_token();
        self.active
            .lock()
            .map_err(|_| invalid("Cannot access active runs"))?
            .insert(id.into(), (rid.into(), cancel.clone()));
        (self.changed)(id, Status::Running);
        Ok(Active {
            host: self,
            id: id.into(),
            _lock: lock,
            cancel,
            // A storage error or early return must never announce a successful run.
            outcome: Status::Interrupted,
        })
    }

    /// Persist all due slots before dispatch so a slow sibling or interactive chat cannot lose one.
    pub async fn tick(self: &Arc<Self>) -> Result<(), CoreError> {
        let target = self.target;
        let bots = with_store(self.store.clone(), move |s| s.list_bots()).await?;
        let mut tasks = self.tasks.lock().await;
        tasks.retain(|_, t| !t.is_finished());
        for bot in bots {
            if self.shutdown.is_cancelled() {
                break;
            }
            if bot.status != BotLoadStatus::Ok || bot.execution_target != target {
                continue;
            }
            let id = bot.id;
            let scan = id.clone();
            let due = with_store(self.store.clone(), move |s| collect_due(s, &scan, target)).await;
            let due = match due {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("Schedule scan for {id}: {e}");
                    continue;
                }
            };
            if due.is_empty() || tasks.contains_key(&id) {
                continue;
            }
            let host = self.clone();
            tasks.insert(
                id.clone(),
                tokio::spawn(async move {
                    for (slot, rid) in due {
                        let _permit = tokio::select! {
                            _ = host.shutdown.cancelled() => return,
                            permit = host.slots.acquire() => permit,
                        };
                        if host.shutdown.is_cancelled() {
                            return;
                        }
                        if let Err(e) = host.run(&id, Some(rid), None, Some(slot), None).await {
                            eprintln!("Routine for {id}: {e}");
                        }
                    }
                }),
            );
        }
        Ok(())
    }

    pub async fn manual(
        &self,
        bot: &str,
        rid: Option<String>,
        prompt: Option<String>,
    ) -> Result<TriggerRunResponse, CoreError> {
        self.run(bot, rid, prompt, None, None).await
    }

    /// Claim a local event under the bot run lock so a busy bot never loses a batch.
    pub async fn local_event(
        &self,
        bot: &str,
        prompt: String,
        claim: impl FnOnce(&BotStore) -> Result<(), CoreError> + Send + 'static,
    ) -> Result<TriggerRunResponse, CoreError> {
        if self.target != ExecutionTarget::Local {
            return Err(invalid("Folder events require local execution"));
        }
        let _slot = tokio::select! {
            _ = self.shutdown.cancelled() => return Err(CoreError::Cancelled),
            slot = self.slots.acquire() => slot.map_err(|_| CoreError::Cancelled)?,
        };
        self.run(bot, None, Some(prompt), None, Some(Box::new(claim)))
            .await
    }

    async fn run(
        &self,
        bot: &str,
        rid: Option<String>,
        prompt: Option<String>,
        slot: Option<DateTime<Utc>>,
        claim: Option<ClaimEvent>,
    ) -> Result<TriggerRunResponse, CoreError> {
        let id = bot.to_owned();
        let target = self.target;
        let (lock, routine, mut progress) = with_store(self.store.clone(), move |s| {
            let lock = s.try_run_lock(&id)?;
            let details = s.get_bot(&id)?;
            let cfg = details
                .config
                .as_ref()
                .ok_or_else(|| invalid("Invalid bot configuration"))?;
            if cfg.execution_target != target {
                return Err(invalid("Execution target changed. Refresh this bot."));
            }
            let Some(rid) = rid else {
                if let Some(claim) = claim {
                    if !s.load_pending_approvals(Some(&id))?.is_empty() {
                        return Err(invalid("Waiting for approval before processing files"));
                    }
                    claim(s)?;
                }
                let r = RoutineConfig {
                    id: String::new(),
                    name: String::new(),
                    prompt: String::new(),
                    cron: String::new(),
                    enabled: false,
                    last_run_at: None,
                };
                let mut p = Progress::new(cfg, &r, Utc::now());
                p.trigger = Trigger::Manual;
                p.remaining_tool_turns = MAX_HEADLESS_TOOL_TURNS;
                return Ok((lock, None, p));
            };
            let routine = cfg
                .schedule
                .routines
                .iter()
                .find(|r| r.id == rid)
                .cloned()
                .ok_or_else(|| invalid("Routine was removed"))?;
            let p = s.edit_state(&id, |latest, state| {
                if latest.execution_target != target || latest.schedule != cfg.schedule {
                    return Err(invalid("Bot changed during dispatch"));
                }
                let now = Utc::now();
                state.sync(cfg, now);
                if slot.is_some() && state.needs_activation(cfg) {
                    return Err(invalid("Activate Local schedules first"));
                }
                let p = state
                    .routines
                    .get_mut(&rid)
                    .ok_or_else(|| invalid("Missing routine state"))?;
                if matches!(p.status, Status::Running | Status::AwaitingApproval)
                    || s.load_pending_approvals(Some(&id))?
                        .iter()
                        .any(|q| q.routine_id.as_deref() == Some(&rid))
                {
                    return Err(invalid("Review the existing run before starting another"));
                }
                if let Some(time) = slot {
                    if !cfg.schedule.enabled
                        || !routine.enabled
                        || p.status != Status::Queued
                        || p.queued_for != slot
                    {
                        return Err(invalid("Scheduled occurrence changed"));
                    }
                    p.queued_for = None;
                    if p.last_processed_slot != slot {
                        p.retries = 0;
                    }
                    p.last_processed_slot = Some(time);
                } else {
                    if p.queued_for.is_some() || p.retry_after.is_some() {
                        return Err(invalid("This routine is already queued"));
                    }
                    p.trigger = Trigger::Manual;
                    p.retries = 0;
                }
                p.run_id = Some(format!(
                    "run_{}_{}",
                    now.timestamp_nanos_opt().unwrap_or_default(),
                    std::process::id()
                ));
                p.execution_target = target;
                p.scheduled_for = slot;
                p.status = Status::Running;
                p.last_attempt_at = Some(now);
                p.pending_approval_id = None;
                p.trigger_message_id = None;
                p.paused_message_id = None;
                p.context_tag = None;
                p.remaining_tool_turns = MAX_HEADLESS_TOOL_TURNS;
                p.last_error = None;
                Ok(p.clone())
            })?;
            Ok((lock, Some(routine), p))
        })
        .await?;
        let mut active = self.track(
            bot,
            routine.as_ref().map(|r| r.id.as_str()).unwrap_or_default(),
            lock,
        )?;
        let result = execute_headless_run(
            self,
            &mut progress,
            None,
            bot.into(),
            routine.clone(),
            prompt,
            active.cancel.clone(),
        )
        .await;
        active.outcome = if let Some(r) = routine {
            self.finish(bot, r.id, progress, &result).await?
        } else {
            match &result {
                Ok(report) if report.status == "completed" => Status::Completed,
                Ok(report) if report.status == "awaiting_approval" => Status::AwaitingApproval,
                Err(CoreError::Cancelled) => Status::Cancelled,
                _ => Status::Failed,
            }
        };
        result
    }

    async fn persist(&self, bot: &str, rid: String, p: Progress) -> Result<(), CoreError> {
        let id = bot.to_owned();
        with_store(self.store.clone(), move |s| {
            s.edit_state(&id, |_, state| {
                let current = state
                    .routines
                    .get_mut(&rid)
                    .ok_or_else(|| invalid("Missing run state"))?;
                if current.run_id != p.run_id {
                    return Err(invalid("Stale run"));
                }
                *current = p;
                Ok(())
            })
        })
        .await
    }

    async fn finish(
        &self,
        bot: &str,
        rid: String,
        mut p: Progress,
        result: &Result<TriggerRunResponse, CoreError>,
    ) -> Result<Status, CoreError> {
        match result {
            Ok(report) if report.status == "awaiting_approval" => {
                p.status = Status::AwaitingApproval
            }
            Ok(report) if report.status == "completed" => {
                p.status = Status::Completed;
                let now = Utc::now();
                p.last_completed_at = Some(now);
                let id = bot.to_owned();
                let r = rid.clone();
                if let Err(e) = with_store(self.store.clone(), move |s| {
                    s.mark_routine_run(&id, Some(&r), &now.to_rfc3339())
                })
                .await
                {
                    p.status = Status::Interrupted;
                    p.last_error =
                        Some("Result saved but completion timestamp failed. Check history.".into());
                    self.persist(bot, rid, p).await?;
                    return Err(e);
                }
            }
            Err(CoreError::Cancelled) => p.status = Status::Cancelled,
            Err(CoreError::Provider { .. })
                if p.remaining_tool_turns == MAX_HEADLESS_TOOL_TURNS - 1
                    && p.scheduled_for.is_some()
                    && p.retries < 2 =>
            {
                p.status = Status::Failed;
                p.last_error = Some("Provider unavailable. Retrying in five minutes.".into());
                p.retry_after = Some(Utc::now() + Duration::minutes(5));
                p.retries += 1;
            }
            Err(CoreError::Io { .. } | CoreError::InvalidJson { .. }) => {
                p.status = Status::Interrupted;
                p.last_error = Some("Storage failed. Check history before restarting.".into());
            }
            _ => {
                p.status = Status::Failed;
                p.last_error = Some(match result {
                    Err(CoreError::Validation(m))
                        if m.starts_with("Approval queue") || m.starts_with("Missing API key") =>
                    {
                        m.chars().take(150).collect()
                    }
                    Ok(_) => "Routine reached its tool limit.".into(),
                    _ => "Execution failed. Check provider settings and history.".into(),
                });
            }
        }
        let status = p.status;
        self.persist(bot, rid, p).await?;
        Ok(status)
    }

    pub async fn resolve(
        &self,
        bot: &str,
        request: &str,
        decision: ApprovalDecision,
    ) -> Result<ResolveQueuedApprovalResponse, CoreError> {
        if matches!(
            decision,
            ApprovalDecision::AllowSession | ApprovalDecision::AllowTaskEdits
        ) {
            return Err(invalid("Background actions require a one-time decision"));
        }
        let id = bot.to_owned();
        let key = request.to_owned();
        let target = self.target;
        let (lock, item, continuation) = with_store(self.store.clone(), move |s| {
            let lock = s.try_run_lock(&id)?;
            let item = s
                .get_queued_approval(&key)?
                .filter(|a| a.bot_id == id && a.status == QueuedApprovalStatus::Pending)
                .ok_or_else(|| invalid("Approval missing or already claimed"))?;
            if item.execution_target.is_some_and(|t| t != target) {
                return Err(invalid("Wrong execution owner"));
            }
            let mut resume = None;
            if item.run_id.is_some() != item.routine_id.is_some() && item.execution_target.is_some()
            {
                return Err(invalid("Incomplete routine approval metadata"));
            }
            if let (Some(rid), Some(run)) = (&item.routine_id, &item.run_id) {
                // Match the runner's effective workspace, but allow rejection even if it is gone.
                let bot = if decision == ApprovalDecision::Deny {
                    s.get_bot(&id)?
                } else {
                    s.runtime_bot(&id)?
                };
                let cfg = bot
                    .config
                    .as_ref()
                    .ok_or_else(|| invalid("Invalid bot configuration"))?;
                let state = s.routine_state(cfg)?;
                let p = state.routines.get(rid).filter(|p| {
                    p.run_id.as_ref() == Some(run)
                        && p.pending_approval_id.as_ref() == Some(&key)
                        && p.status == Status::AwaitingApproval
                });
                let routine = cfg.schedule.routines.iter().find(|r| r.id == *rid);
                if decision != ApprovalDecision::Deny {
                    let (Some(p), Some(r)) = (p, routine) else {
                        return Err(invalid("Run changed. Reject the stale action."));
                    };
                    let history = s.load_messages(&id)?;
                    if is_legacy_context_tag(p.context_tag.as_deref()) {
                        return Err(invalid(
                            "Approval context used a legacy hash format. Reject this stale action and review the routine.",
                        ));
                    }
                    if cfg.execution_target != target
                        || p.execution_target != target
                        || p.context_tag.as_ref() != Some(&context_tag(&bot, r, &item.tool_call)?)
                        || !history
                            .iter()
                            .any(|m| Some(&m.id) == p.trigger_message_id.as_ref())
                        || !history.iter().any(|m| {
                            Some(&m.id) == p.paused_message_id.as_ref()
                                && m.tool_calls.iter().any(|t| {
                                    t.output.contains(&key)
                                        && t.arguments_preview == item.arguments_preview
                                        && t.tool == item.tool
                                })
                        })
                    {
                        return Err(invalid(
                            "Bot or history changed. Reject this action and review the routine.",
                        ));
                    }
                }
                if let (Some(p), Some(r)) = (p, routine) {
                    resume = Some((r.clone(), p.clone()));
                }
            }
            Ok((lock, item, resume))
        })
        .await?;
        let mut active = self.track(bot, item.routine_id.as_deref().unwrap_or_default(), lock)?;
        let tavily_override = self.resolve_tavily_secret();
        let response = resolve_and_execute_queued_approval(
            self.store.clone(),
            &self.data_dir,
            request,
            bot,
            decision,
            active.cancel.clone(),
            item,
            tavily_override.as_deref(),
        )
        .await?;
        active.outcome = if let Some((r, mut p)) = continuation {
            p.pending_approval_id = None;
            if !response.executed {
                p.status = if decision == ApprovalDecision::Deny {
                    Status::Denied
                } else {
                    Status::Failed
                };
                let status = p.status;
                self.persist(bot, r.id, p).await?;
                status
            } else {
                p.status = Status::Running;
                self.persist(bot, r.id.clone(), p.clone()).await?;
                let result = execute_headless_run(
                    self,
                    &mut p,
                    Some(format!("{}: {}", response.approval.tool, response.output)),
                    bot.into(),
                    Some(r.clone()),
                    None,
                    active.cancel.clone(),
                )
                .await;
                let status = self.finish(bot, r.id, p, &result).await?;
                result.map_err(|_| {
                    invalid("Action executed. Review history before restarting the routine.")
                })?;
                status
            }
        } else if decision == ApprovalDecision::Deny {
            Status::Denied
        } else if response.executed {
            Status::Completed
        } else {
            Status::Failed
        };
        Ok(response)
    }
}

#[cfg(test)]
mod tests;
