use chrono::Utc;
use serde::{Deserialize, Serialize};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

fn default_avatar_id() -> String {
    "wisk".to_string()
}

fn default_role() -> String {
    "Assistant".to_string()
}

fn default_provider() -> String {
    "ollama".to_string()
}

fn default_model_id() -> String {
    "llama3.2".to_string()
}

fn default_base_url() -> Option<String> {
    Some("http://localhost:11434".to_string())
}

fn default_temperature() -> f32 {
    0.7
}

fn default_context_window() -> usize {
    8192
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionTarget {
    #[default]
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PermissionMode {
    Deny,
    #[default]
    Ask,
    Allow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Off,
    #[default]
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSettings {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_model_id")]
    pub model_id: String,
    #[serde(default = "default_base_url")]
    pub base_url: Option<String>,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    #[serde(default = "default_context_window")]
    pub context_window: usize,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            model_id: default_model_id(),
            base_url: default_base_url(),
            temperature: default_temperature(),
            context_window: default_context_window(),
            reasoning_effort: ReasoningEffort::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPermissions {
    #[serde(default)]
    pub allowed_root: Option<String>,
    #[serde(default = "default_true")]
    pub read_files: bool,
    #[serde(default)]
    pub write_files: PermissionMode,
    #[serde(default)]
    pub shell_exec: PermissionMode,
    #[serde(default)]
    pub update_memory: PermissionMode,
    #[serde(default = "default_true")]
    pub network: bool,
}

impl Default for ToolPermissions {
    fn default() -> Self {
        Self {
            allowed_root: None,
            read_files: true,
            write_files: PermissionMode::Ask,
            shell_exec: PermissionMode::Ask,
            update_memory: PermissionMode::Ask,
            network: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineConfig {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub cron: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub last_run_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub catch_up_missed: bool,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub routines: Vec<RoutineConfig>,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            catch_up_missed: true,
            last_run_at: None,
            routines: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default = "default_avatar_id")]
    pub avatar_id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default)]
    pub execution_target: ExecutionTarget,
    #[serde(default)]
    pub model: ModelSettings,
    #[serde(default)]
    pub permissions: ToolPermissions,
    #[serde(default)]
    pub schedule: ScheduleConfig,
    #[serde(default = "now_rfc3339")]
    pub created_at: String,
    #[serde(default = "now_rfc3339")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BotLoadStatus {
    Ok,
    InvalidConfig { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSummary {
    pub id: String,
    pub name: String,
    pub avatar_id: String,
    pub description: String,
    pub role: String,
    pub execution_target: ExecutionTarget,
    pub status: BotLoadStatus,
    pub updated_at: String,
    pub folder_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotDetails {
    pub id: String,
    pub folder_path: String,
    pub status: BotLoadStatus,
    pub config: Option<BotConfig>,
    pub raw_config: String,
    pub skill_md: String,
    pub memory_md: String,
    pub has_skill_md: bool,
    pub has_memory_md: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateBotRequest {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub avatar_id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub execution_target: Option<ExecutionTarget>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateBotConfigRequest {
    pub name: String,
    pub avatar_id: String,
    pub description: String,
    pub role: String,
    #[serde(default)]
    pub execution_target: ExecutionTarget,
    #[serde(default)]
    pub model: ModelSettings,
    #[serde(default)]
    pub permissions: ToolPermissions,
    #[serde(default)]
    pub schedule: ScheduleConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub data_dir: String,
    pub bots_dir: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SeedReport {
    pub seeded_now: bool,
    pub created_bots: Vec<String>,
    pub skipped_files: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceState {
    #[serde(default)]
    pub starter_bots_seeded: bool,
    #[serde(default)]
    pub seeded_at: Option<String>,
}
