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
    pub request_id: String,
    pub bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_name: Option<String>,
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

        let mut valid_items = Vec::with_capacity(parsed.items.len());
        for mut item in parsed.items {
            if item.sanitize_from_tool_call().is_ok() {
                valid_items.push(item);
            }
        }
        Ok(valid_items)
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

    /// Appends a new headless pending approval into `<data_dir>/pending_approvals.json` atomically.
    /// Fails closed if the existing queue file is corrupt instead of silently wiping queued items.
    pub fn enqueue_approval(&self, mut item: QueuedApproval) -> Result<QueuedApproval, CoreError> {
        item.sanitize_from_tool_call()?;

        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            items.push(item.clone());

            // Keep pending items prioritized and bound resolved history so the queue file stays small.
            if items.len() > MAX_QUEUED_ITEMS {
                let mut pending: Vec<QueuedApproval> = Vec::new();
                let mut resolved: Vec<QueuedApproval> = Vec::new();
                for entry in items {
                    if entry.status == QueuedApprovalStatus::Pending
                        || entry.status == QueuedApprovalStatus::Approved
                    {
                        pending.push(entry);
                    } else {
                        resolved.push(entry);
                    }
                }
                let keep_resolved = MAX_QUEUED_ITEMS.saturating_sub(pending.len());
                if resolved.len() > keep_resolved {
                    let drop_count = resolved.len() - keep_resolved;
                    resolved.drain(..drop_count);
                }
                if pending.len() > MAX_QUEUED_ITEMS {
                    let drop_count = pending.len() - MAX_QUEUED_ITEMS;
                    pending.drain(..drop_count);
                }
                resolved.extend(pending);
                items = resolved;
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
        validate_request_id(request_id)?;
        validate_bot_id(expected_bot_id)?;

        with_file_lock(&self.approvals_lock_path(), || {
            let mut items = self.load_queued_approvals_unlocked()?;
            let Some(target) = items.iter_mut().find(|i| i.request_id == request_id) else {
                return Err(CoreError::Validation(format!(
                    "Queued approval '{request_id}' was not found"
                )));
            };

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

    fn save_approval_queue(&self, items: &[QueuedApproval]) -> Result<(), CoreError> {
        let payload = ApprovalQueueFile {
            version: 1,
            items: items.to_vec(),
        };
        let pretty = serde_json::to_string_pretty(&payload).map_err(|e| CoreError::InvalidJson {
            file: PENDING_APPROVALS_FILE.to_string(),
            message: e.to_string(),
        })?;
        write_string_safely(&self.pending_approvals_path(), &format!("{pretty}\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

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
