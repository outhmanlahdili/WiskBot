pub mod api;
pub mod auth;
pub mod runner;
pub mod scheduler;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use wiskbot_core::{BotStore, CoreError};

/// Offloads blocking `BotStore` disk/lock operations onto Tokio's blocking thread pool.
pub async fn with_store<T, F>(store: Arc<Mutex<BotStore>>, op: F) -> Result<T, CoreError>
where
    T: Send + 'static,
    F: FnOnce(&BotStore) -> Result<T, CoreError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let guard = store
            .lock()
            .map_err(|_| CoreError::Validation("Internal BotStore lock poisoned".to_string()))?;
        op(&guard)
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Background workspace task failed: {e}")))?
}

/// RAII drop guard ensuring `running_bots` entries are always released on return, panic, or future drop.
pub struct RunningBotGuard {
    set: Arc<Mutex<HashSet<String>>>,
    bot_id: String,
}

impl RunningBotGuard {
    pub fn try_acquire(set: Arc<Mutex<HashSet<String>>>, bot_id: &str) -> Option<Self> {
        let mut guard = set.lock().ok()?;
        if guard.insert(bot_id.to_string()) {
            Some(Self {
                set: Arc::clone(&set),
                bot_id: bot_id.to_string(),
            })
        } else {
            None
        }
    }
}

impl Drop for RunningBotGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.set.lock() {
            guard.remove(&self.bot_id);
        }
    }
}

pub struct DaemonState {
    pub data_dir: PathBuf,
    pub store: Arc<Mutex<BotStore>>,
    pub auth_token: String,
    pub port: u16,
    pub started_at: Instant,
    pub last_tick_at: Arc<Mutex<Option<String>>>,
    pub running_bots: Arc<Mutex<HashSet<String>>>,
    pub routine_backoff: Arc<Mutex<HashMap<(String, String), Instant>>>,
    in_flight_tasks: tokio::sync::Mutex<Vec<JoinHandle<()>>>,
    pub shutdown: CancellationToken,
}

impl DaemonState {
    pub fn new(data_dir: PathBuf, store: BotStore, auth_token: String, port: u16) -> Self {
        Self {
            data_dir,
            store: Arc::new(Mutex::new(store)),
            auth_token,
            port,
            started_at: Instant::now(),
            last_tick_at: Arc::new(Mutex::new(None)),
            running_bots: Arc::new(Mutex::new(HashSet::new())),
            routine_backoff: Arc::new(Mutex::new(HashMap::new())),
            in_flight_tasks: tokio::sync::Mutex::new(Vec::new()),
            shutdown: CancellationToken::new(),
        }
    }

    pub async fn track_task(&self, handle: JoinHandle<()>) {
        let mut tasks = self.in_flight_tasks.lock().await;
        tasks.retain(|h| !h.is_finished());
        tasks.push(handle);
    }

    pub async fn prune_finished_tasks(&self) {
        let mut tasks = self.in_flight_tasks.lock().await;
        tasks.retain(|h| !h.is_finished());
    }

    /// Awaits all currently tracked background routine tasks up to `max_wait`.
    pub async fn wait_for_in_flight_tasks(&self, max_wait: Duration) {
        let handles: Vec<JoinHandle<()>> = {
            let mut tasks = self.in_flight_tasks.lock().await;
            std::mem::take(&mut *tasks)
        };
        if handles.is_empty() {
            return;
        }
        let join_all = async move {
            for h in handles {
                let _ = h.await;
            }
        };
        let _ = tokio::time::timeout(max_wait, join_all).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header::AUTHORIZATION, Method, Request, StatusCode};
    use http_body_util::BodyExt;
    use tempfile::tempdir;
    use tower::ServiceExt;
    use wiskbot_core::{
        generate_daemon_token, ApprovalDecision, DaemonHealthResponse, DaemonStatusResponse,
        ExecutionTarget, QueuedApproval, QueuedApprovalStatus, ResolveQueuedApprovalRequest,
        ResolveQueuedApprovalResponse, RoutineConfig, ScheduleConfig, ToolCall,
        UpdateBotConfigRequest,
    };

    fn test_state() -> (tempfile::TempDir, tempfile::TempDir, Arc<DaemonState>) {
        let data_dir = tempdir().expect("data_dir");
        let work_dir = tempdir().expect("work_dir");
        let store = BotStore::new(data_dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        let wisk = store.get_bot("wisk").expect("get wisk");
        let mut cfg = wisk.config.expect("cfg");
        cfg.execution_target = ExecutionTarget::Remote;
        cfg.permissions.allowed_root = Some(work_dir.path().to_string_lossy().to_string());
        cfg.schedule = ScheduleConfig {
            enabled: true,
            catch_up_missed: true,
            last_run_at: None,
            routines: vec![RoutineConfig {
                id: "daily-brief".to_string(),
                name: "Daily Brief".to_string(),
                prompt: "Summarize workspace updates.".to_string(),
                cron: "@every 30m".to_string(),
                enabled: true,
                last_run_at: None,
            }],
        };

        store
            .update_bot_config(
                "wisk",
                UpdateBotConfigRequest {
                    name: cfg.name,
                    avatar_id: cfg.avatar_id,
                    description: cfg.description,
                    role: cfg.role,
                    execution_target: cfg.execution_target,
                    model: cfg.model,
                    permissions: cfg.permissions,
                    schedule: cfg.schedule,
                },
            )
            .expect("update wisk");

        let token = generate_daemon_token().expect("token");
        let state = Arc::new(DaemonState::new(
            data_dir.path().to_path_buf(),
            store,
            token,
            47831,
        ));
        (data_dir, work_dir, state)
    }

    #[tokio::test]
    async fn api_enforces_bearer_token_on_all_endpoints() {
        let (_data_dir, _work_dir, state) = test_state();
        let app = api::build_router(Arc::clone(&state));

        // Missing token -> 401
        let resp = app
            .clone()
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // Wrong token -> 401
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/status")
                    .header(AUTHORIZATION, "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // Valid token on /health -> 200
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let health: DaemonHealthResponse = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(health.status, "ok");
        assert_eq!(health.port, 47831);

        // Valid token on /status -> lists 24/7 bot with scheduled routine
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/status")
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let status: DaemonStatusResponse = serde_json::from_slice(&bytes).unwrap();
        assert!(status.online);
        assert_eq!(status.active_bots.len(), 1);
        assert_eq!(status.active_bots[0].id, "wisk");
        assert_eq!(status.active_bots[0].routines.len(), 1);
        assert!(status.active_bots[0].routines[0].next_run_at.is_some());
    }

    #[tokio::test]
    async fn api_queues_resolves_prevents_cross_bot_and_blocks_replay() {
        let (_data_dir, work_dir, state) = test_state();
        let app = api::build_router(Arc::clone(&state));

        let approve_item = {
            let guard = state.store.lock().unwrap();
            guard
                .enqueue_approval(QueuedApproval::new(
                    "wisk".to_string(),
                    Some("daily-brief".to_string()),
                    Some("Daily Brief".to_string()),
                    ToolCall::WriteFile {
                        path: "report.md".to_string(),
                        content: "# Report\nApproved from desktop.".to_string(),
                    },
                ))
                .expect("enqueue approve")
        };

        let deny_item = {
            let guard = state.store.lock().unwrap();
            guard
                .enqueue_approval(QueuedApproval::new(
                    "wisk".to_string(),
                    Some("daily-brief".to_string()),
                    Some("Daily Brief".to_string()),
                    ToolCall::WriteFile {
                        path: "should-not-exist.txt".to_string(),
                        content: "nope".to_string(),
                    },
                ))
                .expect("enqueue deny")
        };

        // GET /approvals returns both pending items.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/approvals?bot_id=wisk")
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let listed: Vec<QueuedApproval> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(listed.len(), 2);

        // Cross-bot resolve attempt (passing bot_id="code" for wisk's approval) -> 400
        let cross_bot_body = serde_json::to_vec(&ResolveQueuedApprovalRequest {
            bot_id: "code".to_string(),
            decision: ApprovalDecision::ApproveOnce,
        })
        .unwrap();
        let cross_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/approvals/{}", approve_item.request_id))
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .header("content-type", "application/json")
                    .body(Body::from(cross_bot_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(cross_resp.status(), StatusCode::BAD_REQUEST);
        assert!(!work_dir.path().join("report.md").exists());

        // Approve first item with matching bot_id -> file created & logged.
        let approve_body = serde_json::to_vec(&ResolveQueuedApprovalRequest {
            bot_id: "wisk".to_string(),
            decision: ApprovalDecision::ApproveOnce,
        })
        .unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/approvals/{}", approve_item.request_id))
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .header("content-type", "application/json")
                    .body(Body::from(approve_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let resolved: ResolveQueuedApprovalResponse = serde_json::from_slice(&bytes).unwrap();
        assert!(resolved.executed);
        assert_eq!(resolved.approval.status, QueuedApprovalStatus::Executed);
        assert_eq!(
            std::fs::read_to_string(work_dir.path().join("report.md")).expect("report written"),
            "# Report\nApproved from desktop."
        );

        // Deny second item -> file is NOT created.
        let deny_body = serde_json::to_vec(&ResolveQueuedApprovalRequest {
            bot_id: "wisk".to_string(),
            decision: ApprovalDecision::Deny,
        })
        .unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/approvals/{}", deny_item.request_id))
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .header("content-type", "application/json")
                    .body(Body::from(deny_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let denied: ResolveQueuedApprovalResponse = serde_json::from_slice(&bytes).unwrap();
        assert!(!denied.executed);
        assert_eq!(denied.approval.status, QueuedApprovalStatus::Denied);
        assert!(!work_dir.path().join("should-not-exist.txt").exists());

        // Audit log recorded both outcomes and queue has 0 pending items left.
        let guard = state.store.lock().unwrap();
        assert!(guard.load_pending_approvals(None).unwrap().is_empty());
        assert_eq!(guard.load_audit_log("wisk").unwrap().len(), 2);

        // Replaying an already-resolved approval must be rejected (400).
        drop(guard);
        let replay_body = serde_json::to_vec(&ResolveQueuedApprovalRequest {
            bot_id: "wisk".to_string(),
            decision: ApprovalDecision::ApproveOnce,
        })
        .unwrap();
        let replay = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/approvals/{}", approve_item.request_id))
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .header("content-type", "application/json")
                    .body(Body::from(replay_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(replay.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn api_rejects_unknown_routine_preserves_last_run_at_and_releases_running_guard() {
        let (_data_dir, _work_dir, state) = test_state();
        let app = api::build_router(Arc::clone(&state));

        // Unknown routine_id returns 400 Bad Request.
        let body = serde_json::to_vec(&wiskbot_core::TriggerRunRequest {
            routine_id: Some("does-not-exist".to_string()),
            prompt: None,
        })
        .unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/bots/wisk/run")
                    .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // mark_routine_run updates schedule timestamps while keeping SKILL.md and MEMORY.md untouched.
        let guard = state.store.lock().unwrap();
        let before = guard.get_bot("wisk").unwrap();
        let after = guard
            .mark_routine_run("wisk", Some("daily-brief"), "2026-12-18T12:00:00Z")
            .unwrap();
        assert_eq!(after.skill_md, before.skill_md);
        assert_eq!(after.memory_md, before.memory_md);

        // Stale desktop update_bot_config with last_run_at=None must NOT overwrite fresher daemon timestamp!
        let mut stale_cfg = after.config.clone().unwrap();
        stale_cfg.schedule.last_run_at = None;
        stale_cfg.schedule.routines[0].last_run_at = None;
        let after_desktop_save = guard
            .update_bot_config(
                "wisk",
                UpdateBotConfigRequest {
                    name: stale_cfg.name,
                    avatar_id: stale_cfg.avatar_id,
                    description: "Edited from desktop".to_string(),
                    role: stale_cfg.role,
                    execution_target: stale_cfg.execution_target,
                    model: stale_cfg.model,
                    permissions: stale_cfg.permissions,
                    schedule: stale_cfg.schedule,
                },
            )
            .unwrap();
        let saved_cfg = after_desktop_save.config.unwrap();
        assert_eq!(
            saved_cfg.schedule.last_run_at.as_deref(),
            Some("2026-12-18T12:00:00Z")
        );
        assert_eq!(
            saved_cfg.schedule.routines[0].last_run_at.as_deref(),
            Some("2026-12-18T12:00:00Z")
        );
        drop(guard);

        // RAII RunningBotGuard releases bot on drop.
        {
            let _g1 = RunningBotGuard::try_acquire(Arc::clone(&state.running_bots), "wisk")
                .expect("acquire");
            assert!(
                RunningBotGuard::try_acquire(Arc::clone(&state.running_bots), "wisk").is_none()
            );
        }
        assert!(RunningBotGuard::try_acquire(Arc::clone(&state.running_bots), "wisk").is_some());
    }
}
