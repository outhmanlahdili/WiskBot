use crate::{
    storage::{ensure_dir, read_optional_string_bounded},
    tools::{
        is_sensitive_filename, resolve_scoped_path, strip_verbatim_prefix,
        verify_workspace_root_path,
    },
    validate_bot_id, BotDetails, BotStore, CoreError, PermissionMode,
};
use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 512 * 1024;

fn default_root(data: &Path, id: &str) -> Result<PathBuf, CoreError> {
    validate_bot_id(id)?;
    let relative = format!("outputs/{id}");
    let root = resolve_scoped_path(data, &relative, false, true)?;
    ensure_dir(&root)?;
    let actual = resolve_scoped_path(data, &relative, true, true)?;
    if actual != root || !actual.is_dir() {
        return Err(CoreError::Validation("Invalid output folder".into()));
    }
    Ok(actual)
}

/// Save only at the reviewed destination, preserving any existing file.
pub fn create_output(data: &Path, id: &str, name: &str, content: &str) -> Result<(), CoreError> {
    let root = default_root(data, id)?;
    let path = resolve_scoped_path(&root, name, false, true)?;
    if !crate::storage::write_new_file_only(&path, content)? {
        return Err(CoreError::Validation("Output already exists. Review the existing file.".into()));
    }
    Ok(())
}

pub(crate) fn verify_file_root(data: &Path, id: &str, root: &Path) -> Result<PathBuf, CoreError> {
    if root == data.join("outputs").join(id) {
        return default_root(data, id);
    }
    verify_workspace_root_path(root, Some(data))
}

impl BotStore {
    /// Runtime only. Never persist the fallback or grant shell access to app data.
    pub fn runtime_bot(&self, id: &str) -> Result<BotDetails, CoreError> {
        let mut bot = self.get_bot(id)?;
        if let Some(cfg) = &mut bot.config {
            let perms = &mut cfg.permissions;
            if !perms.sandbox && cfg.execution_target == crate::ExecutionTarget::Local
                && perms
                    .allowed_root
                    .as_deref()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
            {
                default_root(self.data_dir(), id)?;
                perms.allowed_root = Some(
                    self.data_dir()
                        .join("outputs")
                        .join(id)
                        .display()
                        .to_string(),
                );
                perms.shell_exec = PermissionMode::Deny;
            }
        }
        Ok(bot)
    }

    pub fn workspace_file(&self, id: &str, relative: &str) -> Result<PathBuf, CoreError> {
        let cfg = self
            .get_bot(id)?
            .config
            .ok_or_else(|| CoreError::Validation("Invalid bot configuration".into()))?;
        if cfg.permissions.sandbox {
            return Err(CoreError::Validation("Use Computer > Files for sandbox files.".into()));
        }
        let data = self.data_dir();
        let root = match cfg.permissions.allowed_root.as_deref().map(str::trim) {
            None | Some("") => default_root(data, id)?,
            Some(path) => verify_workspace_root_path(Path::new(path), Some(data))?,
        };
        resolve_scoped_path(&root, relative, true, false)
    }
}

#[derive(Serialize)]
pub struct Preview {
    pub path: String,
    pub kind: &'static str,
    pub content: String,
}

pub(crate) fn output_kind(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "html" => Some("html"),
        "md" => Some("md"),
        "csv" => Some("csv"),
        _ => None,
    }
}

pub fn preview(path: &Path) -> Result<Preview, CoreError> {
    let kind = output_kind(path).ok_or_else(|| {
        CoreError::Validation("Only HTML, Markdown and CSV files can be previewed".into())
    })?;
    if !path.is_file() || is_sensitive_filename(&path.to_string_lossy()) {
        return Err(CoreError::Validation("File unavailable for preview".into()));
    }
    let content = read_optional_string_bounded(path, MAX_BYTES)?
        .ok_or_else(|| CoreError::Validation("File no longer exists".into()))?;
    if content
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
    {
        return Err(CoreError::Validation(
            "Binary files cannot be previewed".into(),
        ));
    }
    Ok(Preview {
        path: strip_verbatim_prefix(path).display().to_string(),
        kind,
        content,
    })
}

/// Extracts unique, safe relative deliverable paths (`.html`, `.md`, `.csv`) cited in inline
/// backticks, ignoring triple-backtick fenced code blocks and bot brain files.
pub fn extract_cited_deliverables(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut in_fence = false;

    while i < bytes.len() {
        if bytes[i] == b'`' && bytes.get(i..i + 3) == Some(b"```") {
            in_fence = !in_fence;
            i += 3;
            continue;
        }
        if !in_fence && bytes[i] == b'`' {
            let start = i + 1;
            if let Some(rel_end) = text[start..].find('`') {
                let raw = text[start..start + rel_end].trim();
                let cleaned = raw
                    .trim_start_matches("./")
                    .trim_start_matches(".\\")
                    .trim();
                if is_safe_deliverable_citation(cleaned) && !out.iter().any(|p| p == cleaned) {
                    out.push(cleaned.to_string());
                }
                i = start + rel_end + 1;
                continue;
            }
            break;
        }
        i += 1;
    }

    out
}

fn is_safe_deliverable_citation(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 180
        || s.contains("://")
        || s.contains(':')
        || s.starts_with('/')
        || s.starts_with('\\')
        || s.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let normalized = s.replace('\\', "/");
    if normalized.split('/').any(|seg| seg == "..") {
        return false;
    }
    if is_sensitive_filename(s) {
        return false;
    }
    let path = Path::new(s);
    if output_kind(path).is_none() {
        return false;
    }
    let lower_base = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .unwrap_or_default();
    !matches!(
        lower_base.as_str(),
        "skill.md" | "memory.md" | "config.json" | "agents.md" | "readme.md"
    )
}

/// Returns cited deliverable paths that do not exist in the bot's workspace when the reply
/// appears to claim they were created. Returns empty if any write/edit was denied/blocked
/// or if the reply explicitly negates creation.
pub fn missing_claimed_deliverables(
    store: &BotStore,
    bot_id: &str,
    reply: &str,
    user_prompt: &str,
    collected_tools: &[crate::ToolCallRecord],
) -> Vec<String> {
    if collected_tools.iter().any(|r| {
        matches!(r.tool.as_str(), "write_file" | "edit_file")
            && matches!(
                r.decision,
                crate::ApprovalOutcome::Denied | crate::ApprovalOutcome::Blocked
            )
    }) {
        return Vec::new();
    }

    let cited = extract_cited_deliverables(reply);
    if cited.is_empty() {
        return Vec::new();
    }

    let lower_reply = reply.to_ascii_lowercase();
    const NEGATIONS: &[&str] = &[
        "not found",
        "does not exist",
        "doesn't exist",
        "couldn't find",
        "could not find",
        "cannot create",
        "unable to",
        "didn't create",
        "did not create",
        "not created",
    ];
    if NEGATIONS.iter().any(|p| lower_reply.contains(p)) {
        return Vec::new();
    }

    let has_successful_write = collected_tools.iter().any(|r| r.tool == "write_file" && r.ok);
    const CLAIM_PHRASES: &[&str] = &[
        "created",
        "saved",
        "wrote",
        "written",
        "generated",
        "built",
        "ready",
        "find the",
        "can find",
        "here is",
        "here's",
    ];
    let reply_claims = CLAIM_PHRASES.iter().any(|p| lower_reply.contains(p));
    let lower_prompt = user_prompt.to_ascii_lowercase();

    let mut missing = Vec::new();
    for path in cited {
        let should_check =
            has_successful_write || (reply_claims && lower_prompt.contains(&path.to_ascii_lowercase()));
        if should_check && store.workspace_file(bot_id, &path).is_err() {
            missing.push(path);
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn scoped_default_and_custom() {
        let data = tempfile::tempdir().unwrap();
        let store = BotStore::new(data.path().into());
        store.init_and_seed().unwrap();
        let root = default_root(data.path(), "code").unwrap();
        let perms = store
            .runtime_bot("code")
            .unwrap()
            .config
            .unwrap()
            .permissions;
        assert_eq!(perms.shell_exec, PermissionMode::Deny);
        assert!(store
            .get_bot("code")
            .unwrap()
            .config
            .unwrap()
            .permissions
            .allowed_root
            .is_none());
        assert_eq!(
            verify_file_root(
                data.path(),
                "code",
                Path::new(perms.allowed_root.as_ref().unwrap())
            )
            .unwrap(),
            root
        );
        assert!(verify_file_root(data.path(), "wisk", &root).is_err());
        assert!(verify_file_root(data.path(), "code", &data.path().join("bots")).is_err());
        assert!(default_root(data.path(), "../bots").is_err());
        for path in ["page.html", "notes.MD", "data.csv"] {
            let call = crate::ToolCall::WriteFile {
                path: path.into(),
                content: "ok".into(),
            };
            assert!(!call.is_workspace_edit());
            assert!(matches!(
                crate::evaluate_tool_policy_with_task(&call, &perms, false, true),
                crate::PolicyVerdict::RequireApproval {
                    allow_session_option: false
                }
            ));
            assert!(!root.join(path).exists());
            crate::execute_sync_tool(
                &call,
                perms.allowed_root.as_deref().map(Path::new),
                Some(data.path()),
                "code",
                &store,
                &tokio_util::sync::CancellationToken::new(),
            )
            .unwrap();
            let saved = store.workspace_file("code", path).unwrap();
            assert_eq!(preview(&saved).unwrap().content, "ok");
        }
        assert!(store.workspace_file("code", "page.html").is_ok());
        for bad in [
            "../code/page.html",
            "C:\\page.html",
            "/page.html",
            "page.html:stream",
            "missing.md",
        ] {
            assert!(store.workspace_file("code", bad).is_err());
        }
        let custom = tempfile::tempdir().unwrap();
        assert_eq!(
            verify_file_root(data.path(), "code", custom.path()).unwrap(),
            custom.path().canonicalize().unwrap()
        );
    }
    #[test]
    fn type_and_size() {
        let dir = tempfile::tempdir().unwrap();
        for (name, k) in [("a.HTML", "html"), ("b.Md", "md"), ("x.csv", "csv")] {
            let file = dir.path().join(name);
            fs::write(&file, "ok").unwrap();
            assert_eq!(preview(&file).unwrap().kind, k);
        }
        let file = dir.path().join("a.html.exe");
        fs::write(&file, "ok").unwrap();
        assert!(preview(&file).is_err());
        let file = dir.path().join("a.md");
        assert!(preview(&file).is_err());
        for bytes in [vec![0], vec![255], vec![b'a'; MAX_BYTES + 1]] {
            fs::write(&file, bytes).unwrap();
            assert!(preview(&file).is_err());
        }
    }

    #[test]
    fn extracts_only_safe_non_fenced_non_brain_deliverables() {
        let text = "Created `./vps-comparison.csv` and `vps-report.html`, updated `SKILL.md`, `MEMORY.md`, `README.md`, `../escape.html`, `https://x.com/a.html`, and ```html\n`fenced-only.html`\n``` plus `vps-report.html`.";
        assert_eq!(
            extract_cited_deliverables(text),
            vec!["vps-comparison.csv", "vps-report.html"]
        );
    }

    #[test]
    fn detects_missing_claimed_deliverables_and_skips_denied_or_negated() {
        let data = tempfile::tempdir().unwrap();
        let store = BotStore::new(data.path().into());
        store.init_and_seed().unwrap();
        let root = default_root(data.path(), "wisk").unwrap();
        fs::write(root.join("vps-comparison.csv"), "a,b\n1,2\n").unwrap();

        let ok_write = crate::ToolCallRecord {
            id: "tool_1".into(),
            tool: "write_file".into(),
            arguments_preview: "Path: vps-comparison.csv".into(),
            risk_level: crate::ToolRiskLevel::High,
            decision: crate::ApprovalOutcome::ApprovedOnce,
            ok: true,
            output: "Wrote 8 bytes".into(),
        };
        let reply = "I've created both files: `vps-comparison.csv` and `vps-report.html`.";
        assert_eq!(
            missing_claimed_deliverables(&store, "wisk", reply, "", &[ok_write.clone()]),
            vec!["vps-report.html"]
        );

        let denied_write = crate::ToolCallRecord {
            id: "tool_2".into(),
            tool: "write_file".into(),
            arguments_preview: "Path: vps-report.html".into(),
            risk_level: crate::ToolRiskLevel::High,
            decision: crate::ApprovalOutcome::Denied,
            ok: false,
            output: "Denied".into(),
        };
        assert!(
            missing_claimed_deliverables(&store, "wisk", reply, "", &[ok_write.clone(), denied_write])
                .is_empty()
        );

        assert!(missing_claimed_deliverables(
            &store,
            "wisk",
            "I couldn't find `vps-report.html` in the workspace.",
            "Check vps-report.html",
            &[ok_write],
        )
        .is_empty());

        // Single-file hallucinated claim with no write_file tool call at all.
        assert_eq!(
            missing_claimed_deliverables(
                &store,
                "wisk",
                "I've saved `vps-report.html` for you.",
                "Save the report in vps-report.html",
                &[],
            ),
            vec!["vps-report.html"]
        );
    }
}
