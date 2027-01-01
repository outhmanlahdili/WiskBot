use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use tokio_util::sync::CancellationToken;
use wiskbot_core::sandbox::{
    decode_base64, validate_sandbox_rel_path, SandboxDirListing, DEFAULT_SANDBOX_PREVIEW_BYTES,
    MAX_SANDBOX_READ_BYTES,
};
use wiskbot_core::scheduler::with_store;
use wiskbot_core::validation::reject_symlink_or_reparse;
use wiskbot_core::{
    validate_bot_id, verify_workspace_root_with_data_dir, CoreError, ErrorPayload, ExecutionTarget,
    ToolCall,
};

use crate::AppState;

const ALLOWED_CONTROL_ACTIONS: &[&str] = &["status", "start", "stop", "restart", "files"];

#[derive(Debug, Clone, Serialize)]
pub struct SandboxFilePreview {
    pub path: String,
    pub size: u64,
    pub truncated: bool,
    pub is_binary: bool,
    pub content: String,
    pub mime_hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SandboxExportResult {
    pub exported: bool,
    pub destination: Option<String>,
    pub bytes: usize,
}

fn infer_mime_hint(path: &str, is_binary: bool) -> String {
    if is_binary {
        return "application/octet-stream".to_string();
    }
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("md" | "markdown") => "text/markdown".to_string(),
        Some("html" | "htm") => "text/html".to_string(),
        Some("csv") => "text/csv".to_string(),
        Some("json") => "application/json".to_string(),
        _ => "text/plain".to_string(),
    }
}

pub(crate) fn validate_control_action(action: &str) -> Result<(), CoreError> {
    if ALLOWED_CONTROL_ACTIONS.contains(&action) {
        Ok(())
    } else {
        Err(CoreError::Validation(format!(
            "Unsupported sandbox action '{action}'"
        )))
    }
}

async fn load_sandbox_target(
    state: &AppState,
    bot_id: &str,
) -> Result<ExecutionTarget, ErrorPayload> {
    validate_bot_id(bot_id).map_err(ErrorPayload::from)?;
    let id = bot_id.to_owned();
    let cfg = with_store(Arc::clone(&state.store), move |store| {
        store.get_bot(&id)?.config.ok_or_else(|| {
            CoreError::Validation("Bot config.json is missing or invalid".to_string())
        })
    })
    .await
    .map_err(ErrorPayload::from)?;
    if !cfg.permissions.sandbox {
        return Err(ErrorPayload::from(CoreError::Validation(
            "Docker computer is disabled for this bot.".to_string(),
        )));
    }
    Ok(cfg.execution_target)
}

#[tauri::command]
pub async fn sandbox_control(
    bot_id: String,
    action: String,
    state: State<'_, AppState>,
) -> Result<String, ErrorPayload> {
    validate_control_action(&action).map_err(ErrorPayload::from)?;
    let target = load_sandbox_target(&state, &bot_id).await?;

    match target {
        ExecutionTarget::Local => wiskbot_core::sandbox::control(&state.data_dir, &bot_id, &action)
            .await
            .map_err(ErrorPayload::from),
        ExecutionTarget::Remote => {
            crate::daemon_client::control_daemon_sandbox(&state.data_dir, &bot_id, &action)
                .await
                .map_err(ErrorPayload::from)
        }
    }
}

#[tauri::command]
pub async fn sandbox_list_files(
    bot_id: String,
    path: Option<String>,
    state: State<'_, AppState>,
) -> Result<SandboxDirListing, ErrorPayload> {
    let target = load_sandbox_target(&state, &bot_id).await?;
    let rel = validate_sandbox_rel_path(path.as_deref().unwrap_or("."), true)
        .map_err(ErrorPayload::from)?;

    match target {
        ExecutionTarget::Local => wiskbot_core::sandbox::list_dir(
            &state.data_dir,
            &bot_id,
            &rel,
            CancellationToken::new(),
        )
        .await
        .map_err(ErrorPayload::from),
        ExecutionTarget::Remote => {
            crate::daemon_client::list_daemon_sandbox_files(&state.data_dir, &bot_id, Some(&rel))
                .await
                .map_err(ErrorPayload::from)
        }
    }
}

#[tauri::command]
pub async fn sandbox_read_file(
    bot_id: String,
    path: String,
    max_bytes: Option<usize>,
    state: State<'_, AppState>,
) -> Result<SandboxFilePreview, ErrorPayload> {
    let target = load_sandbox_target(&state, &bot_id).await?;
    let rel = validate_sandbox_rel_path(&path, false).map_err(ErrorPayload::from)?;
    let capped = max_bytes
        .unwrap_or(DEFAULT_SANDBOX_PREVIEW_BYTES)
        .clamp(1, MAX_SANDBOX_READ_BYTES);

    let file = match target {
        ExecutionTarget::Local => wiskbot_core::sandbox::read_file(
            &state.data_dir,
            &bot_id,
            &rel,
            Some(capped),
            CancellationToken::new(),
        )
        .await
        .map_err(ErrorPayload::from)?,
        ExecutionTarget::Remote => crate::daemon_client::read_daemon_sandbox_file(
            &state.data_dir,
            &bot_id,
            &rel,
            Some(capped),
        )
        .await
        .map_err(ErrorPayload::from)?,
    };

    let mime_hint = infer_mime_hint(&file.path, file.is_binary);
    Ok(SandboxFilePreview {
        path: file.path,
        size: file.size,
        truncated: file.truncated,
        is_binary: file.is_binary,
        content: file.text.unwrap_or_default(),
        mime_hint,
    })
}

#[tauri::command]
pub async fn sandbox_export_file(
    window: tauri::Window,
    bot_id: String,
    path: String,
    state: State<'_, AppState>,
) -> Result<SandboxExportResult, ErrorPayload> {
    let target = load_sandbox_target(&state, &bot_id).await?;
    let rel = validate_sandbox_rel_path(&path, false).map_err(ErrorPayload::from)?;

    let file = match target {
        ExecutionTarget::Local => wiskbot_core::sandbox::read_file(
            &state.data_dir,
            &bot_id,
            &rel,
            Some(MAX_SANDBOX_READ_BYTES),
            CancellationToken::new(),
        )
        .await
        .map_err(ErrorPayload::from)?,
        ExecutionTarget::Remote => crate::daemon_client::read_daemon_sandbox_file(
            &state.data_dir,
            &bot_id,
            &rel,
            Some(MAX_SANDBOX_READ_BYTES),
        )
        .await
        .map_err(ErrorPayload::from)?,
    };

    if file.truncated {
        return Err(ErrorPayload::from(CoreError::Validation(format!(
            "File '{}' exceeds the {} MiB export limit.",
            file.path,
            MAX_SANDBOX_READ_BYTES / (1024 * 1024)
        ))));
    }

    let raw_bytes = decode_base64(&file.content_base64).map_err(ErrorPayload::from)?;
    let filename = Path::new(&file.path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| {
            ErrorPayload::from(CoreError::Validation(
                "Invalid filename for export.".to_string(),
            ))
        })?
        .to_string();

    let Some(folder) = crate::folder_watcher::pick_watch_folder(window)
        .map_err(|e| ErrorPayload::from(CoreError::Validation(e)))?
    else {
        return Ok(SandboxExportResult {
            exported: false,
            destination: None,
            bytes: 0,
        });
    };

    let data_dir = state.data_dir.clone();
    let written_path = tauri::async_runtime::spawn_blocking(move || -> Result<(String, usize), CoreError> {
        let verified_dir = verify_workspace_root_with_data_dir(&folder, Some(&data_dir))?;
        let dest = verified_dir.join(&filename);
        let mut handle = std::fs::File::create_new(&dest).map_err(|e| {
            CoreError::Validation(format!(
                "Cannot create '{}' (file may already exist): {e}",
                dest.display()
            ))
        })?;
        if let Err(err) = handle.write_all(&raw_bytes) {
            drop(handle);
            let _ = std::fs::remove_file(&dest);
            return Err(CoreError::Io {
                path: dest.to_string_lossy().to_string(),
                source: err,
            });
        }
        let clean = wiskbot_core::strip_verbatim_prefix(&dest);
        Ok((clean.to_string_lossy().to_string(), raw_bytes.len()))
    })
    .await
    .map_err(|e| ErrorPayload::from(CoreError::Validation(format!("Export task failed: {e}"))))?
    .map_err(ErrorPayload::from)?;

    Ok(SandboxExportResult {
        exported: true,
        destination: Some(written_path.0),
        bytes: written_path.1,
    })
}

/// Removes a deleted bot's `sandbox.id`-scoped Docker container + named volume
/// (strictly routing to Local Docker or Remote daemon, with zero silent fallback)
/// plus best-effort cleanup of `outputs/<bot_id>/` and `browser-profiles/<bot_id>/`.
pub(crate) async fn remove_bot_resources(state: &AppState, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    let bot = bot_id.to_owned();
    let target_opt = with_store(Arc::clone(&state.store), move |store| {
        Ok(store.get_bot(&bot)?.config.map(|c| c.execution_target))
    })
    .await
    .ok()
    .flatten();

    match target_opt {
        Some(ExecutionTarget::Remote) => {
            if let Err(err) = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                crate::daemon_client::remove_daemon_sandbox_resources(&state.data_dir, bot_id),
            )
            .await
            .unwrap_or_else(|_| Err(CoreError::Validation("Timed out removing remote sandbox.".into())))
            {
                eprintln!("Could not confirm remote sandbox cleanup for {bot_id}: {err}");
            }
        }
        _ => {
            if let Err(err) = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                wiskbot_core::sandbox::remove_bot_resources(&state.data_dir, bot_id),
            )
            .await
            .unwrap_or_else(|_| Err(CoreError::Validation("Timed out removing local sandbox.".into())))
            {
                eprintln!("Could not confirm local sandbox cleanup for {bot_id}: {err}");
            }
        }
    }

    // Best-effort cleanup of per-bot outputs/<id>/ and browser-profiles/<id>/ directories.
    let data_dir = state.data_dir.clone();
    let id_owned = bot_id.to_owned();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        for sub in ["outputs", "browser-profiles"] {
            let dir = data_dir.join(sub).join(&id_owned);
            if dir.exists() && reject_symlink_or_reparse(&dir).is_ok() {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    })
    .await;
}

/// Don't strand an auto-restarting container when the inspector loses its controls.
/// An unreachable daemon should not lock the user out of editing their local bot.
pub(crate) async fn stop_previous(
    state: &State<'_, AppState>,
    id: &str,
    next: Option<ExecutionTarget>,
) {
    let bot = id.to_owned();
    let previous = with_store(Arc::clone(&state.store), move |store| {
        Ok(store
            .get_bot(&bot)?
            .config
            .filter(|c| c.permissions.sandbox)
            .map(|c| c.execution_target))
    })
    .await;
    let Ok(Some(target)) = previous else { return };
    if Some(target) == next {
        return;
    }
    let stop = async {
        if sandbox_control(id.into(), "status".into(), state.clone()).await? == "running" {
            sandbox_control(id.into(), "stop".into(), state.clone()).await?;
        }
        Ok::<_, ErrorPayload>(())
    };
    if !matches!(
        tokio::time::timeout(std::time::Duration::from_secs(30), stop).await,
        Ok(Ok(()))
    ) {
        eprintln!("Could not confirm shutdown of the previous computer for {id}.");
    }
}

/// Executes an already-approved desktop chat tool call inside the bot's Docker computer.
/// Dispatches strictly to local core or the authenticated daemon with no host or target fallback.
pub(crate) async fn execute(
    data_dir: &Path,
    bot_id: &str,
    target: &ExecutionTarget,
    call: &ToolCall,
    outcome: wiskbot_core::ApprovalOutcome,
    cancel: CancellationToken,
) -> Result<String, CoreError> {
    validate_bot_id(bot_id)?;
    if !wiskbot_core::sandbox::handles(call) {
        return Err(CoreError::Validation(format!(
            "Tool '{}' is not supported inside the Docker computer.",
            call.name()
        )));
    }
    call.validate()?;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    match target {
        ExecutionTarget::Local => {
            wiskbot_core::sandbox::execute(data_dir, bot_id, call, cancel).await
        }
        ExecutionTarget::Remote => {
            crate::daemon_client::execute_daemon_sandbox(data_dir, bot_id, call, outcome, cancel)
                .await
        }
    }
}
