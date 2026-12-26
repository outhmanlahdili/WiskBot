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
