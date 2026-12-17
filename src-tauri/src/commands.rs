use std::sync::{Arc, Mutex};

use tauri::State;
use wiskbot_core::{
    BotDetails, BotStore, BotSummary, CreateBotRequest, ErrorPayload, UpdateBotConfigRequest,
    WorkspaceInfo,
};

use crate::AppState;

async fn with_store<T, F>(state: State<'_, AppState>, op: F) -> Result<T, ErrorPayload>
where
    T: Send + 'static,
    F: FnOnce(&BotStore) -> Result<T, ErrorPayload> + Send + 'static,
{
    let store: Arc<Mutex<BotStore>> = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        let guard = store.lock().map_err(|_| ErrorPayload {
            code: "STATE_LOCK_ERROR".to_string(),
            message: "Internal workspace state lock was poisoned".to_string(),
            details: None,
        })?;
        op(&guard)
    })
    .await
    .map_err(|e| ErrorPayload {
        code: "TASK_JOIN_ERROR".to_string(),
        message: format!("Background workspace operation failed: {e}"),
        details: None,
    })?
}

#[tauri::command]
pub async fn get_workspace_info(state: State<'_, AppState>) -> Result<WorkspaceInfo, ErrorPayload> {
    with_store(state, |store| Ok(store.workspace_info())).await
}

#[tauri::command]
pub async fn list_bots(state: State<'_, AppState>) -> Result<Vec<BotSummary>, ErrorPayload> {
    with_store(state, |store| store.list_bots().map_err(ErrorPayload::from)).await
}

#[tauri::command]
pub async fn get_bot(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store.get_bot(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn create_bot(
    request: CreateBotRequest,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store.create_bot(request).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn update_bot_config(
    bot_id: String,
    update: UpdateBotConfigRequest,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store
            .update_bot_config(&bot_id, update)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_raw_config(
    bot_id: String,
    raw_json: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store
            .save_raw_config(&bot_id, &raw_json)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_skill(
    bot_id: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store.save_skill(&bot_id, &content).map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn save_memory(
    bot_id: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<BotDetails, ErrorPayload> {
    with_store(state, move |store| {
        store
            .save_memory(&bot_id, &content)
            .map_err(ErrorPayload::from)
    })
    .await
}

#[tauri::command]
pub async fn delete_bot(bot_id: String, state: State<'_, AppState>) -> Result<(), ErrorPayload> {
    with_store(state, move |store| {
        store.delete_bot(&bot_id).map_err(ErrorPayload::from)
    })
    .await
}
