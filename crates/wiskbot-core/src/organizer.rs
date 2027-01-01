//! Deterministic, offline-first, non-clobbering File Organizer.
//! Operates strictly inside a single user-selected folder with kernel-atomic non-overwrite moves.
//! Never deletes files, never uses shell commands, never follows symlinks/junctions/reparse points.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::audit::AuditEntry;
use crate::daemon::{constant_time_eq, sha256_hex};
use crate::error::CoreError;
use crate::storage::{ensure_dir, BotStore};
use crate::tools::{
    is_sensitive_filename, resolve_scoped_path, strip_verbatim_prefix, verify_workspace_root_path,
    ApprovalOutcome, ToolRiskLevel,
};
use crate::validation::{is_symlink_or_reparse_metadata, reject_symlink_or_reparse};

const MAX_SCAN_ENTRIES: usize = 500;
const FULL_HASH_MAX_BYTES: u64 = 16 * 1024 * 1024;
const SAMPLE_HASH_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeMode {
    ByType,
    ByDate,
    CustomRules,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCategoryRule {
    pub folder: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedMove {
    pub id: String,
    pub from: String,
    pub to: String,
    pub category: String,
    pub reason: String,
    pub conflict: bool,
    pub source_size: u64,
    pub source_modified_nanos: u128,
    pub source_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFile {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderOrganizationPlan {
    pub root: String,
    pub mode: OrganizeMode,
    pub plan_digest_sha256: String,
    pub items: Vec<PlannedMove>,
    pub skipped: Vec<SkippedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveOutcome {
    pub id: String,
    pub from: String,
    pub to: String,
    pub status: String, // "moved" | "skipped" | "rejected" | "failed"
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyOrganizationReport {
    pub moved: usize,
    pub skipped: usize,
    pub rejected: usize,
    pub failed: usize,
    pub outcomes: Vec<MoveOutcome>,
}

fn validate_folder_segment(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(CoreError::Validation(
            "Category folder name must be 1–64 characters.".into(),
        ));
    }
    if trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(CoreError::Validation(format!(
            "Invalid category folder name '{trimmed}'."
        )));
    }
    Ok(trimmed.to_string())
}

fn category_for_extension(ext: &str) -> (&'static str, &'static str) {
    match ext {
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "ppt" | "pptx" | "odp" => {
            ("Documents", "Document file")
        }
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tif" | "tiff"
        | "heic" => ("Images", "Image file"),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => ("Audio", "Audio file"),
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => ("Video", "Video file"),
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" => ("Archives", "Archive file"),
        "csv" | "tsv" | "xlsx" | "xls" | "ods" | "parquet" | "json" | "xml" | "yaml" | "yml" => {
            ("Data", "Data or spreadsheet file")
        }
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "cs"
        | "rb" | "php" | "sql" | "html" | "css" | "toml" | "sh" | "ps1" => ("Code", "Source file"),
        _ => ("Other", "General file"),
    }
}

fn is_hidden_or_system_name(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "desktop.ini" | "thumbs.db" | "ntuser.dat"
        )
}

fn file_snapshot(path: &Path) -> Result<(u64, u128, String), CoreError> {
    let meta = fs::symlink_metadata(path).map_err(|source| CoreError::Io {
        path: path.display().to_string(),
        source,
    })?;
    if is_symlink_or_reparse_metadata(&meta) || !meta.is_file() {
        return Err(CoreError::Validation(
            "Source must be a regular file (symlinks and directories are skipped).".into(),
        ));
    }
    let size = meta.len();
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let mut file = File::open(path).map_err(|source| CoreError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let hash_input = if size <= FULL_HASH_MAX_BYTES {
        let mut buf = Vec::with_capacity(size as usize);
        file.read_to_end(&mut buf).map_err(|source| CoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        format!(
            "full:{size}:{}",
            sha256_hex(&String::from_utf8_lossy(&buf))
        )
    } else {
        let mut head = vec![0u8; SAMPLE_HASH_BYTES as usize];
        let mut tail = vec![0u8; SAMPLE_HASH_BYTES as usize];
        file.read_exact(&mut head).map_err(|source| CoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        file.seek(SeekFrom::End(-(SAMPLE_HASH_BYTES as i64)))
            .map_err(|source| CoreError::Io {
                path: path.display().to_string(),
                source,
            })?;
        file.read_exact(&mut tail).map_err(|source| CoreError::Io {
            path: path.display().to_string(),
            source,
        })?;
        format!(
            "sample:{size}:{}:{}",
            sha256_hex(&String::from_utf8_lossy(&head)),
            sha256_hex(&String::from_utf8_lossy(&tail))
        )
    };
    Ok((size, mtime_nanos, sha256_hex(&hash_input)))
}

fn compute_plan_digest(root: &str, mode: OrganizeMode, items: &[PlannedMove]) -> String {
    let canonical = serde_json::to_string(&(root, mode, items)).unwrap_or_default();
    format!("sha256:{}", sha256_hex(&canonical))
}

fn validate_no_reparse_in_rel_parents(root: &Path, rel: &Path) -> Result<(), CoreError> {
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        if cur.exists() || fs::symlink_metadata(&cur).is_ok() {
            let meta = fs::symlink_metadata(&cur).map_err(|source| CoreError::Io {
                path: cur.display().to_string(),
                source,
            })?;
            if is_symlink_or_reparse_metadata(&meta) {
                return Err(CoreError::Validation(format!(
                    "Blocked symlink or junction at '{}'.",
                    cur.display()
                )));
            }
        }
    }
    Ok(())
}

/// Scans a single explicitly selected directory (non-recursively) and builds a deterministic
/// before/after move plan without touching any files. Works completely offline with zero AI model.
pub fn preview_folder_organization(
    data_dir: &Path,
    root_raw: &str,
    mode: OrganizeMode,
    custom_rules: &[CustomCategoryRule],
) -> Result<FolderOrganizationPlan, CoreError> {
    let trimmed_root = root_raw.trim();
    if trimmed_root.is_empty() {
        return Err(CoreError::Validation("Choose a folder to organize.".into()));
    }
    let root = verify_workspace_root_path(Path::new(trimmed_root), Some(data_dir))?;
    reject_symlink_or_reparse(&root)?;

    let mut ext_to_custom: HashMap<String, String> = HashMap::new();
    if mode == OrganizeMode::CustomRules {
        for rule in custom_rules {
            let folder = validate_folder_segment(&rule.folder)?;
            for ext in &rule.extensions {
                let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
                if !clean.is_empty() {
                    ext_to_custom.insert(clean, folder.clone());
                }
            }
        }
        if ext_to_custom.is_empty() {
            return Err(CoreError::Validation(
                "Add at least one custom category rule (folder + file extension).".into(),
            ));
        }
    }

    let mut file_entries: Vec<(String, PathBuf)> = Vec::new();
    let mut skipped: Vec<SkippedFile> = Vec::new();

    for entry in fs::read_dir(&root).map_err(|source| CoreError::Io {
        path: root.display().to_string(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: root.display().to_string(),
            source,
        })?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                skipped.push(SkippedFile {
                    name,
                    reason: "Could not read file metadata".into(),
                });
                continue;
            }
        };
        if is_symlink_or_reparse_metadata(&meta) {
            skipped.push(SkippedFile {
                name,
                reason: "Symlink or junction skipped for safety".into(),
            });
            continue;
        }
        if meta.is_dir() {
            continue;
        }
        if is_hidden_or_system_name(&name) || is_sensitive_filename(&name) {
            skipped.push(SkippedFile {
                name,
                reason: "Sensitive or system file protected".into(),
            });
            continue;
        }
        file_entries.push((name, path));
        if file_entries.len() >= MAX_SCAN_ENTRIES {
            break;
        }
    }

    file_entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

    let mut items: Vec<PlannedMove> = Vec::new();
    let mut planned_destinations: HashSet<String> = HashSet::new();

    for (name, path) in file_entries {
        let ext = Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let (category, reason) = match mode {
            OrganizeMode::ByType => {
                let (cat, why) = category_for_extension(&ext);
                (cat.to_string(), why.to_string())
            }
            OrganizeMode::ByDate => {
                let mtime = fs::symlink_metadata(&path)
                    .ok()
                    .and_then(|m| m.modified().ok());
                match mtime {
                    Some(t) => {
                        let dt: DateTime<Utc> = t.into();
                        (dt.format("%Y-%m").to_string(), format!("Modified {}", dt.format("%Y-%m-%d")))
                    }
                    None => ("Undated".to_string(), "Modification date unavailable".into()),
                }
            }
            OrganizeMode::CustomRules => match ext_to_custom.get(&ext) {
                Some(folder) => (folder.clone(), format!("Matches .{ext} rule")),
                None => {
                    skipped.push(SkippedFile {
                        name,
                        reason: "Does not match any custom rule".into(),
                    });
                    continue;
                }
            },
        };

        let to_rel = format!("{category}/{name}");
        let dst_path = root.join(&category).join(&name);
        let target_key = to_rel.to_ascii_lowercase();
        let conflict = dst_path.exists()
            || fs::symlink_metadata(&dst_path).is_ok()
            || !planned_destinations.insert(target_key);

        let (source_size, source_modified_nanos, source_sha256) = match file_snapshot(&path) {
            Ok(snap) => snap,
            Err(e) => {
                skipped.push(SkippedFile {
                    name,
                    reason: e.to_string(),
                });
                continue;
            }
        };

        let id = format!("mv_{}", items.len());
        items.push(PlannedMove {
            id,
            from: name,
            to: to_rel,
            category,
            reason: if conflict {
                "Destination already exists (will not overwrite)".into()
            } else {
                reason
            },
            conflict,
            source_size,
            source_modified_nanos,
            source_sha256,
        });
    }

    let root_display = strip_verbatim_prefix(&root).display().to_string();
    let digest = compute_plan_digest(&root_display, mode, &items);
    Ok(FolderOrganizationPlan {
        root: root_display,
        mode,
        plan_digest_sha256: digest,
        items,
        skipped,
    })
}

/// Kernel-atomic non-clobbering move on the same volume.
/// Never overwrites an existing destination and never deletes the source as a fallback.
#[cfg(windows)]
fn move_file_no_clobber(src: &Path, dst: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }
    const ERROR_FILE_EXISTS: i32 = 80;
    const ERROR_ALREADY_EXISTS: i32 = 183;

    let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // dwFlags = 0: atomic same-volume rename, NO MOVEFILE_REPLACE_EXISTING, NO MOVEFILE_COPY_ALLOWED.
    let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) };
    if ok != 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if matches!(err.raw_os_error(), Some(ERROR_FILE_EXISTS | ERROR_ALREADY_EXISTS)) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        ));
    }
    Err(err)
}

#[cfg(unix)]
fn move_file_no_clobber(src: &Path, dst: &Path) -> io::Result<()> {
    // hard_link fails atomically with EEXIST if dst exists — never clobbers!
    fs::hard_link(src, dst)?;
    // Only remove src after the hard link is durably established.
    if let Err(err) = fs::remove_file(src) {
        return Err(io::Error::new(
            err.kind(),
            format!("File linked to destination, but removing original failed: {err}"),
        ));
    }
    Ok(())
}

fn log_organizer_audit(
    store: &BotStore,
    bot_id: Option<&str>,
    preview: &str,
    decision: ApprovalOutcome,
    status: &str,
    output: &str,
) {
    let Some(id) = bot_id else { return };
    if store.get_bot(id).is_err() {
        return;
    }
    let entry = AuditEntry::new(
        id.to_string(),
        "organize_move_file".to_string(),
        preview.to_string(),
        ToolRiskLevel::High,
        decision,
        status.to_string(),
        output.to_string(),
    );
    let _ = store.append_audit_entry(id, &entry);
}

/// Applies ONLY user-selected moves from an exact digest-bound preview plan.
/// Re-validates root, symlinks/junctions, sensitive names, source snapshots, and uses
/// kernel-atomic non-clobber moves. Rejecting all (`selected_ids = []`) leaves the folder untouched.
pub fn apply_folder_organization(
    store: &BotStore,
    bot_id: Option<&str>,
    plan: &FolderOrganizationPlan,
    selected_ids: &[String],
    expected_digest: &str,
) -> Result<ApplyOrganizationReport, CoreError> {
    let computed = compute_plan_digest(&plan.root, plan.mode, &plan.items);
    if !constant_time_eq(computed.as_bytes(), expected_digest.as_bytes())
        || !constant_time_eq(plan.plan_digest_sha256.as_bytes(), expected_digest.as_bytes())
    {
        return Err(CoreError::Validation(
            "Organization plan changed after review. Re-scan and review the updated moves.".into(),
        ));
    }

    let valid_ids: HashSet<&str> = plan.items.iter().map(|i| i.id.as_str()).collect();
    for id in selected_ids {
        if !valid_ids.contains(id.as_str()) {
            return Err(CoreError::Validation(format!(
                "Unknown move item '{id}'. Only reviewed moves may be executed."
            )));
        }
    }

    let root = verify_workspace_root_path(Path::new(&plan.root), Some(store.data_dir()))?;
    reject_symlink_or_reparse(&root)?;

    let selected: HashSet<&str> = selected_ids.iter().map(String::as_str).collect();
    let mut report = ApplyOrganizationReport {
        moved: 0,
        skipped: 0,
        rejected: 0,
        failed: 0,
        outcomes: Vec::new(),
    };

    for item in &plan.items {
        let preview = format!("{} -> {}", item.from, item.to);

        if !selected.contains(item.id.as_str()) {
            report.rejected += 1;
            log_organizer_audit(
                store,
                bot_id,
                &preview,
                ApprovalOutcome::Denied,
                "rejected",
                "Unselected by user",
            );
            report.outcomes.push(MoveOutcome {
                id: item.id.clone(),
                from: item.from.clone(),
                to: item.to.clone(),
                status: "rejected".into(),
                message: "Not selected".into(),
            });
            continue;
        }

        if item.conflict {
            report.skipped += 1;
            log_organizer_audit(
                store,
                bot_id,
                &preview,
                ApprovalOutcome::Blocked,
                "skipped",
                "Conflict existed at preview",
            );
            report.outcomes.push(MoveOutcome {
                id: item.id.clone(),
                from: item.from.clone(),
                to: item.to.clone(),
                status: "skipped".into(),
                message: "Destination existed at preview (skipped)".into(),
            });
            continue;
        }

        // Re-validate source & destination strictly inside `root` without symlinks/junctions.
        let from_rel = Path::new(&item.from);
        let to_rel = Path::new(&item.to);
        if is_hidden_or_system_name(&item.from)
            || is_sensitive_filename(&item.from)
            || is_sensitive_filename(&item.to)
            || from_rel.components().count() != 1
        {
            report.failed += 1;
            let msg = "Unsafe source or destination path rejected.".to_string();
            log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::Blocked, "error", &msg);
            report.outcomes.push(MoveOutcome {
                id: item.id.clone(),
                from: item.from.clone(),
                to: item.to.clone(),
                status: "failed".into(),
                message: msg,
            });
            continue;
        }

        let src_check = resolve_scoped_path(&root, &item.from, true, false)
            .and_then(|p| validate_no_reparse_in_rel_parents(&root, from_rel).map(|_| p));
        let dst_check = resolve_scoped_path(&root, &item.to, false, true)
            .and_then(|p| validate_no_reparse_in_rel_parents(&root, to_rel).map(|_| p));

        let (src_path, dst_path) = match (src_check, dst_check) {
            (Ok(s), Ok(d)) => (s, d),
            (Err(e), _) | (_, Err(e)) => {
                report.failed += 1;
                let msg = e.to_string();
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::Blocked, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
                continue;
            }
        };

        // Detect source changed or replaced after preview.
        match file_snapshot(&src_path) {
            Ok((size, mtime_nanos, hash))
                if size == item.source_size
                    && mtime_nanos == item.source_modified_nanos
                    && hash == item.source_sha256 => {}
            Ok(_) => {
                report.failed += 1;
                let msg = "Source file changed after preview. Re-scan before moving.".to_string();
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::Blocked, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
                continue;
            }
            Err(e) => {
                report.failed += 1;
                let msg = format!("Source unavailable: {e}");
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::Blocked, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
                continue;
            }
        }

        if let Some(parent) = dst_path.parent() {
            if let Err(e) = ensure_dir(parent) {
                report.failed += 1;
                let msg = format!("Could not create category folder: {e}");
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::ApprovedOnce, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
                continue;
            }
            if let Err(e) = reject_symlink_or_reparse(parent) {
                report.failed += 1;
                let msg = e.to_string();
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::Blocked, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
                continue;
            }
        }

        match move_file_no_clobber(&src_path, &dst_path) {
            Ok(()) => {
                report.moved += 1;
                let msg = "Moved safely".to_string();
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::ApprovedOnce, "success", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "moved".into(),
                    message: msg,
                });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                report.skipped += 1;
                let msg = "Destination was created after preview; original left untouched.".to_string();
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::ApprovedOnce, "skipped", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "skipped".into(),
                    message: msg,
                });
            }
            Err(err) => {
                report.failed += 1;
                let msg = format!("Move failed: {err}");
                log_organizer_audit(store, bot_id, &preview, ApprovalOutcome::ApprovedOnce, "error", &msg);
                report.outcomes.push(MoveOutcome {
                    id: item.id.clone(),
                    from: item.from.clone(),
                    to: item.to.clone(),
                    status: "failed".into(),
                    message: msg,
                });
            }
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn offline_by_type_and_by_date_plan_and_selected_vs_unselected_moves() {
        let data = tempdir().unwrap();
        let target = tempdir().unwrap();
        let store = BotStore::new(data.path().to_path_buf());
        store.init_and_seed().unwrap();

        fs::write(target.path().join("invoice.pdf"), "pdf-bytes").unwrap();
        fs::write(target.path().join("photo.png"), "png-bytes").unwrap();
        fs::write(target.path().join(".env"), "SECRET=1").unwrap();

        let plan = preview_folder_organization(
            data.path(),
            target.path().to_str().unwrap(),
            OrganizeMode::ByType,
            &[],
        )
        .unwrap();
        assert_eq!(plan.items.len(), 2);
        assert!(plan.skipped.iter().any(|s| s.name == ".env"));

        let pdf_item = plan.items.iter().find(|i| i.from == "invoice.pdf").unwrap();
        let report = apply_folder_organization(
            &store,
            Some("wisk"),
            &plan,
            &[pdf_item.id.clone()],
            &plan.plan_digest_sha256,
        )
        .unwrap();
        assert_eq!(report.moved, 1);
        assert_eq!(report.rejected, 1);
        assert!(target.path().join("Documents/invoice.pdf").exists());
        assert!(!target.path().join("invoice.pdf").exists());
        assert!(target.path().join("photo.png").exists()); // unselected untouched
        assert!(target.path().join(".env").exists()); // sensitive untouched

        let date_plan = preview_folder_organization(
            data.path(),
            target.path().to_str().unwrap(),
            OrganizeMode::ByDate,
            &[],
        )
        .unwrap();
        assert_eq!(date_plan.items.len(), 1);
        assert!(date_plan.items[0].to.ends_with("/photo.png"));

        let audit = store.load_audit_log("wisk").unwrap();
        assert!(audit.iter().any(|a| a.tool == "organize_move_file" && a.status == "success"));
        assert!(audit.iter().any(|a| a.tool == "organize_move_file" && a.status == "rejected"));
    }

    #[test]
    fn rejects_destination_created_after_preview_source_change_and_reject_all() {
        let data = tempdir().unwrap();
        let target = tempdir().unwrap();
        let store = BotStore::new(data.path().to_path_buf());
        store.init_and_seed().unwrap();

        fs::write(target.path().join("a.pdf"), "orig-a").unwrap();
        fs::write(target.path().join("b.pdf"), "orig-b").unwrap();

        let plan = preview_folder_organization(
            data.path(),
            target.path().to_str().unwrap(),
            OrganizeMode::ByType,
            &[],
        )
        .unwrap();

        // Reject all leaves folder untouched.
        let rej = apply_folder_organization(
            &store,
            Some("wisk"),
            &plan,
            &[],
            &plan.plan_digest_sha256,
        )
        .unwrap();
        assert_eq!(rej.moved, 0);
        assert_eq!(rej.rejected, 2);
        assert!(target.path().join("a.pdf").exists());
        assert!(target.path().join("b.pdf").exists());

        // Destination created after preview for a.pdf; source modified for b.pdf.
        fs::create_dir_all(target.path().join("Documents")).unwrap();
        fs::write(target.path().join("Documents/a.pdf"), "existing-dest").unwrap();
        fs::write(target.path().join("b.pdf"), "modified-after-preview").unwrap();

        let all_ids: Vec<String> = plan.items.iter().map(|i| i.id.clone()).collect();
        let partial = apply_folder_organization(
            &store,
            Some("wisk"),
            &plan,
            &all_ids,
            &plan.plan_digest_sha256,
        )
        .unwrap();
        assert_eq!(partial.moved, 0);
        assert_eq!(partial.skipped, 1); // a.pdf non-clobber skipped
        assert_eq!(partial.failed, 1); // b.pdf changed after preview
        assert_eq!(
            fs::read_to_string(target.path().join("Documents/a.pdf")).unwrap(),
            "existing-dest"
        );
        assert_eq!(fs::read_to_string(target.path().join("a.pdf")).unwrap(), "orig-a");
        assert_eq!(
            fs::read_to_string(target.path().join("b.pdf")).unwrap(),
            "modified-after-preview"
        );

        // Digest mismatch and unknown move IDs fail closed.
        assert!(apply_folder_organization(&store, Some("wisk"), &plan, &all_ids, "sha256:bad").is_err());
        assert!(apply_folder_organization(
            &store,
            Some("wisk"),
            &plan,
            &["mv_999".into()],
            &plan.plan_digest_sha256
        )
        .is_err());
    }

    #[test]
    fn symlink_or_junction_destination_escape_is_blocked() {
        let data = tempdir().unwrap();
        let target = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let store = BotStore::new(data.path().to_path_buf());
        store.init_and_seed().unwrap();

        fs::write(target.path().join("doc.pdf"), "hello").unwrap();
        let plan = preview_folder_organization(
            data.path(),
            target.path().to_str().unwrap(),
            OrganizeMode::ByType,
            &[],
        )
        .unwrap();

        // Create a junction (Windows) or symlink (Unix) at Documents pointing outside `target`.
        let link_path = target.path().join("Documents");
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                link_path.to_str().unwrap(),
                outside.path().to_str().unwrap(),
            ])
            .status()
            .is_ok_and(|s| s.success());
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(outside.path(), &link_path).is_ok();

        if linked {
            let report = apply_folder_organization(
                &store,
                Some("wisk"),
                &plan,
                &[plan.items[0].id.clone()],
                &plan.plan_digest_sha256,
            )
            .unwrap();
            assert_eq!(report.moved, 0);
            assert_eq!(report.failed, 1);
            assert!(target.path().join("doc.pdf").exists());
            assert!(!outside.path().join("doc.pdf").exists());
        }
    }
}
