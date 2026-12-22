mod commands;
mod daemon_client;
mod secrets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::Manager;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use wiskbot_core::{ApprovalDecision, BotStore};

pub struct ActiveStream {
    pub stream_id: String,
    pub cancel: CancellationToken,
    /// True when cancelled by explicit user Stop (keep partial output); false on Clear/Delete/Superseded.
    pub persist_on_cancel: Arc<AtomicBool>,
}

pub struct PendingApproval {
    pub bot_id: String,
    pub stream_id: String,
    pub tx: oneshot::Sender<ApprovalDecision>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub store: Arc<Mutex<BotStore>>,
    /// Optional per-provider session base URL overrides.
    pub provider_base_urls: Arc<Mutex<HashMap<String, String>>>,
    /// Active streaming requests keyed by `bot_id`.
    pub active_streams: Arc<Mutex<HashMap<String, ActiveStream>>>,
    /// Pending user approval requests keyed by `request_id`.
    pub pending_approvals: Arc<Mutex<HashMap<String, PendingApproval>>>,
    /// Bots for which the user granted "Allow reads for this session".
    pub session_allowed_reads: Arc<Mutex<HashSet<String>>>,
    /// Optional locally-spawned `wiskbot-daemon` child process handle.
    pub daemon_child: Arc<Mutex<Option<Child>>>,
    /// Serializes `start_daemon` / `stop_daemon` transitions.
    pub daemon_lifecycle_lock: Arc<tokio::sync::Mutex<()>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_local_data_dir()
                .map_err(|e| format!("Failed to resolve local app data directory: {e}"))?;

            let store = BotStore::new(data_dir.clone());
            store
                .init_and_seed()
                .map_err(|e| format!("Failed to initialize WiskBot workspace: {e}"))?;

            app.manage(AppState {
                data_dir,
                store: Arc::new(Mutex::new(store)),
                provider_base_urls: Arc::new(Mutex::new(HashMap::new())),
                active_streams: Arc::new(Mutex::new(HashMap::new())),
                pending_approvals: Arc::new(Mutex::new(HashMap::new())),
                session_allowed_reads: Arc::new(Mutex::new(HashSet::new())),
                daemon_child: Arc::new(Mutex::new(None)),
                daemon_lifecycle_lock: Arc::new(tokio::sync::Mutex::new(())),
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
            commands::delete_provider_api_key,
            commands::check_provider_health,
            commands::send_chat_message,
            commands::stop_generation,
            commands::resolve_tool_approval,
            commands::load_audit_log,
            commands::list_rooms,
            commands::get_room,
            commands::create_room,
            commands::update_room,
            commands::delete_room,
            commands::load_room_history,
            commands::append_room_message,
            commands::verify_directory_path,
            commands::get_daemon_status,
            commands::start_daemon,
            commands::stop_daemon,
            commands::trigger_bot_routine,
            commands::list_queued_approvals,
            commands::resolve_queued_approval,
            commands::validate_schedule_expression,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WiskBot desktop application");
}
