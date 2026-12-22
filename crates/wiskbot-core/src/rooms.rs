use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::CoreError;
use crate::models::{
    now_rfc3339, CreateRoomRequest, HandoffMode, RoomConfig, RoomDetails, RoomLoadStatus,
    RoomMessage, RoomMessageKind, RoomSummary, UpdateRoomRequest, CURRENT_SCHEMA_VERSION,
};
use crate::storage::{read_optional_string_bounded, with_file_lock, write_string_safely, BotStore};
use crate::validation::{
    ensure_contained_room_dir, reject_symlink_or_reparse, safe_room_dir, sanitize_room_id,
    validate_bot_id, validate_room_config, validate_room_id, validate_room_name,
    MAX_ROOM_CONFIG_BYTES,
};

pub const ROOM_FILE: &str = "room.json";
pub const ROOM_HISTORY_FILE: &str = "history.jsonl";
pub const MAX_ROOM_HISTORY_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_ROOM_MESSAGE_BYTES: usize = 512 * 1024;
const MAX_ROOM_MESSAGES: usize = 2000;
const ROOM_LOCK_FILE: &str = ".room.lock";

static ROOM_MESSAGE_SEQ: AtomicU64 = AtomicU64::new(1);

impl RoomMessage {
    /// Builds a room transcript entry with a process-unique ID and the current timestamp.
    pub fn new(kind: RoomMessageKind, bot_id: Option<String>, content: String) -> Self {
        let seq = ROOM_MESSAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let millis = chrono::Utc::now().timestamp_millis();
        let pid = std::process::id();
        Self {
            id: format!("rmsg_{millis}_{pid}_{seq}"),
            at: now_rfc3339(),
            kind,
            bot_id,
            content,
        }
    }
}

/// Folder-backed store for group rooms (`rooms/<room_id>/room.json` + shared `history.jsonl`).
///
/// Mirrors [`BotStore`]'s safety model: strict ID validation, symlink/junction rejection,
/// cross-process file locks around read-modify-write cycles, and atomic writes.
#[derive(Debug, Clone)]
pub struct RoomStore {
    data_dir: PathBuf,
    rooms_dir: PathBuf,
}

impl RoomStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let rooms_dir = data_dir.join("rooms");
        Self { data_dir, rooms_dir }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn rooms_dir(&self) -> &Path {
        &self.rooms_dir
    }

    /// Ensures the `rooms/` directory exists.
    pub fn init(&self) -> Result<(), CoreError> {
        fs::create_dir_all(&self.rooms_dir).map_err(|source| CoreError::Io {
            path: self.rooms_dir.to_string_lossy().to_string(),
            source,
        })
    }

    /// Lists every room folder, skipping symlinks/junctions and reporting corrupt `room.json` files safely.
    pub fn list_rooms(&self) -> Result<Vec<RoomSummary>, CoreError> {
        self.init()?;

        let entries = fs::read_dir(&self.rooms_dir).map_err(|source| CoreError::Io {
            path: self.rooms_dir.to_string_lossy().to_string(),
            source,
        })?;

        let mut rooms = Vec::new();
        for entry_result in entries {
            let Ok(entry) = entry_result else {
                continue;
            };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if crate::validation::is_symlink_or_reparse_metadata(&meta) || !meta.file_type().is_dir()
            {
                continue;
            }
            let Some(folder_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if validate_room_id(folder_name).is_err() {
                continue;
            }
            rooms.push(self.load_room_summary(folder_name, &path));
        }

        rooms.sort_by_cached_key(|room| (room.name.to_lowercase(), room.id.clone()));
        Ok(rooms)
    }

    /// Loads a room's `room.json` plus derived membership/handoff information.
    pub fn get_room(&self, room_id: &str) -> Result<RoomDetails, CoreError> {
        let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
        ensure_contained_room_dir(&self.rooms_dir, &room_dir, room_id)?;

        let room_path = room_dir.join(ROOM_FILE);
        let (raw_config, config, status) =
            match read_optional_string_bounded(&room_path, MAX_ROOM_CONFIG_BYTES) {
                Ok(Some(raw)) => match serde_json::from_str::<RoomConfig>(&raw) {
                    Ok(parsed) if parsed.id != room_id => (
                        raw,
                        None,
                        RoomLoadStatus::InvalidConfig {
                            message: format!(
                                "room.json 'id' ('{}') does not match folder name ('{}')",
                                parsed.id, room_id
                            ),
                        },
                    ),
                    Ok(parsed) => (raw, Some(parsed), RoomLoadStatus::Ok),
                    Err(err) => (
                        raw,
                        None,
                        RoomLoadStatus::InvalidConfig {
                            message: format!("Failed to parse room.json: {err}"),
                        },
                    ),
                },
                Ok(None) => (
                    String::new(),
                    None,
                    RoomLoadStatus::InvalidConfig {
                        message: "room.json is missing in this room folder".to_string(),
                    },
                ),
                Err(err) => (
                    String::new(),
                    None,
                    RoomLoadStatus::InvalidConfig {
                        message: err.to_string(),
                    },
                ),
            };

        let missing_member_bot_ids = config
            .as_ref()
            .map(|cfg| {
                cfg.member_bot_ids
                    .iter()
                    .filter(|bot_id| !self.bot_exists(bot_id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let next_speaker_bot_id = config.as_ref().and_then(next_speaker_of);

        Ok(RoomDetails {
            id: room_id.to_string(),
            folder_path: room_dir.to_string_lossy().to_string(),
            status,
            config,
            raw_config,
            missing_member_bot_ids,
            next_speaker_bot_id,
        })
    }

    /// Creates `rooms/<room_id>/room.json` after validating the room ID and every member bot.
    pub fn create_room(&self, req: CreateRoomRequest) -> Result<RoomDetails, CoreError> {
        self.init()?;

        let name = req.name.trim().to_string();
        validate_room_name(&name)?;

        let room_id = match req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit_id) => {
                validate_room_id(explicit_id)?;
                explicit_id.to_string()
            }
            None => sanitize_room_id(&name)?,
        };

        let member_bot_ids = self.validate_members(&room_id, &req.member_bot_ids, true)?;
        let now = now_rfc3339();

        let config = RoomConfig {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: room_id.clone(),
            name,
            member_bot_ids,
            handoff_mode: req.handoff_mode.unwrap_or_default(),
            last_speaker_bot_id: None,
            turn_index: 0,
            permissions: req.permissions,
            created_at: now.clone(),
            updated_at: now,
        };
        validate_room_config(&config)?;

        let serialized =
            serde_json::to_string_pretty(&config).map_err(|e| CoreError::InvalidJson {
                file: ROOM_FILE.to_string(),
                message: e.to_string(),
            })?;

        let room_dir = safe_room_dir(&self.rooms_dir, &room_id)?;
        reject_symlink_or_reparse(&room_dir)?;

        match fs::create_dir(&room_dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(CoreError::RoomAlreadyExists(room_id));
            }
            Err(source) => {
                return Err(CoreError::Io {
                    path: room_dir.to_string_lossy().to_string(),
                    source,
                });
            }
        }

        if let Err(err) = write_string_safely(&room_dir.join(ROOM_FILE), &format!("{serialized}\n"))
        {
            let _ = fs::remove_dir_all(&room_dir);
            return Err(err);
        }

        self.get_room(&room_id)
    }

    /// Updates a room's name, ordered members, handoff mode, or tool/approval override.
    ///
    /// Never overwrites a missing or malformed `room.json`; membership changes are validated
    /// against the bots that exist on disk before anything is written.
    pub fn update_room(
        &self,
        room_id: &str,
        update: UpdateRoomRequest,
    ) -> Result<RoomDetails, CoreError> {
        let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
        ensure_contained_room_dir(&self.rooms_dir, &room_dir, room_id)?;

        with_file_lock(&room_dir.join(ROOM_LOCK_FILE), || {
            let existing = self.get_room(room_id)?;
            let Some(mut cfg) = existing.config else {
                return Err(CoreError::InvalidJson {
                    file: ROOM_FILE.to_string(),
                    message: "Cannot update room fields while room.json is missing or invalid"
                        .to_string(),
                });
            };

            if cfg.schema_version > CURRENT_SCHEMA_VERSION {
                return Err(CoreError::Validation(format!(
                    "room.json uses newer schema_version {} and will not be downgraded",
                    cfg.schema_version
                )));
            }

            if let Some(name) = update.name.as_deref() {
                let trimmed = name.trim().to_string();
                validate_room_name(&trimmed)?;
                cfg.name = trimmed;
            }

            if let Some(members) = update.member_bot_ids.as_deref() {
                cfg.member_bot_ids = self.validate_members(room_id, members, true)?;
            }

            if let Some(mode) = update.handoff_mode {
                cfg.handoff_mode = mode;
            }

            if update.clear_permissions {
                cfg.permissions = None;
            } else if let Some(permissions) = update.permissions {
                cfg.permissions = Some(permissions);
            }

            normalize_handoff_state(&mut cfg);
            cfg.updated_at = now_rfc3339();
            validate_room_config(&cfg)?;

            let serialized =
                serde_json::to_string_pretty(&cfg).map_err(|e| CoreError::InvalidJson {
                    file: ROOM_FILE.to_string(),
                    message: e.to_string(),
                })?;
            write_string_safely(&room_dir.join(ROOM_FILE), &format!("{serialized}\n"))?;
            self.get_room(room_id)
        })
    }

    /// Deletes a room folder, including its shared transcript.
    pub fn delete_room(&self, room_id: &str) -> Result<(), CoreError> {
        let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
        ensure_contained_room_dir(&self.rooms_dir, &room_dir, room_id)?;

        fs::remove_dir_all(&room_dir).map_err(|source| CoreError::Io {
            path: room_dir.to_string_lossy().to_string(),
            source,
        })
    }

    /// Loads the shared transcript from `rooms/<room_id>/history.jsonl`.
    /// Missing files return an empty list; malformed/non-UTF-8 lines are skipped safely.
    pub fn load_room_history(&self, room_id: &str) -> Result<Vec<RoomMessage>, CoreError> {
        let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
        ensure_contained_room_dir(&self.rooms_dir, &room_dir, room_id)?;

        let history_path = room_dir.join(ROOM_HISTORY_FILE);
        reject_symlink_or_reparse(&history_path)?;

        let file = match File::open(&history_path) {
            Ok(f) => f,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: history_path.to_string_lossy().to_string(),
                    source,
                });
            }
        };

        let meta = file.metadata().map_err(|source| CoreError::Io {
            path: history_path.to_string_lossy().to_string(),
            source,
        })?;
        if meta.len() > MAX_ROOM_HISTORY_BYTES {
            return Err(CoreError::Validation(format!(
                "{ROOM_HISTORY_FILE} exceeds maximum readable size of {} MiB — clear room history to continue",
                MAX_ROOM_HISTORY_BYTES / (1024 * 1024)
            )));
        }

        let mut reader = BufReader::new(file.take(MAX_ROOM_HISTORY_BYTES + 1));
        let mut line_buf = Vec::new();
        let mut messages: Vec<RoomMessage> = Vec::new();

        loop {
            line_buf.clear();
            let read_bytes = reader.read_until(b'\n', &mut line_buf).map_err(|source| {
                CoreError::Io {
                    path: history_path.to_string_lossy().to_string(),
                    source,
                }
            })?;
            if read_bytes == 0 {
                break;
            }

            let Ok(line_str) = std::str::from_utf8(&line_buf) else {
                continue;
            };
            let trimmed = line_str.trim();
            if trimmed.is_empty() {
                continue;
            }

            if let Ok(message) = serde_json::from_str::<RoomMessage>(trimmed) {
                messages.push(message);
            }
        }

        if messages.len() > MAX_ROOM_MESSAGES {
            let drain_count = messages.len() - MAX_ROOM_MESSAGES;
            messages.drain(..drain_count);
        }

        Ok(messages)
    }

    /// Appends one entry to the room transcript and advances sequential-handoff bookkeeping.
    ///
    /// `turn_index` is the position (inside the current round) of the next sequential speaker, so a
    /// `bot` entry must name a current member bot and moves `last_speaker_bot_id` to that bot while
    /// pointing `turn_index` at the member after it; a `user` entry starts a new round
    /// (`turn_index` resets to 0); a `system` entry is a transcript notice and leaves bookkeeping alone.
    pub fn append_room_message(
        &self,
        room_id: &str,
        kind: RoomMessageKind,
        bot_id: Option<&str>,
        content: &str,
    ) -> Result<RoomMessage, CoreError> {
        let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
        ensure_contained_room_dir(&self.rooms_dir, &room_dir, room_id)?;

        if content.trim().is_empty() {
            return Err(CoreError::Validation(
                "Room message content cannot be empty".to_string(),
            ));
        }
        if content.len() > MAX_ROOM_MESSAGE_BYTES {
            return Err(CoreError::Validation(format!(
                "Room message exceeds maximum allowed size of {} KiB",
                MAX_ROOM_MESSAGE_BYTES / 1024
            )));
        }

        let speaker = match kind {
            RoomMessageKind::Bot => {
                let speaker = bot_id.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                    CoreError::Validation(
                        "A bot room message must name the speaking bot_id".to_string(),
                    )
                })?;
                validate_bot_id(speaker)?;
                Some(speaker.to_string())
            }
            RoomMessageKind::User | RoomMessageKind::System => None,
        };

        with_file_lock(&room_dir.join(ROOM_LOCK_FILE), || {
            let existing = self.get_room(room_id)?;
            let Some(mut cfg) = existing.config else {
                return Err(CoreError::InvalidJson {
                    file: ROOM_FILE.to_string(),
                    message: "Cannot append to a room while room.json is missing or invalid"
                        .to_string(),
                });
            };

            reject_newer_schema(&cfg)?;

            if let Some(speaker) = speaker.as_deref() {
                if !cfg.member_bot_ids.iter().any(|m| m == speaker) {
                    return Err(CoreError::RoomMemberNotFound {
                        room_id: room_id.to_string(),
                        bot_id: speaker.to_string(),
                    });
                }
            }

            let message = RoomMessage::new(kind, speaker.clone(), content.to_string());
            let history_path = room_dir.join(ROOM_HISTORY_FILE);

            let previous_len = append_json_line(
                &history_path,
                &serde_json::to_string(&message).map_err(|e| CoreError::InvalidJson {
                    file: ROOM_HISTORY_FILE.to_string(),
                    message: e.to_string(),
                })?,
                MAX_ROOM_HISTORY_BYTES,
            )?;

            match kind {
                RoomMessageKind::Bot => cfg.last_speaker_bot_id = speaker,
                RoomMessageKind::User => cfg.last_speaker_bot_id = None,
                RoomMessageKind::System => {}
            }
            normalize_handoff_state(&mut cfg);
            cfg.updated_at = now_rfc3339();

            let bookkeeping = serde_json::to_string_pretty(&cfg)
                .map_err(|e| CoreError::InvalidJson {
                    file: ROOM_FILE.to_string(),
                    message: e.to_string(),
                })
                .and_then(|serialized| {
                    write_string_safely(&room_dir.join(ROOM_FILE), &format!("{serialized}\n"))
                });

            if let Err(err) = bookkeeping {
                roll_back_history(&history_path, previous_len);
                return Err(err);
            }

            Ok(message)
        })
    }

    /// Removes a deleted bot from every room it belongs to and repairs handoff bookkeeping.
    ///
    /// Rooms and their transcripts are preserved: only the member reference (and a stale
    /// `last_speaker_bot_id`) is cleared, so deleting a bot never corrupts a room. Rooms written
    /// by a newer schema version are left untouched rather than rewritten by this version.
    /// Returns the IDs of the rooms that were changed.
    pub fn detach_bot_from_rooms(&self, bot_id: &str) -> Result<Vec<String>, CoreError> {
        validate_bot_id(bot_id)?;

        if !self.rooms_dir.exists() {
            return Ok(Vec::new());
        }

        let candidates: Vec<String> = self
            .list_rooms()?
            .into_iter()
            .filter(|room| room.member_bot_ids.iter().any(|m| m == bot_id))
            .map(|room| room.id)
            .collect();

        let mut changed = Vec::new();
        for room_id in &candidates {
            let room_dir = safe_room_dir(&self.rooms_dir, room_id)?;
            let rewritten = with_file_lock(&room_dir.join(ROOM_LOCK_FILE), || {
                let existing = self.get_room(room_id)?;
                let Some(mut cfg) = existing.config else {
                    return Ok(false);
                };
                if cfg.schema_version > CURRENT_SCHEMA_VERSION {
                    return Ok(false);
                }

                cfg.member_bot_ids.retain(|member| member != bot_id);
                normalize_handoff_state(&mut cfg);
                cfg.updated_at = now_rfc3339();

                let serialized =
                    serde_json::to_string_pretty(&cfg).map_err(|e| CoreError::InvalidJson {
                        file: ROOM_FILE.to_string(),
                        message: e.to_string(),
                    })?;
                write_string_safely(&room_dir.join(ROOM_FILE), &format!("{serialized}\n"))?;
                Ok(true)
            })?;

            if rewritten {
                changed.push(room_id.clone());
            }
        }

        Ok(changed)
    }

    fn bot_exists(&self, bot_id: &str) -> bool {
        if validate_bot_id(bot_id).is_err() {
            return false;
        }
        let store = BotStore::new(self.data_dir.clone());
        matches!(store.get_bot(bot_id), Ok(details) if details.config.is_some())
    }

    /// Validates ordered membership: unique, non-empty (when required), and each bot must exist.
    fn validate_members(
        &self,
        room_id: &str,
        members: &[String],
        require_non_empty: bool,
    ) -> Result<Vec<String>, CoreError> {
        let mut cleaned = Vec::with_capacity(members.len());
        let mut seen = HashSet::new();

        for raw in members {
            let bot_id = raw.trim().to_string();
            if bot_id.is_empty() {
                return Err(CoreError::Validation(
                    "Room members cannot contain an empty bot ID".to_string(),
                ));
            }
            validate_bot_id(&bot_id)?;
            if !seen.insert(bot_id.clone()) {
                return Err(CoreError::Validation(format!(
                    "Room member bot '{bot_id}' is listed more than once"
                )));
            }
            if !self.bot_exists(&bot_id) {
                return Err(CoreError::RoomMemberNotFound {
                    room_id: room_id.to_string(),
                    bot_id,
                });
            }
            cleaned.push(bot_id);
        }

        if require_non_empty && cleaned.is_empty() {
            return Err(CoreError::Validation(
                "A room needs at least one member bot".to_string(),
            ));
        }

        Ok(cleaned)
    }

    fn load_room_summary(&self, room_id: &str, room_dir: &Path) -> RoomSummary {
        let folder_path = room_dir.to_string_lossy().to_string();
        let room_path = room_dir.join(ROOM_FILE);

        let invalid = |message: String| RoomSummary {
            id: room_id.to_string(),
            name: room_id.to_string(),
            member_bot_ids: Vec::new(),
            handoff_mode: HandoffMode::default(),
            last_speaker_bot_id: None,
            turn_index: 0,
            status: RoomLoadStatus::InvalidConfig { message },
            updated_at: String::new(),
            folder_path: folder_path.clone(),
        };

        match read_optional_string_bounded(&room_path, MAX_ROOM_CONFIG_BYTES) {
            Ok(Some(raw)) => match serde_json::from_str::<RoomConfig>(&raw) {
                Ok(cfg) if cfg.id != room_id => invalid(format!(
                    "room.json 'id' ('{}') does not match folder name ('{}')",
                    cfg.id, room_id
                )),
                Ok(cfg) => RoomSummary {
                    id: room_id.to_string(),
                    name: cfg.name,
                    member_bot_ids: cfg.member_bot_ids,
                    handoff_mode: cfg.handoff_mode,
                    last_speaker_bot_id: cfg.last_speaker_bot_id,
                    turn_index: cfg.turn_index,
                    status: RoomLoadStatus::Ok,
                    updated_at: cfg.updated_at,
                    folder_path,
                },
                Err(err) => invalid(format!("Invalid JSON: {err}")),
            },
            Ok(None) => invalid("room.json is missing in this room folder".to_string()),
            Err(err) => invalid(err.to_string()),
        }
    }
}

/// Returns the next sequential handoff speaker, or `None` for manual rooms / empty rooms.
fn next_speaker_of(cfg: &RoomConfig) -> Option<String> {
    if cfg.handoff_mode != HandoffMode::Sequential || cfg.member_bot_ids.is_empty() {
        return None;
    }
    let index = cfg.turn_index as usize % cfg.member_bot_ids.len();
    Some(cfg.member_bot_ids[index].clone())
}

/// Rejects room files written by a newer WiskBot before rewriting them in this version's shape.
fn reject_newer_schema(cfg: &RoomConfig) -> Result<(), CoreError> {
    if cfg.schema_version > CURRENT_SCHEMA_VERSION {
        return Err(CoreError::Validation(format!(
            "room.json uses newer schema_version {} and will not be downgraded",
            cfg.schema_version
        )));
    }
    Ok(())
}

/// Derives the sequential-handoff cursor from the last speaker, so it stays correct when the
/// member list is reordered or trimmed: `turn_index` always points at the member after the last
/// speaker, and a round whose speaker left the room restarts at the first member.
fn normalize_handoff_state(cfg: &mut RoomConfig) {
    let speaker_position = cfg
        .last_speaker_bot_id
        .as_deref()
        .and_then(|speaker| cfg.member_bot_ids.iter().position(|m| m == speaker));

    match (speaker_position, cfg.member_bot_ids.len()) {
        (Some(position), member_count) if member_count > 0 => {
            cfg.turn_index = ((position + 1) % member_count) as u32;
        }
        _ => {
            cfg.last_speaker_bot_id = None;
            cfg.turn_index = 0;
        }
    }
}

/// Appends one serialized transcript entry to `history.jsonl`; callers hold the room lock.
/// Returns the file's length before the append so a failed bookkeeping write can be rolled back.
fn append_json_line(
    history_path: &Path,
    serialized: &str,
    max_bytes: u64,
) -> Result<u64, CoreError> {
    reject_symlink_or_reparse(history_path)?;

    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(history_path)
        .map_err(|source| CoreError::Io {
            path: history_path.to_string_lossy().to_string(),
            source,
        })?;

    let current_len = file
        .metadata()
        .map_err(|source| CoreError::Io {
            path: history_path.to_string_lossy().to_string(),
            source,
        })?
        .len();

    if current_len.saturating_add(serialized.len() as u64 + 2) > max_bytes {
        return Err(CoreError::Validation(format!(
            "{ROOM_HISTORY_FILE} has reached the {} MiB limit — clear room history to continue",
            max_bytes / (1024 * 1024)
        )));
    }

    // Guard against a missing trailing newline from an external manual edit or crash.
    let needs_leading_newline = if current_len > 0 {
        let mut last_byte = [0u8; 1];
        file.seek(SeekFrom::End(-1))
            .and_then(|_| file.read_exact(&mut last_byte))
            .map(|()| last_byte[0] != b'\n')
            .unwrap_or(false)
    } else {
        false
    };

    if needs_leading_newline {
        writeln!(file).map_err(|source| CoreError::Io {
            path: history_path.to_string_lossy().to_string(),
            source,
        })?;
    }

    writeln!(file, "{serialized}").map_err(|source| CoreError::Io {
        path: history_path.to_string_lossy().to_string(),
        source,
    })?;
    file.sync_all().map_err(|source| CoreError::Io {
        path: history_path.to_string_lossy().to_string(),
        source,
    })?;

    Ok(current_len)
}

/// Truncates `history.jsonl` back to `len` after room.json failed to save, so a retried append
/// cannot duplicate a transcript entry that never reached the room's handoff state.
fn roll_back_history(history_path: &Path, len: u64) {
    if let Ok(file) = OpenOptions::new().write(true).open(history_path) {
        let _ = file.set_len(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PermissionMode;
    use tempfile::tempdir;

    fn seeded_workspace() -> (tempfile::TempDir, RoomStore) {
        let dir = tempdir().expect("tempdir");
        BotStore::new(dir.path().to_path_buf())
            .init_and_seed()
            .expect("seed bots");
        let rooms = RoomStore::new(dir.path().to_path_buf());
        rooms.init().expect("init rooms");
        (dir, rooms)
    }

    fn room_request(name: &str, members: &[&str]) -> CreateRoomRequest {
        CreateRoomRequest {
            name: name.to_string(),
            id: None,
            member_bot_ids: members.iter().map(|m| m.to_string()).collect(),
            handoff_mode: None,
            permissions: None,
        }
    }

    #[test]
    fn room_id_sanitizing_rejects_traversal_and_empty_ids() {
        assert_eq!(sanitize_room_id("Design Room").expect("slug"), "design-room");
        assert_eq!(sanitize_room_id("  Ops__Squad  ").expect("slug"), "ops-squad");
        // Separators and dots are stripped while slugifying, so a generated ID can never traverse.
        assert_eq!(sanitize_room_id("../escape").expect("slug"), "escape");
        assert_eq!(sanitize_room_id("a/b").expect("slug"), "ab");

        for bad in ["", "   ", ".", "..", "...", "---"] {
            assert!(
                matches!(sanitize_room_id(bad), Err(CoreError::InvalidRoomId { .. })),
                "Expected InvalidRoomId from sanitize_room_id for {bad:?}"
            );
        }

        for bad in [
            "",
            "   ",
            ".",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "con",
            "AUX",
            "trailing-",
        ] {
            assert!(
                matches!(validate_room_id(bad), Err(CoreError::InvalidRoomId { .. })),
                "Expected InvalidRoomId from validate_room_id for {bad:?}"
            );
        }

        // Bot IDs remain validated with their own error variant.
        assert!(matches!(
            validate_bot_id("../escape"),
            Err(CoreError::InvalidBotId { .. })
        ));
    }

    #[test]
    fn room_crud_round_trip_keeps_ordered_members_and_folder_files() {
        let (dir, store) = seeded_workspace();

        let created = store
            .create_room(room_request("Design Room", &["wisk", "code"]))
            .expect("create room");
        assert_eq!(created.id, "design-room");
        assert_eq!(created.config.as_ref().expect("cfg").member_bot_ids, vec!["wisk", "code"]);
        assert_eq!(
            created.config.as_ref().expect("cfg").handoff_mode,
            HandoffMode::Sequential
        );
        assert_eq!(created.next_speaker_bot_id.as_deref(), Some("wisk"));
        assert!(created.missing_member_bot_ids.is_empty());
        assert!(dir
            .path()
            .join("rooms")
            .join("design-room")
            .join(ROOM_FILE)
            .exists());

        let listed = store.list_rooms().expect("list rooms");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "design-room");
        assert_eq!(listed[0].status, RoomLoadStatus::Ok);

        let renamed = store
            .update_room(
                "design-room",
                UpdateRoomRequest {
                    name: Some("Design Lab".to_string()),
                    member_bot_ids: Some(vec!["code".to_string(), "wisk".to_string()]),
                    handoff_mode: Some(HandoffMode::Manual),
                    permissions: Some(crate::models::ToolPermissions {
                        allowed_root: None,
                        read_files: true,
                        write_files: PermissionMode::Deny,
                        shell_exec: PermissionMode::Deny,
                        update_memory: PermissionMode::Ask,
                        network: false,
                    }),
                    clear_permissions: false,
                },
            )
            .expect("update room");

        let cfg = renamed.config.expect("cfg");
        assert_eq!(cfg.name, "Design Lab");
        assert_eq!(cfg.member_bot_ids, vec!["code", "wisk"]);
        assert_eq!(cfg.handoff_mode, HandoffMode::Manual);
        assert_eq!(
            cfg.permissions.expect("permissions").write_files,
            PermissionMode::Deny
        );
        assert!(cfg.created_at <= cfg.updated_at);
        assert!(renamed.next_speaker_bot_id.is_none());

        let cleared = store
            .update_room(
                "design-room",
                UpdateRoomRequest {
                    clear_permissions: true,
                    ..UpdateRoomRequest::default()
                },
            )
            .expect("clear permissions");
        assert!(cleared.config.expect("cfg").permissions.is_none());

        // Re-creating the same room ID is rejected rather than overwriting the folder.
        assert!(matches!(
            store.create_room(room_request("Design Room", &["wisk"])),
            Err(CoreError::RoomAlreadyExists(_))
        ));

        store.delete_room("design-room").expect("delete room");
        assert!(matches!(
            store.get_room("design-room"),
            Err(CoreError::RoomNotFound(_))
        ));
        assert!(store.list_rooms().expect("list after delete").is_empty());
    }

    #[test]
    fn transcript_append_load_and_handoff_bookkeeping_round_trip() {
        let (dir, store) = seeded_workspace();
        store
            .create_room(room_request("Ops Room", &["wisk", "code"]))
            .expect("create room");

        assert!(store.load_room_history("ops-room").expect("empty").is_empty());

        let user = store
            .append_room_message("ops-room", RoomMessageKind::User, None, "Plan the release")
            .expect("append user");
        assert_eq!(user.kind, RoomMessageKind::User);
        assert!(user.bot_id.is_none());

        let after_user = store.get_room("ops-room").expect("room");
        assert_eq!(after_user.next_speaker_bot_id.as_deref(), Some("wisk"));

        let bot = store
            .append_room_message("ops-room", RoomMessageKind::Bot, Some("wisk"), "Draft ready")
            .expect("append bot");
        assert_eq!(bot.bot_id.as_deref(), Some("wisk"));

        let mut after_bot = store.get_room("ops-room").expect("room");
        assert_eq!(after_bot.config.as_ref().expect("cfg").turn_index, 1);
        assert_eq!(
            after_bot.config.as_ref().expect("cfg").last_speaker_bot_id.as_deref(),
            Some("wisk")
        );
        assert_eq!(after_bot.next_speaker_bot_id.as_deref(), Some("code"));

        store
            .append_room_message("ops-room", RoomMessageKind::System, None, "Handoff to Code")
            .expect("append system");
        store
            .append_room_message("ops-room", RoomMessageKind::Bot, Some("code"), "Reviewed")
            .expect("append second bot");

        after_bot = store.get_room("ops-room").expect("room");
        assert_eq!(after_bot.config.as_ref().expect("cfg").turn_index, 0);
        assert_eq!(after_bot.next_speaker_bot_id.as_deref(), Some("wisk"));

        let history = store.load_room_history("ops-room").expect("history");
        assert_eq!(history.len(), 4);
        assert_eq!(history[0].content, "Plan the release");
        assert_eq!(history[2].kind, RoomMessageKind::System);
        assert_eq!(history[3].bot_id.as_deref(), Some("code"));
        assert!(history.iter().all(|m| !m.at.is_empty()));

        let raw = fs::read_to_string(
            dir.path()
                .join("rooms")
                .join("ops-room")
                .join(ROOM_HISTORY_FILE),
        )
        .expect("read history file");
        assert_eq!(raw.lines().filter(|l| !l.trim().is_empty()).count(), 4);

        // A user message starts a new round for sequential handoff.
        store
            .append_room_message("ops-room", RoomMessageKind::User, None, "Next task")
            .expect("append user 2");
        let reset = store.get_room("ops-room").expect("room");
        assert_eq!(reset.config.as_ref().expect("cfg").turn_index, 0);
        assert!(reset.config.expect("cfg").last_speaker_bot_id.is_none());

        // Corrupt and unterminated trailing lines are tolerated on load and on append.
        let history_path = dir
            .path()
            .join("rooms")
            .join("ops-room")
            .join(ROOM_HISTORY_FILE);
        let mut raw = fs::read(&history_path).expect("read");
        raw.extend_from_slice(br#"{"broken": true"#);
        fs::write(&history_path, raw).expect("write corrupt");
        store
            .append_room_message("ops-room", RoomMessageKind::User, None, "After corruption")
            .expect("append after corrupt");
        let history = store.load_room_history("ops-room").expect("history");
        assert_eq!(history.len(), 6);
        assert_eq!(history[5].content, "After corruption");
    }

    #[test]
    fn membership_changes_validate_bot_existence_before_writing() {
        let (dir, store) = seeded_workspace();

        assert!(matches!(
            store.create_room(room_request("Ghost Room", &["wisk", "ghost"])),
            Err(CoreError::RoomMemberNotFound { .. })
        ));
        assert!(!dir.path().join("rooms").join("ghost-room").exists());

        assert!(matches!(
            store.create_room(room_request("Empty Room", &[])),
            Err(CoreError::Validation(_))
        ));

        assert!(matches!(
            store.create_room(CreateRoomRequest {
                id: Some("../escape".to_string()),
                ..room_request("Escape Room", &["wisk"])
            }),
            Err(CoreError::InvalidRoomId { .. })
        ));

        let created = store
            .create_room(room_request("Pair Room", &["wisk", "code"]))
            .expect("create room");
        let before = created.raw_config;

        assert!(matches!(
            store.update_room(
                "pair-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(vec!["wisk".to_string(), "nope".to_string()]),
                    ..UpdateRoomRequest::default()
                },
            ),
            Err(CoreError::RoomMemberNotFound { .. })
        ));
        assert!(matches!(
            store.update_room(
                "pair-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(vec!["wisk".to_string(), "wisk".to_string()]),
                    ..UpdateRoomRequest::default()
                },
            ),
            Err(CoreError::Validation(_))
        ));
        assert!(matches!(
            store.update_room(
                "pair-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(Vec::new()),
                    ..UpdateRoomRequest::default()
                },
            ),
            Err(CoreError::Validation(_))
        ));

        // Failed updates never touch room.json.
        assert_eq!(
            fs::read_to_string(dir.path().join("rooms").join("pair-room").join(ROOM_FILE))
                .expect("read room"),
            before
        );

        // Bot messages from non-members are rejected without touching the transcript.
        store
            .create_room(room_request("Solo Room", &["wisk"]))
            .expect("create solo");
        assert!(matches!(
            store.append_room_message("solo-room", RoomMessageKind::Bot, Some("code"), "Hi"),
            Err(CoreError::RoomMemberNotFound { .. })
        ));
        assert!(matches!(
            store.append_room_message("solo-room", RoomMessageKind::Bot, None, "Hi"),
            Err(CoreError::Validation(_))
        ));
        assert!(store.load_room_history("solo-room").expect("history").is_empty());
    }

    #[test]
    fn membership_edits_keep_the_handoff_cursor_on_the_next_member() {
        let (_dir, store) = seeded_workspace();
        store
            .create_room(room_request("Cursor Room", &["wisk", "code", "research"]))
            .expect("create room");
        store
            .append_room_message("cursor-room", RoomMessageKind::Bot, Some("wisk"), "Drafted")
            .expect("append bot");
        let before = store.get_room("cursor-room").expect("room");
        assert_eq!(before.next_speaker_bot_id.as_deref(), Some("code"));

        // Reordering members must not park the cursor back on the last speaker.
        let reordered = store
            .update_room(
                "cursor-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(vec![
                        "code".to_string(),
                        "wisk".to_string(),
                        "research".to_string(),
                    ]),
                    ..UpdateRoomRequest::default()
                },
            )
            .expect("reorder members");
        assert_eq!(reordered.next_speaker_bot_id.as_deref(), Some("research"));
        assert_eq!(reordered.config.as_ref().expect("cfg").turn_index, 2);

        // Dropping a member keeps pointing after the speaker.
        let trimmed = store
            .update_room(
                "cursor-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(vec!["wisk".to_string(), "research".to_string()]),
                    ..UpdateRoomRequest::default()
                },
            )
            .expect("trim members");
        assert_eq!(trimmed.next_speaker_bot_id.as_deref(), Some("research"));

        // Removing the last speaker restarts the round at the first surviving member.
        let restarted = store
            .update_room(
                "cursor-room",
                UpdateRoomRequest {
                    member_bot_ids: Some(vec!["code".to_string(), "research".to_string()]),
                    ..UpdateRoomRequest::default()
                },
            )
            .expect("drop speaker");
        let cfg = restarted.config.expect("cfg");
        assert!(cfg.last_speaker_bot_id.is_none());
        assert_eq!(cfg.turn_index, 0);
        assert_eq!(restarted.next_speaker_bot_id.as_deref(), Some("code"));
    }

    #[test]
    fn newer_schema_rooms_are_never_rewritten_by_appends_or_member_detaches() {
        let (dir, store) = seeded_workspace();
        store
            .create_room(room_request("Future Room", &["wisk", "code"]))
            .expect("create room");

        let room_path = dir.path().join("rooms").join("future-room").join(ROOM_FILE);
        let future = r#"{
  "schema_version": 2,
  "id": "future-room",
  "name": "Future Room",
  "member_bot_ids": ["wisk", "code"],
  "handoff_mode": "sequential",
  "turn_index": 0,
  "future_field": { "keep": "me" }
}
"#;
        fs::write(&room_path, future).expect("write future room");

        assert!(matches!(
            store.append_room_message("future-room", RoomMessageKind::User, None, "Hi"),
            Err(CoreError::Validation(_))
        ));
        assert!(store
            .load_room_history("future-room")
            .expect("history")
            .is_empty());
        assert_eq!(fs::read_to_string(&room_path).expect("room"), future);

        // Detaching a deleted bot skips (rather than rewrites) the newer-schema room.
        BotStore::new(dir.path().to_path_buf())
            .delete_bot("wisk")
            .expect("delete bot still succeeds");
        assert_eq!(fs::read_to_string(&room_path).expect("room"), future);
        assert!(store.rooms_dir().join("future-room").exists());
    }

    #[cfg(windows)]
    #[test]
    fn failed_room_json_save_rolls_back_the_transcript_append() {
        let (dir, store) = seeded_workspace();
        store
            .create_room(room_request("Locked Room", &["wisk", "code"]))
            .expect("create room");
        store
            .append_room_message("locked-room", RoomMessageKind::User, None, "First")
            .expect("append first");

        let room_path = dir.path().join("rooms").join("locked-room").join(ROOM_FILE);
        let room_before = fs::read_to_string(&room_path).expect("read room");
        let mut perms = fs::metadata(&room_path).expect("meta").permissions();
        perms.set_readonly(true);
        fs::set_permissions(&room_path, perms).expect("make read-only");

        let append = store.append_room_message("locked-room", RoomMessageKind::User, None, "Second");
        let mut perms = fs::metadata(&room_path).expect("meta").permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&room_path, perms).expect("make writable");

        assert!(append.is_err(), "expected the blocked room.json save to fail");
        assert_eq!(fs::read_to_string(&room_path).expect("room"), room_before);
        let history = store.load_room_history("locked-room").expect("history");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].content, "First");
    }

    #[test]
    fn deleting_a_member_bot_detaches_it_without_corrupting_the_room() {
        let (dir, store) = seeded_workspace();
        store
            .create_room(room_request("Trio Room", &["wisk", "code", "research"]))
            .expect("create room");
        store
            .append_room_message("trio-room", RoomMessageKind::User, None, "Kick off")
            .expect("append user");
        store
            .append_room_message("trio-room", RoomMessageKind::Bot, Some("code"), "On it")
            .expect("append bot");
        assert_eq!(
            store.get_room("trio-room").expect("room").next_speaker_bot_id.as_deref(),
            Some("research")
        );

        BotStore::new(dir.path().to_path_buf())
            .delete_bot("code")
            .expect("delete member bot");

        let room = store.get_room("trio-room").expect("room still loads");
        let cfg = room.config.expect("room.json still valid");
        assert_eq!(cfg.member_bot_ids, vec!["wisk", "research"]);
        assert!(cfg.last_speaker_bot_id.is_none());
        assert_eq!(cfg.turn_index, 0);
        assert_eq!(room.next_speaker_bot_id.as_deref(), Some("wisk"));
        assert!(!room.raw_config.is_empty());

        // The shared transcript is preserved, including the deleted bot's past turn.
        let history = store.load_room_history("trio-room").expect("history");
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].bot_id.as_deref(), Some("code"));

        // Deleting the remaining members leaves an empty (but valid, still loadable) room.
        let bots = BotStore::new(dir.path().to_path_buf());
        bots.delete_bot("wisk").expect("delete wisk");
        bots.delete_bot("research").expect("delete research");

        let empty = store.get_room("trio-room").expect("empty room loads");
        let cfg = empty.config.expect("cfg");
        assert!(cfg.member_bot_ids.is_empty());
        assert_eq!(cfg.turn_index, 0);
        assert!(empty.next_speaker_bot_id.is_none());

        // Deleting a bot that belongs to no room is a no-op for rooms.
        assert!(store
            .detach_bot_from_rooms("wisk")
            .expect("detach no-op")
            .is_empty());
    }
}
