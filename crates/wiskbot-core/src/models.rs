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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCapabilityTier {
    LocalCompact,
    Balanced,
    Frontier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilityProfile {
    pub tier: ModelCapabilityTier,
    pub max_tool_turns: usize,
    pub max_tool_output_chars: usize,
    pub max_mcp_tools: usize,
    pub max_output_tokens: u32,
    pub compact_prompt: bool,
    pub encourage_parallel_tools: bool,
}

impl ModelCapabilityProfile {
    pub fn local_compact() -> Self {
        Self {
            tier: ModelCapabilityTier::LocalCompact,
            max_tool_turns: 10,
            max_tool_output_chars: 6_000,
            max_mcp_tools: 6,
            max_output_tokens: 4_096,
            compact_prompt: true,
            encourage_parallel_tools: false,
        }
    }

    pub fn balanced() -> Self {
        Self {
            tier: ModelCapabilityTier::Balanced,
            max_tool_turns: 18,
            max_tool_output_chars: 12_000,
            max_mcp_tools: 20,
            max_output_tokens: 8_192,
            compact_prompt: false,
            encourage_parallel_tools: true,
        }
    }

    pub fn frontier() -> Self {
        Self {
            tier: ModelCapabilityTier::Frontier,
            max_tool_turns: 25,
            max_tool_output_chars: 16_384,
            max_mcp_tools: 40,
            max_output_tokens: 16_384,
            compact_prompt: false,
            encourage_parallel_tools: true,
        }
    }

    pub fn for_model(provider: &str, model_id: &str, context_window: usize) -> Self {
        let p = provider.trim().to_ascii_lowercase();
        let m = model_id.trim().to_ascii_lowercase();
        let is_local = p == "ollama" || p == "lmstudio";

        let is_small_local = is_local
            && !["32b", "70b", "72b", "120b", "235b"]
                .iter()
                .any(|big| m.contains(big))
            && (context_window <= 16_384
                || [":1b", ":3b", ":4b", ":7b", ":8b", ":9b", ":12b", ":14b", "phi-3", "phi3", "tinyllama", "smollm"]
                    .iter()
                    .any(|s| m.contains(s)));

        let is_frontier = !is_local
            && (m.contains("claude-sonnet")
                || m.contains("claude-opus")
                || m.contains("claude-3-7")
                || m.contains("claude-4")
                || (m.contains("gpt-4.1") && !m.contains("-mini") && !m.contains("-nano"))
                || (m.contains("gpt-5") && !m.contains("-nano"))
                || m.contains("o3")
                || m.contains("o4")
                || m.contains("gemini-2.5-pro")
                || m.contains("gemini-3")
                || m.contains("gemini-4")
                || m.contains("deepseek-reasoner")
                || m.contains("deepseek-r1")
                || m.contains("grok-3")
                || m.contains("grok-4")
                || m.contains("mistral-large")
                || m.contains("qwen3-235b")
                || m.contains("70b"));

        if is_frontier {
            Self::frontier()
        } else if is_small_local {
            Self::local_compact()
        } else {
            Self::balanced()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelSettings {
    /// When `true`, resolve model from `providers.json` workspace cloud default on the execution host.
    /// Defaults to `false` so existing/upgraded `config.json` overrides are preserved verbatim.
    #[serde(default)]
    pub inherit_workspace_default: bool,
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

impl ModelSettings {
    /// Fresh starter / new-bot model settings that inherit the host's cloud workspace default.
    pub fn inherit_default(temperature: f32) -> Self {
        Self {
            inherit_workspace_default: true,
            provider: String::new(),
            model_id: String::new(),
            base_url: None,
            temperature,
            context_window: default_context_window(),
            reasoning_effort: ReasoningEffort::default(),
        }
    }

    pub fn capability_profile(&self) -> ModelCapabilityProfile {
        ModelCapabilityProfile::for_model(&self.provider, &self.model_id, self.context_window)
    }

    /// Lightweight model-name heuristic for onboarding. Never claims "verified" tool support.
    pub fn tool_support_estimate(provider: &str, model_id: &str) -> &'static str {
        let p = provider.trim().to_ascii_lowercase();
        let m = model_id.trim().to_ascii_lowercase();
        if m.is_empty() || m.contains("embed") || m.contains("whisper") || m.contains("tts") {
            return "unverified";
        }
        let likely_family = m.starts_with("gpt-4")
            || m.starts_with("gpt-5")
            || m.starts_with("o3")
            || m.starts_with("o4")
            || m.starts_with("claude-3")
            || m.starts_with("claude-4")
            || m.starts_with("claude-sonnet")
            || m.starts_with("claude-opus")
            || m.starts_with("claude-haiku")
            || m.contains("gemini-2")
            || m.contains("gemini-3")
            || m.contains("gemini-4")
            || m.contains("qwen2.5")
            || m.contains("qwen3")
            || m.contains("llama-3.1")
            || m.contains("llama3.1")
            || m.contains("llama-3.2")
            || m.contains("llama3.2")
            || m.contains("llama-3.3")
            || m.contains("llama3.3")
            || m.contains("mistral")
            || m.contains("deepseek")
            || m.contains("grok-");
        if matches!(p.as_str(), "ollama" | "lmstudio")
            && (m.contains(":0.5b") || m.contains(":1b") || m.contains(":1.5b") || m.contains(":2b"))
        {
            return "unverified";
        }
        if likely_family {
            "likely"
        } else {
            "unverified"
        }
    }

    /// Best-effort heuristic for whether the configured model accepts screenshot images.
    pub fn supports_vision(&self) -> bool {
        let p = self.provider.trim().to_ascii_lowercase();
        let m = self.model_id.trim().to_ascii_lowercase();
        if m.is_empty() {
            return false;
        }
        if p == "google_ai_studio" && m.contains("gemini") {
            return true;
        }
        if m.contains("llava")
            || m.contains("qwen2-vl")
            || m.contains("qwen2.5-vl")
            || m.contains("qwen3-vl")
            || m.contains("llama3.2-vision")
            || m.contains("llama-3.2-vision")
            || m.contains("gemma3")
            || m.contains("gemma-3")
            || m.contains("minicpm-v")
            || m.contains("pixtral")
            || m.contains("moondream")
            || m.contains("internvl")
            || m.contains("bakllava")
            || m.contains("vision")
            || m.contains("-vl")
        {
            return true;
        }
        m.starts_with("gpt-4o")
            || m.starts_with("gpt-4.1")
            || m.starts_with("gpt-5")
            || m.starts_with("chatgpt-4o")
            || m.starts_with("o3")
            || m.starts_with("o4")
            || m.starts_with("claude-3")
            || m.starts_with("claude-4")
            || m.starts_with("claude-sonnet")
            || m.starts_with("claude-opus")
            || m.starts_with("claude-haiku")
            || m.contains("grok-2-vision")
            || m.contains("grok-3")
            || m.contains("grok-4")
            || m.contains("gemini-")
    }
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            inherit_workspace_default: false,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_desktop: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_allowed_domains: Vec<String>,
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
    /// Opt-in per-bot persistence for the Windows WebView2 interactive browser profile.
    /// Defaults to `false` (ephemeral incognito session).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub persist_browser_session: bool,
}

impl Default for ToolPermissions {
    fn default() -> Self {
        Self {
            sandbox: false,
            sandbox_desktop: false,
            sandbox_allowed_domains: Vec::new(),
            allowed_root: None,
            read_files: true,
            write_files: PermissionMode::Ask,
            shell_exec: PermissionMode::Ask,
            update_memory: PermissionMode::Ask,
            network: true,
            persist_browser_session: false,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notion_read_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub google_calendar_read_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gmail_read_only: bool,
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

#[derive(Clone, Copy)]
pub enum ReadConnector {
    Notion,
    GoogleCalendar,
    Gmail,
}

impl ReadConnector {
    pub fn config_field(self) -> &'static str {
        match self {
            Self::Notion => "notion_read_only",
            Self::GoogleCalendar => "google_calendar_read_only",
            Self::Gmail => "gmail_read_only",
        }
    }

    pub fn enabled_for(self, config: &BotConfig) -> bool {
        config.execution_target == ExecutionTarget::Local && match self {
            Self::Notion => config.notion_read_only,
            Self::GoogleCalendar => config.google_calendar_read_only,
            Self::Gmail => config.gmail_read_only,
        }
    }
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
    #[serde(default)]
    pub model: Option<ModelSettings>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_capability_profiles_classify_tiers_accurately() {
        assert_eq!(
            ModelCapabilityProfile::for_model("ollama", "llama3.2", 8192).tier,
            ModelCapabilityTier::LocalCompact
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("lmstudio", "qwen2.5-coder:7b", 8192).tier,
            ModelCapabilityTier::LocalCompact
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("ollama", "qwen2.5-coder:70b", 32768).tier,
            ModelCapabilityTier::Balanced
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("google_ai_studio", "gemini-2.5-flash", 65536).tier,
            ModelCapabilityTier::Balanced
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("openai", "gpt-4.1-mini", 65536).tier,
            ModelCapabilityTier::Balanced
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("google_ai_studio", "gemini-4-hydrogen", 65536).tier,
            ModelCapabilityTier::Frontier
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("anthropic", "claude-sonnet-4-5-20250929", 65536).tier,
            ModelCapabilityTier::Frontier
        );
        assert_eq!(
            ModelCapabilityProfile::for_model("openai", "gpt-5.4-mini", 65536).tier,
            ModelCapabilityTier::Frontier
        );
    }

    #[test]
    fn desktop_permissions_default_backwards_compatible_and_vision_detection() {
        let perms: ToolPermissions =
            serde_json::from_str(r#"{"read_files":true,"network":true}"#).unwrap();
        assert!(!perms.sandbox);
        assert!(!perms.sandbox_desktop);
        assert!(perms.sandbox_allowed_domains.is_empty());

        let mut m = ModelSettings::default();
        m.provider = "google_ai_studio".into();
        m.model_id = "gemini-2.5-flash".into();
        assert!(m.supports_vision());
        m.provider = "anthropic".into();
        m.model_id = "claude-sonnet-4-5-20250929".into();
        assert!(m.supports_vision());
        m.provider = "openai".into();
        m.model_id = "gpt-4o".into();
        assert!(m.supports_vision());
        m.provider = "ollama".into();
        m.model_id = "qwen2.5-vl:7b".into();
        assert!(m.supports_vision());
        m.provider = "ollama".into();
        m.model_id = "llama3.2:3b".into();
        assert!(!m.supports_vision());
    }
}
