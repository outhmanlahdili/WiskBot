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

    // Computing again produces the exact same deterministic digest.
    let bot = s.runtime_bot("wisk").unwrap();
    let recomputed = context_tag(&bot, &cfg.schedule.routines[0], &q.tool_call).unwrap();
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
async fn scheduled_and_daemon_computer_proposals_only_reach_private_history() {
    for target in [ExecutionTarget::Local, ExecutionTarget::Remote] {
        let (_dir, store, mut config) = setup();
        config.execution_target = target;
        mock(&mut config, vec![
            "```wiskbot_tool\n{\"tool\":\"propose_computer_task\",\"arguments\":{\"goal\":\"Preview report\"}}\n```",
        ]);
        save(&store, &config);
        let result = host(&store, target).manual("wisk", Some("brief".into()), None).await.unwrap();
        assert_eq!(result.status, "completed");
        assert!(result.queued_approvals.is_empty());
        let messages = store.load_messages("wisk").unwrap();
        let record = &messages.last().unwrap().tool_calls[0];
        assert_eq!(record.tool, "propose_computer_task");
        assert!(record.ok);
        assert_eq!(record.arguments_preview, "Preview report");
        assert!(!store.bots_dir().join("wisk/computer-task.json").exists());
    }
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
