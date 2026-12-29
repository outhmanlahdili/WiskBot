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
}
