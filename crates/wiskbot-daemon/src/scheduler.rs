use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use wiskbot_core::{
    describe_schedule, now_rfc3339, BotLoadStatus, CoreError, DaemonBotStatus, DaemonRoutineStatus,
    DaemonStatusResponse, ExecutionTarget,
};

use crate::{with_store, DaemonState};

/// Computes live `/status` snapshot for all 24/7 daemon-managed bots, their routines, and pending approvals.
pub async fn build_daemon_status(state: &DaemonState) -> Result<DaemonStatusResponse, CoreError> {
    let now = Utc::now();
    let store = Arc::clone(&state.store);
    let data_dir = state.data_dir.to_string_lossy().to_string();
    let port = state.port;
    let uptime_secs = state.started_at.elapsed().as_secs();
    let last_tick_at = state.last_tick_at.lock().ok().and_then(|g| g.clone());

    with_store(store, move |guard| {
        let summaries = guard.list_bots()?;
        let all_pending = match guard.load_pending_approvals(None) {
            Ok(items) => items,
            Err(err) => {
                warn!(error = %err, "Failed to read pending_approvals.json while building status");
                Vec::new()
            }
        };

        let mut active_bots = Vec::new();
        for summary in summaries {
            if summary.status != BotLoadStatus::Ok
                || summary.execution_target != ExecutionTarget::Remote
            {
                continue;
            }
            let Ok(details) = guard.get_bot(&summary.id) else {
                continue;
            };
            let Some(cfg) = details.config else {
                continue;
            };

            let runtime = guard.routine_state(&cfg).ok();
            let routines = cfg
                .schedule
                .routines
                .iter()
                .map(|r| {
                    let next = runtime
                        .as_ref()
                        .and_then(|s| s.routines.get(&r.id))
                        .and_then(|p| p.next(now));
                    DaemonRoutineStatus {
                        id: r.id.clone(),
                        name: r.name.clone(),
                        cron: r.cron.clone(),
                        description: describe_schedule(&r.cron),
                        enabled: r.enabled,
                        last_run_at: r.last_run_at.clone(),
                        next_run_at: next,
                    }
                })
                .collect();

            let pending_for_bot = all_pending
                .iter()
                .filter(|item| item.bot_id == cfg.id)
                .count();

            active_bots.push(DaemonBotStatus {
                id: cfg.id,
                name: cfg.name,
                execution_target: cfg.execution_target,
                schedule_enabled: cfg.schedule.enabled,
                catch_up_missed: cfg.schedule.catch_up_missed,
                last_run_at: cfg.schedule.last_run_at,
                routines,
                pending_approvals: pending_for_bot,
            });
        }

        let default_model = wiskbot_core::ProviderStore::new(guard.data_dir().to_path_buf())
            .default_model()
            .ok()
            .flatten();
        let default_route = wiskbot_core::resolve_workspace_default_route(guard.data_dir())
            .ok()
            .flatten();

        Ok(DaemonStatusResponse {
            online: true,
            uptime_secs,
            port,
            data_dir,
            active_bots,
            total_pending_approvals: all_pending
                .iter()
                .filter(|a| a.execution_target != Some(ExecutionTarget::Local))
                .count(),
            last_tick_at,
            default_model,
            default_route,
        })
    })
    .await
}

pub async fn run_scheduler_tick(state: Arc<DaemonState>) {
    if let Ok(mut last) = state.last_tick_at.lock() {
        *last = Some(now_rfc3339());
    }
    if let Err(err) = state.scheduler.tick().await {
        warn!("Schedule scan failed: {err}");
    }
}

/// Spawns the periodic background scheduler loop until `shutdown` is cancelled.
pub fn spawn_scheduler_loop(
    state: Arc<DaemonState>,
    tick_secs: u64,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    let interval_secs = tick_secs.max(5);
    tokio::spawn(async move {
        let wake = state.scheduler.wake_handle();
        // Run an initial wake/startup catch-up pass shortly after boot.
        run_scheduler_tick(Arc::clone(&state)).await;

        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Consume first immediate tick since we just ran the startup pass.
        ticker.tick().await;

        loop {
            tokio::select! {
                _ = shutdown.cancelled() => {
                    info!("Scheduler loop shutting down");
                    break;
                }
                _ = wake.notified() => {
                    ticker.reset();
                    run_scheduler_tick(Arc::clone(&state)).await;
                }
                _ = ticker.tick() => {
                    run_scheduler_tick(Arc::clone(&state)).await;
                }
            }
        }
    })
}
