use std::path::Path;
use std::sync::Arc;

use tauri::State;
use tokio_util::sync::CancellationToken;
use wiskbot_core::scheduler::with_store;
use wiskbot_core::{validate_bot_id, CoreError, ErrorPayload, ExecutionTarget, ToolCall};

use crate::AppState;

const ALLOWED_CONTROL_ACTIONS: &[&str] = &["status", "start", "stop", "restart", "files"];

pub(crate) fn validate_control_action(action: &str) -> Result<(), CoreError> {
    if ALLOWED_CONTROL_ACTIONS.contains(&action) {
        Ok(())
    } else {
        Err(CoreError::Validation(format!(
            "Unsupported sandbox action '{action}'"
        )))
    }
}

#[tauri::command]
pub async fn sandbox_control(
    bot_id: String,
    action: String,
    state: State<'_, AppState>,
) -> Result<String, ErrorPayload> {
    validate_bot_id(&bot_id).map_err(ErrorPayload::from)?;
    validate_control_action(&action).map_err(ErrorPayload::from)?;

    let id = bot_id.clone();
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

    match cfg.execution_target {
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
