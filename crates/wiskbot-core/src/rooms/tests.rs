use super::*;
use tempfile::{tempdir, TempDir};

fn setup() -> (TempDir, BotStore, Room) {
    let dir = tempdir().unwrap();
    let store = BotStore::new(dir.path().into());
    store.init_and_seed().unwrap();
    let room = store
        .create_room("Web project".into(), vec!["wisk".into(), "code".into()])
        .unwrap();
    (dir, store, room)
}

fn prompt() -> ChatMessage {
    ChatMessage::new(ChatRole::User, "Build a page".into(), None, None)
}

#[test]
fn rooms_do_not_inject_or_write_private_threads() {
    let (dir, store, room) = setup();
    store.save_memory("wisk", "memory-secret").unwrap();
    let private = ChatMessage::new(ChatRole::User, "private-secret".into(), None, None);
    store.append_message("wisk", &private).unwrap();
    let (turn, context) = store
        .begin_room_turn(&room.id, store.get_bot("wisk").unwrap(), &mut prompt())
        .unwrap();
    for msg in context.messages {
        assert!(!msg.content.contains("memory-secret") && !msg.content.contains("private-secret"));
    }
    let mut reply = ChatMessage::new(ChatRole::Assistant, "Shared plan".into(), None, None);
    turn.finish(&store, Some(&mut reply)).unwrap();
    drop(turn);
    let reopened = BotStore::new(dir.path().into());
    assert_eq!(reopened.load_messages("wisk").unwrap(), vec![private]);
    assert_eq!(reopened.list_rooms().unwrap().rooms, vec![room.clone()]);
    let history = reopened.room_history(&room.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].room_bot_id.as_deref(), Some("wisk"));
    assert_eq!(reopened.get_bot("wisk").unwrap().memory_md, "memory-secret");
}

#[test]
fn one_confirmed_handoff_only_from_latest_reply_to_another_member() {
    let (_dir, store, room) = setup();
    let begin = |bot: &str, msg: &mut ChatMessage| {
        store.begin_room_turn(&room.id, store.get_bot(bot).unwrap(), msg)
    };
    assert!(begin("research", &mut prompt()).is_err());
    let (turn, _) = begin("wisk", &mut prompt()).unwrap();
    assert!(begin("code", &mut prompt()).is_err());
    let mut reply = ChatMessage::new(ChatRole::Assistant, "@code Implement it".into(), None, None);
    turn.finish(&store, Some(&mut reply)).unwrap();
    drop(turn);
    let mut handoff = prompt();
    handoff.handoff_from = Some("stale".into());
    assert!(begin("code", &mut handoff).is_err());
    handoff.handoff_from = Some(reply.id.clone());
    assert!(begin("wisk", &mut handoff).is_err());
    assert_eq!(store.room_history(&room.id).unwrap().len(), 2);
    let (second, prepared) = begin("code", &mut handoff).unwrap();
    assert!(prepared
        .messages
        .iter()
        .any(|m| m.content.contains("@wisk: @code Implement it")));
    drop(second);
    assert!(begin("code", &mut handoff).is_err());
    assert_eq!(store.room_history(&room.id).unwrap()[2], handoff);
}

#[test]
fn changed_membership_cannot_receive_an_in_flight_reply() {
    let (dir, store, mut room) = setup();
    let (turn, _) = store
        .begin_room_turn(&room.id, store.get_bot("code").unwrap(), &mut prompt())
        .unwrap();
    room.members.push("research".into());
    let file = dir.path().join("rooms/web-project/room.json");
    fs::write(&file, serde_json::to_string(&room).unwrap()).unwrap();
    let mut reply = ChatMessage::new(
        ChatRole::Assistant,
        "For the original team".into(),
        None,
        None,
    );
    assert!(turn.finish(&store, Some(&mut reply)).is_err());
    assert_eq!(store.room_history(&room.id).unwrap().len(), 1);
}

#[test]
fn reject_invalid_members_paths_and_conflicting_or_corrupt_rooms() {
    let (dir, store, room) = setup();
    for ids in [
        vec!["code"],
        vec!["code", "code"],
        vec!["code", "missing"],
        vec!["../wisk", "code"],
    ] {
        assert!(store
            .create_room("Other".into(), ids.into_iter().map(String::from).collect())
            .is_err());
    }
    assert!(store.room_history("../bots/wisk").is_err());
    assert!(store
        .create_room(room.name.clone(), room.members.clone())
        .is_err());
    let path = dir.path().join("rooms/web-project/room.json");
    fs::write(&path, "not JSON").unwrap();
    let other = store.create_room("Other".into(), room.members).unwrap();
    let list = store.list_rooms().unwrap();
    assert_eq!(list.rooms, vec![other]);
    assert_eq!(list.errors.len(), 1);
    assert!(store.room_history(&room.id).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "not JSON");
}

#[test]
fn reactions_stay_in_the_room() {
    use crate::history::Reaction;
    let (_dir, store, room) = setup();
    let mut question = prompt();
    let (turn, _) = store
        .begin_room_turn(&room.id, store.get_bot("code").unwrap(), &mut question)
        .unwrap();
    let mut reply = ChatMessage::new(ChatRole::Assistant, "Yes".into(), None, None);
    turn.finish_with_reaction(
        &store,
        Some(&mut reply),
        Some((question.id, Reaction::Eyes)),
    )
    .unwrap();
    assert!(store
        .set_user_reaction("code", reply.id.clone(), Some(Reaction::Like))
        .is_err());
    store
        .set_user_reaction(&format!("room:{}", room.id), reply.id, Some(Reaction::Like))
        .unwrap();
    let history = store.room_history(&room.id).unwrap();
    assert_eq!(history[0].reaction, Some(Reaction::Eyes));
    assert_eq!(history[1].reaction, Some(Reaction::Like));
    assert!(store.load_messages("code").unwrap().is_empty());
}

#[test]
fn room_context_disables_memory_updates_even_when_bot_allows_them() {
    let (_dir, store, room) = setup();
    let mut bot = store.get_bot("wisk").unwrap();
    bot.memory_md = "- Preference (secret): SYNTH-ROOM-991\n".into();
    if let Some(cfg) = bot.config.as_mut() {
        cfg.permissions.update_memory = PermissionMode::Allow;
    }
    let prepared = room.context(bot, vec![prompt()]);
    let sys = prepared
        .messages
        .first()
        .map(|m| m.content.as_str())
        .unwrap_or("");
    assert!(!sys.contains("SYNTH-ROOM-991"));
    assert!(!sys.contains("update_memory"));
    assert!(sys.contains("Private memory is unavailable"));
}

#[test]
fn deleted_or_corrupt_member_is_rejected_without_breaking_room_or_other_members() {
    let (dir, store, _) = setup();
    let room = store
        .create_room(
            "Three way".into(),
            vec!["wisk".into(), "code".into(), "research".into()],
        )
        .unwrap();
    store.delete_bot("research").unwrap();
    fs::write(dir.path().join("bots/code/config.json"), "{bad").unwrap();

    let listed = store.list_rooms().unwrap();
    assert!(listed.rooms.contains(&room));
    assert!(store.get_bot("research").is_err());

    let corrupt_code = store.get_bot("code").unwrap();
    assert!(corrupt_code.config.is_none());
    let err = store
        .begin_room_turn(&room.id, corrupt_code, &mut prompt())
        .err()
        .expect("corrupt member must be rejected");
    assert!(
        err.to_string().contains("Choose an available member"),
        "{err}"
    );

    let (turn, _) = store
        .begin_room_turn(&room.id, store.get_bot("wisk").unwrap(), &mut prompt())
        .unwrap();
    let mut reply = ChatMessage::new(ChatRole::Assistant, "Still working".into(), None, None);
    turn.finish(&store, Some(&mut reply)).unwrap();
    assert_eq!(store.room_history(&room.id).unwrap().len(), 2);
}

use crate::workflows::{Control, Status, Workflow};

fn start(store: &BotStore, room: &Room) -> Workflow {
    store
        .workflow(
            &room.id,
            None,
            Control::Start {
                members: room.members.clone(),
                task: "Plan a page".into(),
            },
        )
        .unwrap()
        .unwrap()
}

fn read(store: &BotStore, room: &Room) -> Workflow {
    store
        .workflow(&room.id, None, Control::Read)
        .unwrap()
        .unwrap()
}

fn step(
    store: &BotStore,
    room: &Room,
    run: &Workflow,
) -> Result<(RoomTurn, PreparedContext), CoreError> {
    store.begin_workflow_turn(
        &room.id,
        &run.key(),
        store.get_bot(&run.members[run.current])?,
        &mut prompt(),
    )
}

#[test]
fn workflow_checkpoints_resume_without_private_context_or_duplicate_steps() {
    let (dir, store, room) = setup();
    store.save_memory("wisk", "private-secret").unwrap();
    store
        .append_message(
            "wisk",
            &ChatMessage::new(ChatRole::User, "private-chat".into(), None, None),
        )
        .unwrap();
    let first = start(&store, &room);
    let (turn, ctx) = step(&store, &room, &first).unwrap();
    assert!(ctx.messages.iter().all(|m| !m.content.contains("private-")));
    assert!(step(&store, &room, &first).is_err());
    store
        .workflow(&room.id, Some(&first.key()), Control::Pause)
        .unwrap();
    let mut reply = ChatMessage::new(ChatRole::Assistant, "shared plan".into(), None, None);
    turn.finish_workflow(&store, Some(&mut reply), Status::Completed)
        .unwrap();
    drop(turn);
    let reopened = BotStore::new(dir.path().into());
    let second = read(&reopened, &room);
    assert_eq!(second.status, Status::Paused);
    assert_eq!(second.outputs, ["shared plan"]);
    assert!(step(&reopened, &room, &second).is_err());
    reopened
        .workflow(&room.id, Some(&second.key()), Control::Resume)
        .unwrap();
    assert!(step(&reopened, &room, &first).is_err());
    let (last, ctx) = step(&reopened, &room, &second).unwrap();
    assert!(ctx
        .messages
        .iter()
        .any(|m| m.content.contains("shared plan")));
    reply.content = "done".into();
    last.finish_workflow(&reopened, Some(&mut reply), Status::Completed)
        .unwrap();
    drop(last);
    let done = read(&reopened, &room);
    assert_eq!(done.status, Status::Completed);
    assert_eq!(done.outputs, ["shared plan", "done"]);
    assert!(step(&reopened, &room, &second).is_err());
    assert_eq!(reopened.room_history(&room.id).unwrap().len(), 4);
}

#[test]
fn interrupted_approval_is_not_reused_or_replayed() {
    let (dir, store, room) = setup();
    let first = start(&store, &room);
    let (turn, _) = step(&store, &room, &first).unwrap();
    turn.workflow_approval(&store, None).unwrap();
    assert_eq!(read(&store, &room).status, Status::WaitingApproval);
    drop(turn);
    let reopened = BotStore::new(dir.path().into());
    assert_eq!(read(&reopened, &room).status, Status::Paused);
    reopened
        .workflow(&room.id, Some(&first.key()), Control::Resume)
        .unwrap();
    let (retry, _) = step(&reopened, &room, &first).unwrap();
    assert_eq!(reopened.room_history(&room.id).unwrap().len(), 1);
    retry.workflow_approval(&reopened, None).unwrap();
    retry.workflow_approval(&reopened, Some(true)).unwrap();
    drop(retry);
    assert_eq!(read(&reopened, &room).status, Status::Interrupted);
    assert!(step(&reopened, &room, &first).is_err());
}

#[test]
fn recover_reply_appended_before_checkpoint() {
    let (dir, store, room) = setup();
    let first = start(&store, &room);
    let (turn, _) = step(&store, &room, &first).unwrap();
    let mut msg = ChatMessage::new(ChatRole::Assistant, "saved".into(), None, None);
    msg.id = format!("{}_reply", first.key());
    turn.finish(&store, Some(&mut msg)).unwrap();
    drop(turn);
    let reopened = BotStore::new(dir.path().into());
    assert_eq!(read(&reopened, &room).outputs, ["saved"]);
    assert_eq!(read(&reopened, &room).current, 1);
    assert!(step(&reopened, &room, &first).is_err());
}

#[test]
fn cancelled_workflow_blocks_late_results_but_not_manual_turns() {
    let (_dir, store, room) = setup();
    let first = start(&store, &room);
    let (turn, _) = step(&store, &room, &first).unwrap();
    store
        .workflow(&room.id, Some(&first.key()), Control::Cancel)
        .unwrap();
    assert!(turn.workflow_approval(&store, Some(true)).is_err());
    assert!(turn
        .finish_workflow(&store, None, Status::Completed)
        .is_err());
    drop(turn);
    assert_eq!(read(&store, &room).status, Status::Cancelled);
    assert!(step(&store, &room, &first).is_err());
    assert!(store
        .begin_room_turn(&room.id, store.get_bot("code").unwrap(), &mut prompt())
        .is_ok());
}

#[test]
fn workflow_rejects_cycles_oversize_and_missing_members() {
    let (_dir, store, room) = setup();
    for members in [
        vec!["code".into()],
        vec!["code".into(), "wisk".into(), "code".into()],
        (0..9).map(|i| format!("bot{i}")).collect(),
        vec!["wisk".into(), "research".into()],
    ] {
        assert!(store
            .workflow(
                &room.id,
                None,
                Control::Start {
                    members,
                    task: "test".into()
                }
            )
            .is_err());
    }
    let run = start(&store, &room);
    store.delete_bot("code").unwrap();
    assert!(step(&store, &room, &run).is_err());
    assert_eq!(read(&store, &room).status, Status::Failed);
}

#[test]
fn update_and_delete_room_preserve_history_and_clean_broken_rooms() {
    let (dir, store, room) = setup();
    let (turn, _) = store
        .begin_room_turn(&room.id, store.get_bot("wisk").unwrap(), &mut prompt())
        .unwrap();
    // Updating or deleting while a turn is active must fail cleanly.
    assert!(store
        .update_room(&room.id, "Renamed".into(), vec!["wisk".into(), "code".into()])
        .is_err());
    assert!(store.delete_room(&room.id).is_err());
    let mut reply = ChatMessage::new(ChatRole::Assistant, "Initial".into(), None, None);
    turn.finish(&store, Some(&mut reply)).unwrap();
    drop(turn);

    let updated = store
        .update_room(
            &room.id,
            "Build Squad".into(),
            vec!["wisk".into(), "code".into(), "research".into()],
        )
        .unwrap();
    assert_eq!(updated.id, room.id);
    assert_eq!(updated.name, "Build Squad");
    assert_eq!(updated.members, vec!["wisk", "code", "research"]);
    // Existing room history is preserved across updates.
    assert_eq!(store.room_history(&room.id).unwrap().len(), 2);

    // Rejects invalid member list (only 1 bot or missing bot).
    assert!(store
        .update_room(&room.id, "Bad".into(), vec!["wisk".into()])
        .is_err());
    assert!(store
        .update_room(&room.id, "Bad".into(), vec!["wisk".into(), "ghost".into()])
        .is_err());

    // Delete works even after a member is deleted or room.json is corrupt.
    store.delete_bot("research").unwrap();
    fs::write(dir.path().join("rooms").join(&room.id).join("room.json"), "{corrupt").unwrap();
    assert!(store.delete_room("../bots/wisk").is_err());
    store.delete_room(&room.id).unwrap();
    assert!(store.list_rooms().unwrap().rooms.is_empty());
}

#[test]
fn workflow_isolation_keeps_cloud_bot_memory_empty_and_connectors_denied() {
    let (_dir, store, room) = setup();
    let mut cfg = store.get_bot("wisk").unwrap().config.unwrap();
    cfg.model.provider = "openai".into();
    cfg.model.model_id = "gpt-4o-mini".into();
    store
        .save_raw_config("wisk", &serde_json::to_string(&cfg).unwrap())
        .unwrap();
    store.save_memory("wisk", "TOP-SECRET-CLOUD-MEM").unwrap();

    let run = start(&store, &room);
    let (_turn, ctx) = step(&store, &room, &run).unwrap();
    assert!(ctx
        .messages
        .iter()
        .all(|m| !m.content.contains("TOP-SECRET-CLOUD-MEM")));
    assert!(matches!(
        evaluate_tool_policy(&ToolCall::GmailListMessages { query: None, max_results: None }, &cfg.permissions, true),
        PolicyVerdict::Deny { .. }
    ));
}

#[test]
fn room_policy_denies_memory_and_connectors_and_gates_everything_else() {
    assert!(matches!(
        room_policy(
            &ToolCall::UpdateMemory {
                content: "secret".into(),
                mode: "append".into(),
            },
            PolicyVerdict::AutoAllow,
        ),
        PolicyVerdict::Deny { .. }
    ));
    assert!(matches!(
        room_policy(
            &ToolCall::GmailListMessages {
                query: None,
                max_results: None,
            },
            PolicyVerdict::AutoAllow,
        ),
        PolicyVerdict::Deny { .. }
    ));
    assert!(matches!(
        room_policy(
            &ToolCall::ReadFile {
                path: "notes.txt".into(),
                start_line: None,
                end_line: None,
            },
            PolicyVerdict::AutoAllow,
        ),
        PolicyVerdict::RequireApproval {
            allow_session_option: false
        }
    ));
    assert!(matches!(
        room_policy(
            &ToolCall::RunCommand {
                command: "echo ok".into(),
            },
            PolicyVerdict::Deny {
                reason: "blocked".into()
            },
        ),
        PolicyVerdict::Deny { .. }
    ));
}

#[test]
fn legacy_workflow_json_and_legacy_approvals_migrate_cleanly() {
    let (dir, store, room) = setup();
    let room_dir = dir.path().join("rooms").join(&room.id);
    // Exact pre-Sprint-1 workflow.json shape (missing version, steps, timestamps, budgets, resume_context).
    let legacy_wf = serde_json::json!({
        "id": "wf_legacy",
        "members": ["wisk", "code"],
        "task": "Migrate me cleanly",
        "current": 1,
        "outputs": ["step one complete"],
        "status": "paused",
        "in_flight": false,
        "error": null,
        "approved_tool": false,
        "pause_after": false
    });
    fs::write(
        room_dir.join("workflow.json"),
        serde_json::to_string_pretty(&legacy_wf).unwrap(),
    )
    .unwrap();
    // Exact pre-Sprint-1 pending_approvals.json shape (missing room_id, workflow_key, context_tag).
    let legacy_approvals = serde_json::json!({
        "version": 1,
        "items": [{
            "request_id": "qappr_legacy_1",
            "bot_id": "wisk",
            "tool_call": { "tool": "run_command", "arguments": { "command": "echo hi" } },
            "tool": "run_command",
            "arguments_preview": "echo hi",
            "risk_level": "high",
            "status": "pending",
            "created_at": "2027-01-01T00:00:00Z"
        }]
    });
    fs::write(
        dir.path().join(PENDING_APPROVALS_FILE),
        serde_json::to_string_pretty(&legacy_approvals).unwrap(),
    )
    .unwrap();

    let loaded = read(&store, &room);
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded.status, Status::Paused);
    assert_eq!(loaded.steps.len(), 2);
    assert_eq!(loaded.steps[0].status, Status::Completed);
    assert_eq!(
        loaded.steps[0].handoff_summary.as_deref(),
        Some("step one complete")
    );
    assert_eq!(loaded.steps[1].status, Status::Paused);
    assert!(loaded.max_total_turns >= 6);

    let pending = store.load_pending_approvals(None).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].room_id.is_none());
    assert!(pending[0].workflow_key.is_none());
}
