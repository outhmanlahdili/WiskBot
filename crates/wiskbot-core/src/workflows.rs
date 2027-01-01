//! A fixed plan. The room turn lock is also the live lease for an in-flight step.
use crate::{
    rooms::{Room, RoomTurn},
    storage::{read_optional_string_bounded, write_string_safely},
    *,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

const MAX: usize = 8;
const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    WaitingApproval,
    Paused,
    Completed,
    Failed,
    Cancelled,
}
use Status::*;

#[derive(Debug, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub members: Vec<String>,
    pub task: String,
    pub current: usize,
    pub outputs: Vec<String>,
    pub status: Status,
    pub in_flight: bool,
    pub error: Option<String>,
    approved_tool: bool,
    pub pause_after: bool,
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

impl Workflow {
    pub(crate) fn key(&self) -> String {
        format!("{}_{}", self.id, self.current)
    }
    fn active(&self) -> bool {
        matches!(self.status, Running | WaitingApproval | Paused)
    }
    fn validate(&self) -> Result<(), CoreError> {
        if !(2..=MAX).contains(&self.members.len())
            || self.members.iter().collect::<HashSet<_>>().len() != self.members.len()
            || self.task.trim().is_empty()
            || self.task.len() > 8000
            || self.current != self.outputs.len()
            || self.current > self.members.len()
            || (self.status == Completed) != (self.current == self.members.len())
            || (self.status == WaitingApproval && !self.in_flight)
        {
            return Err(invalid("Choose 2–8 different members and a task of up to 8000 bytes. Check workflow.json for invalid progress."));
        }
        Ok(())
    }
    fn read(dir: &Path) -> Result<Option<Self>, CoreError> {
        let Some(json) = read_optional_string_bounded(&dir.join("workflow.json"), LIMIT)? else {
            return Ok(None);
        };
        let run: Self = serde_json::from_str(&json).map_err(|e| CoreError::InvalidJson {
            file: "workflow.json".into(),
            message: e.to_string(),
        })?;
        run.validate()?;
        Ok(Some(run))
    }
    fn save(&self, dir: &Path) -> Result<(), CoreError> {
        self.validate()?;
        let json = serde_json::to_string_pretty(self).map_err(|e| invalid(&e.to_string()))?;
        if json.len() > LIMIT {
            return Err(invalid("Workflow output too large."));
        }
        write_string_safely(&dir.join("workflow.json"), &json)
    }
    fn check_members(&self, store: &BotStore, room: &Room) -> Result<(), CoreError> {
        for id in &self.members {
            if !room.members.contains(id) || !store.get_bot(id).is_ok_and(|b| b.config.is_some()) {
                return Err(invalid(&format!("Unavailable room member @{id}.")));
            }
        }
        Ok(())
    }
    fn advance(&mut self, text: String) {
        self.outputs.push(text);
        self.current += 1;
        self.in_flight = false;
        self.approved_tool = false;
        if self.current == self.members.len() {
            self.status = Completed;
        } else if self.pause_after {
            self.status = Paused;
        }
        self.pause_after = false;
    }
    fn fail(&mut self, reason: String) {
        self.status = Failed;
        self.error = Some(reason);
        self.in_flight = false;
    }
}

fn lock(dir: &Path) -> Result<std::fs::File, CoreError> {
    BotStore::try_file_lock(&dir.join(".workflow.lock"))?
        .ok_or_else(|| invalid("Workflow busy. Try again."))
}

pub(crate) fn has_active_workflow(dir: &Path) -> Result<bool, CoreError> {
    Ok(Workflow::read(dir)?.is_some_and(|w| w.active()))
}

impl BotStore {
    pub fn workflow(
        &self,
        id: &str,
        key: Option<&str>,
        control: Control,
    ) -> Result<Option<Workflow>, CoreError> {
        let (room, dir) = self.read_room(id)?;
        let _guard = lock(&dir)?;
        let old = Workflow::read(&dir)?;
        if let Control::Start { members, task } = control {
            if old.is_some_and(|r| r.active()) {
                return Err(invalid("Finish the current workflow first."));
            }
            let _turn = Self::try_file_lock(&dir.join(".turn.lock"))?
                .ok_or_else(|| invalid("Room busy."))?;
            let run = Workflow {
                id: ChatMessage::new(ChatRole::User, String::new(), None, None).id,
                members,
                task,
                current: 0,
                outputs: vec![],
                status: Running,
                in_flight: false,
                error: None,
                approved_tool: false,
                pause_after: false,
            };
            run.validate()?;
            run.check_members(self, &room)?;
            run.save(&dir)?;
            return Ok(Some(run));
        }
        let Some(mut run) = old else { return Ok(None) };
        if !matches!(control, Control::Read) && (key != Some(run.key().as_str()) || !run.active()) {
            return Err(invalid("Workflow changed. Refresh the room."));
        }
        if matches!(control, Control::Read) {
            if !run.active() {
                return Ok(Some(run));
            }
            if run.in_flight {
                let Some(_lease) = Self::try_file_lock(&dir.join(".turn.lock"))? else {
                    return Ok(Some(run));
                };
                // A crash may separate transcript append and checkpoint replacement.
                let reply = format!("{}_reply", run.key());
                if let Some(msg) = Self::load_history_at(&dir)?.into_iter().find(|m| {
                    m.id == reply
                        && m.role == ChatRole::Assistant
                        && m.room_bot_id.as_ref() == run.members.get(run.current)
                }) {
                    run.advance(msg.content);
                } else if run.approved_tool {
                    run.fail("Interrupted after tool approval. Check the audit log before starting again.".into());
                } else {
                    run.in_flight = false;
                    run.pause_after = false;
                    run.status = Paused;
                    run.error = Some("Interrupted. Resume to retry the unfinished reply.".into());
                }
            } else if let Err(e) = run.check_members(self, &room) {
                run.fail(e.to_string());
            } else {
                return Ok(Some(run));
            }
        } else {
            match control {
                Control::Pause if run.in_flight => run.pause_after = true,
                Control::Pause if run.status == Running => run.status = Paused,
                Control::Resume if run.pause_after => run.pause_after = false,
                Control::Resume if run.status == Paused => {
                    run.check_members(self, &room)?;
                    run.status = Running;
                    run.error = None;
                }
                Control::Cancel => {
                    run.status = Cancelled;
                    run.in_flight = false;
                }
                Control::Fail { reason } if !run.in_flight && run.status == Running => {
                    run.fail(reason)
                }
                _ => return Err(invalid("Invalid workflow transition.")),
            }
        }
        run.save(&dir)?;
        Ok(Some(run))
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
            || run.status != Running
            || run.in_flight
            || run.members.get(run.current) != Some(&bot.id)
        {
            return Err(invalid("Stale or duplicate workflow step."));
        }
        run.check_members(self, &room)?;
        let lease =
            Self::try_file_lock(&dir.join(".turn.lock"))?.ok_or_else(|| invalid("Room busy."))?;
        let mut history = Self::load_history_at(&dir)?;
        let task = format!(
            "Workflow step {}/{} · {}\n{}\nBuild on earlier replies. Reply as yourself only.",
            run.current + 1,
            run.members.len(),
            run.members.join(" → "),
            run.task
        );
        *prompt = ChatMessage::new(ChatRole::User, task, None, None);
        prompt.id = format!("{key}_prompt");
        prompt.room_bot_id = Some(bot.id.clone());
        run.in_flight = true;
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
        mut msg: Option<&mut ChatMessage>,
        status: Status,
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
                (Completed, Some(m)) => run.advance(m.content.clone()),
                (Cancelled, _) => {
                    run.status = Cancelled;
                    run.in_flight = false;
                }
                _ => run.fail("Step failed or produced no reply.".into()),
            }
            Ok(())
        })?;
        budget.ok_or_else(|| invalid("Missing workflow turn."))
    }
}
