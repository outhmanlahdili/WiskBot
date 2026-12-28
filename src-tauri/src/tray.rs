use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::{Emitter, Manager};
use tokio::sync::Notify;
use wiskbot_core::{run_state::Status, CoreError, ErrorPayload};

#[cfg(windows)]
mod preferences;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::remove;

#[derive(Default)]
pub struct Desktop {
    ready: AtomicBool,
    close_to_tray: AtomicBool,
    notifications: AtomicBool,
}

#[derive(serde::Serialize)]
pub struct Settings {
    close_to_tray: bool,
    startup: bool,
    notifications: bool,
    tray_ready: bool,
    startup_error: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    CloseToTray,
    Startup,
    Notifications,
}

#[tauri::command]
pub fn desktop_settings(state: tauri::State<'_, Desktop>) -> Settings {
    #[cfg(windows)]
    let startup = preferences::startup(None);
    #[cfg(not(windows))]
    let startup: std::io::Result<bool> = Ok(false);
    Settings {
        close_to_tray: state.close_to_tray.load(Ordering::Relaxed),
        notifications: state.notifications.load(Ordering::Relaxed),
        tray_ready: state.ready.load(Ordering::Relaxed),
        startup: matches!(startup, Ok(true)),
        startup_error: startup.err().map(|e| e.to_string()),
    }
}

#[tauri::command]
pub fn set_desktop_setting(
    state: tauri::State<'_, Desktop>,
    setting: Setting,
    enabled: bool,
) -> Result<Settings, ErrorPayload> {
    #[cfg(not(windows))]
    return Err(CoreError::Validation("Windows is required.".into()).into());
    #[cfg(windows)]
    {
        let failure = |e| CoreError::Validation(format!("Could not save desktop setting. {e}"));
        match setting {
            Setting::Startup => {
                preferences::startup(Some(enabled)).map_err(failure)?;
            }
            Setting::CloseToTray => {
                preferences::set("CloseToTray", enabled).map_err(failure)?;
                state.close_to_tray.store(enabled, Ordering::Relaxed);
            }
            Setting::Notifications => {
                preferences::set("Notifications", enabled).map_err(failure)?;
                state.notifications.store(enabled, Ordering::Relaxed);
            }
        }
        Ok(desktop_settings(state))
    }
}

pub fn setup(app: &tauri::App, wake: Arc<Notify>) {
    app.manage(Desktop::default());
    #[cfg(windows)]
    {
        let desktop = app.state::<Desktop>();
        desktop.close_to_tray.store(
            preferences::enabled("CloseToTray").unwrap_or(false),
            Ordering::Relaxed,
        );
        desktop.notifications.store(
            preferences::enabled("Notifications").unwrap_or(false),
            Ordering::Relaxed,
        );
        if let Err(e) = windows::install(app, wake) {
            eprintln!("Windows tray unavailable: {e}");
        }
    }
}

pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        if window.label() == "main"
            && window.try_state::<Desktop>().is_some_and(|d| {
                d.ready.load(Ordering::Relaxed) && d.close_to_tray.load(Ordering::Relaxed)
            })
            && window.hide().is_ok()
        {
            api.prevent_close();
        }
    }
}

fn notification(status: Status) -> Option<&'static str> {
    match status {
        Status::Completed => Some("Task completed. Open WiskBot to review the result."),
        Status::AwaitingApproval => {
            Some("An action needs your approval. Open WiskBot to review it.")
        }
        Status::Failed | Status::Interrupted => {
            Some("Task failed. Open WiskBot to review the run.")
        }
        _ => None,
    }
}

pub fn notify(app: &tauri::AppHandle, status: Status) {
    if let Some(text) = notification(status) {
        notify_text(app, text);
    }
}

pub fn notify_text(app: &tauri::AppHandle, text: &'static str) {
    #[cfg(windows)]
    {
        let state = app.state::<Desktop>();
        if state.ready.load(Ordering::Relaxed) && state.notifications.load(Ordering::Relaxed) {
            let _ = app.run_on_main_thread(move || windows::notify(text));
        }
    }
    #[cfg(not(windows))]
    let _ = (app, text);
}

pub fn notify_hidden_chat(app: &tauri::AppHandle, status: Status) {
    if app
        .get_webview_window("main")
        .is_some_and(|w| matches!(w.is_visible(), Ok(false)))
    {
        notify(app, status);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_actionable_outcomes_notify() {
        for status in [
            Status::Idle,
            Status::Running,
            Status::Queued,
            Status::Denied,
            Status::Cancelled,
        ] {
            assert!(notification(status).is_none());
        }
        for status in [
            Status::Completed,
            Status::AwaitingApproval,
            Status::Failed,
            Status::Interrupted,
        ] {
            assert!(notification(status).is_some());
        }
    }
}
