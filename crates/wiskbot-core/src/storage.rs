use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use crate::error::CoreError;
use crate::models::{
    now_rfc3339, BotConfig, BotDetails, BotLoadStatus, BotSummary, CreateBotRequest,
    ExecutionTarget, ModelSettings, ScheduleConfig, SeedReport, ToolPermissions,
    UpdateBotConfigRequest, WorkspaceInfo, WorkspaceState, CURRENT_SCHEMA_VERSION,
};
use crate::presets::{default_memory_md, default_skill_md, starter_bot_templates};
use crate::validation::{
    ensure_contained_bot_dir, is_symlink_or_reparse_metadata, reject_symlink_or_reparse,
    safe_bot_dir, sanitize_bot_id, validate_bot_config, validate_bot_id, validate_markdown_size,
    MAX_CONFIG_BYTES, MAX_MARKDOWN_BYTES,
};

pub const CONFIG_FILE: &str = "config.json";
pub const SKILL_FILE: &str = "SKILL.md";
pub const MEMORY_FILE: &str = "MEMORY.md";
pub(crate) const WORKSPACE_STATE_FILE: &str = "workspace_state.json";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct BotStore {
    data_dir: PathBuf,
    bots_dir: PathBuf,
    state_file: PathBuf,
}

impl BotStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let bots_dir = data_dir.join("bots");
        let state_file = data_dir.join(WORKSPACE_STATE_FILE);
        Self {
            data_dir,
            bots_dir,
            state_file,
        }
    }

    pub fn workspace_info(&self) -> WorkspaceInfo {
        WorkspaceInfo {
            data_dir: self.data_dir.to_string_lossy().to_string(),
            bots_dir: self.bots_dir.to_string_lossy().to_string(),
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn bots_dir(&self) -> &Path {
        &self.bots_dir
    }

    /// Ensures workspace directories exist and runs non-overwriting first-launch seeding.
    pub fn init_and_seed(&self) -> Result<SeedReport, CoreError> {
        ensure_dir(&self.data_dir)?;
        ensure_dir(&self.bots_dir)?;

        let state = self.read_workspace_state()?;
        if state.starter_bots_seeded {
            return Ok(SeedReport::default());
        }

        let mut report = SeedReport::default();

        for template in starter_bot_templates() {
            let bot_dir = safe_bot_dir(&self.bots_dir, template.id)?;
            reject_symlink_or_reparse(&bot_dir)?;
            let dir_existed = bot_dir.exists();
            ensure_dir(&bot_dir)?;

            let config_json = serde_json::to_string_pretty(&template.config).map_err(|e| {
                CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: e.to_string(),
                }
            })?;

            let files = [
                (CONFIG_FILE, format!("{config_json}\n")),
                (SKILL_FILE, template.skill_md),
                (MEMORY_FILE, template.memory_md),
            ];

            let mut created_any = false;
            for (filename, content) in files {
                let path = bot_dir.join(filename);
                reject_symlink_or_reparse(&path)?;
                if write_new_file_only(&path, &content)? {
                    created_any = true;
                } else {
                    report
                        .skipped_files
                        .push(format!("{}/{filename}", template.id));
                }
            }

            if !dir_existed || created_any {
                report.created_bots.push(template.id.to_string());
            }
        }

        report.seeded_now = !report.created_bots.is_empty();

        let updated_state = WorkspaceState {
            starter_bots_seeded: true,
            seeded_at: Some(now_rfc3339()),
        };
        let state_json =
            serde_json::to_string_pretty(&updated_state).map_err(|e| CoreError::InvalidJson {
                file: WORKSPACE_STATE_FILE.to_string(),
                message: e.to_string(),
            })?;
        write_string_safely(&self.state_file, &format!("{state_json}\n"))?;

        Ok(report)
    }

    /// Lists all bot folders under `bots/`, skipping symlinks/junctions and reporting corrupt configs safely.
    pub fn list_bots(&self) -> Result<Vec<BotSummary>, CoreError> {
        ensure_dir(&self.bots_dir)?;

        let entries = fs::read_dir(&self.bots_dir).map_err(|source| CoreError::Io {
            path: self.bots_dir.to_string_lossy().to_string(),
            source,
        })?;

        let mut bots = Vec::new();

        for entry_result in entries {
            let entry = match entry_result {
                Ok(e) => e,
                Err(_) => continue,
            };

            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_symlink_or_reparse_metadata(&meta) || !meta.file_type().is_dir() {
                continue;
            }

            let Some(folder_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };

            if validate_bot_id(folder_name).is_err() {
                continue;
            }

            bots.push(self.load_bot_summary(folder_name, &path));
        }

        bots.sort_by_cached_key(|bot| {
            let rank = match bot.id.as_str() {
                "wisk" => 0u8,
                "code" => 1u8,
                "research" => 2u8,
                _ => 3u8,
            };
            (rank, bot.name.to_lowercase(), bot.id.clone())
        });

        Ok(bots)
    }

    /// Loads full bot details (`config.json`, `SKILL.md`, `MEMORY.md`) without overwriting malformed edits.
    pub fn get_bot(&self, bot_id: &str) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;

        let config_path = bot_dir.join(CONFIG_FILE);
        let skill_path = bot_dir.join(SKILL_FILE);
        let memory_path = bot_dir.join(MEMORY_FILE);

        let (raw_config, config, status) = match read_optional_string_bounded(&config_path, MAX_CONFIG_BYTES) {
            Ok(Some(raw)) => match serde_json::from_str::<BotConfig>(&raw) {
                Ok(parsed) if parsed.id != bot_id => (
                    raw,
                    None,
                    BotLoadStatus::InvalidConfig {
                        message: format!(
                            "config.json 'id' ('{}') does not match folder name ('{}')",
                            parsed.id, bot_id
                        ),
                    },
                ),
                Ok(parsed) => (raw, Some(parsed), BotLoadStatus::Ok),
                Err(err) => (
                    raw,
                    None,
                    BotLoadStatus::InvalidConfig {
                        message: format!("Failed to parse config.json: {err}"),
                    },
                ),
            },
            Ok(None) => (
                String::new(),
                None,
                BotLoadStatus::InvalidConfig {
                    message: "config.json is missing in this bot folder".to_string(),
                },
            ),
            Err(err) => (
                String::new(),
                None,
                BotLoadStatus::InvalidConfig {
                    message: err.to_string(),
                },
            ),
        };

        let skill_opt = read_optional_string_bounded(&skill_path, MAX_MARKDOWN_BYTES)?;
        let memory_opt = read_optional_string_bounded(&memory_path, MAX_MARKDOWN_BYTES)?;

        Ok(BotDetails {
            id: bot_id.to_string(),
            folder_path: bot_dir.to_string_lossy().to_string(),
            status,
            config,
            raw_config,
            has_skill_md: skill_opt.is_some(),
            skill_md: skill_opt.unwrap_or_default(),
            has_memory_md: memory_opt.is_some(),
            memory_md: memory_opt.unwrap_or_default(),
        })
    }

    /// Creates a new bot folder (`config.json`, `SKILL.md`, `MEMORY.md`) without overwriting existing bots.
    pub fn create_bot(&self, req: CreateBotRequest) -> Result<BotDetails, CoreError> {
        ensure_dir(&self.bots_dir)?;

        let name = req.name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::Validation("Bot name cannot be empty".to_string()));
        }

        let bot_id = match req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit_id) => {
                validate_bot_id(explicit_id)?;
                explicit_id.to_string()
            }
            None => sanitize_bot_id(&name)?,
        };

        let avatar_id = req
            .avatar_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("wisk")
            .to_string();

        let role = req
            .role
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Assistant")
            .to_string();

        let description = req
            .description
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();

        let execution_target = req.execution_target.unwrap_or(ExecutionTarget::Local);
        let now = now_rfc3339();

        let config = BotConfig {
            schema_version: CURRENT_SCHEMA_VERSION,
            id: bot_id.clone(),
            name: name.clone(),
            avatar_id,
            description,
            role: role.clone(),
            execution_target,
            model: req.model.unwrap_or_else(|| ModelSettings::inherit_default(0.7)),
            notion_read_only: false,
            google_calendar_read_only: false,
            gmail_read_only: false,
            permissions: ToolPermissions::default(),
            schedule: ScheduleConfig::default(),
            created_at: now.clone(),
            updated_at: now,
        };

        validate_bot_config(&config)?;

        let config_json = serde_json::to_string_pretty(&config).map_err(|e| {
            CoreError::InvalidJson {
                file: CONFIG_FILE.to_string(),
                message: e.to_string(),
            }
        })?;

        let bot_dir = safe_bot_dir(&self.bots_dir, &bot_id)?;
        reject_symlink_or_reparse(&bot_dir)?;

        match fs::create_dir(&bot_dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(CoreError::BotAlreadyExists(bot_id));
            }
            Err(source) => {
                return Err(CoreError::Io {
                    path: bot_dir.to_string_lossy().to_string(),
                    source,
                });
            }
        }

        let init_result = (|| -> Result<(), CoreError> {
            write_new_file_only(&bot_dir.join(CONFIG_FILE), &format!("{config_json}\n"))?;
            write_new_file_only(&bot_dir.join(SKILL_FILE), &default_skill_md(&name, &role))?;
            write_new_file_only(&bot_dir.join(MEMORY_FILE), &default_memory_md(&name))?;
            Ok(())
        })();

        if let Err(err) = init_result {
            let _ = fs::remove_dir_all(&bot_dir);
            return Err(err);
        }

        self.get_bot(&bot_id)
    }

    /// Updates structured `config.json` fields while refusing to silently overwrite invalid/missing configs.
    /// Preserves fresher disk `schedule.last_run_at` / per-routine `last_run_at` timestamps so UI saves
    /// never regress daemon run state or cause duplicate catch-up runs.
    pub fn update_bot_config(
        &self,
        bot_id: &str,
        update: UpdateBotConfigRequest,
    ) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;

        with_file_lock(&bot_dir.join(".wiskbot.lock"), || {
            let existing = self.get_bot(bot_id)?;
            let Some(existing_cfg) = existing.config else {
                return Err(CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: "Cannot update structured fields while config.json is missing or invalid; repair it via raw config save first".to_string(),
                });
            };

            if existing_cfg.schema_version > CURRENT_SCHEMA_VERSION {
                return Err(CoreError::Validation(format!(
                    "config.json uses newer schema_version {} and will not be downgraded",
                    existing_cfg.schema_version
                )));
            }

            let name = update.name.trim().to_string();
            let avatar_id = if update.avatar_id.trim().is_empty() {
                "wisk".to_string()
            } else {
                update.avatar_id.trim().to_string()
            };
            let role = if update.role.trim().is_empty() {
                "Assistant".to_string()
            } else {
                update.role.trim().to_string()
            };

            let mut merged_schedule = update.schedule;
            preserve_run_times(&mut merged_schedule, &existing_cfg.schedule);
            let config = BotConfig {
                schema_version: existing_cfg.schema_version.max(CURRENT_SCHEMA_VERSION),
                id: bot_id.to_string(),
                name,
                avatar_id,
                description: update.description.trim().to_string(),
                role,
                execution_target: update.execution_target,
                model: update.model,
                notion_read_only: existing_cfg.notion_read_only,
                google_calendar_read_only: existing_cfg.google_calendar_read_only,
                gmail_read_only: existing_cfg.gmail_read_only,
                permissions: update.permissions,
                schedule: merged_schedule,
                created_at: existing_cfg.created_at.clone(),
                updated_at: now_rfc3339(),
            };

            validate_bot_config(&config)?;
            let _execution = self.prepare_schedule_edit(Some(&existing_cfg), &config)?;

            let serialized = serde_json::to_string_pretty(&config).map_err(|e| {
                CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: e.to_string(),
                }
            })?;

            write_string_safely(&bot_dir.join(CONFIG_FILE), &format!("{serialized}\n"))?;
            self.get_bot(bot_id)
        })
    }

    /// Update the connector grant without overwriting other bot settings.
    pub fn set_connector_read_only(
        &self,
        bot_id: &str,
        connector: crate::models::ReadConnector,
        enabled: bool,
    ) -> Result<(), CoreError> {
        let dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &dir, bot_id)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let bot = self.get_bot(bot_id)?;
            let config = bot
                .config
                .ok_or_else(|| CoreError::Validation("Repair bot configuration first.".into()))?;
            if config.schema_version > CURRENT_SCHEMA_VERSION {
                return Err(CoreError::Validation(
                    "This bot uses a newer config version.".into(),
                ));
            }
            if enabled && config.execution_target != ExecutionTarget::Local {
                return Err(CoreError::Validation("This connector requires a local bot.".into()));
            }
            let mut json: serde_json::Value = serde_json::from_str(&bot.raw_config)
                .map_err(|e| CoreError::Validation(e.to_string()))?;
            json[connector.config_field()] = enabled.into();
            let json = serde_json::to_string_pretty(&json)
                .map_err(|e| CoreError::Validation(e.to_string()))?;
            write_string_safely(&dir.join(CONFIG_FILE), &format!("{json}\n"))
        })
    }

    /// Validates and saves raw `config.json` content (used for raw JSON editing and corrupt file recovery).
    pub fn save_raw_config(&self, bot_id: &str, raw_json: &str) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;

        if raw_json.len() > MAX_CONFIG_BYTES {
            return Err(CoreError::Validation(format!(
                "config.json exceeds maximum allowed size of {} KiB",
                MAX_CONFIG_BYTES / 1024
            )));
        }

        let mut parsed: BotConfig =
            serde_json::from_str(raw_json).map_err(|e| CoreError::InvalidJson {
                file: CONFIG_FILE.to_string(),
                message: e.to_string(),
            })?;

        if parsed.id != bot_id {
            return Err(CoreError::Validation(format!(
                "config.json 'id' ('{}') must match folder name ('{}')",
                parsed.id, bot_id
            )));
        }

        validate_bot_config(&parsed)?;
        parsed.updated_at = now_rfc3339();

        with_file_lock(&bot_dir.join(".wiskbot.lock"), || {
            let previous = self.get_bot(bot_id)?.config;
            if let Some(old) = &previous {
                preserve_run_times(&mut parsed.schedule, &old.schedule);
            }
            let _execution = self.prepare_schedule_edit(previous.as_ref(), &parsed)?;
            let pretty =
                serde_json::to_string_pretty(&parsed).map_err(|e| CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: e.to_string(),
                })?;
            write_string_safely(&bot_dir.join(CONFIG_FILE), &format!("{pretty}\n"))?;
            self.get_bot(bot_id)
        })
    }

    // Called inside the config lock. Try-lock only, so a live runner can still finish.
    fn prepare_schedule_edit(
        &self,
        old: Option<&BotConfig>,
        cfg: &BotConfig,
    ) -> Result<Option<File>, CoreError> {
        if old.is_some_and(|c| {
            c.schedule == cfg.schedule && c.execution_target == cfg.execution_target
        }) {
            return Ok(None);
        }
        let guard = self.try_run_lock(&cfg.id)?;
        if cfg.schedule.routines.is_empty() && old.is_none_or(|c| c.schedule.routines.is_empty()) {
            return Ok(Some(guard));
        }
        let baseline = old.filter(|previous| validate_bot_config(previous).is_ok()).unwrap_or(cfg);
        let mut state = self.routine_state(baseline)?;
        if let Some(prev) = old {
            for (id, progress) in &state.routines {
                if progress.status == crate::run_state::Status::AwaitingApproval
                    && (prev.execution_target != cfg.execution_target
                        || prev.schedule.routines.iter().find(|r| &r.id == id)
                            != cfg.schedule.routines.iter().find(|r| &r.id == id))
                {
                    return Err(CoreError::Validation("Review pending actions before changing this routine or switching execution mode.".into()));
                }
            }
            if !state.needs_activation(prev) && cfg.execution_target == ExecutionTarget::Local {
                state.local_confirmed = true;
            }
        }
        state.sync(cfg, chrono::Utc::now());
        self.save_state(&cfg.id, &state)?;
        Ok(Some(guard))
    }

    /// Saves `SKILL.md` for an existing bot folder without modifying `config.json`.
    pub fn save_skill(&self, bot_id: &str, content: &str) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;
        validate_markdown_size(content, SKILL_FILE)?;

        write_string_safely(&bot_dir.join(SKILL_FILE), content)?;
        self.get_bot(bot_id)
    }

    /// Saves `MEMORY.md` for an existing bot folder without modifying `config.json`.
    pub fn save_memory(&self, bot_id: &str, content: &str) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;
        validate_markdown_size(content, MEMORY_FILE)?;

        with_file_lock(&bot_dir.join(".wiskbot.lock"), || {
            write_string_safely(&bot_dir.join(MEMORY_FILE), content)
        })?;
        self.get_bot(bot_id)
    }

    /// Re-read under the same lock as sync so an approved append keeps intervening edits.
    pub fn append_memory(&self, bot_id: &str, content: &str) -> Result<bool, CoreError> {
        let dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &dir, bot_id)?;
        with_file_lock(&dir.join(".wiskbot.lock"), || {
            let path = dir.join(MEMORY_FILE);
            let current = read_optional_string_bounded(&path, MAX_MARKDOWN_BYTES)?.unwrap_or_default();
            let Some(next) = crate::memory::append_note(current, content) else {
                return Ok(false);
            };
            validate_markdown_size(&next, MEMORY_FILE)?;
            write_string_safely(&path, &next)?;
            Ok(true)
        })
    }

    /// Applies a remote sync push (`config.json`, `SKILL.md`, `MEMORY.md`) safely.
    /// Creates the bot folder if it does not exist yet. Preserves this host's existing
    /// `permissions.allowed_root` and newer `schedule.last_run_at` timestamps so cross-OS
    /// pushes (e.g. Windows → Linux VPS) never wipe host workspace paths or regress daemon state.
    pub fn apply_remote_sync_push(
        &self,
        bot_id: &str,
        req: &crate::daemon::BotSyncPushRequest,
    ) -> Result<crate::daemon::BotSyncPushResponse, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        reject_symlink_or_reparse(&bot_dir)?;
        validate_markdown_size(&req.skill_md, SKILL_FILE)?;
        validate_markdown_size(&req.memory_md, MEMORY_FILE)?;

        let created = !bot_dir.exists();
        if created {
            fs::create_dir_all(&self.bots_dir).map_err(|source| CoreError::Io {
                path: self.bots_dir.to_string_lossy().to_string(),
                source,
            })?;
            match fs::create_dir(&bot_dir) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(source) => {
                    return Err(CoreError::Io {
                        path: bot_dir.to_string_lossy().to_string(),
                        source,
                    });
                }
            }
        } else {
            ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;
        }

        with_file_lock(&bot_dir.join(".wiskbot.lock"), || {
            let existing_cfg = if created {
                None
            } else {
                self.get_bot(bot_id).ok().and_then(|b| b.config)
            };

            let mut cfg = req.config.clone();
            cfg.id = bot_id.to_string();
            if let Some(prev) = &existing_cfg {
                cfg.schema_version = prev.schema_version.max(CURRENT_SCHEMA_VERSION);
                cfg.permissions.allowed_root = prev.permissions.allowed_root.clone();
                preserve_run_times(&mut cfg.schedule, &prev.schedule);
                cfg.created_at = prev.created_at.clone();
            } else {
                cfg.schema_version = CURRENT_SCHEMA_VERSION;
                if cfg
                    .permissions
                    .allowed_root
                    .as_deref()
                    .is_some_and(is_foreign_os_path)
                {
                    cfg.permissions.allowed_root = None;
                }
                if cfg.created_at.trim().is_empty() {
                    cfg.created_at = now_rfc3339();
                }
            }
            cfg.updated_at = now_rfc3339();
            validate_bot_config(&cfg)?;

            let serialized = serde_json::to_string_pretty(&cfg).map_err(|e| {
                CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: e.to_string(),
                }
            })?;
            if serialized.len() > MAX_CONFIG_BYTES {
                return Err(CoreError::Validation(format!(
                    "config.json exceeds maximum allowed size of {} KiB",
                    MAX_CONFIG_BYTES / 1024
                )));
            }

            write_string_safely(&bot_dir.join(CONFIG_FILE), &format!("{serialized}\n"))?;
            write_string_safely(&bot_dir.join(SKILL_FILE), &req.skill_md)?;
            write_string_safely(&bot_dir.join(MEMORY_FILE), &req.memory_md)?;

            Ok(crate::daemon::BotSyncPushResponse {
                bot_id: bot_id.to_string(),
                created,
                config_sha256: crate::daemon::bot_config_sync_hash(&cfg),
                skill_sha256: crate::daemon::sha256_hex(&req.skill_md),
                memory_sha256: crate::daemon::sha256_hex(&req.memory_md),
            })
        })
    }

    /// Writes synced remote `routine_state.json` safely under the bot lock.
    pub fn apply_remote_routine_state(
        &self,
        bot_id: &str,
        state: &crate::run_state::State,
    ) -> Result<(), CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;
        with_file_lock(&bot_dir.join(".wiskbot.lock"), || self.save_state(bot_id, state))
    }

    /// Updates `schedule.last_run_at` (and the matching routine's `last_run_at`) atomically
    /// under cross-process lock without touching `SKILL.md` or `MEMORY.md`.
    pub fn mark_routine_run(
        &self,
        bot_id: &str,
        routine_id: Option<&str>,
        run_at: &str,
    ) -> Result<BotDetails, CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;

        with_file_lock(&bot_dir.join(".wiskbot.lock"), || {
            let existing = self.get_bot(bot_id)?;
            let Some(cfg) = existing.config else {
                return Err(CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: "Cannot update routine run timestamp while config.json is invalid"
                        .to_string(),
                });
            };

            if cfg.schema_version > CURRENT_SCHEMA_VERSION {
                return Err(CoreError::Validation(format!(
                    "config.json uses newer schema_version {} and will not be downgraded",
                    cfg.schema_version
                )));
            }

            // Patch only completion fields. A background run must preserve user extensions.
            validate_bot_config(&cfg)?;
            let mut raw: serde_json::Value =
                serde_json::from_str(&existing.raw_config).map_err(|e| CoreError::InvalidJson {
                    file: CONFIG_FILE.into(),
                    message: e.to_string(),
                })?;
            raw["schedule"]["last_run_at"] = run_at.into();
            if let Some(rid) = routine_id {
                let routine = raw["schedule"]["routines"]
                    .as_array_mut()
                    .and_then(|items| items.iter_mut().find(|item| item["id"] == rid))
                    .ok_or_else(|| {
                        CoreError::Validation("Routine removed before completion".into())
                    })?;
                routine["last_run_at"] = run_at.into();
            }
            raw["updated_at"] = now_rfc3339().into();

            let serialized =
                serde_json::to_string_pretty(&raw).map_err(|e| CoreError::InvalidJson {
                    file: CONFIG_FILE.to_string(),
                    message: e.to_string(),
                })?;

            if serialized.len() >= MAX_CONFIG_BYTES {
                return Err(CoreError::Validation(
                    "Routine timestamp exceeds config size limit".into(),
                ));
            }
            write_string_safely(&bot_dir.join(CONFIG_FILE), &format!("{serialized}\n"))?;
            self.get_bot(bot_id)
        })
    }

    /// Deletes a bot folder cleanly after strict ID, symlink/junction, and canonical parent checks.
    pub fn delete_bot(&self, bot_id: &str) -> Result<(), CoreError> {
        let bot_dir = safe_bot_dir(&self.bots_dir, bot_id)?;
        ensure_contained_bot_dir(&self.bots_dir, &bot_dir, bot_id)?;

        let _execution = self.try_run_lock(bot_id)?;
        fs::remove_dir_all(&bot_dir).map_err(|source| CoreError::Io {
            path: bot_dir.to_string_lossy().to_string(),
            source,
        })?;
        let _ = self.remove_queued_approvals_for_bot(bot_id);
        Ok(())
    }

    fn load_bot_summary(&self, bot_id: &str, bot_dir: &Path) -> BotSummary {
        let config_path = bot_dir.join(CONFIG_FILE);
        let folder_path = bot_dir.to_string_lossy().to_string();

        match read_optional_string_bounded(&config_path, MAX_CONFIG_BYTES) {
            Ok(Some(raw)) => match serde_json::from_str::<BotConfig>(&raw) {
                Ok(cfg) if cfg.id != bot_id => BotSummary {
                    id: bot_id.to_string(),
                    name: bot_id.to_string(),
                    avatar_id: "wisk".to_string(),
                    description: "config.json ID does not match folder name.".to_string(),
                    role: "Config Error".to_string(),
                    execution_target: ExecutionTarget::Local,
                    status: BotLoadStatus::InvalidConfig {
                        message: format!(
                            "config.json 'id' ('{}') does not match folder name ('{}')",
                            cfg.id, bot_id
                        ),
                    },
                    updated_at: String::new(),
                    folder_path,
                },
                Ok(cfg) => BotSummary {
                    id: bot_id.to_string(),
                    name: cfg.name,
                    avatar_id: cfg.avatar_id,
                    description: cfg.description,
                    role: cfg.role,
                    execution_target: cfg.execution_target,
                    status: BotLoadStatus::Ok,
                    updated_at: cfg.updated_at,
                    folder_path,
                },
                Err(err) => BotSummary {
                    id: bot_id.to_string(),
                    name: bot_id.to_string(),
                    avatar_id: "wisk".to_string(),
                    description: "Invalid config.json — open Config tab to inspect and fix."
                        .to_string(),
                    role: "Config Error".to_string(),
                    execution_target: ExecutionTarget::Local,
                    status: BotLoadStatus::InvalidConfig {
                        message: format!("Invalid JSON: {err}"),
                    },
                    updated_at: String::new(),
                    folder_path,
                },
            },
            Ok(None) => BotSummary {
                id: bot_id.to_string(),
                name: bot_id.to_string(),
                avatar_id: "wisk".to_string(),
                description: "Missing config.json in this bot folder.".to_string(),
                role: "Missing Config".to_string(),
                execution_target: ExecutionTarget::Local,
                status: BotLoadStatus::InvalidConfig {
                    message: "config.json is missing".to_string(),
                },
                updated_at: String::new(),
                folder_path,
            },
            Err(err) => BotSummary {
                id: bot_id.to_string(),
                name: bot_id.to_string(),
                avatar_id: "wisk".to_string(),
                description: "Could not read config.json.".to_string(),
                role: "Read Error".to_string(),
                execution_target: ExecutionTarget::Local,
                status: BotLoadStatus::InvalidConfig {
                    message: err.to_string(),
                },
                updated_at: String::new(),
                folder_path,
            },
        }
    }

    fn read_workspace_state(&self) -> Result<WorkspaceState, CoreError> {
        match read_optional_string_bounded(&self.state_file, MAX_CONFIG_BYTES)? {
            Some(raw) => match serde_json::from_str::<WorkspaceState>(&raw) {
                Ok(state) => Ok(state),
                // Once workspace_state.json exists on disk, never re-seed or resurrect deleted starter bots.
                Err(_) => Ok(WorkspaceState {
                    starter_bots_seeded: true,
                    seeded_at: None,
                }),
            },
            None => Ok(WorkspaceState::default()),
        }
    }
}

pub(crate) fn ensure_dir(path: &Path) -> Result<(), CoreError> {
    fs::create_dir_all(path).map_err(|source| CoreError::Io {
        path: path.to_string_lossy().to_string(),
        source,
    })
}

/// Reads a UTF-8 file safely with symlink/junction rejection and an upper byte cap.
pub fn read_optional_string_bounded(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<String>, CoreError> {
    reject_symlink_or_reparse(path)?;

    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(CoreError::Io {
                path: path.to_string_lossy().to_string(),
                source,
            });
        }
    };

    let meta = file.metadata().map_err(|source| CoreError::Io {
        path: path.to_string_lossy().to_string(),
        source,
    })?;
    if meta.len() > max_bytes as u64 {
        return Err(CoreError::Validation(format!(
            "File '{}' exceeds maximum readable size of {} KiB",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
            max_bytes / 1024
        )));
    }

    let mut buffer = Vec::with_capacity(meta.len().min(max_bytes as u64) as usize);
    file.take((max_bytes + 1) as u64)
        .read_to_end(&mut buffer)
        .map_err(|source| CoreError::Io {
            path: path.to_string_lossy().to_string(),
            source,
        })?;

    if buffer.len() > max_bytes {
        return Err(CoreError::Validation(format!(
            "File '{}' exceeds maximum readable size of {} KiB",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
            max_bytes / 1024
        )));
    }

    let text = String::from_utf8(buffer).map_err(|e| {
        CoreError::Validation(format!(
            "File '{}' is not valid UTF-8: {e}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("file")
        ))
    })?;

    Ok(Some(text))
}

/// Exclusively creates a new file without ever truncating or overwriting an existing file.
/// Returns `Ok(true)` if created, `Ok(false)` if the file already existed.
pub(crate) fn write_new_file_only(path: &Path, content: &str) -> Result<bool, CoreError> {
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            let write_res = file
                .write_all(content.as_bytes())
                .and_then(|()| file.sync_all());
            if let Err(source) = write_res {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(CoreError::Io {
                    path: path.to_string_lossy().to_string(),
                    source,
                });
            }
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(source) => Err(CoreError::Io {
            path: path.to_string_lossy().to_string(),
            source,
        }),
    }
}

fn is_foreign_os_path(path: &str) -> bool {
    let p = path.trim();
    if cfg!(windows) {
        p.starts_with('/') && !p.starts_with("//")
    } else {
        let bytes = p.as_bytes();
        (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
            || p.starts_with("\\\\")
    }
}

fn preserve_run_times(schedule: &mut ScheduleConfig, old: &ScheduleConfig) {
    schedule.last_run_at =
        pick_newer_timestamp(schedule.last_run_at.take(), old.last_run_at.clone());
    for r in &mut schedule.routines {
        if let Some(prev) = old.routines.iter().find(|p| p.id == r.id) {
            r.last_run_at = pick_newer_timestamp(r.last_run_at.take(), prev.last_run_at.clone());
        }
    }
}

fn pick_newer_timestamp(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(sa), Some(sb)) => {
            let pa = chrono::DateTime::parse_from_rfc3339(sa.trim()).ok();
            let pb = chrono::DateTime::parse_from_rfc3339(sb.trim()).ok();
            match (pa, pb) {
                (Some(da), Some(db)) => {
                    if db > da {
                        Some(sb)
                    } else {
                        Some(sa)
                    }
                }
                (None, Some(_)) => Some(sb),
                _ => Some(sa),
            }
        }
        (Some(sa), None) => Some(sa),
        (None, Some(sb)) => Some(sb),
        (None, None) => None,
    }
}

/// Acquires a cross-process OS advisory exclusive lock (`flock`/`LockFileEx`) on `lock_path`
/// for the duration of `op`, protecting multi-process read-modify-write cycles between
/// `wiskbot-desktop` and `wiskbot-daemon`.
pub fn with_file_lock<T, F>(lock_path: &Path, op: F) -> Result<T, CoreError>
where
    F: FnOnce() -> Result<T, CoreError>,
{
    reject_symlink_or_reparse(lock_path)?;
    if let Some(parent) = lock_path.parent() {
        ensure_dir(parent)?;
    }
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|source| CoreError::Io {
            path: lock_path.to_string_lossy().to_string(),
            source,
        })?;
    lock_file.lock().map_err(|source| CoreError::Io {
        path: lock_path.to_string_lossy().to_string(),
        source,
    })?;
    let res = op();
    let _ = lock_file.unlock();
    res
}

/// Atomically writes UTF-8 text via a unique temp file + bounded Windows rename retries.
pub fn write_string_safely(path: &Path, content: &str) -> Result<(), CoreError> {
    write_string_safely_inner(path, content, false)
}

/// Atomically writes secret UTF-8 text, creating the temporary file with `0o600` on Unix
/// BEFORE writing any secret bytes (zero TOCTOU permission window).
pub(crate) fn write_secret_string_safely(path: &Path, content: &str) -> Result<(), CoreError> {
    write_string_safely_inner(path, content, true)
}

fn write_string_safely_inner(
    path: &Path,
    content: &str,
    secret_mode: bool,
) -> Result<(), CoreError> {
    reject_symlink_or_reparse(path)?;

    let parent = path.parent().ok_or_else(|| {
        CoreError::Validation(format!(
            "Invalid target file path '{}'",
            path.to_string_lossy()
        ))
    })?;
    ensure_dir(parent)?;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let pid = std::process::id();
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.wiskbot.tmp"));

    let write_tmp_result = (|| -> Result<(), std::io::Error> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if secret_mode {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut tmp_file = opts.open(&tmp_path)?;
        tmp_file.write_all(content.as_bytes())?;
        tmp_file.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_tmp_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io {
            path: tmp_path.to_string_lossy().to_string(),
            source,
        });
    }

    // Retry rename briefly for transient Windows AV / OneDrive sharing locks (no non-atomic fallback).
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..5u64 {
        match fs::rename(&tmp_path, path) {
            Ok(()) => {
                #[cfg(not(unix))]
                let _ = secret_mode;
                return Ok(());
            }
            Err(err) => {
                last_err = Some(err);
                if attempt < 4 {
                    thread::sleep(Duration::from_millis(20 * (attempt + 1)));
                }
            }
        }
    }

    let _ = fs::remove_file(&tmp_path);
    Err(CoreError::Io {
        path: path.to_string_lossy().to_string(),
        source: last_err.unwrap_or_else(|| std::io::Error::other("Atomic rename failed")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn first_launch_seeding_creates_starter_bots_and_is_idempotent() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());

        let report = store.init_and_seed().expect("initial seed");
        assert!(report.seeded_now);
        assert_eq!(report.created_bots, vec!["wisk", "code", "research"]);

        let bots = store.list_bots().expect("list bots");
        let ids: Vec<&str> = bots.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, vec!["wisk", "code", "research"]);

        let second = store.init_and_seed().expect("second seed");
        assert!(!second.seeded_now);
        assert!(second.created_bots.is_empty());
    }

    #[test]
    fn seeding_never_overwrites_existing_user_files() {
        let dir = tempdir().expect("tempdir");
        let wisk_dir = dir.path().join("bots").join("wisk");
        fs::create_dir_all(&wisk_dir).expect("mkdir");
        let custom_skill = "# Custom Wisk Skill\nDo not touch my edits!\n";
        fs::write(wisk_dir.join(SKILL_FILE), custom_skill).expect("write custom skill");

        let store = BotStore::new(dir.path().to_path_buf());
        let report = store.init_and_seed().expect("seed");
        assert!(report.skipped_files.contains(&"wisk/SKILL.md".to_string()));

        let wisk = store.get_bot("wisk").expect("get wisk");
        assert_eq!(wisk.skill_md, custom_skill);
        assert!(wisk.config.is_some());
        assert!(wisk.has_memory_md);
    }

    #[test]
    fn deleted_starter_bot_is_not_recreated_even_if_state_file_is_corrupt() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        for id in ["wisk", "code", "research"] {
            store.delete_bot(id).expect("delete starter");
        }
        // Corrupt workspace_state.json while bots/ is empty.
        fs::write(dir.path().join(WORKSPACE_STATE_FILE), "{ broken state").expect("corrupt state");

        let report = store.init_and_seed().expect("re-init");
        assert!(!report.seeded_now);
        assert!(store.list_bots().expect("list").is_empty());
    }

    #[test]
    fn full_bot_crud_lifecycle_and_markdown_preserves_config_json() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        let created = store
            .create_bot(CreateBotRequest {
                name: "Ops Bot".to_string(),
                id: None,
                avatar_id: Some("terminal".to_string()),
                description: Some("Local devops helper".to_string()),
                role: Some("DevOps".to_string()),
                execution_target: Some(ExecutionTarget::Remote),
                model: None,
            })
            .expect("create bot");

        assert_eq!(created.id, "ops-bot");
        let initial_created_at = created.config.as_ref().expect("cfg").created_at.clone();

        // Inject custom unknown key into config.json and verify save_skill / save_memory leave it byte-for-byte untouched.
        let cfg_path = dir.path().join("bots").join("ops-bot").join(CONFIG_FILE);
        let original_raw = fs::read_to_string(&cfg_path).expect("read cfg");
        let custom_raw = original_raw.replacen("{", "{\n  \"custom_user_note\": \"keep me\",", 1);
        fs::write(&cfg_path, &custom_raw).expect("write custom cfg");

        let after_skill = store
            .save_skill("ops-bot", "# Updated Skill\r\nWindows line\r\n")
            .expect("save skill");
        assert_eq!(after_skill.skill_md, "# Updated Skill\r\nWindows line\r\n");
        assert_eq!(fs::read_to_string(&cfg_path).expect("read cfg"), custom_raw);

        let after_mem = store
            .save_memory("ops-bot", "# Updated Memory\n")
            .expect("save memory");
        assert_eq!(after_mem.memory_md, "# Updated Memory\n");
        assert_eq!(fs::read_to_string(&cfg_path).expect("read cfg"), custom_raw);

        let updated = store
            .update_bot_config(
                "ops-bot",
                UpdateBotConfigRequest {
                    name: "Ops Runner".to_string(),
                    avatar_id: "spark".to_string(),
                    description: "Updated description".to_string(),
                    role: "Infra Engineer".to_string(),
                    execution_target: ExecutionTarget::Local,
                    model: ModelSettings::default(),
                    permissions: ToolPermissions::default(),
                    schedule: ScheduleConfig::default(),
                },
            )
            .expect("update config");

        let cfg = updated.config.expect("cfg");
        assert_eq!(cfg.name, "Ops Runner");
        assert_eq!(cfg.created_at, initial_created_at);

        store.delete_bot("ops-bot").expect("delete");
        assert!(matches!(
            store.get_bot("ops-bot"),
            Err(CoreError::BotNotFound(_))
        ));
    }

    #[test]
    fn corrupt_config_json_is_preserved_and_blocks_structured_overwrite_until_repaired() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        let broken_json = "{ \"id\": \"wisk\", broken_json ";
        let cfg_path = dir.path().join("bots").join("wisk").join(CONFIG_FILE);
        fs::write(&cfg_path, broken_json).expect("write broken json");

        let list = store.list_bots().expect("list bots");
        let wisk_summary = list.iter().find(|b| b.id == "wisk").expect("wisk present");
        assert!(matches!(wisk_summary.status, BotLoadStatus::InvalidConfig { .. }));

        let details = store.get_bot("wisk").expect("get wisk");
        assert!(details.config.is_none());
        assert_eq!(details.raw_config, broken_json);

        // Structured update must NOT silently overwrite corrupt config.json.
        let update_res = store.update_bot_config(
            "wisk",
            UpdateBotConfigRequest {
                name: "Wisk".to_string(),
                avatar_id: "wisk".to_string(),
                description: String::new(),
                role: "Assistant".to_string(),
                execution_target: ExecutionTarget::Local,
                model: ModelSettings::default(),
                permissions: ToolPermissions::default(),
                schedule: ScheduleConfig::default(),
            },
        );
        assert!(matches!(update_res, Err(CoreError::InvalidJson { .. })));
        assert_eq!(fs::read_to_string(&cfg_path).expect("still intact"), broken_json);

        // Mismatched id in raw config must fail without overwriting disk.
        let mismatch = store.save_raw_config("wisk", r#"{"id":"other","name":"Wisk"}"#);
        assert!(matches!(mismatch, Err(CoreError::Validation(_))));
        assert_eq!(fs::read_to_string(&cfg_path).expect("still intact"), broken_json);

        // Valid recovery via save_raw_config succeeds.
        let recovered = store
            .save_raw_config("wisk", r#"{"id":"wisk","name":"Wisk Recovered"}"#)
            .expect("recover config");
        assert_eq!(recovered.status, BotLoadStatus::Ok);
        assert_eq!(recovered.config.expect("cfg").name, "Wisk Recovered");
    }

    #[test]
    fn missing_markdown_files_and_duplicate_or_empty_names_are_handled_cleanly() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        // Remove SKILL.md and MEMORY.md and ensure get_bot reports false cleanly.
        let code_dir = dir.path().join("bots").join("code");
        fs::remove_file(code_dir.join(SKILL_FILE)).expect("rm skill");
        fs::remove_file(code_dir.join(MEMORY_FILE)).expect("rm memory");

        let code = store.get_bot("code").expect("get code");
        assert!(!code.has_skill_md);
        assert!(!code.has_memory_md);

        let recreated = store.save_skill("code", "# Restored").expect("recreate skill");
        assert!(recreated.has_skill_md);

        // Empty / whitespace name rejected.
        let empty = store.create_bot(CreateBotRequest {
            name: "   ".to_string(),
            id: None,
            avatar_id: None,
            description: None,
            role: None,
            execution_target: None,
            model: None,
        });
        assert!(matches!(empty, Err(CoreError::Validation(_))));

        // Duplicate slug collision rejected.
        let dup = store.create_bot(CreateBotRequest {
            name: "Wisk!".to_string(),
            id: None,
            avatar_id: None,
            description: None,
            role: None,
            execution_target: None,
            model: None,
        });
        assert!(matches!(dup, Err(CoreError::BotAlreadyExists(_))));

        // Explicit traversal ID rejected rather than silently sanitized.
        let traversal = store.create_bot(CreateBotRequest {
            name: "Escape".to_string(),
            id: Some("../escape".to_string()),
            avatar_id: None,
            description: None,
            role: None,
            execution_target: None,
            model: None,
        });
        assert!(matches!(traversal, Err(CoreError::InvalidBotId { .. })));
    }

    #[test]
    fn invalid_ids_and_unsafe_base_urls_are_rejected() {
        let dir = tempdir().expect("tempdir");
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().expect("seed");

        for bad_id in ["", ".", "..", "../escape", "a/b", "a\\b", "con", "AUX", "trailing-"] {
            assert!(
                matches!(store.get_bot(bad_id), Err(CoreError::InvalidBotId { .. })),
                "Expected InvalidBotId for {bad_id:?}"
            );
            assert!(
                matches!(store.delete_bot(bad_id), Err(CoreError::InvalidBotId { .. })),
                "Expected InvalidBotId on delete for {bad_id:?}"
            );
        }

        // Unsafe base_url schemes / embedded credentials rejected on save_raw_config.
        for bad_url in [
            "file:///C:/Windows/win.ini",
            "http://example.com/v1",
            "https://user:pass@api.example.com/v1",
        ] {
            let json = format!(
                r#"{{"id":"wisk","name":"Wisk","model":{{"provider":"ollama","model_id":"llama3.2","base_url":"{bad_url}","temperature":0.7}}}}"#
            );
            assert!(
                matches!(store.save_raw_config("wisk", &json), Err(CoreError::Validation(_))),
                "Expected Validation error for base_url={bad_url}"
            );
        }

        // Loopback http and remote https are accepted.
        let ok_json = r#"{"id":"wisk","name":"Wisk","model":{"provider":"ollama","model_id":"llama3.2","base_url":"http://127.0.0.1:11434","temperature":0.5}}"#;
        assert!(store.save_raw_config("wisk", ok_json).is_ok());
    }
}
