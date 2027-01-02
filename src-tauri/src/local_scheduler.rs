use crate::AppState;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{Emitter, State};
use wiskbot_core::{
    run_state::{Progress, Status, Trigger},
    scheduler::{with_store, Scheduler},
    BotStore, CoreError, ErrorPayload, ExecutionTarget,
};

pub fn start(
    app: tauri::AppHandle,
    store: Arc<Mutex<BotStore>>,
    data_dir: PathBuf,
    wake: Arc<tokio::sync::Notify>,
) -> Arc<Scheduler> {
    let events = app.clone();
    let cb_store = store.clone();
    let scheduler = Scheduler::new(
        store,
        data_dir,
        ExecutionTarget::Local,
        |provider| crate::secrets::resolve_provider_secret(provider).map(|(key, _)| key),
        move |bot, status| {
            let _ = events.emit("routine-state-changed", bot);
            if matches!(status, Status::Failed | Status::Interrupted) {
                // Derive the canonical failure key so initiative::poll cannot fire a duplicate notification.
                let event_key = cb_store
                    .lock()
                    .ok()
                    .and_then(|s| {
                        let cfg = s.get_bot(bot).ok()?.config?;
                        let st = s.routine_state(&cfg).ok()?;
                        let (rid, run) = st
                            .routines
                            .iter()
                            .filter(|(_, p)| matches!(p.status, Status::Failed | Status::Interrupted))
                            .max_by_key(|(_, p)| p.last_attempt_at)?;
                        let stamp = run.last_attempt_at.map(|t| t.timestamp()).unwrap_or(0);
                        Some(format!("routine_fail:{bot}:{rid}:{stamp}"))
                    })
                    .unwrap_or_else(|| format!("routine_fail:{bot}:latest"));
                crate::tray::notify_once(
                    &events,
                    &event_key,
                    "A scheduled routine failed. Open WiskBot to review the diagnosis and next step.",
                );
                let poll_app = events.clone();
                let bot_id = bot.to_string();
                tauri::async_runtime::spawn(async move {
                    crate::initiative::poll(&poll_app, &[bot_id]).await;
                });
            } else {
                crate::tray::notify(&events, status);
            }
        },
    );
    let wf_events = app.clone();
    scheduler.set_workflow_changed_callback(move |room_id, wf_status| {
        let _ = wf_events.emit("workflow-state-changed", room_id);
        let mapped = match wf_status {
            wiskbot_core::workflows::Status::Completed => Some(Status::Completed),
            wiskbot_core::workflows::Status::WaitingApproval => Some(Status::AwaitingApproval),
            wiskbot_core::workflows::Status::Failed => Some(Status::Failed),
            wiskbot_core::workflows::Status::Interrupted => Some(Status::Interrupted),
            _ => None,
        };
        if let Some(s) = mapped {
            crate::tray::notify(&wf_events, s);
        }
    });
    let host = scheduler.clone();
    let sched_wake = scheduler.wake_handle();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        let mut gmail_tick = tokio::time::interval(Duration::from_secs(120));
        // The first scan runs after the desktop has registered AppState.
        gmail_tick.reset();
        gmail_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = host.shutdown.cancelled() => break,
                _ = gmail_tick.tick() => {
                    crate::gmail_watch::poll(app.clone());
                    continue;
                }
                _ = sched_wake.notified() => {
                    ticker.reset();
                }
                _ = ticker.tick() => {},
                _ = wake.notified() => {
                    ticker.reset();
                    gmail_tick.reset_immediately();
                    let _ = app.emit("routine-state-changed", "");
                }
            }
            // Keep startup, resume, workflow triggers and the fallback timer on one serial dispatch path.
            if let Err(e) = host.tick().await {
                eprintln!("Local schedule check failed: {e}");
            }
            crate::folder_watcher::poll(&app, &host).await;
            crate::reminders::poll(&app).await;
            crate::proactive::poll(&app).await;
        }
    });
    scheduler
}

#[derive(serde::Serialize)]
pub struct RuntimeStatus {
    name: String,
    catch_up_slot: Option<chrono::DateTime<chrono::Utc>>,
    status: Status,
    trigger: Trigger,
    last_completed_at: Option<chrono::DateTime<chrono::Utc>>,
    next_run_at: Option<String>,
    last_error: Option<String>,
    retry_after: Option<chrono::DateTime<chrono::Utc>>,
}

fn catch_up_slot(
    p: &Progress,
    started: chrono::DateTime<chrono::Utc>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    if p.execution_target != ExecutionTarget::Local || p.trigger != Trigger::CatchUp {
        return None;
    }
    if p.status == Status::Queued {
        return p.queued_for;
    }
    if p.status == Status::AwaitingApproval || p.last_attempt_at.is_some_and(|t| t >= started) {
        return p.scheduled_for;
    }
    None
}

#[derive(Default, serde::Serialize)]
pub struct BotStatus {
    needs_activation: bool,
    error: Option<String>,
    routines: BTreeMap<String, RuntimeStatus>,
}

#[tauri::command]
pub async fn get_routine_status(
    state: State<'_, AppState>,
) -> Result<BTreeMap<String, BotStatus>, ErrorPayload> {
    let started = state.started_at;
    with_store(state.store.clone(), move |s| {
        let mut reports = BTreeMap::new();
        let now = chrono::Utc::now();
        for bot in s.list_bots()? {
            let Ok(Some(cfg)) = s.get_bot(&bot.id).map(|details| details.config) else {
                continue;
            };
            if cfg.schedule.routines.is_empty() {
                continue;
            }
            let mut report = BotStatus::default();
            match s.routine_state(&cfg) {
                Ok(mut data) => {
                    data.sync(&cfg, now);
                    report.needs_activation = data.needs_activation(&cfg);
                    for (id, p) in data.routines {
                        let next_run_at = if report.needs_activation
                            || matches!(p.status, Status::Interrupted | Status::AwaitingApproval)
                        {
                            None
                        } else {
                            p.next(now)
                        };
                        let name = cfg
                            .schedule
                            .routines
                            .iter()
                            .find(|r| r.id == id)
                            .map(|r| r.name.clone())
                            .unwrap_or_else(|| id.clone());
                        report.routines.insert(
                            id,
                            RuntimeStatus {
                                name,
                                catch_up_slot: catch_up_slot(&p, started),
                                status: p.status,
                                trigger: p.trigger,
                                last_completed_at: p.last_completed_at,
                                next_run_at,
                                last_error: p.last_error,
                                retry_after: p.retry_after,
                            },
                        );
                    }
                }
                Err(e) => report.error = Some(e.to_string()),
            }
            reports.insert(bot.id, report);
        }
        Ok(reports)
    })
    .await
    .map_err(Into::into)
}

#[tauri::command]
pub async fn activate_local_schedules(
    bot_id: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorPayload> {
    with_store(state.store.clone(), move |s| s.activate_local(&bot_id))
        .await
        .map_err(Into::into)
}

pub async fn target(state: &AppState, id: &str) -> Result<ExecutionTarget, CoreError> {
    let id = id.to_owned();
    with_store(state.store.clone(), move |s| {
        s.get_bot(&id)?
            .config
            .map(|cfg| cfg.execution_target)
            .ok_or_else(|| {
                CoreError::Validation("Repair bot configuration before running routines.".into())
            })
    })
    .await
}

#[tauri::command]
pub async fn cancel_routine_run(
    bot_id: String,
    routine_id: String,
    state: State<'_, AppState>,
) -> Result<(), ErrorPayload> {
    match target(&state, &bot_id).await? {
        ExecutionTarget::Local => state.scheduler.cancel(&bot_id, &routine_id),
        ExecutionTarget::Remote => {
            crate::daemon_client::cancel_daemon_run(&state.data_dir, &bot_id, &routine_id).await
        }
    }
    .map_err(Into::into)
}
