mod commands;
mod connectors;
mod desktop;
mod github;
mod initiative;
mod interactive;
mod google;
mod daemon_client;
mod local_scheduler;
mod folder_watcher;
mod local_inference;
mod notion;
mod open_loops;
mod proactive;
mod sandbox;
mod secrets;
mod tray;

use google::gmail_watch;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::Manager;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use wiskbot_core::{ApprovalDecision, BotStore, McpManager, McpStore, ProviderStore};

pub struct ActiveStream {
    pub stream_id: String,
    pub workflow_key: Option<String>,
    pub cancel: CancellationToken,
    /// True when cancelled by explicit user Stop (keep partial output); false on Clear/Delete/Superseded.
    pub persist_on_cancel: Arc<AtomicBool>,
}

pub struct PendingApproval {
    pub bot_id: String,
    pub stream_id: String,
    pub tx: oneshot::Sender<(ApprovalDecision, Option<String>)>,
}

pub struct AppState {
    pub scheduler: Arc<wiskbot_core::scheduler::Scheduler>,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub data_dir: PathBuf,
    pub store: Arc<Mutex<BotStore>>,
    /// Persisted local runner endpoints and custom provider definitions (`providers.json`).
    pub provider_store: Arc<ProviderStore>,
    /// Persisted local stdio MCP servers (`mcp_servers.json`).
    pub mcp_store: Arc<McpStore>,
    /// Long-lived stdio MCP server sessions and cached tool metadata.
    pub mcp_manager: Arc<McpManager>,
    /// Active streaming requests keyed by private bot ID or room:<id>.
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
            let data_dir = {
                #[cfg(debug_assertions)]
                let env_dir = std::env::var_os("WISKBOT_DATA_DIR")
                    .map(PathBuf::from)
                    .filter(|p| !p.as_os_str().is_empty() && p.is_absolute());
                #[cfg(not(debug_assertions))]
                let env_dir: Option<PathBuf> = None;

                match env_dir {
                    Some(dir) => dir,
                    None => app
                        .path()
                        .app_local_data_dir()
                        .map_err(|e| format!("Failed to resolve local app data directory: {e}"))?,
                }
            };

            let was_existing_workspace =
                wiskbot_core::onboarding::detect_existing_workspace_before_seed(&data_dir)
                    .unwrap_or(true);
            let store = BotStore::new(data_dir.clone());
            let seed_report = store
                .init_and_seed()
                .map_err(|e| format!("Failed to initialize WiskBot workspace: {e}"))?;
            if let Err(err) = wiskbot_core::onboarding::init_onboarding_state(
                &data_dir,
                was_existing_workspace,
                &seed_report,
            ) {
                eprintln!("Onboarding state could not be initialized safely: {err}");
            }

            let provider_store = ProviderStore::new(data_dir.clone());
            let mcp_store = McpStore::new(data_dir.clone());
            let mcp_manager = McpManager::new();

            let store = Arc::new(Mutex::new(store));
            let started_at = chrono::Utc::now();
            let wake = Arc::new(tokio::sync::Notify::new());
            tray::setup(app, wake.clone());
            let scheduler =
                local_scheduler::start(app.handle().clone(), store.clone(), data_dir.clone(), wake);
            scheduler.set_tavily_secret_loader(|| {
                secrets::resolve_tavily_api_key().map(|(key, _)| key)
            });
            app.manage(AppState {
                scheduler,
                started_at,
                data_dir,
                store,
                provider_store: Arc::new(provider_store),
                mcp_store: Arc::new(mcp_store),
                mcp_manager: Arc::new(mcp_manager),
                active_streams: Arc::new(Mutex::new(HashMap::new())),
                pending_approvals: Arc::new(Mutex::new(HashMap::new())),
                session_allowed_reads: Arc::new(Mutex::new(HashSet::new())),
                daemon_child: Arc::new(Mutex::new(None)),
                daemon_lifecycle_lock: Arc::new(tokio::sync::Mutex::new(())),
            });
            github::start(app.handle().clone());
            gmail_watch::poll(app.handle().clone());
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .manage(interactive::Sessions::default())
        .manage(desktop::DesktopSessions::default())
        .invoke_handler({
            let dispatch: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
            interactive::browser_control,
            desktop::desktop_status,
            desktop::desktop_control,
            sandbox::sandbox_control,
            sandbox::sandbox_list_files,
            sandbox::sandbox_read_file,
            sandbox::sandbox_export_file,
            github::github_status,
            github::github_status_all,
            github::github_update_draft,
            github::oauth::github_oauth_app_status,
            github::oauth::github_oauth_app_save,
            github::oauth::github_oauth_app_clear,
            github::oauth::github_device_start,
            github::oauth::github_device_poll,
            github::oauth::github_device_cancel,
            github::oauth::github_sign_out,
            github::oauth::github_list_repos,
            connectors::connectors_settings_get,
            connectors::connectors_settings_set,
            notion::notion_status,
            notion::notion_save,
            notion::notion_forget_token,
            notion::notion_set_access,
            notion::notion_test,
            notion::notion_search_shared_pages,
            google::google_oauth_app_status,
            google::google_oauth_app_save,
            google::google_oauth_app_import_json,
            google::google_oauth_app_clear,
            google::google_status,
            google::google_connect,
            google::google_cancel_connect,
            google::google_disconnect,
            google::google_set_access,
            google::google_test,
            gmail_watch::gmail_watch_status,
            gmail_watch::gmail_watch_save,
            gmail_watch::gmail_watch_check,
            gmail_watch::gmail_watch_update_draft,
            gmail_watch::gmail_watch_send_draft,
            gmail_watch::gmail_watch_dismiss,
            github::github_posting_ready,
            github::github_watch,
            github::github_set_access,
            github::github_test,
            github::github_check,
            github::github_decide,
            github::github_token,
            tray::desktop_settings,
            tray::set_desktop_setting,
            commands::get_workspace_info,
            commands::list_bots,
            commands::list_rooms,
            commands::create_room,
            commands::update_room,
            commands::delete_room,
            commands::room_workflow,
            commands::load_room_history,
            commands::get_bot,
            commands::create_bot,
            commands::update_bot_config,
            commands::save_raw_config,
            commands::save_skill,
            commands::save_memory,
            commands::delete_bot,
            commands::load_chat_history,
            commands::set_message_reaction,
            commands::clear_chat_history,
            commands::get_context_budget,
            commands::get_provider_settings,
            commands::save_provider_settings,
            commands::upsert_custom_provider,
            commands::delete_custom_provider,
            commands::delete_provider_api_key,
            commands::check_provider_health,
            commands::tavily_key_status,
            commands::tavily_key_save,
            commands::tavily_key_clear,
            commands::send_chat_message,
            commands::stop_generation,
            commands::resolve_tool_approval,
            commands::load_audit_log,
            commands::verify_directory_path,
            commands::preview_output,
            commands::save_output_copy,
            commands::open_workspace_path,
            commands::open_external_url,
            commands::get_browser_status,
            commands::list_mcp_servers,
            commands::upsert_mcp_server,
            commands::delete_mcp_server,
            commands::set_mcp_server_enabled,
            commands::test_mcp_server,
            commands::get_daemon_status,
            commands::start_daemon,
            commands::stop_daemon,
            commands::get_daemon_connection,
            commands::save_daemon_connection,
            commands::test_daemon_connection,
            commands::sync_remote_daemon,
            commands::resolve_sync_conflict,
            commands::trigger_bot_routine,
            local_scheduler::get_routine_status,
            proactive::get_check_in,
            proactive::save_check_in,
            proactive::check_in_now,
            proactive::get_proactive_inbox,
            initiative::initiative_edit_proposal,
            initiative::initiative_decide,
            folder_watcher::folder_watch_status,
            folder_watcher::folder_watch_save,
            folder_watcher::folder_watch_check,
            folder_watcher::pick_watch_folder,
            local_scheduler::activate_local_schedules,
            local_scheduler::cancel_routine_run,
            commands::list_queued_approvals,
            commands::resolve_queued_approval,
            commands::validate_schedule_expression,
            commands::get_onboarding_state,
            commands::save_onboarding_state,
            commands::preview_folder_organization,
            commands::apply_folder_organization,
            commands::gather_research_sources,
            ];
            move |invoke| {
                // External browser windows must never call WiskBot commands.
                invoke.message.webview().label() == "main" && dispatch(invoke)
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building WiskBot desktop application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                #[cfg(windows)]
                tray::remove();
                let state = app.state::<AppState>();
                let scheduler = &state.scheduler;
                scheduler.shutdown.cancel();
                tauri::async_runtime::block_on(scheduler.drain(std::time::Duration::from_secs(3)));
                if let Ok(store) = state.store.lock() {
                    let _ = store.checkpoint_running_local_workflows_for_exit();
                }
                let mcp_manager = &state.mcp_manager;
                tauri::async_runtime::block_on(mcp_manager.stop_all());
                tauri::async_runtime::block_on(desktop::stop_all(app));
            }
        });
}
