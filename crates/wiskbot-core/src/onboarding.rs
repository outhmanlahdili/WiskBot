//! First-launch onboarding state persistence and reliable existing-user detection.
//! Kept inside `<data_dir>/onboarding.json` with atomic writes and fail-closed corruption handling.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::models::{now_rfc3339, SeedReport};
use crate::storage::{
    ensure_dir, read_optional_string_bounded, write_string_safely, WORKSPACE_STATE_FILE,
};
use crate::validation::reject_symlink_or_reparse;

pub const ONBOARDING_FILE: &str = "onboarding.json";
const MAX_ONBOARDING_BYTES: usize = 64 * 1024;
const CURRENT_ONBOARDING_VERSION: u32 = 1;

const VALID_STEPS: &[&str] = &["welcome", "provider", "goal"];
const VALID_GOALS: &[&str] = &["research", "organize", "inbox", "briefing", "coding", "blank"];

const EXISTING_DATA_MARKERS: &[&str] = &[
    WORKSPACE_STATE_FILE,
    ONBOARDING_FILE,
    "providers.json",
    "mcp_servers.json",
    "connectors.json",
    "proactive.json",
    "pending_approvals.json",
    "daemon_connection.json",
];

fn default_version() -> u32 {
    CURRENT_ONBOARDING_VERSION
}

fn default_step() -> String {
    "welcome".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default = "default_step")]
    pub last_step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub migrated_existing_user: bool,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            version: CURRENT_ONBOARDING_VERSION,
            completed: false,
            skipped: false,
            last_step: default_step(),
            selected_goal: None,
            completed_at: None,
            migrated_existing_user: false,
        }
    }
}

impl OnboardingState {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.version != CURRENT_ONBOARDING_VERSION {
            return Err(CoreError::Validation(format!(
                "Unsupported onboarding.json version {}",
                self.version
            )));
        }
        if !VALID_STEPS.contains(&self.last_step.as_str()) {
            return Err(CoreError::Validation(format!(
                "Invalid onboarding step '{}'",
                self.last_step
            )));
        }
        if let Some(ref goal) = self.selected_goal {
            if !VALID_GOALS.contains(&goal.as_str()) {
                return Err(CoreError::Validation(format!(
                    "Invalid onboarding goal '{goal}'"
                )));
            }
        }
        Ok(())
    }
}

fn dir_has_any_entry(path: &Path) -> Result<bool, CoreError> {
    if !path.exists() {
        return Ok(false);
    }
    reject_symlink_or_reparse(path)?;
    let mut entries = fs::read_dir(path).map_err(|source| CoreError::Io {
        path: path.display().to_string(),
        source,
    })?;
    Ok(entries.next().is_some())
}

/// Checks whether `<data_dir>` already belongs to an existing user **before** `init_and_seed()`.
/// Returns `true` even if the user deleted all starter bots or has zero conversation history.
pub fn detect_existing_workspace_before_seed(data_dir: &Path) -> Result<bool, CoreError> {
    if !data_dir.exists() {
        return Ok(false);
    }
    reject_symlink_or_reparse(data_dir)?;

    for marker in EXISTING_DATA_MARKERS {
        let path = data_dir.join(marker);
        if path.exists() {
            return Ok(true);
        }
    }

    if dir_has_any_entry(&data_dir.join("bots"))? {
        return Ok(true);
    }
    if dir_has_any_entry(&data_dir.join("rooms"))? {
        return Ok(true);
    }
    Ok(false)
}

/// Loads `<data_dir>/onboarding.json`. Fails closed on corrupt JSON instead of overwriting.
pub fn load_onboarding_state(data_dir: &Path) -> Result<OnboardingState, CoreError> {
    let path = data_dir.join(ONBOARDING_FILE);
    reject_symlink_or_reparse(&path)?;
    let Some(raw) = read_optional_string_bounded(&path, MAX_ONBOARDING_BYTES)? else {
        // When missing outside startup init, treat existing workspace markers conservatively.
        if detect_existing_workspace_before_seed(data_dir).unwrap_or(true) {
            return Ok(OnboardingState {
                version: CURRENT_ONBOARDING_VERSION,
                completed: true,
                skipped: false,
                last_step: "welcome".to_string(),
                selected_goal: None,
                completed_at: None,
                migrated_existing_user: true,
            });
        }
        return Ok(OnboardingState::default());
    };
    let parsed: OnboardingState = serde_json::from_str(&raw).map_err(|e| CoreError::InvalidJson {
        file: ONBOARDING_FILE.to_string(),
        message: e.to_string(),
    })?;
    parsed.validate()?;
    Ok(parsed)
}

/// Atomically persists validated onboarding state to `<data_dir>/onboarding.json`.
pub fn save_onboarding_state(
    data_dir: &Path,
    state: &OnboardingState,
) -> Result<OnboardingState, CoreError> {
    ensure_dir(data_dir)?;
    let path = data_dir.join(ONBOARDING_FILE);
    reject_symlink_or_reparse(&path)?;

    let mut next = state.clone();
    next.version = CURRENT_ONBOARDING_VERSION;
    if next.completed && next.completed_at.is_none() {
        next.completed_at = Some(now_rfc3339());
    }
    next.validate()?;

    let json = serde_json::to_string_pretty(&next).map_err(|e| CoreError::InvalidJson {
        file: ONBOARDING_FILE.to_string(),
        message: e.to_string(),
    })?;
    write_string_safely(&path, &format!("{json}\n"))?;
    Ok(next)
}

/// Initializes `onboarding.json` on app startup using pre-seed workspace detection.
/// Existing users are automatically marked completed/migrated so updates never force onboarding.
pub fn init_onboarding_state(
    data_dir: &Path,
    was_existing_workspace: bool,
    seed_report: &SeedReport,
) -> Result<OnboardingState, CoreError> {
    let path = data_dir.join(ONBOARDING_FILE);
    reject_symlink_or_reparse(&path)?;
    if path.exists() {
        return load_onboarding_state(data_dir);
    }

    let is_existing = was_existing_workspace
        || !seed_report.skipped_files.is_empty()
        || !seed_report.seeded_now;

    let initial = if is_existing {
        OnboardingState {
            version: CURRENT_ONBOARDING_VERSION,
            completed: true,
            skipped: false,
            last_step: "welcome".to_string(),
            selected_goal: None,
            completed_at: Some(now_rfc3339()),
            migrated_existing_user: true,
        }
    } else {
        OnboardingState::default()
    };

    save_onboarding_state(data_dir, &initial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BotStore;
    use tempfile::tempdir;

    #[test]
    fn fresh_install_shows_onboarding_and_persists_skip_resume() {
        let dir = tempdir().unwrap();
        assert!(!detect_existing_workspace_before_seed(dir.path()).unwrap());

        let store = BotStore::new(dir.path().to_path_buf());
        let report = store.init_and_seed().unwrap();
        let initial = init_onboarding_state(dir.path(), false, &report).unwrap();
        assert!(!initial.completed);
        assert!(!initial.skipped);
        assert!(!initial.migrated_existing_user);

        // Save mid-flow progress (resume on restart).
        let mid = OnboardingState {
            last_step: "provider".into(),
            ..initial
        };
        save_onboarding_state(dir.path(), &mid).unwrap();
        let reloaded = load_onboarding_state(dir.path()).unwrap();
        assert_eq!(reloaded.last_step, "provider");
        assert!(!reloaded.completed);

        // Skip persists across restart.
        let skipped = OnboardingState {
            skipped: true,
            ..reloaded
        };
        save_onboarding_state(dir.path(), &skipped).unwrap();
        let after_restart = load_onboarding_state(dir.path()).unwrap();
        assert!(after_restart.skipped);
        assert!(!after_restart.completed);
    }

    #[test]
    fn existing_workspace_with_zero_history_or_deleted_starter_bots_skips_onboarding() {
        let dir = tempdir().unwrap();
        let store = BotStore::new(dir.path().to_path_buf());
        store.init_and_seed().unwrap();

        // Simulate returning user who deleted ALL starter bots and has zero chat history.
        store.delete_bot("wisk").unwrap();
        store.delete_bot("code").unwrap();
        store.delete_bot("research").unwrap();

        assert!(detect_existing_workspace_before_seed(dir.path()).unwrap());
        let reseed = store.init_and_seed().unwrap();
        assert!(!reseed.seeded_now);
        assert!(store.list_bots().unwrap().is_empty()); // Never recreates deleted starter bots.

        let state = init_onboarding_state(dir.path(), true, &reseed).unwrap();
        assert!(state.completed);
        assert!(state.migrated_existing_user);
    }

    #[test]
    fn existing_workspace_with_custom_bot_only_is_detected_as_existing() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("bots").join("custom-helper")).unwrap();
        assert!(detect_existing_workspace_before_seed(dir.path()).unwrap());
    }

    #[test]
    fn corrupt_onboarding_json_fails_closed_without_overwriting() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(ONBOARDING_FILE);
        fs::write(&path, "{ broken json").unwrap();
        assert!(matches!(
            load_onboarding_state(dir.path()),
            Err(CoreError::InvalidJson { .. })
        ));
        assert!(matches!(
            init_onboarding_state(dir.path(), false, &SeedReport::default()),
            Err(CoreError::InvalidJson { .. })
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken json");
    }
}
