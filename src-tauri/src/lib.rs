mod commands;

use std::sync::{Arc, Mutex};

use tauri::Manager;
use wiskbot_core::BotStore;

pub struct AppState {
    pub store: Arc<Mutex<BotStore>>,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running WiskBot desktop application");
}
