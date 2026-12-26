use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::models::now_rfc3339;
use crate::storage::BotStore;
use crate::tools::{ApprovalOutcome, ToolRiskLevel};
use crate::validation::{ensure_contained_bot_dir, reject_symlink_or_reparse, safe_bot_dir};

pub const AUDIT_FILE: &str = "audit.jsonl";
const AUDIT_ROTATED_FILE: &str = "audit.jsonl.1";
const MAX_AUDIT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_AUDIT_ENTRIES: usize = 500;

static AUDIT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: String,
    pub bot_id: String,
    pub tool: String,
    pub arguments_preview: String,
    pub risk_level: ToolRiskLevel,
    pub decision: ApprovalOutcome,
    pub status: String,
    pub output_preview: String,
}

impl AuditEntry {
    pub fn new(
        bot_id: String,
        tool: String,
        arguments_preview: String,
        risk_level: ToolRiskLevel,
        decision: ApprovalOutcome,
        status: String,
        output_preview: String,
    ) -> Self {
        let seq = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
        let millis = chrono::Utc::now().timestamp_millis();
        let pid = std::process::id();
        Self {
            id: format!("aud_{millis}_{pid}_{seq}"),
            timestamp: now_rfc3339(),
            bot_id,
            tool,
            arguments_preview: truncate_preview(&arguments_preview, 400),
            risk_level,
            decision,
            status,
            output_preview: truncate_preview(&output_preview, 600),
        }
    }
}

fn truncate_preview(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

impl BotStore {
    /// Appends an action record to `bots/<bot_id>/audit.jsonl` (append-only, rotating at 16 MiB)
    /// under a cross-process file lock.
    pub fn append_audit_entry(&self, bot_id: &str, entry: &AuditEntry) -> Result<(), CoreError> {
        let bot_dir = safe_bot_dir(self.bots_dir(), bot_id)?;
        ensure_contained_bot_dir(self.bots_dir(), &bot_dir, bot_id)?;

        let audit_path = bot_dir.join(AUDIT_FILE);
        reject_symlink_or_reparse(&audit_path)?;

        let serialized = serde_json::to_string(entry).map_err(|e| CoreError::InvalidJson {
            file: AUDIT_FILE.to_string(),
            message: e.to_string(),
        })?;

        crate::storage::with_file_lock(&bot_dir.join(".audit.lock"), || {
            if let Ok(meta) = fs::symlink_metadata(&audit_path) {
                if meta.len().saturating_add(serialized.len() as u64 + 2) > MAX_AUDIT_BYTES {
                    let rotated_path = bot_dir.join(AUDIT_ROTATED_FILE);
                    reject_symlink_or_reparse(&rotated_path)?;
                    // On Unix, rename atomically replaces rotated_path; on Windows, retry after removing old rotated file only if rename fails.
                    if fs::rename(&audit_path, &rotated_path).is_err() {
                        let _ = fs::remove_file(&rotated_path);
                        let _ = fs::rename(&audit_path, &rotated_path);
                    }
                }
            }

            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(&audit_path)
                .map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?;

            let current_len = file
                .metadata()
                .map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?
                .len();

            let needs_leading_newline = if current_len > 0 {
                let mut last = [0u8; 1];
                file.seek(SeekFrom::End(-1))
                    .and_then(|_| file.read_exact(&mut last))
                    .map(|()| last[0] != b'\n')
                    .unwrap_or(false)
            } else {
                false
            };

            if needs_leading_newline {
                writeln!(file).map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?;
            }

            writeln!(file, "{serialized}").map_err(|source| CoreError::Io {
                path: audit_path.to_string_lossy().to_string(),
                source,
            })?;
            file.sync_all().map_err(|source| CoreError::Io {
                path: audit_path.to_string_lossy().to_string(),
                source,
            })?;

            Ok(())
        })
    }

    /// Reads the most recent entries from `bots/<bot_id>/audit.jsonl`.
    pub fn load_audit_log(&self, bot_id: &str) -> Result<Vec<AuditEntry>, CoreError> {
        let bot_dir = safe_bot_dir(self.bots_dir(), bot_id)?;
        ensure_contained_bot_dir(self.bots_dir(), &bot_dir, bot_id)?;

        let audit_path = bot_dir.join(AUDIT_FILE);
        reject_symlink_or_reparse(&audit_path)?;

        let file = match File::open(&audit_path) {
            Ok(f) => f,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                });
            }
        };

        let mut reader = BufReader::new(file.take(MAX_AUDIT_BYTES));
        let mut line_buf = Vec::new();
        let mut entries = Vec::new();

        loop {
            line_buf.clear();
            let n = reader.read_until(b'\n', &mut line_buf).map_err(|source| {
                CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                }
            })?;
            if n == 0 {
                break;
            }
            let Ok(text) = std::str::from_utf8(&line_buf) else {
                continue;
            };
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<AuditEntry>(trimmed) {
                entries.push(entry);
            }
        }

        if entries.len() > MAX_AUDIT_ENTRIES {
            let drain = entries.len() - MAX_AUDIT_ENTRIES;
            entries.drain(..drain);
        }

        Ok(entries)
    }

    /// Loads audit entries strictly after `after_id`.
    /// Returns `(entries, cursor_found)`. When `after_id` is not found (e.g. after rotation),
    /// returns all current entries with `cursor_found = false` so sync never stalls.
    pub fn load_audit_entries_after(
        &self,
        bot_id: &str,
        after_id: Option<&str>,
    ) -> Result<(Vec<AuditEntry>, bool), CoreError> {
        let all = self.load_audit_log(bot_id)?;
        let Some(cursor) = after_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok((all, true));
        };
        if let Some(pos) = all.iter().rposition(|e| e.id == cursor) {
            Ok((all.into_iter().skip(pos + 1).collect(), true))
        } else {
            Ok((all, false))
        }
    }

    /// Appends remote audit entries that are not already present locally (dedup by `id`).
    pub fn merge_remote_audit_entries(
        &self,
        bot_id: &str,
        incoming: &[AuditEntry],
    ) -> Result<usize, CoreError> {
        if incoming.is_empty() {
            return Ok(0);
        }
        let bot_dir = safe_bot_dir(self.bots_dir(), bot_id)?;
        ensure_contained_bot_dir(self.bots_dir(), &bot_dir, bot_id)?;

        let audit_path = bot_dir.join(AUDIT_FILE);
        reject_symlink_or_reparse(&audit_path)?;

        crate::storage::with_file_lock(&bot_dir.join(".audit.lock"), || {
            let mut seen = std::collections::HashSet::new();
            if let Ok(file) = File::open(&audit_path) {
                let mut reader = BufReader::new(file.take(MAX_AUDIT_BYTES));
                let mut buf = Vec::new();
                while let Ok(n) = reader.read_until(b'\n', &mut buf) {
                    if n == 0 {
                        break;
                    }
                    if let Ok(text) = std::str::from_utf8(&buf) {
                        if let Ok(entry) = serde_json::from_str::<AuditEntry>(text.trim()) {
                            seen.insert(entry.id);
                        }
                    }
                    buf.clear();
                }
            }

            let mut to_append = Vec::new();
            for entry in incoming {
                if entry.id.trim().is_empty() || !seen.insert(entry.id.clone()) {
                    continue;
                }
                let line = serde_json::to_string(entry).map_err(|e| CoreError::InvalidJson {
                    file: AUDIT_FILE.to_string(),
                    message: e.to_string(),
                })?;
                to_append.push(line);
            }

            if to_append.is_empty() {
                return Ok(0);
            }

            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(&audit_path)
                .map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?;

            let current_len = file
                .metadata()
                .map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?
                .len();

            if current_len > 0 {
                let mut last = [0u8; 1];
                let needs_newline = file
                    .seek(SeekFrom::End(-1))
                    .and_then(|_| file.read_exact(&mut last))
                    .map(|()| last[0] != b'\n')
                    .unwrap_or(false);
                if needs_newline {
                    writeln!(file).map_err(|source| CoreError::Io {
                        path: audit_path.to_string_lossy().to_string(),
                        source,
                    })?;
                }
            }

            for line in &to_append {
                writeln!(file, "{line}").map_err(|source| CoreError::Io {
                    path: audit_path.to_string_lossy().to_string(),
                    source,
                })?;
            }
            file.sync_all().map_err(|source| CoreError::Io {
                path: audit_path.to_string_lossy().to_string(),
                source,
            })?;
            Ok(to_append.len())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn audit_append_load_corrupt_line_missing_newline_and_truncation() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        assert!(store.load_audit_log("wisk").expect("empty").is_empty());

        let long_arg = "x".repeat(500);
        let long_out = "y".repeat(700);
        let entry1 = AuditEntry::new(
            "wisk".to_string(),
            "write_file".to_string(),
            long_arg,
            ToolRiskLevel::High,
            ApprovalOutcome::ApprovedOnce,
            "success".to_string(),
            long_out,
        );
        assert!(entry1.arguments_preview.ends_with("..."));
        assert!(entry1.output_preview.ends_with("..."));

        store.append_audit_entry("wisk", &entry1).expect("append 1");

        // Append a corrupt line without trailing newline; next append must still parse cleanly.
        let audit_path = dir.path().join("bots").join("wisk").join(AUDIT_FILE);
        let mut f = OpenOptions::new().append(true).open(&audit_path).expect("open");
        write!(f, "{{broken_audit_line").expect("write broken");
        drop(f);

        let entry2 = AuditEntry::new(
            "wisk".to_string(),
            "run_command".to_string(),
            "Command: cargo test".to_string(),
            ToolRiskLevel::High,
            ApprovalOutcome::Denied,
            "denied".to_string(),
            "User denied this action.".to_string(),
        );
        store.append_audit_entry("wisk", &entry2).expect("append 2");

        let loaded = store.load_audit_log("wisk").expect("load");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].tool, "write_file");
        assert_eq!(loaded[1].decision, ApprovalOutcome::Denied);
    }
}
