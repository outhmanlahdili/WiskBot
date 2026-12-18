use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use wiskbot_core::{
    describe_schedule, is_routine_due, next_run_after, now_rfc3339, BotLoadStatus, CoreError,
    DaemonBotStatus, DaemonRoutineStatus, DaemonStatusResponse, ExecutionTarget,
};

use crate::runner::execute_headless_run;
use crate::{with_store, DaemonState, RunningBotGuard};

const FAILURE_BACKOFF_SECS: u64 = 300; // 5-minute cooldown before retrying a failed routine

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

            let routines = cfg
                .schedule
                .routines
                .iter()
                .map(|r| {
                    let next = if cfg.schedule.enabled && r.enabled {
                        next_run_after(&r.cron, now, r.last_run_at.as_deref())
                            .ok()
                            .flatten()
                            .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                    } else {
                        None
                    };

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

        Ok(DaemonStatusResponse {
            online: true,
            uptime_secs,
            port,
            data_dir,
            active_bots,
            total_pending_approvals: all_pending.len(),
            last_tick_at,
        })
    })
    .await
}

/// Evaluates all 24/7 bots once and spawns tracked headless runs for any due routines.
pub async fn run_scheduler_tick(state: Arc<DaemonState>) {
    let tick_stamp = now_rfc3339();
    if let Ok(mut guard) = state.last_tick_at.lock() {
        *guard = Some(tick_stamp);
    }

    // Prune completed background handles so memory stays bounded.
    state.prune_finished_tasks().await;

    let now = Utc::now();
    let now_inst = Instant::now();

    let candidates = match with_store(Arc::clone(&state.store), move |guard| {
        let summaries = guard.list_bots()?;
        let mut bots = Vec::new();
        for summary in summaries {
            if summary.status != BotLoadStatus::Ok
                || summary.execution_target != ExecutionTarget::Remote
            {
                continue;
            }
            if let Ok(details) = guard.get_bot(&summary.id) {
                if let Some(cfg) = details.config {
                    if cfg.schedule.enabled {
                        bots.push(cfg);
                    }
                }
            }
        }
        Ok(bots)
    })
    .await
    {
        Ok(list) => list,
        Err(err) => {
            warn!("Scheduler failed to scan bots: {err}");
            return;
        }
    };

    for cfg in candidates {
        // Pick the first due routine not currently in failure backoff so one broken routine
        // never starves sibling routines or spams retries every 30s.
        let due_routine = cfg.schedule.routines.into_iter().find(|routine| {
            let backoff_key = (cfg.id.clone(), routine.id.clone());
            if let Ok(backoff) = state.routine_backoff.lock() {
                if let Some(&until) = backoff.get(&backoff_key) {
                    if now_inst < until {
                        return false;
                    }
                }
            }
            match is_routine_due(routine, now, cfg.schedule.catch_up_missed) {
                Ok(due) => due,
                Err(err) => {
                    warn!(
                        bot_id = %cfg.id,
                        routine_id = %routine.id,
                        error = %err,
                        "Skipping routine with invalid schedule expression"
                    );
                    false
                }
            }
        });

        let Some(routine) = due_routine else {
            continue;
        };

        let Some(run_guard) = RunningBotGuard::try_acquire(Arc::clone(&state.running_bots), &cfg.id)
        else {
            continue;
        };

        let state_bg = Arc::clone(&state);
        let bot_id = cfg.id.clone();
        let routine_id = routine.id.clone();
        let routine_name = routine.name.clone();
        let cancel = state.shutdown.child_token();

        info!(bot_id = %bot_id, routine = %routine_name, "Starting scheduled 24/7 routine");
        let handle = tokio::spawn(async move {
            let _guard = run_guard;
            let res = execute_headless_run(
                Arc::clone(&state_bg.store),
                state_bg.data_dir.clone(),
                bot_id.clone(),
                Some(routine),
                None,
                cancel,
            )
            .await;

            match res {
                Ok(report) => {
                    if let Ok(mut backoff) = state_bg.routine_backoff.lock() {
                        backoff.remove(&(bot_id.clone(), routine_id.clone()));
                    }
                    info!(
                        bot_id = %bot_id,
                        status = %report.status,
                        queued_approvals = report.queued_approvals.len(),
                        "Finished scheduled routine"
                    );
                }
                Err(err) => {
                    if let Ok(mut backoff) = state_bg.routine_backoff.lock() {
                        backoff.insert(
                            (bot_id.clone(), routine_id.clone()),
                            Instant::now() + Duration::from_secs(FAILURE_BACKOFF_SECS),
                        );
                    }
                    warn!(
                        bot_id = %bot_id,
                        routine_id = %routine_id,
                        cooldown_secs = FAILURE_BACKOFF_SECS,
                        error = %err,
                        "Scheduled routine failed; entering backoff cooldown"
                    );
                }
            }
        });

        state.track_task(handle).await;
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
                _ = ticker.tick() => {
                    run_scheduler_tick(Arc::clone(&state)).await;
                }
            }
        }
    })
}
