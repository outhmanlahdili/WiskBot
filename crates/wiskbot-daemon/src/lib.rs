pub mod api;
pub mod auth;
pub mod scheduler;
pub mod telegram_bridge;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
pub use wiskbot_core::scheduler::with_store;
use wiskbot_core::{scheduler::Scheduler, BotStore, ExecutionTarget};

pub struct DaemonState {
    pub data_dir: PathBuf,
    pub store: Arc<Mutex<BotStore>>,
    pub auth_token: String,
    pub port: u16,
    pub allow_shutdown: bool,
    pub started_at: Instant,
    pub last_tick_at: Arc<Mutex<Option<String>>>,
    pub scheduler: Arc<Scheduler>,
    pub shutdown: CancellationToken,
}

impl DaemonState {
    pub fn new(data_dir: PathBuf, store: BotStore, auth_token: String, port: u16) -> Self {
        Self::new_with_shutdown(data_dir, store, auth_token, port, true)
    }

    pub fn new_with_shutdown(
        data_dir: PathBuf,
        store: BotStore,
        auth_token: String,
        port: u16,
        allow_shutdown: bool,
    ) -> Self {
        let store = Arc::new(Mutex::new(store));
        let scheduler = Scheduler::new(
            store.clone(),
            data_dir.clone(),
            ExecutionTarget::Remote,
            |provider| Ok(auth::resolve_provider_secret_headless(provider).0),
            |_, _| {},
        );
        Self {
            data_dir,
            store,
            auth_token,
            port,
            allow_shutdown,
            started_at: Instant::now(),
            last_tick_at: Arc::new(Mutex::new(None)),
            shutdown: scheduler.shutdown.clone(),
            scheduler,
        }
    }

    pub async fn wait_for_in_flight_tasks(&self, max_wait: Duration) {
        self.scheduler.drain(max_wait).await;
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
    async fn sandbox_requires_auth_sync_and_explicit_write_approval() {
        let (_data, work, state) = test_state();
        let app = api::build_router(Arc::clone(&state));
        let request = |uri: &str, body: serde_json::Value| {
            Request::builder()
                .method(if uri.starts_with("/sync/") { Method::PUT } else { Method::POST })
                .uri(uri)
                .header(AUTHORIZATION, format!("Bearer {}", state.auth_token))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())).unwrap()
        };
        let status = || request("/bots/wisk/sandbox/control", serde_json::json!({"action":"status"}));
        let mut unauth = status();
        unauth.headers_mut().remove(AUTHORIZATION);
        assert_eq!(app.clone().oneshot(unauth).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(app.clone().oneshot(status()).await.unwrap().status(), StatusCode::FORBIDDEN);

        let bot = state.store.lock().unwrap().get_bot("wisk").unwrap();
        let mut config = bot.config.unwrap();
        config.permissions.sandbox = true;
        let sync = request("/sync/sandbox-bots/wisk", serde_json::json!({
            "config": config, "skill_md":bot.skill_md, "memory_md":bot.memory_md
        }));
        assert_eq!(app.clone().oneshot(sync).await.unwrap().status(), StatusCode::OK);
        assert_eq!(app.clone().oneshot(status()).await.unwrap().status(), StatusCode::OK);
        for (decision, expected) in [
            (None, StatusCode::FORBIDDEN),
            (Some("allow_task_edits"), StatusCode::FORBIDDEN),
            (Some("approve_once"), StatusCode::BAD_REQUEST), // No computer started
        ] {
            let write = request("/bots/wisk/sandbox/execute", serde_json::json!({
                "call": ToolCall::WriteFile {path:"host.txt".into(), content:"never".into()},
                "decision":decision
            }));
            assert_eq!(app.clone().oneshot(write).await.unwrap().status(), expected);
            assert!(!work.path().join("host.txt").exists());
        }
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

        let store = state.store.lock().unwrap();
        let guard = store.try_run_lock("wisk").unwrap();
        assert!(store.try_run_lock("wisk").is_err());
        drop(guard);
        assert!(store.try_run_lock("wisk").is_ok());
    }

    #[tokio::test]
    async fn api_sync_push_pull_cursor_fallback_and_remote_shutdown_guard() {
        let (_data_dir, work_dir, _base_state) = test_state();
        let dir2 = tempdir().expect("dir2");
        let store2 = BotStore::new(dir2.path().to_path_buf());
        store2.init_and_seed().expect("seed");
        {
            let wisk = store2.get_bot("wisk").unwrap();
            let mut cfg = wisk.config.unwrap();
            cfg.execution_target = ExecutionTarget::Remote;
            cfg.permissions.allowed_root = Some(work_dir.path().to_string_lossy().to_string());
            cfg.schedule.last_run_at = Some("2026-12-26T01:00:00Z".to_string());
            store2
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
                .unwrap();
            store2
                .append_message(
                    "wisk",
                    &wiskbot_core::ChatMessage::new(
                        wiskbot_core::ChatRole::User,
                        "First remote msg".to_string(),
                        None,
                        None,
                    ),
                )
                .unwrap();
            store2
                .append_message(
                    "wisk",
                    &wiskbot_core::ChatMessage::new(
                        wiskbot_core::ChatRole::Assistant,
                        "Second remote msg".to_string(),
                        Some("ollama".to_string()),
                        Some("llama3.2".to_string()),
                    ),
                )
                .unwrap();
        }
        let token = generate_daemon_token().unwrap();
        let state = Arc::new(DaemonState::new_with_shutdown(
            dir2.path().to_path_buf(),
            store2,
            token.clone(),
            47831,
            false,
        ));
        let app = api::build_router(Arc::clone(&state));

        // Remote shutdown disabled -> 403 Forbidden
        let shut = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/shutdown")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(shut.status(), StatusCode::FORBIDDEN);

        // Unauthorized sync -> 401
        let unauth = app
            .clone()
            .oneshot(Request::builder().uri("/sync/bots").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // GET /sync/bots lists wisk
        let list_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sync/bots")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list_bytes = list_resp.into_body().collect().await.unwrap().to_bytes();
        let meta: Vec<wiskbot_core::SyncBotMeta> = serde_json::from_slice(&list_bytes).unwrap();
        assert!(meta.iter().any(|b| b.id == "wisk"));

        // GET /sync/bots/wisk with unknown cursor falls back cleanly (cursor_found = false)
        let pull_fallback = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sync/bots/wisk?after_message_id=missing_id")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pull_fallback.status(), StatusCode::OK);
        let pb = pull_fallback.into_body().collect().await.unwrap().to_bytes();
        let pulled: wiskbot_core::BotSyncPullResponse = serde_json::from_slice(&pb).unwrap();
        assert!(!pulled.messages_cursor_found);
        assert_eq!(pulled.messages.len(), 2);

        // Incremental pull after first message returns only second message (cursor_found = true)
        let first_id = pulled.messages[0].id.clone();
        let pull_inc = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/sync/bots/wisk?after_message_id={first_id}"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let ib = pull_inc.into_body().collect().await.unwrap().to_bytes();
        let inc: wiskbot_core::BotSyncPullResponse = serde_json::from_slice(&ib).unwrap();
        assert!(inc.messages_cursor_found);
        assert_eq!(inc.messages.len(), 1);
        assert_eq!(inc.messages[0].content, "Second remote msg");

        // PUT /sync/bots/wisk preserves daemon allowed_root & fresher last_run_at
        let mut push_cfg = pulled.config.clone();
        push_cfg.description = "Pushed from laptop".to_string();
        push_cfg.permissions.allowed_root = Some("/different/laptop/path".to_string());
        push_cfg.schedule.last_run_at = None;
        let push_body = serde_json::to_vec(&wiskbot_core::BotSyncPushRequest {
            config: push_cfg.clone(),
            skill_md: "# Updated Skill".to_string(),
            memory_md: "# Updated Memory".to_string(),
        })
        .unwrap();
        let push_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri("/sync/bots/wisk")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(push_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(push_resp.status(), StatusCode::OK);
        let check = state.store.lock().unwrap().get_bot("wisk").unwrap();
        let saved = check.config.unwrap();
        assert_eq!(saved.description, "Pushed from laptop");
        assert_eq!(
            saved.permissions.allowed_root.as_deref(),
            Some(work_dir.path().to_string_lossy().as_ref())
        );
        assert_eq!(
            saved.schedule.last_run_at.as_deref(),
            Some("2026-12-26T01:00:00Z")
        );
        assert_eq!(check.skill_md, "# Updated Skill");

        // PUT /sync/bots/newremote creates a brand-new bot folder safely
        push_cfg.id = "newremote".to_string();
        push_cfg.name = "New Remote".to_string();
        let upsert_body = serde_json::to_vec(&wiskbot_core::BotSyncPushRequest {
            config: push_cfg,
            skill_md: "# New".to_string(),
            memory_md: "# Mem".to_string(),
        })
        .unwrap();
        let upsert_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri("/sync/bots/newremote")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(upsert_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(upsert_resp.status(), StatusCode::OK);
        let ub = upsert_resp.into_body().collect().await.unwrap().to_bytes();
        let upserted: wiskbot_core::BotSyncPushResponse = serde_json::from_slice(&ub).unwrap();
        assert!(upserted.created);

        // GET /sync/bots/wisk?include_logs=false returns brain files without transferring logs.
        let light_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sync/bots/wisk?include_logs=false")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(light_resp.status(), StatusCode::OK);
        let lb = light_resp.into_body().collect().await.unwrap().to_bytes();
        let light: wiskbot_core::BotSyncPullResponse = serde_json::from_slice(&lb).unwrap();
        assert_eq!(light.skill_md, "# Updated Skill");
        assert!(light.messages.is_empty());
        assert!(light.audit_entries.is_empty());
        assert!(light.pending_approvals.is_empty());
    }

    #[tokio::test]
    async fn sandbox_browse_read_enforces_auth_traversal_bounds_and_offline_fail_closed() {
        let (_data, work, state) = test_state();
        let app = api::build_router(Arc::clone(&state));
        let token = state.auth_token.clone();

        // Write a host file in work_dir to prove sandbox endpoints NEVER fall back to host files.
        std::fs::write(work.path().join("host-only.txt"), "host secret").unwrap();

        // Unauthenticated requests -> 401
        for uri in [
            "/bots/wisk/sandbox/files",
            "/bots/wisk/sandbox/file?path=host-only.txt",
        ] {
            let resp = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        }

        // Sandbox disabled -> 403
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bots/wisk/sandbox/files")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Local-targeted bot ("code") -> 403
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bots/code/sandbox/files")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Enable sandbox on remote bot "wisk".
        let bot = state.store.lock().unwrap().get_bot("wisk").unwrap();
        let mut config = bot.config.unwrap();
        config.permissions.sandbox = true;
        let sync = Request::builder()
            .method(Method::PUT)
            .uri("/sync/sandbox-bots/wisk")
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "config": config,
                    "skill_md": bot.skill_md,
                    "memory_md": bot.memory_md
                })
                .to_string(),
            ))
            .unwrap();
        assert_eq!(app.clone().oneshot(sync).await.unwrap().status(), StatusCode::OK);

        // Path traversal & invalid paths rejected (400) for subdir listing
        for bad_uri in [
            "/bots/wisk/sandbox/files?path=..%2Fetc",
            "/bots/wisk/sandbox/files?path=a%2F..%2F..%2Fb",
            "/bots/wisk/sandbox/files?path=%2Fetc%2Fpasswd",
            "/bots/wisk/sandbox/files?path=C%3A%5CWindows",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(bad_uri)
                        .header(AUTHORIZATION, format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "expected 400 for {bad_uri}");
        }

        // Path traversal, root path, and invalid max_bytes rejected (400) for bounded read
        let over_cap = wiskbot_core::sandbox::MAX_SANDBOX_READ_BYTES + 1;
        for bad_uri in [
            "/bots/wisk/sandbox/file?path=.".to_string(),
            "/bots/wisk/sandbox/file?path=..%2Fsecret.txt".to_string(),
            "/bots/wisk/sandbox/file?path=%2Fetc%2Fpasswd".to_string(),
            "/bots/wisk/sandbox/file?path=notes.md&max_bytes=0".to_string(),
            format!("/bots/wisk/sandbox/file?path=notes.md&max_bytes={over_cap}"),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(&bad_uri)
                        .header(AUTHORIZATION, format!("Bearer {token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "expected 400 for {bad_uri}");
        }

        // Valid paths with computer not started / Docker offline fail closed (400) and never leak host files
        let list_offline = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/bots/wisk/sandbox/files?path=.")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list_offline.status(), StatusCode::BAD_REQUEST);
        let list_body = String::from_utf8_lossy(
            &list_offline.into_body().collect().await.unwrap().to_bytes(),
        )
        .into_owned();
        assert!(!list_body.contains("host-only.txt"));

        let read_offline = app
            .oneshot(
                Request::builder()
                    .uri("/bots/wisk/sandbox/file?path=host-only.txt&max_bytes=1024")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(read_offline.status(), StatusCode::BAD_REQUEST);
        let read_body = String::from_utf8_lossy(
            &read_offline.into_body().collect().await.unwrap().to_bytes(),
        )
        .into_owned();
        assert!(!read_body.contains("host secret"));
    }

    #[tokio::test]
    async fn sandbox_remove_validates_target_id_and_sandbox_id_scope() {
        let (data_dir, _work, state) = test_state();
        let app = api::build_router(Arc::clone(&state));
        let token = state.auth_token.clone();

        // Unauthenticated DELETE -> 401
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/bots/wisk/sandbox")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // Local-targeted bot ("code") -> 403
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/bots/code/sandbox")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Nonexistent bot -> idempotent 200 with nothing removed
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/bots/ghost-bot/sandbox")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let report: wiskbot_core::sandbox::SandboxRemovalReport =
            serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report.bot_id, "ghost-bot");
        assert!(report.container_name.is_none());
        assert!(!report.container_removed);
        assert!(!report.volume_removed);

        // Remote bot without sandbox.id -> idempotent 200 with nothing removed
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/bots/wisk/sandbox")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let report: wiskbot_core::sandbox::SandboxRemovalReport =
            serde_json::from_slice(&bytes).unwrap();
        assert!(!report.container_removed);
        assert!(!report.volume_removed);

        // Malformed sandbox.id -> 400 Bad Request (never invokes Docker with untrusted name) + audited
        std::fs::write(data_dir.path().join("bots/wisk/sandbox.id"), "--malicious-flag").unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri("/bots/wisk/sandbox")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let audits = state.store.lock().unwrap().load_audit_log("wisk").unwrap();
        assert!(audits
            .iter()
            .any(|a| a.tool == "sandbox_remove" && a.status == "error"));

        // Verify validate_removal_args enforces strict sandbox.id scope
        let valid_name = format!("wisk-wisk-{}", "a".repeat(32));
        let valid_cid = "b".repeat(64);
        assert!(
            wiskbot_core::sandbox::validate_removal_args("wisk", &valid_name, Some(&valid_cid))
                .is_ok()
        );
        assert!(
            wiskbot_core::sandbox::validate_removal_args("code", &valid_name, Some(&valid_cid))
                .is_err()
        );
        assert!(
            wiskbot_core::sandbox::validate_removal_args("wisk", &valid_name, Some("not-hex"))
                .is_err()
        );
    }

    #[tokio::test]
    async fn at8_daemon_executes_remote_room_workflow_without_desktop_ui() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        fn spawn_ollama(reply_text: &'static str) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut buf = [0; 16384];
                let mut req = Vec::new();
                loop {
                    let n = socket.read(&mut buf).unwrap();
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&buf[..n]);
                    let body = String::from_utf8_lossy(&req);
                    if let Some((h, d)) = body.split_once("\r\n\r\n") {
                        let len = h
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length: ")?
                                    .parse::<usize>()
                                    .ok()
                            })
                            .unwrap_or(0);
                        if d.len() >= len {
                            break;
                        }
                    }
                }
                let json = serde_json::json!({
                    "message": { "role": "assistant", "content": reply_text },
                    "done": true
                });
                let content = format!("{json}\n");
                let _ = write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",
                    content.len()
                );
            });
            url
        }

        let (_data_dir, _work_dir, state) = test_state();
        let room = {
            let store = state.store.lock().unwrap();
            let mut wisk = store.get_bot("wisk").unwrap().config.unwrap();
            wisk.execution_target = ExecutionTarget::Remote;
            wisk.model.inherit_workspace_default = false;
            wisk.model.provider = "ollama".into();
            wisk.model.model_id = "test".into();
            wisk.model.base_url = Some(spawn_ollama("Daemon step 1 done"));
            store
                .save_raw_config("wisk", &serde_json::to_string(&wisk).unwrap())
                .unwrap();

            let mut code = store.get_bot("code").unwrap().config.unwrap();
            code.execution_target = ExecutionTarget::Remote;
            code.model.inherit_workspace_default = false;
            code.model.provider = "ollama".into();
            code.model.model_id = "test".into();
            code.model.base_url = Some(spawn_ollama("Daemon step 2 done"));
            store
                .save_raw_config("code", &serde_json::to_string(&code).unwrap())
                .unwrap();

            store
                .create_room("Daemon Squad".into(), vec!["wisk".into(), "code".into()])
                .unwrap()
        };

        let app = api::build_router(Arc::clone(&state));
        let token = state.auth_token.clone();

        // Start workflow via authenticated daemon HTTP API.
        let start_body = serde_json::json!({
            "control": {
                "action": "start",
                "members": ["wisk", "code"],
                "task": "Run headless on daemon"
            }
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/rooms/{}/workflow", room.id))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(start_body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // Tick daemon scheduler directly and drain — zero React, zero Tauri.
        state.scheduler.tick_workflows().await.unwrap();
        state.wait_for_in_flight_tasks(Duration::from_secs(5)).await;

        // Read workflow state via HTTP API.
        let get_resp = app
            .oneshot(
                Request::builder()
                    .uri(format!("/rooms/{}/workflow", room.id))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get_resp.status(), StatusCode::OK);
        let bytes = get_resp.into_body().collect().await.unwrap().to_bytes();
        let wf: Option<wiskbot_core::workflows::Workflow> = serde_json::from_slice(&bytes).unwrap();
        let wf = wf.expect("workflow persisted");
        assert_eq!(wf.status, wiskbot_core::workflows::Status::Completed);
        assert_eq!(wf.outputs, vec!["Daemon step 1 done", "Daemon step 2 done"]);
    }

    #[tokio::test]
    async fn sprint3_daemon_status_exposes_non_secret_default_model() {
        use wiskbot_core::{ProviderStore, WorkspaceDefaultModel};

        let (_data_dir, _work_dir, state) = test_state();
        let expected = WorkspaceDefaultModel {
            provider: "openrouter".into(),
            model_id: "openrouter/free".into(),
            base_url: None,
        };
        ProviderStore::new(state.data_dir.clone())
            .set_default_model(Some(expected.clone()))
            .expect("set daemon default");

        let app = api::build_router(Arc::clone(&state));
        let token = state.auth_token.clone();
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/status")
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let raw = String::from_utf8_lossy(&bytes);
        assert!(!raw.contains("\"api_key\""));
        assert!(!raw.contains("auth_token"));
        let status: wiskbot_core::DaemonStatusResponse =
            serde_json::from_slice(&bytes).expect("parse status");
        assert_eq!(status.default_model, Some(expected));
        let route = status.default_route.expect("default_route resolved");
        assert_eq!(route.provider, "openrouter");
        assert_eq!(route.model_id, "openrouter/free");
        assert_eq!(route.transport, wiskbot_core::RouteTransport::Cloud);
        assert_eq!(route.source, wiskbot_core::RouteSource::WorkspaceDefault);
    }

    #[tokio::test]
    async fn sprint3_daemon_inheriting_bot_missing_key_fails_closed_without_http_call() {
        use wiskbot_core::{
            ProviderApiFormat, ProviderStore, UpsertCustomProviderRequest, WorkspaceDefaultModel,
        };

        let (_data_dir, _work_dir, state) = test_state();
        let pstore = ProviderStore::new(state.data_dir.clone());
        pstore
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some("daemon-cloud-test".into()),
                name: "Daemon Cloud Test".into(),
                api_format: ProviderApiFormat::Openai,
                base_url: "https://example.invalid/v1".into(),
                default_model: "test-cloud-model".into(),
                models: vec!["test-cloud-model".into()],
                requires_api_key: true,
            })
            .expect("upsert custom cloud provider");
        pstore
            .set_default_model(Some(WorkspaceDefaultModel {
                provider: "daemon-cloud-test".into(),
                model_id: "test-cloud-model".into(),
                base_url: None,
            }))
            .expect("set daemon default");

        // Configure wisk to inherit daemon's workspace default.
        let cfg = {
            let store = state.store.lock().unwrap();
            let mut wisk = store.get_bot("wisk").unwrap().config.unwrap();
            wisk.execution_target = ExecutionTarget::Remote;
            wisk.model.inherit_workspace_default = true;
            wisk.model.provider = String::new();
            wisk.model.model_id = String::new();
            wisk.model.base_url = None;
            store
                .save_raw_config("wisk", &serde_json::to_string(&wisk).unwrap())
                .unwrap();
            wisk
        };

        let err = state
            .scheduler
            .manual("wisk", Some("daily-brief".into()), None)
            .await
            .unwrap_err();
        let err_msg = err.to_string();
        assert!(
            err_msg.to_lowercase().contains("daemon") || err_msg.to_lowercase().contains("key"),
            "expected actionable daemon missing-key error, got: {err_msg}"
        );
        state.wait_for_in_flight_tasks(Duration::from_secs(5)).await;

        let rt = state.store.lock().unwrap().routine_state(&cfg).unwrap();
        let p = rt.routines.get("daily-brief").expect("routine progress");
        assert_eq!(p.status, wiskbot_core::run_state::Status::Failed);
        let persisted_err = p.last_error.as_deref().unwrap_or("");
        assert!(
            persisted_err.to_lowercase().contains("daemon")
                || persisted_err.to_lowercase().contains("key"),
            "expected actionable daemon missing-key error, got: {persisted_err}"
        );
    }
}
