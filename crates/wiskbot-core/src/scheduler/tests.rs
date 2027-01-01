use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::Duration as Wait,
};
use tempfile::{tempdir, TempDir};

fn setup() -> (TempDir, BotStore, BotConfig) {
    let dir = tempdir().unwrap();
    let store = BotStore::new(dir.path().to_owned());
    store.init_and_seed().unwrap();
    let mut cfg = store.get_bot("wisk").unwrap().config.unwrap();
    cfg.schedule.enabled = true;
    cfg.schedule.routines = vec![RoutineConfig {
        id: "brief".into(),
        name: "Brief".into(),
        cron: "@every 1m".into(),
        prompt: "Give a summary".into(),
        enabled: true,
        last_run_at: None,
    }];
    cfg.model.inherit_workspace_default = false;
    cfg.model.provider = "ollama".into();
    cfg.model.model_id = "test".into();
    (dir, store, cfg)
}

fn save(s: &BotStore, cfg: &BotConfig) {
    s.save_raw_config("wisk", &serde_json::to_string(cfg).unwrap())
        .unwrap();
}

fn host(s: &BotStore, target: ExecutionTarget) -> Arc<Scheduler> {
    Scheduler::new(
        Arc::new(Mutex::new(s.clone())),
        s.data_dir().into(),
        target,
        |_| Ok(None),
        |_, _| {},
    )
}

fn mock(cfg: &mut BotConfig, answers: Vec<&'static str>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    cfg.model.base_url = Some(format!("http://{}", server.local_addr().unwrap()));
    std::thread::spawn(move || {
        for text in answers {
            let (mut socket, _) = server.accept().unwrap();
            socket.set_read_timeout(Some(Wait::from_secs(5))).unwrap();
            let mut buf = [0; 32768];
            let mut request = Vec::new();
            loop {
                let n = socket.read(&mut buf).unwrap();
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&buf[..n]);
                let body = String::from_utf8_lossy(&request);
                if let Some((headers, data)) = body.split_once("\r\n\r\n") {
                    let len = headers
                        .lines()
                        .find_map(|h| {
                            h.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap();
                    if data.len() >= len {
                        break;
                    }
                }
            }
            if text == "slow" {
                std::thread::sleep(Wait::from_secs(2));
                return;
            }
            let json =
                serde_json::json!({"message":{"role":"assistant","content":text},"done":true});
            let content = format!("{json}\n");
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",content.len()).unwrap();
        }
    });
}

#[test]
fn first_run_catchup_interval_cron_and_window() {
    let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
    let start = at("2026-12-01T08:00:00Z");
    let now = at("2026-12-01T10:15:00Z");
    let slot = crate::schedule::latest_slot;
    assert_eq!(
        slot("@every 1m", start, start + Duration::seconds(150), false).unwrap(),
        Some(start + Duration::minutes(2))
    );
    assert!(
        slot("@every 1h", start, start + Duration::minutes(59), true)
            .unwrap()
            .is_none()
    );
    for expr in ["@every 1h", "0 * * * *"] {
        assert_eq!(
            slot(expr, start, now, true).unwrap(),
            Some(at("2026-12-01T10:00:00Z"))
        );
        assert_eq!(slot(expr, start, now, false).unwrap(), None);
        assert_eq!(
            slot(expr, start, now - Duration::minutes(15), false).unwrap(),
            Some(at("2026-12-01T10:00:00Z"))
        );
    }
    assert_eq!(
        slot("0 9 1 * *", start, now + Duration::days(8), true).unwrap(),
        None
    );
}

#[tokio::test]
async fn existing_local_requires_activation_and_corrupt_state_is_preserved() {
    let (_dir, s, cfg) = setup();
    let path = s.bots_dir().join("wisk");
    std::fs::write(
        path.join("config.json"),
        serde_json::to_string(&cfg).unwrap(),
    )
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick().await.unwrap();
    assert!(s.routine_state(&cfg).unwrap().needs_activation(&cfg));
    s.activate_local("wisk").unwrap();
    assert!(!s.routine_state(&cfg).unwrap().needs_activation(&cfg));
    std::fs::write(path.join("routine_state.json"), "{oops").unwrap();
    h.tick().await.unwrap();
    assert!(h.manual("wisk", Some("brief".into()), None).await.is_err());
    assert_eq!(
        std::fs::read_to_string(path.join("routine_state.json")).unwrap(),
        "{oops"
    );
}

#[tokio::test]
async fn local_tick_queues_all_siblings_and_respects_ownership_and_busy_chat() {
    let (_dir, s, mut cfg) = setup();
    cfg.schedule.routines[0].cron = "@every 5m".into();
    let mut second = cfg.schedule.routines[0].clone();
    second.id = "other".into();
    cfg.schedule.routines.push(second);
    mock(&mut cfg, vec!["first", "second"]);
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        for p in state.routines.values_mut() {
            p.activated_at = Utc::now() - Duration::seconds(390);
        }
        Ok(())
    })
    .unwrap();
    let local = host(&s, ExecutionTarget::Local);
    let remote = host(&s, ExecutionTarget::Remote);
    remote.tick().await.unwrap();
    assert!(remote
        .manual("wisk", Some("brief".into()), None)
        .await
        .is_err());
    let lock = s.try_run_lock("wisk").unwrap();
    local.tick().await.unwrap();
    assert!(s
        .routine_state(&cfg)
        .unwrap()
        .routines
        .values()
        .all(|p| p.status == Status::Queued));
    assert!(s.delete_bot("wisk").is_err());
    drop(lock);
    local.tick().await.unwrap();
    local.drain(Wait::from_secs(10)).await;
    let state = s.routine_state(&cfg).unwrap();
    assert!(
        state
            .routines
            .values()
            .all(|p| p.status == Status::Completed && p.trigger == Trigger::CatchUp),
        "{state:?}"
    );
    save(&s, &cfg);
    assert!(s
        .get_bot("wisk")
        .unwrap()
        .config
        .unwrap()
        .schedule
        .last_run_at
        .is_some());
    local.tick().await.unwrap();
    local.drain(Wait::from_secs(5)).await;
    assert_eq!(s.load_messages("wisk").unwrap().len(), 4);
}

const MEMORY:&str="```wiskbot_tool\n{\"tool\":\"update_memory\",\"arguments\":{\"mode\":\"append\",\"content\":\"Saved exactly once\"}}\n```";

#[tokio::test]
async fn gated_memory_resumes_once_after_restart_and_manual_keeps_schedule() {
    let (_dir, s, mut cfg) = setup();
    cfg.permissions.update_memory = PermissionMode::Allow;
    mock(&mut cfg, vec![MEMORY, "All done", MEMORY]);
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    assert_eq!(run.status, "awaiting_approval");
    let q = &run.queued_approvals[0];
    assert_eq!(q.execution_target, Some(ExecutionTarget::Local));
    let before = s.get_bot("wisk").unwrap();
    assert!(!before.memory_md.contains("Saved exactly once"));
    assert!(before.config.unwrap().schedule.last_run_at.is_none());
    drop(h);
    let h = host(&s, ExecutionTarget::Local);
    h.tick().await.unwrap();
    let result = h
        .resolve("wisk", &q.request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(result.executed, "{}", result.output);
    assert!(h
        .resolve("wisk", &q.request_id, ApprovalDecision::ApproveOnce)
        .await
        .is_err());
    let state = s.routine_state(&cfg).unwrap();
    assert_eq!(state.routines["brief"].status, Status::Completed);
    assert!(state.routines["brief"].last_processed_slot.is_none());
    assert_eq!(
        s.load_messages("wisk").unwrap().last().unwrap().content,
        "All done"
    );
    let next = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    h.resolve(
        "wisk",
        &next.queued_approvals[0].request_id,
        ApprovalDecision::Deny,
    )
    .await
    .unwrap();
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Denied
    );
    assert_eq!(
        s.get_bot("wisk")
            .unwrap()
            .memory_md
            .matches("Saved exactly once")
            .count(),
        1
    );
}

#[tokio::test]
async fn cancel_and_recover_without_replaying_an_uncertain_action() {
    let (_dir, s, mut cfg) = setup();
    mock(&mut cfg, vec!["slow"]);
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let other = h.clone();
    let task = tokio::spawn(async move { other.manual("wisk", Some("brief".into()), None).await });
    for _ in 0..100 {
        if h.cancel("wisk", "brief").is_ok() {
            break;
        }
        tokio::time::sleep(Wait::from_millis(10)).await;
    }
    assert!(matches!(task.await.unwrap(), Err(CoreError::Cancelled)));
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Cancelled
    );
    s.edit_state("wisk", |_, d| {
        d.routines.get_mut("brief").unwrap().status = Status::Running;
        Ok(())
    })
    .unwrap();
    h.tick().await.unwrap();
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Interrupted
    );
}

#[tokio::test]
async fn outage_retry_survives_restart_and_schedule_change_clears_backlog() {
    let (_dir, s, mut cfg) = setup();
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    cfg.model.base_url = Some(format!("http://{addr}"));
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        state.routines.get_mut("brief").unwrap().activated_at = Utc::now() - Duration::minutes(3);
        Ok(())
    })
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick().await.unwrap();
    h.drain(Wait::from_secs(10)).await;
    let state = s.routine_state(&cfg).unwrap();
    assert_eq!(state.routines["brief"].status, Status::Failed);
    assert!(state.routines["brief"].retry_after.is_some());
    let restarted = host(&s, ExecutionTarget::Local);
    restarted.tick().await.unwrap();
    assert_eq!(state, s.routine_state(&cfg).unwrap());
    cfg.schedule.routines[0].cron = "@daily".into();
    save(&s, &cfg);
    let after = s.routine_state(&cfg).unwrap();
    assert_eq!(after.routines["brief"].status, Status::Idle);
    assert!(after.routines["brief"].retry_after.is_none());
    assert!(s.load_messages("wisk").unwrap().is_empty());
}

#[tokio::test]
async fn daemon_owns_remote_schedule_and_switch_does_not_replay() {
    let (_dir, s, mut cfg) = setup();
    cfg.execution_target = ExecutionTarget::Remote;
    mock(&mut cfg, vec!["remote complete"]);
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        state.routines.get_mut("brief").unwrap().activated_at = Utc::now() - Duration::minutes(3);
        Ok(())
    })
    .unwrap();
    let remote = host(&s, ExecutionTarget::Remote);
    let local = host(&s, ExecutionTarget::Local);
    local.tick().await.unwrap();
    assert!(local
        .manual("wisk", Some("brief".into()), None)
        .await
        .is_err());
    remote.tick().await.unwrap();
    remote.drain(Wait::from_secs(10)).await;
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Completed
    );
    cfg.execution_target = ExecutionTarget::Local;
    save(&s, &cfg);
    local.tick().await.unwrap();
    local.drain(Wait::from_secs(5)).await;
    assert_eq!(s.load_messages("wisk").unwrap().len(), 2);
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Idle
    );
}

#[tokio::test]
async fn resume_and_periodic_ticks_report_one_catch_up_outcome() {
    let (_dir, store, mut cfg) = setup();
    cfg.schedule.routines[0].cron = "@every 15m".into();
    mock(&mut cfg, vec!["Summary"]);
    save(&store, &cfg);
    store
        .edit_state("wisk", |_, state| {
            state.routines.get_mut("brief").unwrap().activated_at =
                Utc::now() - Duration::minutes(35);
            Ok(())
        })
        .unwrap();
    let (events, received) = std::sync::mpsc::channel();
    let scheduler = Scheduler::new(
        Arc::new(Mutex::new(store.clone())),
        store.data_dir().into(),
        ExecutionTarget::Local,
        |_| Ok(None),
        move |bot, status| events.send((bot.to_owned(), status)).unwrap(),
    );
    scheduler.tick().await.unwrap();
    scheduler.tick().await.unwrap();
    scheduler.drain(Wait::from_secs(10)).await;
    scheduler.tick().await.unwrap();
    scheduler.drain(Wait::from_secs(10)).await;
    assert_eq!(
        store.routine_state(&cfg).unwrap().routines["brief"].trigger,
        Trigger::CatchUp
    );
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        vec![
            ("wisk".into(), Status::Running),
            ("wisk".into(), Status::Completed)
        ]
    );
}

#[tokio::test]
async fn caught_up_write_and_followup_command_each_need_separate_approval() {
    let (_dir, s, mut cfg) = setup();
    let folder = tempdir().unwrap();
    cfg.permissions.allowed_root = Some(folder.path().display().to_string());
    cfg.permissions.write_files = PermissionMode::Allow;
    cfg.permissions.shell_exec = PermissionMode::Allow;
    cfg.schedule.routines[0].cron = "@every 15m".into();
    mock(&mut cfg,vec![
        "```wiskbot_tool\n{\"tool\":\"write_file\",\"arguments\":{\"path\":\"report.md\",\"content\":\"approved\"}}\n```",
        "```wiskbot_tool\n{\"tool\":\"run_command\",\"arguments\":{\"command\":\"echo test\"}}\n```"
    ]);
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        state.routines.get_mut("brief").unwrap().activated_at = Utc::now() - Duration::minutes(35);
        Ok(())
    })
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick().await.unwrap();
    h.drain(Wait::from_secs(10)).await;
    let first = s.load_pending_approvals(None).unwrap().remove(0);
    assert_eq!(first.trigger, Some(Trigger::CatchUp));
    let report = folder.path().join("report.md");
    assert!(!report.exists());
    assert!(h
        .resolve("wisk", &first.request_id, ApprovalDecision::AllowSession)
        .await
        .is_err());
    h.resolve("wisk", &first.request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(report).unwrap(), "approved");
    let second = s.load_pending_approvals(None).unwrap().remove(0);
    assert_eq!(second.tool, "run_command");
    assert_eq!(second.run_id, first.run_id);
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].remaining_tool_turns,
        MAX_HEADLESS_TOOL_TURNS - 2
    );
    h.resolve("wisk", &second.request_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Denied
    );
    assert!(s
        .get_bot("wisk")
        .unwrap()
        .config
        .unwrap()
        .schedule
        .last_run_at
        .is_none());
    let audit = s.load_audit_log("wisk").unwrap();
    for (tool, status) in [("write_file", "success"), ("run_command", "denied")] {
        assert_eq!(audit.iter().filter(|e| e.tool == tool && e.status == status).count(), 1);
    }
    assert!(!audit.iter().any(|e| e.tool == "run_command" && e.status == "success"));
}

#[test]
fn completion_preserves_custom_config_fields() {
    let (_dir, s, cfg) = setup();
    let path = s.bots_dir().join("wisk/config.json");
    let mut json = serde_json::to_value(cfg).unwrap();
    json["custom"] = serde_json::json!({"label":"user"});
    json["schedule"]["routines"][0]["note"] = "keep".into();
    std::fs::write(&path, json.to_string()).unwrap();
    s.mark_routine_run("wisk", Some("brief"), "2026-12-25T09:00:00Z")
        .unwrap();
    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(after["custom"], json["custom"]);
    assert_eq!(after["schedule"]["routines"][0]["note"], "keep");
}

#[tokio::test]
async fn disabled_routines_are_skipped_while_enabled_sibling_runs() {
    let (_dir, s, mut cfg) = setup();
    cfg.schedule.routines[0].cron = "@every 5m".into();
    cfg.schedule.routines[0].enabled = false;
    let mut active_sibling = cfg.schedule.routines[0].clone();
    active_sibling.id = "active".into();
    active_sibling.enabled = true;
    cfg.schedule.routines.push(active_sibling);
    mock(&mut cfg, vec!["only enabled ran"]);
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        for p in state.routines.values_mut() {
            p.activated_at = Utc::now() - Duration::minutes(10);
        }
        Ok(())
    })
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick().await.unwrap();
    h.drain(Wait::from_secs(10)).await;
    let state = s.routine_state(&cfg).unwrap();
    assert_eq!(state.routines["brief"].status, Status::Idle);
    assert_eq!(state.routines["active"].status, Status::Completed);
    assert_eq!(s.load_messages("wisk").unwrap().len(), 2);

    // Master schedule toggle off skips even enabled routines.
    cfg.schedule.enabled = false;
    save(&s, &cfg);
    s.edit_state("wisk", |_, state| {
        state.routines.get_mut("active").unwrap().activated_at = Utc::now() - Duration::minutes(10);
        Ok(())
    })
    .unwrap();
    h.tick().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    assert_eq!(s.load_messages("wisk").unwrap().len(), 2);
}

#[tokio::test]
async fn deleted_routine_prunes_state_and_blocks_stale_approval() {
    let (_dir, s, mut cfg) = setup();
    mock(&mut cfg, vec![MEMORY]);
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    let q = &run.queued_approvals[0];

    // Delete the routine while its approval is pending.
    cfg.schedule.routines.clear();
    let blocked_edit = s
        .save_raw_config("wisk", &serde_json::to_string(&cfg).unwrap())
        .unwrap_err();
    assert!(
        blocked_edit.to_string().contains("Review pending actions"),
        "{blocked_edit}"
    );

    // Simulate external disk removal bypassing save_raw_config.
    std::fs::write(
        s.bots_dir().join("wisk/config.json"),
        serde_json::to_string(&cfg).unwrap(),
    )
    .unwrap();
    let err = h.manual("wisk", Some("brief".into()), None).await.unwrap_err();
    assert!(err.to_string().contains("Routine was removed"), "{err}");

    // Pending approval stays visible so ApproveOnce is blocked and Deny clears it.
    let kept = s.routine_state(&cfg).unwrap();
    assert_eq!(kept.routines["brief"].status, Status::AwaitingApproval);
    let approve_err = h
        .resolve("wisk", &q.request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap_err();
    assert!(
        approve_err.to_string().contains("Run changed. Reject the stale action."),
        "{approve_err}"
    );
    assert!(!s.get_bot("wisk").unwrap().memory_md.contains("Saved exactly once"));

    let denied = h
        .resolve("wisk", &q.request_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert!(!denied.executed);
    h.tick().await.unwrap();
    assert!(!s.routine_state(&cfg).unwrap().routines.contains_key("brief"));
}

#[tokio::test]
async fn concurrent_manual_run_rejected_while_locked_and_cancel_marks_cancelled() {
    let (_dir, s, mut cfg) = setup();
    mock(&mut cfg, vec!["slow"]);
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let first_host = h.clone();
    let first = tokio::spawn(async move {
        first_host.manual("wisk", Some("brief".into()), None).await
    });
    for _ in 0..100 {
        if s.available_lock("wisk").unwrap().is_none() {
            break;
        }
        tokio::time::sleep(Wait::from_millis(10)).await;
    }
    let overlap_err = h.manual("wisk", Some("brief".into()), None).await.unwrap_err();
    assert!(
        overlap_err.to_string().contains("Bot is busy"),
        "{overlap_err}"
    );
    h.cancel("wisk", "brief").unwrap();
    assert!(matches!(first.await.unwrap(), Err(CoreError::Cancelled)));
    assert_eq!(
        s.routine_state(&cfg).unwrap().routines["brief"].status,
        Status::Cancelled
    );
}

#[tokio::test]
async fn context_tag_is_deterministic_sha256_and_legacy_hash_requires_rereview() {
    let (_dir, s, mut cfg) = setup();
    cfg.permissions.update_memory = PermissionMode::Allow;
    mock(&mut cfg, vec![MEMORY]);
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    let q = &run.queued_approvals[0];

    let state = s.routine_state(&cfg).unwrap();
    let tag = state.routines["brief"]
        .context_tag
        .as_deref()
        .expect("context_tag should be set");
    assert!(tag.starts_with("sha256:"), "expected sha256 prefix, got {tag}");
    assert_eq!(tag.len(), "sha256:".len() + 64);

    // Computing again produces the exact same deterministic digest bound to pinned_route.
    let bot = s.runtime_bot("wisk").unwrap();
    let pinned = state.routines["brief"]
        .pinned_route
        .as_ref()
        .expect("pinned_route should be persisted before approval");
    let recomputed = context_tag(&bot, &cfg.schedule.routines[0], &q.tool_call, pinned).unwrap();
    assert_eq!(recomputed, tag);

    // Simulate a legacy unprefixed DefaultHasher tag on disk: ApproveOnce rejects cleanly without panicking.
    s.edit_state("wisk", |_, st| {
        st.routines.get_mut("brief").unwrap().context_tag = Some("9a7b3c4d12345678".into());
        Ok(())
    })
    .unwrap();
    let legacy_err = h
        .resolve("wisk", &q.request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap_err();
    assert!(
        legacy_err.to_string().contains("legacy hash"),
        "unexpected error: {legacy_err}"
    );

    // User can still cleanly deny the legacy stale approval.
    let denied = h
        .resolve("wisk", &q.request_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert!(!denied.executed);
}

#[tokio::test]
async fn runner_processes_all_parallel_native_tool_calls_and_blocks_self_scheduling() {
    let (_dir, s, mut cfg) = setup();
    let folder = tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "alpha-content").unwrap();
    std::fs::write(folder.path().join("b.txt"), "beta-content").unwrap();
    cfg.permissions.allowed_root = Some(folder.path().display().to_string());
    cfg.permissions.read_files = true;

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    cfg.model.base_url = Some(format!("http://{}", server.local_addr().unwrap()));
    std::thread::spawn(move || {
        let replies = [
            serde_json::json!({
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [
                        { "function": { "name": "read_file", "arguments": { "path": "a.txt" } } },
                        { "function": { "name": "read_file", "arguments": { "path": "b.txt" } } },
                        { "function": { "name": "schedule_routine", "arguments": { "cron": "@every 1m" } } }
                    ]
                },
                "done": true
            }),
            serde_json::json!({
                "message": {
                    "role": "assistant",
                    "content": "Read both files."
                },
                "done": true
            }),
        ];
        for reply in replies {
            let (mut socket, _) = server.accept().unwrap();
            socket.set_read_timeout(Some(Wait::from_secs(5))).unwrap();
            let mut buf = [0; 32768];
            let mut request = Vec::new();
            loop {
                let n = socket.read(&mut buf).unwrap();
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&buf[..n]);
                let body = String::from_utf8_lossy(&request);
                if let Some((headers, data)) = body.split_once("\r\n\r\n") {
                    let len = headers
                        .lines()
                        .find_map(|h| {
                            h.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap();
                    if data.len() >= len {
                        break;
                    }
                }
            }
            let content = format!("{reply}\n");
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",
                content.len()
            )
            .unwrap();
        }
    });

    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    h.set_tavily_secret_loader(|| Ok(Some("tvly-keyring-test".into())));
    assert_eq!(h.resolve_tavily_secret().as_deref(), Some("tvly-keyring-test"));

    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    assert_eq!(run.status, "completed");
    assert_eq!(run.tool_calls.len(), 3);
    assert!(run.tool_calls[0].ok && run.tool_calls[0].output.contains("alpha-content"));
    assert!(run.tool_calls[1].ok && run.tool_calls[1].output.contains("beta-content"));
    assert!(!run.tool_calls[2].ok);
    assert_eq!(run.tool_calls[2].decision, ApprovalOutcome::Blocked);
    assert!(run.tool_calls[2].output.contains("Self-scheduling tools are blocked"));
}

fn mock_capture(
    cfg: &mut BotConfig,
    replies: Vec<serde_json::Value>,
) -> Arc<Mutex<Vec<String>>> {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    cfg.model.base_url = Some(format!("http://{}", server.local_addr().unwrap()));
    let captured = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    std::thread::spawn(move || {
        for reply in replies {
            let Ok((mut socket, _)) = server.accept() else {
                return;
            };
            socket.set_read_timeout(Some(Wait::from_secs(5))).unwrap();
            let mut buf = [0; 32768];
            let mut request = Vec::new();
            loop {
                let Ok(n) = socket.read(&mut buf) else {
                    return;
                };
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&buf[..n]);
                let body = String::from_utf8_lossy(&request);
                if let Some((headers, data)) = body.split_once("\r\n\r\n") {
                    let len = headers
                        .lines()
                        .find_map(|h| {
                            h.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap_or(0);
                    if data.len() >= len {
                        if let Ok(mut guard) = cap_clone.lock() {
                            guard.push(data[..len].to_string());
                        }
                        break;
                    }
                }
            }
            if reply.get("http_error").is_some() {
                let body = r#"{"error":"upstream failure"}"#;
                let _ = write!(
                    socket,
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                continue;
            }
            let content = format!("{reply}\n");
            let _ = write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",
                content.len()
            );
        }
    });
    captured
}

fn mock_reply(text: &str) -> serde_json::Value {
    serde_json::json!({ "message": { "role": "assistant", "content": text }, "done": true })
}

fn setup_two_bot_room(
    s: &BotStore,
    target: ExecutionTarget,
    wisk_replies: Vec<serde_json::Value>,
    code_replies: Vec<serde_json::Value>,
) -> (crate::rooms::Room, TempDir, Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<String>>>) {
    let work = tempdir().unwrap();
    let mut wisk_cfg = s.get_bot("wisk").unwrap().config.unwrap();
    wisk_cfg.execution_target = target;
    wisk_cfg.model.inherit_workspace_default = false;
    wisk_cfg.model.provider = "ollama".into();
    wisk_cfg.model.model_id = "test".into();
    wisk_cfg.permissions.allowed_root = Some(work.path().display().to_string());
    wisk_cfg.permissions.write_files = PermissionMode::Ask;
    let wisk_cap = mock_capture(&mut wisk_cfg, wisk_replies);
    s.save_raw_config("wisk", &serde_json::to_string(&wisk_cfg).unwrap())
        .unwrap();

    let mut code_cfg = s.get_bot("code").unwrap().config.unwrap();
    code_cfg.execution_target = target;
    code_cfg.model.inherit_workspace_default = false;
    code_cfg.model.provider = "ollama".into();
    code_cfg.model.model_id = "test".into();
    code_cfg.permissions.allowed_root = Some(work.path().display().to_string());
    code_cfg.permissions.write_files = PermissionMode::Ask;
    let code_cap = mock_capture(&mut code_cfg, code_replies);
    s.save_raw_config("code", &serde_json::to_string(&code_cfg).unwrap())
        .unwrap();

    let room = s
        .create_room("Squad".into(), vec!["wisk".into(), "code".into()])
        .unwrap();
    (room, work, wisk_cap, code_cap)
}

#[tokio::test]
async fn at1_autonomous_multi_agent_workflow_and_concurrent_ticks_single_owner() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, wisk_cap, code_cap) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![mock_reply("Step 1 research output")],
        vec![mock_reply("Step 2 final deliverable")],
    );

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Draft a brief".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    // Fire concurrent ticks (EC-2): only one runner should execute step 0 -> step 1.
    let (r1, r2) = tokio::join!(h.tick_workflows(), h.tick_workflows());
    r1.unwrap();
    r2.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf = s
        .workflow(&room.id, None, Control::Read)
        .unwrap()
        .unwrap();
    assert_eq!(wf.status, WfStatus::Completed);
    assert_eq!(wf.current, 2);
    assert_eq!(wf.outputs, vec!["Step 1 research output", "Step 2 final deliverable"]);
    assert_eq!(wisk_cap.lock().unwrap().len(), 1);
    assert_eq!(code_cap.lock().unwrap().len(), 1);
    // Structured handoff passed step 1 summary to step 2.
    assert!(code_cap.lock().unwrap()[0].contains("Step 1 research output"));
}

#[tokio::test]
async fn at2_clean_exit_checkpoints_running_local_workflow_as_paused() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![mock_reply("First")],
        vec![mock_reply("Second")],
    );
    let wf = s
        .workflow(
            &room.id,
            None,
            Control::Start {
                members: vec!["wisk".into(), "code".into()],
                task: "Exit test".into(),
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(wf.status, WfStatus::Queued);
    assert_eq!(s.checkpoint_running_local_workflows_for_exit().unwrap(), 1);

    let reopened = BotStore::new(dir.path().to_owned());
    let paused = reopened
        .workflow(&room.id, None, Control::Read)
        .unwrap()
        .unwrap();
    assert_eq!(paused.status, WfStatus::Paused);
    assert!(paused.error.as_deref().unwrap_or("").contains("exit"));

    // Manual Resume -> scheduler completes autonomously.
    reopened
        .workflow(&room.id, Some(&paused.key()), Control::Resume)
        .unwrap();
    let h = host(&reopened, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    assert_eq!(
        reopened
            .workflow(&room.id, None, Control::Read)
            .unwrap()
            .unwrap()
            .status,
        WfStatus::Completed
    );
}

#[tokio::test]
async fn at3_and_ec7_workflow_pending_approval_survives_restart_with_room_privacy() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    s.save_memory("wisk", "TOP-SECRET-PRIVATE-MEMORY-XYZ").unwrap();
    s.append_message(
        "wisk",
        &ChatMessage::new(ChatRole::User, "PRIVATE-CHAT-HISTORY-999".into(), None, None),
    )
    .unwrap();

    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "Requesting write",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "summary.md", "content": "verified content" }
                }
            }]
        },
        "done": true
    });
    let (room, work, wisk_cap, _code_cap) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![write_call, mock_reply("Wrote summary.md cleanly.")],
        vec![mock_reply("Reviewed summary.md.")],
    );

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Write summary.md and review".into(),
        },
    )
    .unwrap();

    let h1 = host(&s, ExecutionTarget::Local);
    h1.tick_workflows().await.unwrap();
    h1.drain(Wait::from_secs(5)).await;

    // Simulate full restart (new BotStore + new Scheduler).
    let reopened = BotStore::new(dir.path().to_owned());
    assert_eq!(reopened.checkpoint_running_local_workflows_for_exit().unwrap(), 0);
    let wf = reopened
        .workflow(&room.id, None, Control::Read)
        .unwrap()
        .unwrap();
    assert_eq!(wf.status, WfStatus::WaitingApproval);
    assert!(wf.pending_approval_id.is_some());
    assert!(!work.path().join("summary.md").exists());

    // Ensure privacy isolation in persisted resume_context (EC-7).
    let resume_json = serde_json::to_string(&wf.resume_context).unwrap();
    assert!(!resume_json.contains("TOP-SECRET-PRIVATE-MEMORY-XYZ"));
    assert!(!resume_json.contains("PRIVATE-CHAT-HISTORY-999"));

    let pending = reopened.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].room_id.as_deref(), Some(room.id.as_str()));

    let h2 = host(&reopened, ExecutionTarget::Local);
    let resp = h2
        .resolve(&pending[0].bot_id, &pending[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(resp.executed);
    assert_eq!(
        std::fs::read_to_string(work.path().join("summary.md")).unwrap(),
        "verified content"
    );

    h2.tick_workflows().await.unwrap();
    h2.drain(Wait::from_secs(5)).await;

    // Verify resumed provider prompt also never contained private data.
    let caps = wisk_cap.lock().unwrap();
    assert!(caps.len() >= 2);
    assert!(!caps[1].contains("TOP-SECRET-PRIVATE-MEMORY-XYZ"));
    assert!(!caps[1].contains("PRIVATE-CHAT-HISTORY-999"));

    let done = reopened
        .workflow(&room.id, None, Control::Read)
        .unwrap()
        .unwrap();
    assert_eq!(done.status, WfStatus::Completed);
}

#[tokio::test]
async fn at4_and_ec8_rejected_workflow_action_never_executes_and_blocks_repeat() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();

    let first_write = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "blocked.txt", "content": "attempt 1" }
                }
            }]
        },
        "done": true
    });
    // Bot tries to bypass denial by changing content for the same target path!
    let repeat_write = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "blocked.txt", "content": "attempt 2 bypass" }
                }
            }]
        },
        "done": true
    });

    let (room, work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![first_write, repeat_write],
        vec![mock_reply("Should not run")],
    );
    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Try writing blocked.txt".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let pending = s.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);
    let denied = h
        .resolve(&pending[0].bot_id, &pending[0].request_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert!(!denied.executed);
    assert!(!work.path().join("blocked.txt").exists());
    assert!(s
        .load_audit_log("wisk")
        .unwrap()
        .iter()
        .any(|a| a.status == "denied"));

    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    // Must NOT enqueue a second approval; must pause with clear explanation.
    assert!(s.load_pending_approvals(None).unwrap().is_empty());
    let wf = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf.status, WfStatus::Paused);
    assert!(wf.error.as_deref().unwrap_or("").contains("denied"));
    assert!(!work.path().join("blocked.txt").exists());
}

#[tokio::test]
async fn at5_ec1_ec5_crash_boundaries_and_active_owner_protection() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![],
        vec![],
    );

    // EC-1 (workflow): simulate crash between pending_approvals.json enqueue and workflow.json WaitingApproval update.
    let wf = s
        .workflow(
            &room.id,
            None,
            Control::Start {
                members: vec!["wisk".into(), "code".into()],
                task: "Crash boundary test".into(),
            },
        )
        .unwrap()
        .unwrap();
    let (turn, _) = s
        .begin_workflow_turn(&room.id, &wf.key(), s.get_bot("wisk").unwrap(), &mut ChatMessage::new(ChatRole::User, "hi".into(), None, None))
        .unwrap();
    let mut qa = QueuedApproval::new(
        "wisk".into(),
        None,
        Some("Room".into()),
        ToolCall::RunCommand {
            command: "echo safe".into(),
        },
    );
    qa.room_id = Some(room.id.clone());
    qa.workflow_key = Some(wf.key());
    qa.context_tag = Some("sha256:test".into());
    let saved_qa = s.enqueue_approval(qa).unwrap();

    // EC-5: while `.turn.lock` is HELD by legitimate owner, Control::Read MUST NOT mark Interrupted!
    let live = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(live.status, WfStatus::Running);
    assert!(live.in_flight);

    // Drop lock (simulate crash before workflow.json updated).
    drop(turn);
    let reconciled = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(reconciled.status, WfStatus::WaitingApproval);
    assert_eq!(
        reconciled.pending_approval_id.as_deref(),
        Some(saved_qa.request_id.as_str())
    );

    // AT-5: claim approval (`Approved`), simulate crash while lock held vs lock dropped.
    s.claim_pending_approval(&saved_qa.request_id, "wisk").unwrap();
    assert!(s.claim_pending_approval(&saved_qa.request_id, "wisk").is_err());
    let interrupted = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(interrupted.status, WfStatus::Interrupted);
    assert!(interrupted.error.as_deref().unwrap_or("").contains("audit"));

    // EC-1 (routine): crash between pending_approvals.json enqueue and routine_state.json update.
    let (_d2, s2, mut cfg2) = setup();
    cfg2.execution_target = ExecutionTarget::Local;
    save(&s2, &cfg2);
    s2.edit_state("wisk", |_, st| {
        st.local_confirmed = true;
        let p = st.routines.get_mut("brief").unwrap();
        p.status = Status::Running;
        p.run_id = Some("run_crash_1".into());
        Ok(())
    })
    .unwrap();
    let mut rqa = QueuedApproval::new(
        "wisk".into(),
        Some("brief".into()),
        Some("Brief".into()),
        ToolCall::RunCommand {
            command: "echo r".into(),
        },
    );
    rqa.run_id = Some("run_crash_1".into());
    rqa.execution_target = Some(ExecutionTarget::Local);
    let saved_rqa = s2.enqueue_approval(rqa).unwrap();

    // EC-5 (routine): active lock protects Running state from premature Interrupted.
    let routine_lock = s2.try_run_lock("wisk").unwrap();
    assert!(collect_due(&s2, "wisk", ExecutionTarget::Local).unwrap().is_empty());
    assert_eq!(
        s2.routine_state(&cfg2).unwrap().routines["brief"].status,
        Status::Running
    );
    drop(routine_lock);

    // Once lock is free, reconcile forward to AwaitingApproval!
    collect_due(&s2, "wisk", ExecutionTarget::Local).unwrap();
    let p_after = &s2.routine_state(&cfg2).unwrap().routines["brief"];
    assert_eq!(p_after.status, Status::AwaitingApproval);
    assert_eq!(
        p_after.pending_approval_id.as_deref(),
        Some(saved_rqa.request_id.as_str())
    );

    // Claim (`Approved`) + free lock -> Interrupted with uncertain-outcome notice.
    s2.claim_pending_approval(&saved_rqa.request_id, "wisk").unwrap();
    collect_due(&s2, "wisk", ExecutionTarget::Local).unwrap();
    let p_stuck = &s2.routine_state(&cfg2).unwrap().routines["brief"];
    assert_eq!(p_stuck.status, Status::Interrupted);
    assert!(p_stuck.last_error.as_deref().unwrap_or("").contains("approved"));
}

#[tokio::test]
async fn at6_failed_provider_preserves_prior_step_and_valid_json() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![mock_reply("Step 0 preserved")],
        vec![serde_json::json!({ "http_error": true })],
    );
    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Handle failure".into(),
        },
    )
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf.status, WfStatus::Failed);
    assert_eq!(wf.outputs, vec!["Step 0 preserved"]);
    assert_eq!(wf.steps[0].status, WfStatus::Completed);
    assert_eq!(wf.steps[1].status, WfStatus::Failed);
    assert!(wf.error.is_some());
}

#[tokio::test]
async fn at7_and_ec3_cancel_stops_dispatch_and_invalidates_pending_approval() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "never.txt", "content": "nope" }
                }
            }]
        },
        "done": true
    });
    let (room, work, _wc, code_cap) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![write_call],
        vec![mock_reply("Should never be called")],
    );
    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Cancel test".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    let req_id = wf.pending_approval_id.clone().unwrap();
    s.workflow(&room.id, Some(&wf.key()), Control::Cancel).unwrap();

    // Pending approval is invalidated immediately.
    assert!(s.load_pending_approvals(None).unwrap().is_empty());
    let cancelled = s.get_queued_approval(&req_id).unwrap().unwrap();
    assert_eq!(cancelled.status, QueuedApprovalStatus::Denied);

    // Approving after cancellation (EC-3) fails closed and never executes.
    assert!(h
        .resolve("wisk", &req_id, ApprovalDecision::ApproveOnce)
        .await
        .is_err());
    assert!(!work.path().join("never.txt").exists());
    assert_eq!(code_cap.lock().unwrap().len(), 0);
    assert_eq!(
        s.workflow(&room.id, None, Control::Read).unwrap().unwrap().status,
        WfStatus::Cancelled
    );
}

#[tokio::test]
async fn ec4_approval_blocked_after_permission_change() {
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "perm.txt", "content": "nope" }
                }
            }]
        },
        "done": true
    });
    let (room, work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![write_call],
        vec![],
    );
    s.workflow(
        &room.id,
        None,
        crate::workflows::Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Permission change".into(),
        },
    )
    .unwrap();
    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let pending = s.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);

    // Revoke file_write permission BEFORE user clicks Approve.
    let mut cfg = s.get_bot("wisk").unwrap().config.unwrap();
    cfg.permissions.write_files = PermissionMode::Deny;
    s.save_raw_config("wisk", &serde_json::to_string(&cfg).unwrap())
        .unwrap();

    assert!(h
        .resolve(&pending[0].bot_id, &pending[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .is_err());
    assert!(!work.path().join("perm.txt").exists());
}

#[tokio::test]
async fn ec9_headless_runner_verifies_claimed_deliverables() {
    let (_dir, s, mut cfg) = setup();
    let folder = tempdir().unwrap();
    cfg.permissions.allowed_root = Some(folder.path().display().to_string());
    cfg.schedule.routines[0].prompt = "Save report.md with findings".into();
    // Both initial reply and nudged reply falsely claim report.md was saved.
    let _cap = mock_capture(
        &mut cfg,
        vec![
            mock_reply("I have saved `report.md` for you."),
            mock_reply("I created `report.md` successfully."),
        ],
    );
    save(&s, &cfg);
    let h = host(&s, ExecutionTarget::Local);
    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    assert_eq!(run.status, "completed");
    let text = run.assistant_message.unwrap().content;
    assert!(text.contains("Verification warning"));
    assert!(text.contains("report.md"));
    let p = &s.routine_state(&cfg).unwrap().routines["brief"];
    assert_eq!(p.missing_deliverables, vec!["report.md"]);
    assert!(p.verification_note.is_some());
}

#[tokio::test]
async fn room_workflow_approvals_never_leak_to_private_history_bidirectional() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    s.save_memory("wisk", "PRIVATE-MEM-SENTINEL-1").unwrap();
    s.append_message(
        "wisk",
        &ChatMessage::new(ChatRole::User, "PRIVATE-CHAT-SENTINEL-1".into(), None, None),
    )
    .unwrap();

    // Turn 1: approved write succeeds
    // Turn 2: rejected write is denied
    // Turn 3: approved read of missing file fails
    // Turn 4: step 0 finishes cleanly
    let approved_write = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "Writing room-ok.txt",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "room-ok.txt", "content": "ROOM-SECRET-OUTPUT-OK" }
                }
            }]
        },
        "done": true
    });
    let rejected_write = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "Trying room-deny.txt",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "room-deny.txt", "content": "ROOM-SECRET-DENIED" }
                }
            }]
        },
        "done": true
    });
    let failed_read = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "Reading missing file",
            "tool_calls": [{
                "function": {
                    "name": "read_file",
                    "arguments": { "path": "does-not-exist-room-err.txt" }
                }
            }]
        },
        "done": true
    });

    let (room, work, wisk_cap, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![
            approved_write,
            rejected_write,
            failed_read,
            mock_reply("Step 1 finished after mixed approval outcomes."),
        ],
        vec![mock_reply("Step 2 complete.")],
    );

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Test room approval isolation".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    // 1. Approved write
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    let p1 = s.load_pending_approvals(None).unwrap();
    assert_eq!(p1.len(), 1);
    let r1 = h
        .resolve(&p1[0].bot_id, &p1[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(r1.executed);
    assert_eq!(
        std::fs::read_to_string(work.path().join("room-ok.txt")).unwrap(),
        "ROOM-SECRET-OUTPUT-OK"
    );

    // 2. Rejected write
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    let p2 = s.load_pending_approvals(None).unwrap();
    assert_eq!(p2.len(), 1);
    let r2 = h
        .resolve(&p2[0].bot_id, &p2[0].request_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert!(!r2.executed);
    assert!(!work.path().join("room-deny.txt").exists());

    // 3. Approved read that fails at execution time
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    let p3 = s.load_pending_approvals(None).unwrap();
    assert_eq!(p3.len(), 1);
    let r3 = h
        .resolve(&p3[0].bot_id, &p3[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(!r3.executed);
    assert_eq!(r3.approval.status, QueuedApprovalStatus::Failed);

    // Finish step 0 + step 1
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;
    let done = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(done.status, WfStatus::Completed);

    // Private -> room isolation: no private memory or private chat sent to room provider calls.
    for req in wisk_cap.lock().unwrap().iter() {
        assert!(!req.contains("PRIVATE-MEM-SENTINEL-1"));
        assert!(!req.contains("PRIVATE-CHAT-SENTINEL-1"));
    }

    // Room -> private isolation: private history & MEMORY.md completely untouched across approved, rejected, and failed room actions.
    let private_msgs = s.load_messages("wisk").unwrap();
    assert_eq!(private_msgs.len(), 1);
    assert_eq!(private_msgs[0].content, "PRIVATE-CHAT-SENTINEL-1");
    assert!(private_msgs[0].tool_calls.is_empty());
    assert_eq!(s.get_bot("wisk").unwrap().memory_md, "PRIVATE-MEM-SENTINEL-1");

    // Room history DID receive the room-scoped tool outcomes.
    let room_msgs = s.room_history(&room.id).unwrap();
    assert!(room_msgs
        .iter()
        .any(|m| m.content.contains("Executed approved workflow action `write_file`")));
    assert!(room_msgs
        .iter()
        .any(|m| m.content.contains("Denied workflow action `write_file`")));
    assert!(room_msgs
        .iter()
        .any(|m| m.content.contains("Approved workflow action `read_file` failed")));

    // Audit log recorded all three outcomes.
    let audit = s.load_audit_log("wisk").unwrap();
    assert!(audit.iter().any(|a| a.status == "success"));
    assert!(audit.iter().any(|a| a.status == "denied"));
    assert!(audit.iter().any(|a| a.status == "error"));
}

#[tokio::test]
async fn private_routine_approval_still_appends_to_private_history() {
    let (_dir, s, mut cfg) = setup();
    let folder = tempdir().unwrap();
    cfg.execution_target = ExecutionTarget::Local;
    cfg.permissions.allowed_root = Some(folder.path().display().to_string());
    cfg.permissions.write_files = PermissionMode::Ask;
    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "private-routine.txt", "content": "ok" }
                }
            }]
        },
        "done": true
    });
    let _cap = mock_capture(&mut cfg, vec![write_call, mock_reply("Done.")]);
    save(&s, &cfg);

    let h = host(&s, ExecutionTarget::Local);
    let run = h.manual("wisk", Some("brief".into()), None).await.unwrap();
    assert_eq!(run.status, "awaiting_approval");
    let pending = s.load_pending_approvals(Some("wisk")).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].room_id.is_none());

    let res = h
        .resolve("wisk", &pending[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(res.executed);
    assert!(s
        .load_messages("wisk")
        .unwrap()
        .iter()
        .any(|m| m.content.contains("Executed approved routine action `write_file`")));
}

#[tokio::test]
async fn mixed_local_remote_workflow_rejected_and_midrun_flip_fails_cleanly() {
    use crate::workflows::{Control, Status as WfStatus};
    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![mock_reply("Step 1 done")],
        vec![mock_reply("Should never run")],
    );

    // 1. Mixed targets rejected immediately at Start.
    let mut code_cfg = s.get_bot("code").unwrap().config.unwrap();
    code_cfg.execution_target = ExecutionTarget::Remote;
    s.save_raw_config("code", &serde_json::to_string(&code_cfg).unwrap())
        .unwrap();

    let err = s
        .workflow(
            &room.id,
            None,
            Control::Start {
                members: vec!["wisk".into(), "code".into()],
                task: "Mixed targets".into(),
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("Mixed Local/Remote"));

    // 2. Flip back to Local, start workflow, pause after step 0, then flip code -> Remote.
    code_cfg.execution_target = ExecutionTarget::Local;
    s.save_raw_config("code", &serde_json::to_string(&code_cfg).unwrap())
        .unwrap();
    let wf = s
        .workflow(
            &room.id,
            None,
            Control::Start {
                members: vec!["wisk".into(), "code".into()],
                task: "Flip midrun".into(),
            },
        )
        .unwrap()
        .unwrap();
    let (turn, _) = s
        .begin_workflow_turn(
            &room.id,
            &wf.key(),
            s.get_bot("wisk").unwrap(),
            &mut ChatMessage::new(ChatRole::User, "hi".into(), None, None),
        )
        .unwrap();
    let mut reply = ChatMessage::new(ChatRole::Assistant, "Step 1 done".into(), None, None);
    turn.finish_workflow(&s, Some(&mut reply), WfStatus::Completed)
        .unwrap();
    drop(turn);

    // Now flip step 1 member to Remote mid-workflow.
    code_cfg.execution_target = ExecutionTarget::Remote;
    s.save_raw_config("code", &serde_json::to_string(&code_cfg).unwrap())
        .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let failed = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(failed.status, WfStatus::Failed);
    assert!(failed
        .error
        .as_deref()
        .unwrap_or("")
        .contains("Mixed Local/Remote"));
}

#[tokio::test]
async fn sprint3_two_bot_room_workflow_pins_distinct_routes() {
    use crate::routing::{RouteSource, RouteTransport};
    use crate::workflows::{Control, Status as WfStatus};

    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();
    let (room, _work, wisk_cap, code_cap) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![mock_reply("Alpha route reply")],
        vec![mock_reply("Beta route reply")],
    );
    let wisk_url = s
        .get_bot("wisk")
        .unwrap()
        .config
        .unwrap()
        .model
        .base_url
        .unwrap();
    let code_url = s
        .get_bot("code")
        .unwrap()
        .config
        .unwrap()
        .model
        .base_url
        .unwrap();
    assert_ne!(wisk_url, code_url);

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Route check".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf.status, WfStatus::Completed);
    assert_eq!(wf.outputs, vec!["Alpha route reply", "Beta route reply"]);
    assert_eq!(wisk_cap.lock().unwrap().len(), 1);
    assert_eq!(code_cap.lock().unwrap().len(), 1);

    let r0 = wf.steps[0].pinned_route.as_ref().expect("step 0 pinned");
    let r1 = wf.steps[1].pinned_route.as_ref().expect("step 1 pinned");
    assert_eq!(r0.base_url.trim_end_matches('/'), wisk_url.trim_end_matches('/'));
    assert_eq!(r1.base_url.trim_end_matches('/'), code_url.trim_end_matches('/'));
    assert_eq!(r0.source, RouteSource::BotOverride);
    assert_eq!(r0.transport, RouteTransport::Local);
}

#[tokio::test]
async fn sprint3_route_change_during_approval_wait_keeps_pinned_route_and_new_run_picks_up_new_route()
{
    use crate::workflows::{Control, Status as WfStatus};

    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();

    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "note.txt", "content": "pinned ok" }
                }
            }]
        },
        "done": true
    });
    let (room, work, mock_a_cap, _code_cap) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![write_call, mock_reply("Resumed on mock A")],
        vec![mock_reply("Step 2 done"), mock_reply("Step 2b done")],
    );
    let url_a = s
        .get_bot("wisk")
        .unwrap()
        .config
        .unwrap()
        .model
        .base_url
        .unwrap();

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Write note.txt".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf.status, WfStatus::WaitingApproval);
    assert_eq!(
        wf.steps[0].pinned_route.as_ref().unwrap().base_url.trim_end_matches('/'),
        url_a.trim_end_matches('/')
    );

    // Switch wisk to a brand-new mock B while waiting for approval.
    let mut wisk_cfg = s.get_bot("wisk").unwrap().config.unwrap();
    let mock_b_cap = mock_capture(&mut wisk_cfg, vec![mock_reply("New run on mock B")]);
    let url_b = wisk_cfg.model.base_url.clone().unwrap();
    assert_ne!(url_a, url_b);
    s.save_raw_config("wisk", &serde_json::to_string(&wisk_cfg).unwrap())
        .unwrap();

    // Approving resumes step 0 on the ORIGINAL pinned route (mock A), NOT mock B.
    let pending = s.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);
    let res = h
        .resolve(&pending[0].bot_id, &pending[0].request_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap();
    assert!(res.executed);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    assert!(work.path().join("note.txt").exists());
    assert_eq!(mock_a_cap.lock().unwrap().len(), 2);
    assert_eq!(mock_b_cap.lock().unwrap().len(), 0);
    let wf_done = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf_done.status, WfStatus::Completed);

    // A NEW workflow run picks up the updated route (mock B).
    let room2 = s
        .create_room("Squad2".into(), vec!["wisk".into(), "code".into()])
        .unwrap();
    s.workflow(
        &room2.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Fresh run".into(),
        },
    )
    .unwrap();
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let wf2 = s.workflow(&room2.id, None, Control::Read).unwrap().unwrap();
    assert_eq!(wf2.status, WfStatus::Completed);
    assert_eq!(wf2.outputs[0], "New run on mock B");
    assert_eq!(mock_b_cap.lock().unwrap().len(), 1);
    assert_eq!(
        wf2.steps[0].pinned_route.as_ref().unwrap().base_url.trim_end_matches('/'),
        url_b.trim_end_matches('/')
    );
}

#[tokio::test]
async fn sprint3_pre_upgrade_pending_approval_without_pinned_route_fails_closed() {
    use crate::approvals::PENDING_APPROVALS_FILE;
    use crate::workflows::{Control, Status as WfStatus};

    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();

    let write_call = serde_json::json!({
        "message": {
            "role": "assistant",
            "content": "",
            "tool_calls": [{
                "function": {
                    "name": "write_file",
                    "arguments": { "path": "legacy.txt", "content": "should not write" }
                }
            }]
        },
        "done": true
    });
    let (room, work, _wc, _cc) = setup_two_bot_room(
        &s,
        ExecutionTarget::Local,
        vec![write_call],
        vec![mock_reply("Never")],
    );

    s.workflow(
        &room.id,
        None,
        Control::Start {
            members: vec!["wisk".into(), "code".into()],
            task: "Write legacy.txt".into(),
        },
    )
    .unwrap();

    let h = host(&s, ExecutionTarget::Local);
    h.tick_workflows().await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let pending = s.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);
    let req_id = pending[0].request_id.clone();
    let bot_id = pending[0].bot_id.clone();

    // Simulate pre-upgrade persisted files with no pinned_route.
    let approvals_path = s.data_dir().join(PENDING_APPROVALS_FILE);
    let mut raw_approvals: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&approvals_path).unwrap()).unwrap();
    if let Some(arr) = raw_approvals.as_array_mut() {
        for item in arr {
            if let Some(obj) = item.as_object_mut() {
                obj.remove("pinned_route");
            }
        }
    }
    std::fs::write(&approvals_path, serde_json::to_string_pretty(&raw_approvals).unwrap()).unwrap();

    let wf_path = s.data_dir().join("rooms").join(&room.id).join("workflow.json");
    let mut raw_wf: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&wf_path).unwrap()).unwrap();
    if let Some(steps) = raw_wf.get_mut("steps").and_then(|v| v.as_array_mut()) {
        for st in steps {
            if let Some(obj) = st.as_object_mut() {
                obj.remove("pinned_route");
            }
        }
    }
    std::fs::write(&wf_path, serde_json::to_string_pretty(&raw_wf).unwrap()).unwrap();

    // ApproveOnce must fail closed without executing the file write.
    let err = h
        .resolve(&bot_id, &req_id, ApprovalDecision::ApproveOnce)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("predates model route pinning"), "got: {err}");
    assert!(!work.path().join("legacy.txt").exists());

    // Deny must still succeed cleanly so the user can clear the stale approval.
    let denied = h
        .resolve(&bot_id, &req_id, ApprovalDecision::Deny)
        .await
        .unwrap();
    assert!(!denied.executed);
    assert!(!work.path().join("legacy.txt").exists());
    let wf_after = s.workflow(&room.id, None, Control::Read).unwrap().unwrap();
    assert_ne!(wf_after.status, WfStatus::Completed);
}

#[tokio::test]
async fn sprint3_failed_cloud_provider_never_falls_back_to_local_ollama() {
    use crate::provider_store::{ProviderStore, UpsertCustomProviderRequest};
    use crate::providers::ProviderApiFormat;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let dir = tempdir().unwrap();
    let s = BotStore::new(dir.path().to_owned());
    s.init_and_seed().unwrap();

    // Spawn a mock loopback Ollama that counts any unexpected fallback hit.
    let ollama_hits = Arc::new(AtomicUsize::new(0));
    let ollama_hits_bg = Arc::clone(&ollama_hits);
    let ollama_srv = TcpListener::bind("127.0.0.1:0").unwrap();
    ollama_srv.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Wait::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Ok((_sock, _)) = ollama_srv.accept() {
                ollama_hits_bg.fetch_add(1, Ordering::SeqCst);
            } else {
                std::thread::sleep(Wait::from_millis(20));
            }
        }
    });

    // Spawn a custom OpenAI-compatible mock returning HTTP 500.
    let fail_srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let fail_url = format!("http://{}/v1", fail_srv.local_addr().unwrap());
    let fail_hits = Arc::new(AtomicUsize::new(0));
    let fail_hits_bg = Arc::clone(&fail_hits);
    std::thread::spawn(move || {
        if let Ok((mut sock, _)) = fail_srv.accept() {
            fail_hits_bg.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 8192];
            let _ = sock.read(&mut buf);
            let body = r#"{"error":{"message":"rate limited"}}"#;
            let _ = write!(
                sock,
                "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });

    ProviderStore::new(s.data_dir().to_owned())
        .upsert_custom_provider(UpsertCustomProviderRequest {
            id: Some("mock-cloud".into()),
            name: "Mock Cloud".into(),
            api_format: ProviderApiFormat::Openai,
            base_url: fail_url.clone(),
            default_model: "mock-model".into(),
            models: vec!["mock-model".into()],
            requires_api_key: true,
        })
        .unwrap();

    let mut cfg = s.get_bot("wisk").unwrap().config.unwrap();
    cfg.schedule.enabled = true;
    cfg.schedule.routines = vec![RoutineConfig {
        id: "brief".into(),
        name: "Brief".into(),
        cron: "@every 1m".into(),
        prompt: "Run cloud routine".into(),
        enabled: true,
        last_run_at: None,
    }];
    cfg.model.inherit_workspace_default = false;
    cfg.model.provider = "mock-cloud".into();
    cfg.model.model_id = "mock-model".into();
    cfg.model.base_url = Some(fail_url);
    save(&s, &cfg);

    let h = Scheduler::new(
        Arc::new(Mutex::new(s.clone())),
        s.data_dir().into(),
        ExecutionTarget::Local,
        |p| {
            if p == "mock-cloud" {
                Ok(Some("fake-test-key".into()))
            } else {
                Ok(None)
            }
        },
        |_, _| {},
    );
    let err = h
        .manual("wisk", Some("brief".into()), None)
        .await
        .unwrap_err();
    assert!(!err.to_string().is_empty());
    h.drain(Wait::from_secs(5)).await;

    let rt = s.routine_state(&cfg).unwrap();
    let p = rt.routines.get("brief").unwrap();
    assert_eq!(p.status, crate::run_state::Status::Failed);
    assert_eq!(fail_hits.load(Ordering::SeqCst), 1);
    assert_eq!(ollama_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn sprint3_explicit_local_bot_runs_offline_despite_cloud_workspace_default() {
    use crate::provider_store::{ProviderStore, WorkspaceDefaultModel};
    use crate::routing::{RouteSource, RouteTransport};

    let (_dir, s, mut cfg) = setup();
    ProviderStore::new(s.data_dir().to_owned())
        .set_default_model(Some(WorkspaceDefaultModel {
            provider: "openrouter".into(),
            model_id: "openrouter/free".into(),
            base_url: None,
        }))
        .unwrap();

    // Bot explicitly opts into local Ollama; no cloud keys are supplied.
    cfg.model.inherit_workspace_default = false;
    cfg.model.provider = "ollama".into();
    cfg.model.model_id = "test".into();
    mock(&mut cfg, vec!["Offline local reply"]);
    save(&s, &cfg);

    let h = host(&s, ExecutionTarget::Local);
    h.manual("wisk", Some("brief".into()), None).await.unwrap();
    h.drain(Wait::from_secs(5)).await;

    let rt = s.routine_state(&cfg).unwrap();
    let p = rt.routines.get("brief").unwrap();
    assert_eq!(p.status, crate::run_state::Status::Completed);
    let pinned = p.pinned_route.as_ref().expect("pinned route persisted");
    assert_eq!(pinned.transport, RouteTransport::Local);
    assert_eq!(pinned.source, RouteSource::BotOverride);
    assert_eq!(pinned.provider, "ollama");
}
