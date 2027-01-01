use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::models::now_rfc3339;
use crate::storage::{
    read_optional_string_bounded, with_file_lock, write_string_safely, BotStore,
};
use crate::tools::{ToolCall, ToolRiskLevel};
use crate::validation::{reject_symlink_or_reparse, validate_bot_id};

pub const PENDING_APPROVALS_FILE: &str = "pending_approvals.json";
const APPROVALS_LOCK_FILE: &str = ".pending_approvals.lock";
const MAX_QUEUE_BYTES: usize = 4 * 1024 * 1024; // 4 MiB safety cap
const MAX_QUEUED_ITEMS: usize = 200;
const MAX_REQUEST_ID_LEN: usize = 80;
const MAX_WORKFLOW_KEY_LEN: usize = 120;

/// Strictly validates a workflow step key (`<workflow_id>_<step_index>`).
pub fn validate_workflow_key(key: &str) -> Result<(), CoreError> {
    if key.is_empty() || key.len() > MAX_WORKFLOW_KEY_LEN {
        return Err(CoreError::Validation(
            "Workflow key must be 1..=120 characters".to_string(),
        ));
    }
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(CoreError::Validation(
            "Workflow key may only contain ASCII letters, digits, '_', and '-'".to_string(),
        ));
    }
    Ok(())
}

static QUEUED_APPROVAL_SEQ: AtomicU64 = AtomicU64::new(1);

/// Strictly validates a queued approval `request_id` to prevent URL path traversal or injection.
pub fn validate_request_id(request_id: &str) -> Result<(), CoreError> {
    if request_id.is_empty() || request_id.len() > MAX_REQUEST_ID_LEN {
        return Err(CoreError::Validation(
            "Approval request_id must be 1..=80 characters".to_string(),
        ));
    }
    if !request_id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(CoreError::Validation(
            "Approval request_id may only contain lowercase letters, digits, '_', and '-'"
                .to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueuedApprovalStatus {
    Pending,
    Approved,
    Denied,
    Executed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedApproval {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    pub request_id: String,
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<crate::ExecutionTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<crate::run_state::Trigger>,
    /// Non-secret model route pinned when this approval was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_route: Option<crate::routing::PinnedModelRoute>,
    pub tool_call: ToolCall,
    pub tool: String,
    pub arguments_preview: String,
    pub risk_level: ToolRiskLevel,
    pub status: QueuedApprovalStatus,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_output: Option<String>,
}

impl QueuedApproval {
    pub fn new(
        bot_id: String,
        routine_id: Option<String>,
        routine_name: Option<String>,
        tool_call: ToolCall,
    ) -> Self {
        let seq = QUEUED_APPROVAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let millis = chrono::Utc::now().timestamp_millis();
        let pid = std::process::id();
        let tool = tool_call.name().to_string();
        let arguments_preview = tool_call.arguments_preview();
        let risk_level = tool_call.risk_level();

        Self {
            sandbox: false,
            run_id: None,
            room_id: None,
            workflow_key: None,
            context_tag: None,
            execution_target: None,
            trigger: None,
            pinned_route: None,
            request_id: format!("qappr_{millis}_{pid}_{seq}"),
            bot_id,
            routine_id,
            routine_name,
            tool_call,
            tool,
            arguments_preview,
            risk_level,
            status: QueuedApprovalStatus::Pending,
            created_at: now_rfc3339(),
            resolved_at: None,
            execution_output: None,
        }
    }

    /// Re-derives display and risk fields directly from `tool_call` so tampered disk preview
    /// strings can never spoof the Approval Card or audit log.
    fn sanitize_from_tool_call(&mut self) -> Result<(), CoreError> {
        validate_request_id(&self.request_id)?;
        validate_bot_id(&self.bot_id)?;
        if let Some(ref rid) = self.room_id {
            validate_bot_id(rid)?;
        }
        if let Some(ref key) = self.workflow_key {
            validate_workflow_key(key)?;
        }
        self.tool_call.validate()?;
        self.tool = self.tool_call.name().to_string();
        self.arguments_preview = self.tool_call.arguments_preview();
        self.risk_level = self.tool_call.risk_level();
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ApprovalQueueFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    items: Vec<QueuedApproval>,
}

fn default_version() -> u32 {
    1
}

impl BotStore {
    fn pending_approvals_path(&self) -> std::path::PathBuf {
        self.data_dir().join(PENDING_APPROVALS_FILE)
    }

    fn approvals_lock_path(&self) -> std::path::PathBuf {
        self.data_dir().join(APPROVALS_LOCK_FILE)
    }

    fn load_queued_approvals_unlocked(&self) -> Result<Vec<QueuedApproval>, CoreError> {
        let path = self.pending_approvals_path();
        reject_symlink_or_reparse(&path)?;

        let Some(raw) = read_optional_string_bounded(&path, MAX_QUEUE_BYTES)? else {
            return Ok(Vec::new());
        };

        let parsed: ApprovalQueueFile =
            serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
                file: PENDING_APPROVALS_FILE.to_string(),
                message: e.to_string(),
            })?;

        if parsed.version != 1 {
            return Err(CoreError::Validation(
                "Unsupported approval queue version".into(),
            ));
        }
        let mut items = parsed.items;
        let mut ids = std::collections::HashSet::new();
        for item in &mut items {
            item.sanitize_from_tool_call()?;
            if !ids.insert(item.request_id.clone()) {
                return Err(CoreError::Validation(
                    "Duplicate approval request ID".into(),
                ));
            }
        }
        Ok(items)
    }

    /// Loads all queued approval records from `<data_dir>/pending_approvals.json`,
    /// re-deriving display/risk fields from `tool_call` to prevent preview spoofing.
    pub fn load_queued_approvals(&self) -> Result<Vec<QueuedApproval>, CoreError> {
        with_file_lock(&self.approvals_lock_path(), || {
            self.load_queued_approvals_unlocked()
        })
    }

    /// Returns only currently pending approvals, optionally filtered by `bot_id`.
    pub fn load_pending_approvals(
        &self,
        bot_id: Option<&str>,
    ) -> Result<Vec<QueuedApproval>, CoreError> {
        if let Some(id) = bot_id {
            validate_bot_id(id)?;
        }

        let items = self.load_queued_approvals()?;
        Ok(items
            .into_iter()
            .filter(|item| {
                item.status == QueuedApprovalStatus::Pending
                    && bot_id.map(|id| item.bot_id == id).unwrap_or(true)
            })
            .collect())
    }

    /// Looks up a single queued approval by `request_id`.
    pub fn get_queued_approval(
        &self,
        request_id: &str,
    ) -> Result<Option<QueuedApproval>, CoreError> {
        validate_request_id(request_id)?;
        let items = self.load_queued_approvals()?;
        Ok(items.into_iter().find(|i| i.request_id == request_id))
    }

    /// Returns approvals stuck in `Approved` (claimed, outcome uncertain until terminal update).
    pub fn load_uncertain_approvals(
        &self,
        bot_id: Option<&str>,
    ) -> Result<Vec<QueuedApproval>, CoreError> {
        if let Some(id) = bot_id {
            validate_bot_id(id)?;
        }
        let items = self.load_queued_approvals()?;
        Ok(items
            .into_iter()
            .filter(|i| {
                i.status == QueuedApprovalStatus::Approved
                    && bot_id.map(|id| i.bot_id == id).unwrap_or(true)
            })
            .collect())
    }

    /// Returns all queue records matching a specific bot routine run.
    pub fn find_approvals_for_run(
        &self,
        bot_id: &str,
        routine_id: &str,
        run_id: &str,
    ) -> Result<Vec<QueuedApproval>, CoreError> {
        validate_bot_id(bot_id)?;
        let items = self.load_queued_approvals()?;
        Ok(items
            .into_iter()
            .filter(|i| {
                i.bot_id == bot_id
                    && i.routine_id.as_deref() == Some(routine_id)
                    && i.run_id.as_deref() == Some(run_id)
            })
            .collect())
    }

    /// Returns all queue records matching a specific room workflow step.
    pub fn find_approvals_for_workflow(
        &self,
        room_id: &str,
        workflow_key: &str,
    ) -> Result<Vec<QueuedApproval>, CoreError> {
        validate_bot_id(room_id)?;
        validate_workflow_key(workflow_key)?;
        let items = self.load_queued_approvals()?;
        Ok(items
            .into_iter()
            .filter(|i| {
                i.room_id.as_deref() == Some(room_id)
                    && i.workflow_key.as_deref() == Some(workflow_key)
            })
            .collect())
    }

    /// Atomically invalidates all unresolved `Pending` approvals belonging to a cancelled workflow.
    pub fn cancel_pending_approvals_for_workflow(
        &self,
        room_id: &str,
        workflow_id: &str,
    ) -> Result<Vec<QueuedApproval>, CoreError> {
        validate_bot_id(room_id)?;
        let prefix = format!("{workflow_id}_");
        let path = self.pending_approvals_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            let mut cancelled = Vec::new();
            let now = now_rfc3339();
            for item in &mut items {
                if item.status == QueuedApprovalStatus::Pending
                    && item.room_id.as_deref() == Some(room_id)
                    && item
                        .workflow_key
                        .as_deref()
                        .is_some_and(|k| k.starts_with(&prefix))
                {
                    item.status = QueuedApprovalStatus::Denied;
                    item.resolved_at = Some(now.clone());
                    item.execution_output = Some("Cancelled with workflow.".to_string());
                    cancelled.push(item.clone());
                }
            }
            if !cancelled.is_empty() {
                self.save_approval_queue(&items)?;
            }
            Ok(cancelled)
        })
    }

    /// Appends a new headless pending approval into `<data_dir>/pending_approvals.json` atomically.
    /// Fails closed if the existing queue file is corrupt instead of silently wiping queued items.
    pub fn enqueue_approval(&self, mut item: QueuedApproval) -> Result<QueuedApproval, CoreError> {
        item.sanitize_from_tool_call()?;

        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            if items.iter().any(|i| i.request_id == item.request_id) {
                return Err(CoreError::Validation(
                    "Duplicate approval request ID".into(),
                ));
            }
            items.push(item.clone());
            // Leave room for the claim and terminal status even when the queue is near full.
            while items.len() > MAX_QUEUED_ITEMS
                || Self::encode_queue(&items)?.len() > MAX_QUEUE_BYTES - 65536
            {
                let Some(index) = items.iter().position(|i| {
                    !matches!(
                        i.status,
                        QueuedApprovalStatus::Pending | QueuedApprovalStatus::Approved
                    )
                }) else {
                    return Err(CoreError::Validation(
                        "Approval queue full. Review pending actions before retrying.".into(),
                    ));
                };
                items.remove(index);
            }
            self.save_approval_queue(&items)?;
            Ok(item)
        })
    }

    /// Atomically claims a `Pending` approval (`Pending -> Approved`) under cross-process lock
    /// while verifying `bot_id` ownership, preventing concurrent double-execution (TOCTOU) and
    /// cross-bot approval confusion.
    pub fn claim_pending_approval(
        &self,
        request_id: &str,
        expected_bot_id: &str,
    ) -> Result<QueuedApproval, CoreError> {
        self.claim_checked(request_id, expected_bot_id, None)
    }

    pub(crate) fn claim_checked(
        &self,
        request_id: &str,
        expected_bot_id: &str,
        expected: Option<&QueuedApproval>,
    ) -> Result<QueuedApproval, CoreError> {
        validate_request_id(request_id)?;
        validate_bot_id(expected_bot_id)?;

        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            let Some(target) = items.iter_mut().find(|i| i.request_id == request_id) else {
                return Err(CoreError::Validation(format!(
                    "Queued approval '{request_id}' was not found"
                )));
            };

            if expected.is_some_and(|item| item != target) {
                return Err(CoreError::Validation(
                    "Pending action changed during review".into(),
                ));
            }
            if target.bot_id != expected_bot_id {
                return Err(CoreError::Validation(
                    "Queued approval does not belong to the specified bot".to_string(),
                ));
            }
            if target.status != QueuedApprovalStatus::Pending {
                return Err(CoreError::Validation(format!(
                    "Queued approval '{request_id}' has already been claimed or resolved ({:?})",
                    target.status
                )));
            }

            target.status = QueuedApprovalStatus::Approved;
            let claimed = target.clone();
            self.save_approval_queue(&items)?;
            Ok(claimed)
        })
    }

    /// Updates an existing queued approval's status and execution output atomically.
    pub fn update_queued_approval(
        &self,
        request_id: &str,
        status: QueuedApprovalStatus,
        execution_output: Option<String>,
    ) -> Result<QueuedApproval, CoreError> {
        validate_request_id(request_id)?;

        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            let Some(target) = items.iter_mut().find(|i| i.request_id == request_id) else {
                return Err(CoreError::Validation(format!(
                    "Queued approval '{request_id}' was not found"
                )));
            };

            target.status = status;
            target.resolved_at = Some(now_rfc3339());
            target.execution_output = execution_output;
            let updated = target.clone();

            self.save_approval_queue(&items)?;
            Ok(updated)
        })
    }

    /// Removes pending/queued approvals belonging to a deleted bot.
    pub fn remove_queued_approvals_for_bot(&self, bot_id: &str) -> Result<(), CoreError> {
        validate_bot_id(bot_id)?;
        let path = self.pending_approvals_path();
        if !path.exists() {
            return Ok(());
        }
        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            let before = items.len();
            items.retain(|i| i.bot_id != bot_id);
            if items.len() != before {
                self.save_approval_queue(&items)?;
            }
            Ok(())
        })
    }

    fn encode_queue(items: &[QueuedApproval]) -> Result<String, CoreError> {
        let payload = ApprovalQueueFile {
            version: 1,
            items: items.to_vec(),
        };
        let pretty = serde_json::to_string_pretty(&payload).map_err(|e| CoreError::InvalidJson {
            file: PENDING_APPROVALS_FILE.to_string(),
            message: e.to_string(),
        })?;
        Ok(format!("{pretty}\n"))
    }

    fn save_approval_queue(&self, items: &[QueuedApproval]) -> Result<(), CoreError> {
        let mut compact = items.to_vec();
        let mut text = Self::encode_queue(&compact)?;
        if text.len() > MAX_QUEUE_BYTES {
            // Execution outputs also live in history. Never sacrifice pending work for them.
            for item in &mut compact {
                if item.resolved_at.is_some() {
                    item.execution_output = None;
                }
            }
            text = Self::encode_queue(&compact)?;
        }
        if text.len() > MAX_QUEUE_BYTES {
            return Err(CoreError::Validation(
                "Approval queue exceeds the 4 MiB limit".into(),
            ));
        }
        write_string_safely(&self.pending_approvals_path(), &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn saturation_preserves_all_unresolved_items() {
        let dir = tempdir().unwrap();
        let store = BotStore::new(dir.path().into());
        let make = || {
            QueuedApproval::new(
                "wisk".into(),
                None,
                None,
                ToolCall::RunCommand {
                    command: "echo hi".into(),
                },
            )
        };
        let pending: Vec<_> = (0..MAX_QUEUED_ITEMS).map(|_| make()).collect();
        store.save_approval_queue(&pending).unwrap();
        assert!(store.enqueue_approval(make()).is_err());
        assert_eq!(store.load_pending_approvals(None).unwrap(), pending);
        store
            .update_queued_approval(&pending[0].request_id, QueuedApprovalStatus::Denied, None)
            .unwrap();
        store.enqueue_approval(make()).unwrap();
        assert_eq!(
            store.load_pending_approvals(None).unwrap().len(),
            MAX_QUEUED_ITEMS
        );
    }

    #[test]
    fn enqueue_claim_replay_block_and_preview_sanitization() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        assert!(store.load_pending_approvals(None).expect("empty").is_empty());

        let item1 = QueuedApproval::new(
            "wisk".to_string(),
            Some("r-daily".to_string()),
            Some("Daily Summary".to_string()),
            ToolCall::WriteFile {
                path: "summary.md".to_string(),
                content: "# Summary\nAll good.".to_string(),
            },
        );
        let saved1 = store.enqueue_approval(item1).expect("enqueue 1");

        // Tamper with outer preview, tool, and risk fields on disk; load must re-derive all of
        // them directly from `tool_call`.
        let path = dir.path().join(PENDING_APPROVALS_FILE);
        let raw = std::fs::read_to_string(&path).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        json["items"][0]["tool"] = serde_json::json!("read_file");
        json["items"][0]["arguments_preview"] = serde_json::json!("spoofed safe preview");
        json["items"][0]["risk_level"] = serde_json::json!("low");
        std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
        let loaded = store
            .get_queued_approval(&saved1.request_id)
            .unwrap()
            .unwrap();
        assert_eq!(loaded.tool, "write_file");
        assert_eq!(loaded.risk_level, ToolRiskLevel::High);
        assert!(loaded.arguments_preview.contains("summary.md"));

        // Cross-bot claim must fail.
        assert!(store.claim_pending_approval(&saved1.request_id, "code").is_err());

        // First claim transitions Pending -> Approved; second claim fails (prevents double-exec).
        let claimed = store
            .claim_pending_approval(&saved1.request_id, "wisk")
            .expect("claim 1");
        assert_eq!(claimed.status, QueuedApprovalStatus::Approved);
        assert!(store.claim_pending_approval(&saved1.request_id, "wisk").is_err());

        // Corrupt queue file must fail closed on enqueue instead of wiping.
        std::fs::write(&path, "{ broken queue").unwrap();
        let extra = QueuedApproval::new(
            "wisk".to_string(),
            None,
            None,
            ToolCall::RunCommand {
                command: "echo hi".to_string(),
            },
        );
        assert!(matches!(
            store.enqueue_approval(extra),
            Err(CoreError::InvalidJson { .. })
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken queue");

        // Request ID traversal validation
        assert!(validate_request_id("../shutdown").is_err());
        assert!(validate_request_id("qappr_123_45_1").is_ok());
    }
}
