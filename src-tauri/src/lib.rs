mod commands;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::Manager;
use tokio_util::sync::CancellationToken;
use wiskbot_core::BotStore;

pub struct ActiveStream {
    pub stream_id: String,
    pub cancel: CancellationToken,
    /// True when cancelled by explicit user Stop (keep partial output); false on Clear/Delete/Superseded.
    pub persist_on_cancel: Arc<AtomicBool>,
}

pub struct AppState {
    pub store: Arc<Mutex<BotStore>>,
    /// Temporary Phase 2 in-memory API keys (moved to OS keyring in Phase 3).
    pub provider_keys: Arc<Mutex<HashMap<String, String>>>,
    /// Optional per-provider session base URL overrides.
    pub provider_base_urls: Arc<Mutex<HashMap<String, String>>>,
    /// Active streaming requests keyed by `bot_id`.
    pub active_streams: Arc<Mutex<HashMap<String, ActiveStream>>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_local_data_dir()
                .map_err(|e| format!("Failed to resolve local app data directory: {e}"))?;

            let store = BotStore::new(data_dir);
            store
                .init_and_seed()
                .map_err(|e| format!("Failed to initialize WiskBot workspace: {e}"))?;

            app.manage(AppState {
                store: Arc::new(Mutex::new(store)),
                provider_keys: Arc::new(Mutex::new(HashMap::new())),
                provider_base_urls: Arc::new(Mutex::new(HashMap::new())),
                active_streams: Arc::new(Mutex::new(HashMap::new())),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_workspace_info,
            commands::list_bots,
            commands::get_bot,
            commands::create_bot,
            commands::update_bot_config,
            commands::save_raw_config,
            commands::save_skill,
            commands::save_memory,
            commands::delete_bot,
            commands::load_chat_history,
            commands::clear_chat_history,
            commands::get_context_budget,
            commands::get_provider_settings,
            commands::save_provider_settings,
            commands::check_provider_health,
            commands::send_chat_message,
            commands::stop_generation,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WiskBot desktop application");
}
