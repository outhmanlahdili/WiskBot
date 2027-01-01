//! Shared local and daemon scheduling. Disk state is authoritative across processes.
use crate::{
    run_state::{Progress, Status, Trigger},
    runner::{
        execute_headless_run, execute_workflow_step, resolve_and_execute_queued_approval,
        MAX_HEADLESS_TOOL_TURNS,
    },
    *,
};
use chrono::{DateTime, Duration, Utc};
use std::{
    collections::HashMap,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
};
use tokio::sync::{Notify, Semaphore};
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

type WorkflowChangedFn = Box<dyn Fn(&str, crate::workflows::Status) + Send + Sync>;

pub struct Scheduler {
    pub store: Arc<Mutex<BotStore>>,
    pub data_dir: PathBuf,
    pub target: ExecutionTarget,
    pub shutdown: CancellationToken,
    wake: Arc<Notify>,
    pub(crate) secret: Secret,
    tavily_secret: RwLock<Option<TavilySecretLoader>>,
    active: Mutex<HashMap<String, (String, CancellationToken)>>,
    tasks: tokio::sync::Mutex<HashMap<String, JoinHandle<()>>>,
    slots: Semaphore,
    changed: Box<dyn Fn(&str, Status) + Send + Sync>,
    workflow_changed: RwLock<Option<WorkflowChangedFn>>,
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
    pinned_route: &crate::routing::PinnedModelRoute,
) -> Result<String, CoreError> {
    let cfg = bot
        .config
        .as_ref()
        .ok_or_else(|| invalid("Invalid bot configuration"))?;
    // Deterministic cross-process change detection bound to the pinned route (never raw `cfg.model`).
    let route_binding = crate::routing::route_binding_json(pinned_route);
    let canonical = serde_json::to_string(&(
        &r.name,
        &r.prompt,
        &r.cron,
        &route_binding,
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
                .any(|p| matches!(p.status, Status::AwaitingApproval | Status::Running))
        {
            s.load_queued_approvals().unwrap_or_default()
        } else {
            Vec::new()
        };
        for (rid, p) in &mut state.routines {
            if lock.is_some() {
                let matching: Vec<&QueuedApproval> = pending
                    .iter()
                    .filter(|a| {
                        a.bot_id == id
                            && a.routine_id.as_deref() == Some(rid.as_str())
                            && a.run_id.is_some()
                            && a.run_id == p.run_id
                    })
                    .collect();
                match p.status {
                    Status::Running => {
                        if let Some(pa) = matching
                            .iter()
                            .rev()
                            .find(|a| a.status == QueuedApprovalStatus::Pending)
                        {
                            // Deterministic forward reconciliation across crash between enqueue and state save.
                            p.status = Status::AwaitingApproval;
                            p.pending_approval_id = Some(pa.request_id.clone());
                            p.context_tag = pa.context_tag.clone().or_else(|| p.context_tag.clone());
                            p.pinned_route = pa.pinned_route.clone().or_else(|| p.pinned_route.clone());
                            p.last_error = None;
                        } else if let Some(stuck) = matching
                            .iter()
                            .rev()
                            .find(|a| a.status == QueuedApprovalStatus::Approved)
                        {
                            p.status = Status::Interrupted;
                            p.last_error = Some(format!(
                                "Action `{}` was approved and started before interruption. Review audit log before restarting.",
                                stuck.tool
                            ));
                        } else {
                            p.status = Status::Interrupted;
                            p.last_error = Some(
                                "Interrupted. Review history and audit before starting a new run."
                                    .into(),
                            );
                        }
                    }
                    Status::AwaitingApproval => {
                        if let Some(stuck) = matching
                            .iter()
                            .rev()
                            .find(|a| a.status == QueuedApprovalStatus::Approved)
                        {
                            p.status = Status::Interrupted;
                            p.last_error = Some(format!(
                                "Action `{}` was approved and started before interruption. Review audit log before restarting.",
                                stuck.tool
                            ));
                        } else {
                            let valid_pending = matching.iter().any(|a| {
                                a.status == QueuedApprovalStatus::Pending
                                    && Some(&a.request_id) == p.pending_approval_id.as_ref()
                            });
                            if !valid_pending {
                                p.status = Status::Interrupted;
                                p.last_error = Some(
                                    "Interrupted. Review history and audit before starting a new run."
                                        .into(),
                                );
                            }
                        }
                    }
                    _ => {}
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
            wake: Arc::new(Notify::new()),
            active: Mutex::default(),
            tasks: tokio::sync::Mutex::default(),
            slots: Semaphore::new(3),
            changed: Box::new(changed),
            workflow_changed: RwLock::new(None),
        })
    }

    pub fn wake_handle(&self) -> Arc<Notify> {
        Arc::clone(&self.wake)
    }

    pub fn notify(&self) {
        self.wake.notify_one();
    }

    pub fn set_workflow_changed_callback(
        &self,
        cb: impl Fn(&str, crate::workflows::Status) + Send + Sync + 'static,
    ) {
        if let Ok(mut guard) = self.workflow_changed.write() {
            *guard = Some(Box::new(cb));
        }
    }

    fn emit_workflow_changed(&self, room_id: &str, status: crate::workflows::Status) {
        if let Ok(guard) = self.workflow_changed.read() {
            if let Some(cb) = guard.as_ref() {
                cb(room_id, status);
            }
        }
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

    /// Cancels an active workflow step task keyed by `room:<room_id>`, if one is running.
    pub fn cancel_workflow(&self, room_id: &str) -> bool {
        let key = format!("room:{room_id}");
        if let Ok(active) = self.active.lock() {
            if let Some((_, token)) = active.get(&key) {
                token.cancel();
                return true;
            }
        }
        false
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

    /// Persist all due slots and dispatch autonomous room workflows without depending on UI mounts.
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
        drop(tasks);
        self.tick_workflows().await?;
        Ok(())
    }

    /// Scans rooms with `workflow.json`, runs deterministic crash reconciliation when unlocked,
    /// and dispatches runnable steps on the single shared scheduler with per-room deduplication.
    pub async fn tick_workflows(self: &Arc<Self>) -> Result<(), CoreError> {
        if self.shutdown.is_cancelled() {
            return Ok(());
        }
        let target = self.target;
        let workflows = with_store(self.store.clone(), |s| s.list_rooms_with_workflows()).await?;
        let mut tasks = self.tasks.lock().await;
        tasks.retain(|_, t| !t.is_finished());

        for (room, wf) in workflows {
            if self.shutdown.is_cancelled() {
                break;
            }
            if !wf.runnable() {
                continue;
            }
            let task_key = format!("room:{}", room.id);
            if tasks.contains_key(&task_key) {
                continue;
            }
            let room_id = room.id.clone();
            let member_ok = {
                let Some(member_id) = wf.members.get(wf.current).cloned() else {
                    continue;
                };
                with_store(self.store.clone(), move |s| {
                    Ok(s.get_bot(&member_id)
                        .ok()
                        .and_then(|b| b.config)
                        .is_some_and(|c| c.execution_target == target))
                })
                .await
                .unwrap_or(false)
            };
            if !member_ok {
                continue;
            }
            // Also guard against double-tracking inside `self.active`.
            let cancel = {
                let mut active = match self.active.lock() {
                    Ok(g) => g,
                    Err(_) => continue,
                };
                if active.contains_key(&task_key) {
                    continue;
                }
                let token = self.shutdown.child_token();
                active.insert(task_key.clone(), ("workflow".into(), token.clone()));
                token
            };

            let host = self.clone();
            let tk = task_key.clone();
            tasks.insert(
                task_key,
                tokio::spawn(async move {
                    let mut last_status;
                    loop {
                        let _permit = tokio::select! {
                            _ = cancel.cancelled() => {
                                last_status = crate::workflows::Status::Cancelled;
                                break;
                            }
                            permit = host.slots.acquire() => permit,
                        };
                        if cancel.is_cancelled() {
                            last_status = crate::workflows::Status::Cancelled;
                            break;
                        }
                        match execute_workflow_step(&host, room_id.clone(), cancel.clone()).await {
                            Ok(status) => {
                                last_status = status;
                                host.emit_workflow_changed(&room_id, status);
                                if matches!(status, crate::workflows::Status::Queued | crate::workflows::Status::Running)
                                    && !cancel.is_cancelled()
                                {
                                    // Check if next step is runnable and belongs to this host.
                                    let rid_chk = room_id.clone();
                                    let keep_going = with_store(host.store.clone(), move |s| {
                                        let Some(next) = s.read_workflow_snapshot(&rid_chk)? else {
                                            return Ok(false);
                                        };
                                        if !next.runnable() {
                                            return Ok(false);
                                        }
                                        let Some(mid) = next.members.get(next.current) else {
                                            return Ok(false);
                                        };
                                        Ok(s.get_bot(mid)
                                            .ok()
                                            .and_then(|b| b.config)
                                            .is_some_and(|c| c.execution_target == target))
                                    })
                                    .await
                                    .unwrap_or(false);
                                    if keep_going {
                                        continue;
                                    }
                                }
                                break;
                            }
                            Err(err) => {
                                eprintln!("Workflow step error in room {room_id}: {err}");
                                last_status = crate::workflows::Status::Failed;
                                break;
                            }
                        }
                    }
                    if let Ok(mut active) = host.active.lock() {
                        active.remove(&tk);
                    }
                    host.emit_workflow_changed(&room_id, last_status);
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
                p.pinned_route = None;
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

    pub(crate) async fn persist(&self, bot: &str, rid: String, p: Progress) -> Result<(), CoreError> {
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
            Err(CoreError::Provider { message, .. }) if message.starts_with("Missing API key") => {
                p.status = Status::Failed;
                p.last_error = Some(message.chars().take(240).collect());
            }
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
                        if m.starts_with("Approval queue")
                            || m.starts_with("Missing API key")
                            || m.starts_with("No ")
                            || m.starts_with("Provider '")
                            || m.contains("API key")
                            || m.contains("daemon host") =>
                    {
                        m.chars().take(240).collect()
                    }
                    Ok(_) => "Routine reached its tool limit.".into(),
                    _ => "Execution failed. Check provider settings and history.".into(),
                });
            }
        }
        if p.status != Status::AwaitingApproval {
            p.resume_context.clear();
        }
        let status = p.status;
        self.persist(bot, rid, p).await?;
        Ok(status)
    }

    pub async fn resolve(
        self: &Arc<Self>,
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

        // Check if this approval belongs to a room workflow first (separate single-ownership path).
        let wf_meta = {
            let k = key.clone();
            with_store(self.store.clone(), move |s| {
                Ok(s.get_queued_approval(&k)?.and_then(|a| {
                    match (a.room_id.clone(), a.workflow_key.clone()) {
                        (Some(rid), Some(wk)) => Some((rid, wk, a)),
                        _ => None,
                    }
                }))
            })
            .await?
        };
        if let Some((room_id, wf_key, item)) = wf_meta {
            return self
                .resolve_workflow_approval(bot, request, &room_id, &wf_key, item, decision)
                .await;
        }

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
                    let (Some(item_route), Some(progress_route)) =
                        (item.pinned_route.as_ref(), p.pinned_route.as_ref())
                    else {
                        return Err(invalid(
                            "Pending approval predates model route pinning and its original route cannot be verified. Reject this action and restart the routine for fresh approval.",
                        ));
                    };
                    if item_route != progress_route {
                        return Err(invalid(
                            "Approval model route does not match the running routine route. Reject this stale action and restart the routine.",
                        ));
                    }
                    if cfg.execution_target != target
                        || p.execution_target != target
                        || p.context_tag.as_ref() != Some(&context_tag(&bot, r, &item.tool_call, progress_route)?)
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

    async fn resolve_workflow_approval(
        self: &Arc<Self>,
        bot: &str,
        request: &str,
        room_id: &str,
        wf_key: &str,
        expected: QueuedApproval,
        decision: ApprovalDecision,
    ) -> Result<ResolveQueuedApprovalResponse, CoreError> {
        use crate::workflows::{denied_tool_signatures, workflow_context_tag, Status as WfStatus};

        let id = bot.to_owned();
        let key = request.to_owned();
        let rid = room_id.to_owned();
        let wk = wf_key.to_owned();
        let target = self.target;

        // Validate ownership, workflow state, room membership, context tag, and fresh permissions
        // under bot lock BEFORE claiming `Pending -> Approved`.
        let (bot_lock, validated_item) = with_store(self.store.clone(), move |s| {
            if expected.bot_id != id || expected.status != QueuedApprovalStatus::Pending {
                return Err(invalid("Approval missing or already claimed"));
            }
            if expected.execution_target.is_some_and(|t| t != target) {
                return Err(invalid("Wrong execution owner"));
            }
            let bot_lock = s.try_run_lock(&id)?;
            let (room, _) = s.read_room(&rid)?;
            let wf = s
                .read_workflow_snapshot(&rid)?
                .ok_or_else(|| invalid("Workflow no longer exists."))?;
            if wf.status != WfStatus::WaitingApproval
                || wf.key() != wk
                || wf.pending_approval_id.as_deref() != Some(key.as_str())
                || wf.members.get(wf.current).map(String::as_str) != Some(id.as_str())
            {
                return Err(invalid(
                    "Workflow changed or was cancelled. This approval is no longer valid.",
                ));
            }
            if decision != ApprovalDecision::Deny {
                let bot_details = s.runtime_bot(&id)?;
                let cfg = bot_details
                    .config
                    .as_ref()
                    .ok_or_else(|| invalid("Invalid bot configuration"))?;
                if cfg.execution_target != target
                    || cfg.permissions.sandbox != expected.sandbox
                {
                    return Err(invalid(
                        "Execution environment changed. Reject this stale action.",
                    ));
                }
                let step_route = wf.steps.get(wf.current).and_then(|st| st.pinned_route.as_ref());
                let (Some(item_route), Some(pinned_step_route)) =
                    (expected.pinned_route.as_ref(), step_route)
                else {
                    return Err(invalid(
                        "Pending approval predates model route pinning and its original route cannot be verified. Reject this action and restart the workflow for fresh approval.",
                    ));
                };
                if item_route != pinned_step_route {
                    return Err(invalid(
                        "Approval model route does not match the workflow step route. Reject this stale action and restart the workflow.",
                    ));
                }
                let expected_tag = workflow_context_tag(
                    &room,
                    &wf,
                    &bot_details,
                    &expected.tool_call,
                    pinned_step_route,
                )?;
                if wf.context_tag.as_deref() != Some(expected_tag.as_str())
                    || expected
                        .context_tag
                        .as_deref()
                        .is_some_and(|t| t != expected_tag)
                {
                    return Err(invalid(
                        "Workflow, room, model, or permissions changed since approval was requested.",
                    ));
                }
                let base_verdict = evaluate_tool_policy(&expected.tool_call, &cfg.permissions, false);
                let verdict = crate::rooms::room_policy(&expected.tool_call, base_verdict);
                if matches!(verdict, PolicyVerdict::Deny { .. }) {
                    return Err(invalid(
                        "Current bot permissions deny this action. Approval blocked.",
                    ));
                }
            }
            Ok((bot_lock, expected))
        })
        .await?;

        let track_key = format!("room:{room_id}");
        let cancel = {
            let mut active = self
                .active
                .lock()
                .map_err(|_| invalid("Cannot access active runs"))?;
            if active.contains_key(&track_key) {
                return Err(invalid("Workflow is already running."));
            }
            let token = self.shutdown.child_token();
            active.insert(track_key.clone(), ("approval".into(), token.clone()));
            token
        };
        struct ClearActive<'a>(&'a Scheduler, String);
        impl Drop for ClearActive<'_> {
            fn drop(&mut self) {
                if let Ok(mut active) = self.0.active.lock() {
                    active.remove(&self.1);
                }
            }
        }
        let _active_guard = ClearActive(self, track_key);

        let tavily_override = self.resolve_tavily_secret();
        let response = resolve_and_execute_queued_approval(
            self.store.clone(),
            &self.data_dir,
            request,
            bot,
            decision,
            cancel.clone(),
            validated_item,
            tavily_override.as_deref(),
        )
        .await?;

        let (denied_sigs, feedback_msg) = if decision == ApprovalDecision::Deny {
            let sigs = denied_tool_signatures(&response.approval.tool_call);
            let msg = ProviderMessage::text(
                ChatRole::User,
                format!(
                    "[Tool Denied by User] The user rejected `{}` ({}). Do NOT repeat this action or attempt to bypass it through another tool. Continue safely without executing it, or explain clearly that you cannot proceed because this action is required.",
                    response.approval.tool, response.approval.arguments_preview
                ),
            );
            (sigs, msg)
        } else if response.executed {
            let msg = ProviderMessage::text(
                ChatRole::User,
                format!(
                    "[Approved Tool Result: {}]\n{}\nContinue the workflow step. Do not repeat the executed action.",
                    response.approval.tool, response.output
                ),
            );
            (Vec::new(), msg)
        } else {
            let msg = ProviderMessage::text(
                ChatRole::User,
                format!(
                    "[Approved Tool Failed: {}]\n{}\nDo not blindly retry the failed action. Report honestly or continue safely.",
                    response.approval.tool, response.output
                ),
            );
            (Vec::new(), msg)
        };

        let rid_chk = room_id.to_owned();
        let wk_chk = wf_key.to_owned();
        let approved_executed = response.executed;
        let saved_wf = with_store(self.store.clone(), move |s| {
            s.checkpoint_workflow_after_approval(
                &rid_chk,
                &wk_chk,
                approved_executed,
                denied_sigs,
                feedback_msg,
            )
        })
        .await;

        // Release bot lock + active guard before waking/continuing via tick_workflows.
        drop(bot_lock);
        drop(_active_guard);

        match saved_wf {
            Ok(_) => {
                self.emit_workflow_changed(room_id, crate::workflows::Status::Running);
                self.notify();
            }
            Err(err) => {
                self.emit_workflow_changed(room_id, crate::workflows::Status::Cancelled);
                return Err(err);
            }
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests;
