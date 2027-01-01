//! Durable multi-agent room workflow state, crash reconciliation, and structured handoffs.
//! The room turn lock (`.turn.lock`) is the live execution lease for an in-flight step.
use crate::{
    approvals::QueuedApprovalStatus,
    rooms::{Room, RoomTurn},
    storage::{read_optional_string_bounded, write_string_safely},
    *,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

const MAX_MEMBERS: usize = 8;
const LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const MAX_RESUME_CONTEXT_BYTES: usize = 64 * 1024;
pub(crate) const MAX_TURNS_PER_STEP_DEFAULT: usize = 6;
pub(crate) const MAX_TOTAL_WORKFLOW_TURNS: usize = 48;

fn default_workflow_version() -> u8 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Running,
    WaitingApproval,
    Paused,
    Interrupted,
    Completed,
    Failed,
    Cancelled,
}
use Status::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub member: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_summary: Option<String>,
    #[serde(default)]
    pub deliverables: Vec<String>,
    #[serde(default)]
    pub missing_deliverables: Vec<String>,
    #[serde(default)]
    pub tool_calls_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Non-secret model route pinned before the first provider request for this step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_route: Option<crate::routing::PinnedModelRoute>,
}

impl WorkflowStep {
    fn queued(member: String) -> Self {
        Self {
            member,
            status: Queued,
            started_at: None,
            finished_at: None,
            handoff_summary: None,
            deliverables: Vec::new(),
            missing_deliverables: Vec::new(),
            tool_calls_count: 0,
            error: None,
            pinned_route: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workflow {
    #[serde(default = "default_workflow_version")]
    pub version: u8,
    pub id: String,
    pub members: Vec<String>,
    pub task: String,
    pub current: usize,
    pub outputs: Vec<String>,
    pub status: Status,
    pub in_flight: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub approved_tool: bool,
    #[serde(default)]
    pub pause_after: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_approval_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tag: Option<String>,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
    #[serde(default)]
    pub max_total_turns: usize,
    #[serde(default)]
    pub turns_used: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resume_context: Vec<ProviderMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denied_signatures: Vec<String>,
    #[serde(default)]
    pub step_remaining_turns: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Control {
    Read,
    Start { members: Vec<String>, task: String },
    Pause,
    Resume,
    Cancel,
    Fail { reason: String },
}

fn invalid(reason: &str) -> CoreError {
    CoreError::Validation(reason.into())
}

pub(crate) fn bound_resume_context(mut msgs: Vec<ProviderMessage>) -> Vec<ProviderMessage> {
    while !msgs.is_empty() {
        let size = serde_json::to_vec(&msgs).map(|b| b.len()).unwrap_or(usize::MAX);
        if size <= MAX_RESUME_CONTEXT_BYTES {
            break;
        }
        // Drop oldest intermediate messages while preserving the most recent tool/assistant context.
        msgs.remove(0);
    }
    msgs
}

pub fn workflow_context_tag(
    room: &Room,
    wf: &Workflow,
    bot: &BotDetails,
    call: &ToolCall,
    pinned_route: &crate::routing::PinnedModelRoute,
) -> Result<String, CoreError> {
    let cfg = bot
        .config
        .as_ref()
        .ok_or_else(|| invalid("Invalid bot configuration"))?;
    // Strictly omits private `bot.memory_md` — rooms never depend on or expose private memory.
    // Binds to the exact pinned route (provider, model_id, base_url, api_format) rather than raw `cfg.model`.
    let route_binding = crate::routing::route_binding_json(pinned_route);
    let canonical = serde_json::to_string(&(
        &room.id,
        &room.members,
        &wf.id,
        wf.current,
        &wf.task,
        &bot.id,
        cfg.execution_target,
        &route_binding,
        &cfg.permissions,
        &bot.skill_md,
        call,
    ))
    .map_err(|e| invalid(&e.to_string()))?;
    Ok(format!("sha256:{}", sha256_hex(&canonical)))
}

fn denied_target_key(call: &ToolCall) -> Option<String> {
    match call {
        ToolCall::WriteFile { path, .. }
        | ToolCall::EditFile { path, .. }
        | ToolCall::ReadFile { path, .. } => {
            let norm = path.trim().replace('\\', "/").to_ascii_lowercase();
            Some(format!("file:{norm}"))
        }
        ToolCall::RunCommand { command } => {
            let norm = command
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_ascii_lowercase();
            Some(format!("cmd:{norm}"))
        }
        ToolCall::McpCall {
            server_id,
            tool_name,
            ..
        } => Some(format!("mcp:{server_id}:{tool_name}")),
        _ => None,
    }
}

/// Returns both exact canonical signature and target-level signature so a bot cannot bypass a
/// user denial by making trivial whitespace/content edits to the same target.
pub fn denied_tool_signatures(call: &ToolCall) -> Vec<String> {
    let raw = serde_json::to_string(call).unwrap_or_default();
    let exact = format!("exact:{}", sha256_hex(&format!("{}|{raw}", call.name())));
    let mut sigs = vec![exact];
    if let Some(target) = denied_target_key(call) {
        sigs.push(format!("target:{}", sha256_hex(&target)));
    }
    sigs
}

pub fn is_repeated_denied_call(denied_signatures: &[String], call: &ToolCall) -> bool {
    if denied_signatures.is_empty() {
        return false;
    }
    let candidates = denied_tool_signatures(call);
    candidates
        .iter()
        .any(|sig| denied_signatures.iter().any(|existing| existing == sig))
}

fn summarize_handoff(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= 400 {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed.chars().take(400).collect();
        format!("{prefix}…")
    }
}

#[derive(Default)]
pub struct StepOutcome {
    pub deliverables: Vec<String>,
    pub missing_deliverables: Vec<String>,
    pub tool_calls_count: usize,
    pub turns_used: usize,
    pub error: Option<String>,
}

impl Workflow {
    pub fn key(&self) -> String {
        format!("{}_{}", self.id, self.current)
    }

    /// True while a workflow is live/pending user action (cannot be overwritten by Start).
    pub fn active(&self) -> bool {
        matches!(self.status, Queued | Running | WaitingApproval | Paused)
    }

    /// True when the scheduler should dispatch the current step immediately.
    pub fn runnable(&self) -> bool {
        matches!(self.status, Queued | Running) && !self.in_flight && self.current < self.members.len()
    }

    fn normalize_legacy(&mut self) {
        if self.version == 0 {
            self.version = 1;
        }
        if self.max_total_turns == 0 && !self.members.is_empty() {
            self.max_total_turns = (self.members.len() * MAX_TURNS_PER_STEP_DEFAULT)
                .min(MAX_TOTAL_WORKFLOW_TURNS);
        }
        if self.steps.is_empty() && !self.members.is_empty() {
            self.steps = self
                .members
                .iter()
                .enumerate()
                .map(|(idx, member)| {
                    if let Some(output) = self.outputs.get(idx) {
                        WorkflowStep {
                            member: member.clone(),
                            status: Completed,
                            started_at: None,
                            finished_at: None,
                            handoff_summary: Some(summarize_handoff(output)),
                            deliverables: Vec::new(),
                            missing_deliverables: Vec::new(),
                            tool_calls_count: 0,
                            error: None,
                            pinned_route: None,
                        }
                    } else if idx == self.current {
                        WorkflowStep {
                            member: member.clone(),
                            status: self.status,
                            started_at: None,
                            finished_at: None,
                            handoff_summary: None,
                            deliverables: Vec::new(),
                            missing_deliverables: Vec::new(),
                            tool_calls_count: 0,
                            error: self.error.clone(),
                            pinned_route: None,
                        }
                    } else {
                        WorkflowStep::queued(member.clone())
                    }
                })
                .collect();
        }
    }

    fn validate(&self) -> Result<(), CoreError> {
        if !(2..=MAX_MEMBERS).contains(&self.members.len())
            || self.members.iter().collect::<HashSet<_>>().len() != self.members.len()
            || self.task.trim().is_empty()
            || self.task.len() > 8000
            || self.current != self.outputs.len()
            || self.current > self.members.len()
            || (self.status == Completed) != (self.current == self.members.len())
        {
            return Err(invalid(
                "Choose 2–8 different members and a task of up to 8000 bytes. Check workflow.json for invalid progress.",
            ));
        }
        if self.version > 1 {
            return Err(invalid("Unsupported workflow.json version."));
        }
        Ok(())
    }

    fn read(dir: &Path) -> Result<Option<Self>, CoreError> {
        let Some(json) = read_optional_string_bounded(&dir.join("workflow.json"), LIMIT)? else {
            return Ok(None);
        };
        let mut run: Self = serde_json::from_str(&json).map_err(|e| CoreError::InvalidJson {
            file: "workflow.json".into(),
            message: e.to_string(),
        })?;
        run.normalize_legacy();
        run.validate()?;
        Ok(Some(run))
    }

    fn save(&mut self, dir: &Path) -> Result<(), CoreError> {
        self.updated_at = Some(now_rfc3339());
        self.validate()?;
        let json = serde_json::to_string_pretty(self).map_err(|e| invalid(&e.to_string()))?;
        if json.len() > LIMIT {
            return Err(invalid("Workflow output too large."));
        }
        write_string_safely(&dir.join("workflow.json"), &json)
    }

    fn check_members(&self, store: &BotStore, room: &Room) -> Result<(), CoreError> {
        let mut expected_target: Option<ExecutionTarget> = None;
        for id in &self.members {
            if !room.members.contains(id) {
                return Err(invalid(&format!("Unavailable room member @{id}.")));
            }
            let Some(cfg) = store.get_bot(id).ok().and_then(|b| b.config) else {
                return Err(invalid(&format!("Unavailable room member @{id}.")));
            };
            match expected_target {
                None => expected_target = Some(cfg.execution_target),
                Some(prev) if prev != cfg.execution_target => {
                    return Err(invalid(
                        "All workflow members must use the same execution target (all Local or all Remote). Mixed Local/Remote workflows are not supported while room synchronization is unavailable.",
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    fn current_step_mut(&mut self) -> Option<&mut WorkflowStep> {
        self.steps.get_mut(self.current)
    }

    fn advance(&mut self, text: String, outcome: StepOutcome) {
        let now = now_rfc3339();
        if let Some(step) = self.current_step_mut() {
            step.status = Completed;
            step.finished_at = Some(now);
            step.handoff_summary = Some(summarize_handoff(&text));
            step.deliverables = outcome.deliverables;
            step.missing_deliverables = outcome.missing_deliverables;
            step.tool_calls_count += outcome.tool_calls_count;
            step.error = outcome.error;
        }
        self.outputs.push(text);
        self.current += 1;
        self.in_flight = false;
        self.approved_tool = false;
        self.pending_approval_id = None;
        self.context_tag = None;
        self.resume_context.clear();
        self.denied_signatures.clear();
        self.step_remaining_turns = 0;
        self.turns_used = self.turns_used.saturating_add(outcome.turns_used);
        self.error = None;
        if self.current == self.members.len() {
            self.status = Completed;
        } else if self.pause_after {
            self.status = Paused;
        } else {
            self.status = Queued;
        }
        self.pause_after = false;
    }

    fn fail(&mut self, reason: String) {
        let now = now_rfc3339();
        if let Some(step) = self.current_step_mut() {
            step.status = Failed;
            step.finished_at = Some(now);
            step.error = Some(reason.clone());
        }
        self.status = Failed;
        self.error = Some(reason);
        self.in_flight = false;
        self.pending_approval_id = None;
        self.context_tag = None;
        self.resume_context.clear();
    }

    fn interrupt(&mut self, reason: String) {
        let now = now_rfc3339();
        if let Some(step) = self.current_step_mut() {
            step.status = Interrupted;
            step.finished_at = Some(now);
            step.error = Some(reason.clone());
        }
        self.status = Interrupted;
        self.error = Some(reason);
        self.in_flight = false;
    }

    fn pause(&mut self, reason: Option<String>) {
        if let Some(step) = self.current_step_mut() {
            step.status = Paused;
            if let Some(ref r) = reason {
                step.error = Some(r.clone());
            }
        }
        self.status = Paused;
        self.in_flight = false;
        self.pause_after = false;
        self.error = reason;
    }

    fn build_handoff_prompt(&self, bot_id: &str) -> String {
        let mut sections = vec![format!(
            "Workflow step {}/{} · Owner: @{bot_id} · Team: {}",
            self.current + 1,
            self.members.len(),
            self.members
                .iter()
                .map(|m| format!("@{m}"))
                .collect::<Vec<_>>()
                .join(" → ")
        )];
        sections.push(format!("Task:\n{}", self.task));
        if self.current > 0 {
            let mut prior = Vec::new();
            for (idx, step) in self.steps.iter().take(self.current).enumerate() {
                let summary = step
                    .handoff_summary
                    .as_deref()
                    .or_else(|| self.outputs.get(idx).map(String::as_str))
                    .unwrap_or("(no output)");
                let mut line = format!("- Step {} (@{}): {}", idx + 1, step.member, summary);
                if !step.deliverables.is_empty() {
                    line.push_str(&format!(" [Verified files: {}]", step.deliverables.join(", ")));
                }
                if !step.missing_deliverables.is_empty() {
                    line.push_str(&format!(
                        " [Missing files: {}]",
                        step.missing_deliverables.join(", ")
                    ));
                }
                prior.push(line);
            }
            sections.push(format!("Prior step handoffs:\n{}", prior.join("\n")));
        }
        sections.push(
            "Build on earlier replies. Reply only as yourself. Never repeat or bypass a user-denied action.".to_string(),
        );
        sections.join("\n\n")
    }
}

fn lock(dir: &Path) -> Result<std::fs::File, CoreError> {
    BotStore::try_file_lock(&dir.join(".workflow.lock"))?
        .ok_or_else(|| invalid("Workflow busy. Try again."))
}

pub(crate) fn has_active_workflow(dir: &Path) -> Result<bool, CoreError> {
    Ok(Workflow::read(dir)?.is_some_and(|w| w.active()))
}

/// Deterministic crash reconciliation executed ONLY when `.turn.lock` is FREE (no active owner).
/// Returns `true` if `run` was mutated and must be persisted.
fn reconcile_workflow_locked(
    store: &BotStore,
    room: &Room,
    dir: &Path,
    run: &mut Workflow,
) -> Result<bool, CoreError> {
    if !run.active() {
        return Ok(false);
    }
    let key = run.key();
    let reply_id = format!("{key}_reply");

    if run.in_flight {
        let approvals = store.find_approvals_for_workflow(&room.id, &key).unwrap_or_default();
        if let Some(pending) = approvals
            .iter()
            .rev()
            .find(|a| a.status == QueuedApprovalStatus::Pending)
        {
            // Crash occurred between pending_approvals.json write and workflow.json WaitingApproval update.
            run.status = WaitingApproval;
            run.in_flight = false;
            run.pending_approval_id = Some(pending.request_id.clone());
            run.context_tag = pending.context_tag.clone();
            if let Some(step) = run.current_step_mut() {
                step.status = WaitingApproval;
            }
            return Ok(true);
        }
        if let Some(stuck) = approvals
            .iter()
            .rev()
            .find(|a| a.status == QueuedApprovalStatus::Approved)
        {
            run.interrupt(format!(
                "Action `{}` was approved and started before an interruption. Review the audit log and workspace before starting again.",
                stuck.tool
            ));
            return Ok(true);
        }
        if let Some(msg) = BotStore::load_history_at(dir)?.into_iter().find(|m| {
            m.id == reply_id
                && m.role == ChatRole::Assistant
                && m.room_bot_id.as_ref() == run.members.get(run.current)
        }) {
            run.advance(msg.content, StepOutcome::default());
            return Ok(true);
        }
        if let Some(exec) = approvals
            .iter()
            .rev()
            .find(|a| a.status == QueuedApprovalStatus::Executed)
        {
            run.interrupt(format!(
                "Approved action `{}` executed, but step continuation was interrupted. Review room history and audit log.",
                exec.tool
            ));
            return Ok(true);
        }
        if run.approved_tool {
            run.interrupt(
                "Interrupted after approved tool execution. Review the audit log before starting again."
                    .into(),
            );
            return Ok(true);
        }
        if let Some(denied) = approvals
            .iter()
            .rev()
            .find(|a| a.status == QueuedApprovalStatus::Denied)
        {
            run.pause(Some(format!(
                "Action `{}` was denied before interruption. Resume to continue without executing it.",
                denied.tool
            )));
            return Ok(true);
        }
        run.pause(Some(
            "Interrupted before reply completed. Resume to retry the unfinished step.".into(),
        ));
        return Ok(true);
    }

    if run.status == WaitingApproval {
        if let Some(ref req_id) = run.pending_approval_id.clone() {
            match store.get_queued_approval(req_id)? {
                Some(item) if item.status == QueuedApprovalStatus::Pending => {
                    // Valid pending approval survives restart verbatim!
                    return Ok(false);
                }
                Some(item) if item.status == QueuedApprovalStatus::Approved => {
                    run.interrupt(format!(
                        "Action `{}` was approved and started before an interruption. Review the audit log and workspace before starting again.",
                        item.tool
                    ));
                    return Ok(true);
                }
                Some(item) if item.status == QueuedApprovalStatus::Executed => {
                    if let Some(msg) = BotStore::load_history_at(dir)?.into_iter().find(|m| {
                        m.id == reply_id
                            && m.role == ChatRole::Assistant
                            && m.room_bot_id.as_ref() == run.members.get(run.current)
                    }) {
                        run.advance(msg.content, StepOutcome::default());
                    } else {
                        run.interrupt(format!(
                            "Approved action `{}` executed, but step continuation was interrupted. Review room history and audit log.",
                            item.tool
                        ));
                    }
                    return Ok(true);
                }
                Some(item) if item.status == QueuedApprovalStatus::Denied => {
                    run.pending_approval_id = None;
                    run.pause(Some(format!(
                        "Action `{}` was denied. Resume to continue without executing it.",
                        item.tool
                    )));
                    return Ok(true);
                }
                Some(item) if item.status == QueuedApprovalStatus::Failed => {
                    let msg = item
                        .execution_output
                        .unwrap_or_else(|| format!("Approved action `{}` failed.", item.tool));
                    run.fail(msg);
                    return Ok(true);
                }
                Some(_) => return Ok(false),
                None => {
                    run.interrupt(
                        "Pending approval record is missing. Review the audit log before starting again."
                            .into(),
                    );
                    return Ok(true);
                }
            }
        } else {
            // Legacy WaitingApproval without pending_approval_id
            if run.approved_tool {
                run.interrupt(
                    "Interrupted after approved tool execution. Review the audit log before starting again."
                        .into(),
                );
            } else {
                run.pause(Some(
                    "Interrupted before approval could be persisted. Resume to retry this step."
                        .into(),
                ));
            }
            return Ok(true);
        }
    }

    if let Err(e) = run.check_members(store, room) {
        run.fail(e.to_string());
        return Ok(true);
    }

    Ok(false)
}

impl BotStore {
    pub fn workflow(
        &self,
        id: &str,
        key: Option<&str>,
        control: Control,
    ) -> Result<Option<Workflow>, CoreError> {
        let (room, dir) = self.read_room(id)?;
        let (result, cancel_wf_id) = {
            let _guard = lock(&dir)?;
            let old = Workflow::read(&dir)?;
            if let Control::Start { members, task } = control {
                if old.is_some_and(|r| r.active()) {
                    return Err(invalid("Finish or cancel the current workflow first."));
                }
                let _turn = Self::try_file_lock(&dir.join(".turn.lock"))?
                    .ok_or_else(|| invalid("Room busy."))?;
                let now = now_rfc3339();
                let steps = members
                    .iter()
                    .map(|m| WorkflowStep::queued(m.clone()))
                    .collect();
                let max_total_turns =
                    (members.len() * MAX_TURNS_PER_STEP_DEFAULT).min(MAX_TOTAL_WORKFLOW_TURNS);
                let mut run = Workflow {
                    version: 1,
                    id: ChatMessage::new(ChatRole::User, String::new(), None, None).id,
                    members,
                    task,
                    current: 0,
                    outputs: vec![],
                    status: Queued,
                    in_flight: false,
                    error: None,
                    approved_tool: false,
                    pause_after: false,
                    pending_approval_id: None,
                    context_tag: None,
                    steps,
                    max_total_turns,
                    turns_used: 0,
                    resume_context: Vec::new(),
                    denied_signatures: Vec::new(),
                    step_remaining_turns: 0,
                    created_at: Some(now.clone()),
                    updated_at: Some(now),
                };
                run.validate()?;
                run.check_members(self, &room)?;
                run.save(&dir)?;
                return Ok(Some(run));
            }
            let Some(mut run) = old else { return Ok(None) };
            let can_cancel_interrupted =
                matches!(control, Control::Cancel) && run.status == Interrupted;
            if !matches!(control, Control::Read)
                && (key != Some(run.key().as_str()) || (!run.active() && !can_cancel_interrupted))
            {
                return Err(invalid("Workflow changed. Refresh the room."));
            }
            let mut cancel_wf_id = None;
            if matches!(control, Control::Read) {
                if !run.active() {
                    return Ok(Some(run));
                }
                // Active owner guard: NEVER reconcile while `.turn.lock` is legitimately held.
                let Some(_lease) = Self::try_file_lock(&dir.join(".turn.lock"))? else {
                    return Ok(Some(run));
                };
                if reconcile_workflow_locked(self, &room, &dir, &mut run)? {
                    run.save(&dir)?;
                }
                return Ok(Some(run));
            } else {
                match control {
                    Control::Pause if run.in_flight => run.pause_after = true,
                    Control::Pause if matches!(run.status, Queued | Running) => run.pause(None),
                    Control::Resume if run.pause_after => run.pause_after = false,
                    Control::Resume if run.status == Paused => {
                        run.check_members(self, &room)?;
                        run.status = Queued;
                        run.error = None;
                        if let Some(step) = run.current_step_mut() {
                            step.status = Queued;
                            step.error = None;
                        }
                    }
                    Control::Cancel => {
                        cancel_wf_id = Some(run.id.clone());
                        if let Some(step) = run.current_step_mut() {
                            step.status = Cancelled;
                            step.finished_at = Some(now_rfc3339());
                        }
                        run.status = Cancelled;
                        run.in_flight = false;
                        run.pause_after = false;
                        run.pending_approval_id = None;
                        run.context_tag = None;
                        run.resume_context.clear();
                    }
                    Control::Fail { reason }
                        if !run.in_flight && matches!(run.status, Queued | Running) =>
                    {
                        run.fail(reason)
                    }
                    _ => return Err(invalid("Invalid workflow transition.")),
                }
                run.save(&dir)?;
            }
            (run, cancel_wf_id)
        };

        // Release `.workflow.lock` BEFORE acquiring `.pending_approvals.lock` (strict lock ordering).
        if let Some(wf_id) = cancel_wf_id {
            if let Ok(cancelled_items) = self.cancel_pending_approvals_for_workflow(&room.id, &wf_id)
            {
                for item in cancelled_items {
                    let entry = AuditEntry::new(
                        item.bot_id,
                        item.tool,
                        item.arguments_preview,
                        item.risk_level,
                        ApprovalOutcome::Blocked,
                        "cancelled".to_string(),
                        "Cancelled with workflow.".to_string(),
                    );
                    let _ = self.append_audit_entry(&entry.bot_id, &entry);
                }
            }
        }
        Ok(Some(result))
    }

    /// Reads and reconciles workflows only for rooms that actually have a `workflow.json`.
    pub fn list_rooms_with_workflows(&self) -> Result<Vec<(Room, Workflow)>, CoreError> {
        let root = self.data_dir().join("rooms");
        if !root.exists() {
            return Ok(Vec::new());
        }
        let listed = self.list_rooms()?;
        let mut out = Vec::new();
        for room in listed.rooms {
            let dir = root.join(&room.id);
            if !dir.join("workflow.json").exists() {
                continue;
            }
            let Ok(_wf_guard) = lock(&dir) else {
                continue;
            };
            let Ok(Some(mut wf)) = Workflow::read(&dir) else {
                continue;
            };
            if wf.active() {
                if let Ok(Some(_lease)) = Self::try_file_lock(&dir.join(".turn.lock")) {
                    if let Ok(true) = reconcile_workflow_locked(self, &room, &dir, &mut wf) {
                        let _ = wf.save(&dir);
                    }
                }
            }
            out.push((room, wf));
        }
        Ok(out)
    }

    /// Clean-exit checkpoint for desktop shutdown (`RunEvent::Exit`).
    /// Active local `Queued`/`Running` workflows with no uncertain approved side effect become
    /// `Paused` for manual Resume; `WaitingApproval` and `Interrupted` are preserved verbatim.
    pub fn checkpoint_running_local_workflows_for_exit(&self) -> Result<usize, CoreError> {
        let root = self.data_dir().join("rooms");
        if !root.exists() {
            return Ok(0);
        }
        let listed = self.list_rooms()?;
        let mut paused_count = 0usize;
        for room in listed.rooms {
            let dir = root.join(&room.id);
            if !dir.join("workflow.json").exists() {
                continue;
            }
            let Ok(_wf_guard) = lock(&dir) else {
                continue;
            };
            let Ok(Some(mut wf)) = Workflow::read(&dir) else {
                continue;
            };
            if !matches!(wf.status, Queued | Running) {
                continue;
            }
            let member_is_local = wf
                .members
                .get(wf.current)
                .and_then(|id| self.get_bot(id).ok())
                .and_then(|b| b.config)
                .is_some_and(|c| c.execution_target == ExecutionTarget::Local);
            if !member_is_local {
                continue;
            }
            let Ok(Some(_lease)) = Self::try_file_lock(&dir.join(".turn.lock")) else {
                continue;
            };
            if wf.approved_tool && wf.in_flight {
                wf.interrupt(
                    "Application exited after approved tool execution. Review the audit log before starting again."
                        .into(),
                );
            } else {
                wf.pause(Some(
                    "Paused on application exit. Resume when ready.".into(),
                ));
            }
            wf.save(&dir)?;
            paused_count += 1;
        }
        Ok(paused_count)
    }

    pub fn begin_workflow_turn(
        &self,
        id: &str,
        key: &str,
        bot: BotDetails,
        prompt: &mut ChatMessage,
    ) -> Result<(RoomTurn, PreparedContext), CoreError> {
        let (room, dir) = self.read_room(id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != key
            || !matches!(run.status, Queued | Running)
            || run.in_flight
            || run.members.get(run.current) != Some(&bot.id)
        {
            return Err(invalid("Stale or duplicate workflow step."));
        }
        run.check_members(self, &room)?;
        let lease =
            Self::try_file_lock(&dir.join(".turn.lock"))?.ok_or_else(|| invalid("Room busy."))?;
        let mut history = Self::load_history_at(&dir)?;
        let task = run.build_handoff_prompt(&bot.id);
        *prompt = ChatMessage::new(ChatRole::User, task, None, None);
        prompt.id = format!("{key}_prompt");
        prompt.room_bot_id = Some(bot.id.clone());
        let now = now_rfc3339();
        run.status = Running;
        run.in_flight = true;
        run.error = None;
        if let Some(step) = run.current_step_mut() {
            step.status = Running;
            if step.started_at.is_none() {
                step.started_at = Some(now);
            }
            step.error = None;
        }
        run.save(&dir)?;
        if !history.iter().any(|m| m.id == prompt.id) {
            Self::append_history_at(&dir, prompt)?;
        }
        history.retain(|m| m.id != prompt.id);
        history.push(prompt.clone());
        let bot_id = bot.id.clone();
        let context = room.context(bot, history);
        Ok((
            RoomTurn {
                room,
                bot_id,
                _lock: lease,
                workflow: Some(key.into()),
            },
            context,
        ))
    }

    pub(crate) fn read_workflow_snapshot(&self, room_id: &str) -> Result<Option<Workflow>, CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        Workflow::read(&dir)
    }

    pub(crate) fn checkpoint_workflow_pinned_route(
        &self,
        room_id: &str,
        key: &str,
        route: crate::routing::PinnedModelRoute,
    ) -> Result<(), CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != key || !run.active() {
            return Err(CoreError::Cancelled);
        }
        if let Some(step) = run.current_step_mut() {
            step.pinned_route = Some(route);
        }
        run.save(&dir)?;
        Ok(())
    }

    pub(crate) fn checkpoint_workflow_waiting_approval(
        &self,
        room_id: &str,
        key: &str,
        request_id: String,
        context_tag: String,
        resume_context: Vec<ProviderMessage>,
        step_remaining_turns: usize,
        turns_delta: usize,
        tool_calls_delta: usize,
    ) -> Result<Workflow, CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != key || !run.active() {
            return Err(CoreError::Cancelled);
        }
        run.status = WaitingApproval;
        run.in_flight = false;
        run.pending_approval_id = Some(request_id);
        run.context_tag = Some(context_tag);
        run.resume_context = bound_resume_context(resume_context);
        run.step_remaining_turns = step_remaining_turns;
        run.turns_used = run.turns_used.saturating_add(turns_delta);
        if let Some(step) = run.current_step_mut() {
            step.status = WaitingApproval;
            step.tool_calls_count += tool_calls_delta;
        }
        run.save(&dir)?;
        Ok(run)
    }

    pub(crate) fn checkpoint_workflow_pause(
        &self,
        room_id: &str,
        key: &str,
        reason: String,
        turns_delta: usize,
        tool_calls_delta: usize,
    ) -> Result<Workflow, CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != key || !run.active() {
            return Err(CoreError::Cancelled);
        }
        run.turns_used = run.turns_used.saturating_add(turns_delta);
        run.pending_approval_id = None;
        run.context_tag = None;
        run.resume_context.clear();
        if let Some(step) = run.current_step_mut() {
            step.tool_calls_count += tool_calls_delta;
        }
        run.pause(Some(reason));
        run.save(&dir)?;
        Ok(run)
    }

    pub(crate) fn checkpoint_workflow_after_approval(
        &self,
        room_id: &str,
        key: &str,
        approved_executed: bool,
        denied_sigs: Vec<String>,
        feedback_msg: ProviderMessage,
    ) -> Result<Workflow, CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != key || run.status != WaitingApproval {
            return Err(CoreError::Cancelled);
        }
        run.pending_approval_id = None;
        run.context_tag = None;
        run.approved_tool |= approved_executed;
        for sig in denied_sigs {
            if !run.denied_signatures.contains(&sig) {
                run.denied_signatures.push(sig);
            }
        }
        run.resume_context.push(feedback_msg);
        run.resume_context = bound_resume_context(std::mem::take(&mut run.resume_context));
        run.status = Running;
        run.in_flight = false;
        run.error = None;
        if let Some(step) = run.current_step_mut() {
            step.status = Running;
            step.error = None;
        }
        run.save(&dir)?;
        Ok(run)
    }

    pub(crate) fn mark_workflow_cancelled_step_exit(
        &self,
        room_id: &str,
        key: &str,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        let (_, dir) = self.read_room(room_id)?;
        let _guard = lock(&dir)?;
        let Some(mut run) = Workflow::read(&dir)? else {
            return Ok(());
        };
        if run.key() != key {
            return Ok(());
        }
        run.in_flight = false;
        run.resume_context.clear();
        if run.status != Cancelled {
            if run.approved_tool {
                run.interrupt(reason.unwrap_or_else(|| {
                    "Interrupted after approved tool execution. Review the audit log.".into()
                }));
            } else {
                run.pause(Some(reason.unwrap_or_else(|| {
                    "Paused on cancellation/exit. Resume when ready.".into()
                })));
            }
        }
        run.save(&dir)
    }
}

impl RoomTurn {
    fn update_run(
        &self,
        store: &BotStore,
        change: impl FnOnce(&mut Workflow) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        let Some(key) = &self.workflow else {
            return Ok(());
        };
        let (_, dir) = store.read_room(&self.room.id)?;
        let _guard = lock(&dir)?;
        let mut run = Workflow::read(&dir)?.ok_or_else(|| invalid("Missing workflow."))?;
        if run.key() != *key || !run.in_flight || !run.active() {
            return Err(CoreError::Cancelled);
        }
        change(&mut run)?;
        run.save(&dir)
    }

    pub fn workflow_approval(
        &self,
        store: &BotStore,
        approved: Option<bool>,
    ) -> Result<(), CoreError> {
        self.update_run(store, |run| {
            if run.status == Paused {
                return Err(invalid("Paused before tool approval."));
            }
            run.status = if approved.is_none() {
                WaitingApproval
            } else {
                Running
            };
            run.approved_tool |= approved == Some(true);
            Ok(())
        })
    }

    pub fn finish_workflow(
        &self,
        store: &BotStore,
        msg: Option<&mut ChatMessage>,
        status: Status,
    ) -> Result<ContextBudget, CoreError> {
        self.finish_workflow_detailed(store, msg, status, StepOutcome::default())
    }

    pub fn finish_workflow_detailed(
        &self,
        store: &BotStore,
        mut msg: Option<&mut ChatMessage>,
        status: Status,
        outcome: StepOutcome,
    ) -> Result<ContextBudget, CoreError> {
        let mut budget = None;
        self.update_run(store, |run| {
            if status == Completed {
                if let Some(m) = msg.as_mut() {
                    m.id = format!("{}_reply", run.key());
                }
            }
            budget = Some(self.finish(store, msg.as_deref_mut())?);
            match (status, msg) {
                (Completed, Some(m)) => run.advance(m.content.clone(), outcome),
                (Cancelled, _) => {
                    if let Some(step) = run.current_step_mut() {
                        step.status = Cancelled;
                        step.finished_at = Some(now_rfc3339());
                    }
                    run.status = Cancelled;
                    run.in_flight = false;
                    run.pending_approval_id = None;
                    run.context_tag = None;
                    run.resume_context.clear();
                }
                (Paused, _) => {
                    run.pause(outcome.error);
                    run.turns_used = run.turns_used.saturating_add(outcome.turns_used);
                    run.resume_context.clear();
                }
                _ => run.fail(
                    outcome
                        .error
                        .unwrap_or_else(|| "Step failed or produced no reply.".into()),
                ),
            }
            Ok(())
        })?;
        budget.ok_or_else(|| invalid("Missing workflow turn."))
    }
}
