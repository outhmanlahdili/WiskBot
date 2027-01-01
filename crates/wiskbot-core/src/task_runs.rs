use crate::{
    storage::{read_optional_string_bounded, write_string_safely},
    validation::reject_symlink_or_reparse,
    CoreError,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_STEPS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    WaitingApproval,
    Executing,
    Paused,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run<A, T> {
    pub id: String,
    pub goal: String,
    pub target: T,
    pub status: Status,
    pub revision: u32,
    pub steps: Vec<String>,
    pub pending: Option<A>,
    pub message: String,
}

impl<A: Serialize + serde::de::DeserializeOwned, T: Serialize + serde::de::DeserializeOwned>
    Run<A, T>
{
    pub fn load(dir: &Path) -> Result<Option<Self>, CoreError> {
        let path = dir.join("computer-task.json");
        reject_symlink_or_reparse(&path)?;
        read_optional_string_bounded(&path, 128 * 1024)?
            .map(|raw| {
                serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
                    file: "computer-task.json".into(),
                    message: e.to_string(),
                })
            })
            .transpose()
    }

    pub fn save(&self, dir: &Path) -> Result<(), CoreError> {
        let path = dir.join("computer-task.json");
        reject_symlink_or_reparse(&path)?;
        let raw =
            serde_json::to_string_pretty(self).map_err(|e| CoreError::Validation(e.to_string()))?;
        write_string_safely(&path, &raw)
    }

    pub fn transition(&mut self, status: Status, message: impl Into<String>) {
        self.revision = self.revision.saturating_add(1);
        self.pending = None;
        self.status = status;
        self.message = message.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_claim_is_cleared_and_isolated_to_one_bot() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut run = Run {
            id: "task".into(),
            goal: "test goal".into(),
            target: "test-window".to_string(),
            status: Status::WaitingApproval,
            revision: 7,
            steps: Vec::new(),
            pending: Some("click".to_string()),
            message: String::new(),
        };
        run.save(a.path()).unwrap();
        assert!(Run::<String, String>::load(b.path()).unwrap().is_none());

        let mut claimed = Run::<String, String>::load(a.path()).unwrap().unwrap();
        claimed.transition(Status::Executing, "claimed");
        claimed.save(a.path()).unwrap();
        let recovered = Run::<String, String>::load(a.path()).unwrap().unwrap();
        assert_eq!(recovered.status, Status::Executing);
        assert_eq!(recovered.revision, 8);
        assert!(recovered.pending.is_none());

        run.transition(Status::Paused, "stale proposal discarded");
        assert!(run.pending.is_none());
    }
}
