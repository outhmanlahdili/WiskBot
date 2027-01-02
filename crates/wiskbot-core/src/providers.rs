use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
use crate::history::{ChatRole, MAX_MESSAGE_BYTES};
use crate::models::ReasoningEffort;
use crate::tools::{NativeToolCall, ToolSpec};
use crate::validation::{validate_base_url, validate_model_id};

pub const KNOWN_PROVIDERS: &[&str] = &[
    "ollama",
    "lmstudio",
    "openrouter",
    "groq",
    "google_ai_studio",
    "openai",
    "anthropic",
    "deepseek",
    "mistral",
    "xai",
    "together",
    "acp_claude",
    "acp_codex",
    "acp_gemini",
    "acp_opencode",
];

const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderApiFormat {
    Ollama,
    Gemini,
    Openai,
    Anthropic,
    Acp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCategory {
    Local,
    Cloud,
    Custom,
}

#[derive(Debug, Clone, Copy)]
pub struct BuiltinProviderSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub category: ProviderCategory,
    pub api_format: ProviderApiFormat,
    pub default_base_url: &'static str,
    pub official_host: Option<&'static str>,
    pub env_vars: &'static [&'static str],
    pub curated_models: &'static [&'static str],
}

const BUILTIN_PROVIDER_SPECS: &[BuiltinProviderSpec] = &[
    BuiltinProviderSpec {
        id: "ollama",
        display_name: "Ollama",
        category: ProviderCategory::Local,
        api_format: ProviderApiFormat::Ollama,
        default_base_url: "http://localhost:11434",
        official_host: None,
        env_vars: &[],
        curated_models: &["llama3.2", "qwen2.5-coder", "gemma3", "deepseek-r1"],
    },
    BuiltinProviderSpec {
        id: "lmstudio",
        display_name: "LM Studio",
        category: ProviderCategory::Local,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "http://localhost:1234/v1",
        official_host: None,
        env_vars: &[],
        curated_models: &["local-model"],
    },
    BuiltinProviderSpec {
        id: "openrouter",
        display_name: "OpenRouter",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://openrouter.ai/api/v1",
        official_host: Some("openrouter.ai"),
        env_vars: &["OPENROUTER_API_KEY"],
        curated_models: &[
            "openrouter/free",
            "z-ai/glm-5.3:free",
            "nvidia/nemotron-3.5-lightning:free",
            "google/gemma-4-31b-it:free",
        ],
    },
    BuiltinProviderSpec {
        id: "groq",
        display_name: "Groq",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.groq.com/openai/v1",
        official_host: Some("api.groq.com"),
        env_vars: &["GROQ_API_KEY"],
        curated_models: &[
            "llama-3.3-70b-versatile",
            "llama-3.1-8b-instant",
            "mixtral-8x7b-32768",
            "gemma2-9b-it",
        ],
    },
    BuiltinProviderSpec {
        id: "google_ai_studio",
        display_name: "Google AI Studio",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Gemini,
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        official_host: Some("generativelanguage.googleapis.com"),
        env_vars: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        curated_models: &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
    },
    BuiltinProviderSpec {
        id: "openai",
        display_name: "OpenAI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.openai.com/v1",
        official_host: Some("api.openai.com"),
        env_vars: &["OPENAI_API_KEY"],
        curated_models: &["gpt-4.1-mini", "gpt-4.1", "gpt-4o-mini", "o4-mini"],
    },
    BuiltinProviderSpec {
        id: "anthropic",
        display_name: "Anthropic",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Anthropic,
        default_base_url: "https://api.anthropic.com/v1",
        official_host: Some("api.anthropic.com"),
        env_vars: &["ANTHROPIC_API_KEY"],
        curated_models: &[
            "claude-sonnet-4-5-20250929",
            "claude-haiku-4-5-20251001",
            "claude-opus-4-1-20250805",
        ],
    },
    BuiltinProviderSpec {
        id: "deepseek",
        display_name: "DeepSeek",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.deepseek.com/v1",
        official_host: Some("api.deepseek.com"),
        env_vars: &["DEEPSEEK_API_KEY"],
        curated_models: &["deepseek-chat", "deepseek-reasoner"],
    },
    BuiltinProviderSpec {
        id: "mistral",
        display_name: "Mistral",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.mistral.ai/v1",
        official_host: Some("api.mistral.ai"),
        env_vars: &["MISTRAL_API_KEY"],
        curated_models: &[
            "mistral-small-latest",
            "mistral-large-latest",
            "codestral-latest",
        ],
    },
    BuiltinProviderSpec {
        id: "xai",
        display_name: "xAI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.x.ai/v1",
        official_host: Some("api.x.ai"),
        env_vars: &["XAI_API_KEY"],
        curated_models: &["grok-3-mini", "grok-3"],
    },
    BuiltinProviderSpec {
        id: "together",
        display_name: "Together AI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Openai,
        default_base_url: "https://api.together.xyz/v1",
        official_host: Some("api.together.xyz"),
        env_vars: &["TOGETHER_API_KEY"],
        curated_models: &[
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            "Qwen/Qwen2.5-Coder-32B-Instruct",
            "deepseek-ai/DeepSeek-V3",
        ],
    },
    BuiltinProviderSpec {
        id: "acp_claude",
        display_name: "Claude Code (CLI)",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Acp,
        default_base_url: "acp://acp_claude",
        official_host: None,
        env_vars: &[],
        curated_models: &["default"],
    },
    BuiltinProviderSpec {
        id: "acp_codex",
        display_name: "Codex CLI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Acp,
        default_base_url: "acp://acp_codex",
        official_host: None,
        env_vars: &[],
        curated_models: &["default"],
    },
    BuiltinProviderSpec {
        id: "acp_gemini",
        display_name: "Gemini CLI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Acp,
        default_base_url: "acp://acp_gemini",
        official_host: None,
        env_vars: &[],
        curated_models: &["default"],
    },
    BuiltinProviderSpec {
        id: "acp_opencode",
        display_name: "OpenCode CLI",
        category: ProviderCategory::Cloud,
        api_format: ProviderApiFormat::Acp,
        default_base_url: "acp://acp_opencode",
        official_host: None,
        env_vars: &[],
        curated_models: &["default"],
    },
];

const MAX_STREAM_LINE_BYTES: usize = 256 * 1024;
const MAX_HEALTH_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StreamTimeouts {
    header_secs: u64,
    idle_secs: u64,
    max_thinking_secs: u64,
}

fn stream_timeouts_for_effort(effort: ReasoningEffort, has_tools: bool) -> StreamTimeouts {
    let base = match effort {
        ReasoningEffort::Off | ReasoningEffort::Low => StreamTimeouts {
            header_secs: 50,
            idle_secs: 45,
            max_thinking_secs: 60,
        },
        ReasoningEffort::Medium => StreamTimeouts {
            header_secs: 60,
            idle_secs: 60,
            max_thinking_secs: 90,
        },
        ReasoningEffort::High => StreamTimeouts {
            header_secs: 90,
            idle_secs: 90,
            max_thinking_secs: 150,
        },
    };
    if has_tools {
        // Tool-calling streams (notably Gemini SSE) buffer full functionCall JSON
        // payloads server-side before emitting a chunk, so give them extra headroom.
        StreamTimeouts {
            header_secs: base.header_secs.max(120),
            idle_secs: base.idle_secs.max(90),
            max_thinking_secs: base.max_thinking_secs.max(120),
        }
    } else {
        base
    }
}

static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();
static LOOPBACK_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderImage {
    pub mime_type: String,
    pub data_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderMessage {
    pub role: ChatRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<NativeToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ProviderImage>,
}

impl ProviderMessage {
    pub fn text(role: ChatRole, content: String) -> Self {
        Self {
            role,
            content,
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            images: Vec::new(),
        }
    }

    pub fn assistant_tool_calls(content: String, tool_calls: Vec<NativeToolCall>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content,
            tool_calls,
            tool_call_id: None,
            tool_name: None,
            images: Vec::new(),
        }
    }

    pub fn tool_result(tool_call_id: String, tool_name: String, content: String) -> Self {
        Self {
            role: ChatRole::User,
            content,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id),
            tool_name: Some(tool_name),
            images: Vec::new(),
        }
    }

    pub fn tool_result_with_images(
        tool_call_id: String,
        tool_name: String,
        content: String,
        images: Vec<ProviderImage>,
    ) -> Self {
        Self {
            role: ChatRole::User,
            content,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id),
            tool_name: Some(tool_name),
            images,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StreamResult {
    pub text: String,
    pub tool_calls: Vec<NativeToolCall>,
}

#[derive(Debug, Clone, Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments_raw: String,
    arguments_value: Option<serde_json::Value>,
}

#[derive(Debug, Default)]
pub(crate) struct ToolCallAccumulator {
    by_index: BTreeMap<usize, PartialToolCall>,
    complete: Vec<NativeToolCall>,
    next_seq: usize,
}

impl ToolCallAccumulator {
    fn next_id(&mut self) -> String {
        self.next_seq += 1;
        format!("call_{}", self.next_seq)
    }

    fn push_complete(&mut self, id: Option<String>, name: String, arguments: serde_json::Value) {
        self.push_complete_with_sig(id, name, arguments, None);
    }

    fn push_complete_with_sig(
        &mut self,
        id: Option<String>,
        name: String,
        arguments: serde_json::Value,
        thought_signature: Option<String>,
    ) {
        if name.trim().is_empty() {
            return;
        }
        let final_id = id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.next_id());
        self.complete.push(NativeToolCall {
            id: final_id,
            name,
            arguments,
            thought_signature,
        });
    }

    fn upsert_fragment(
        &mut self,
        index: usize,
        id: Option<&str>,
        name: Option<&str>,
        args_chunk: Option<&str>,
    ) {
        let entry = self.by_index.entry(index).or_default();
        if let Some(id_val) = id.filter(|s| !s.trim().is_empty()) {
            entry.id = id_val.to_string();
        }
        if let Some(name_val) = name.filter(|s| !s.trim().is_empty()) {
            entry.name.push_str(name_val);
        }
        if let Some(chunk) = args_chunk {
            entry.arguments_raw.push_str(chunk);
        }
    }

    pub(crate) fn finish(mut self) -> Vec<NativeToolCall> {
        let mut out = self.complete;
        let entries: Vec<PartialToolCall> = self.by_index.into_values().collect();
        for partial in entries {
            if partial.name.trim().is_empty() {
                continue;
            }
            let id = if partial.id.trim().is_empty() {
                self.next_seq += 1;
                format!("call_{}", self.next_seq)
            } else {
                partial.id
            };
            let arguments = if let Some(val) = partial.arguments_value {
                val
            } else if partial.arguments_raw.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&partial.arguments_raw)
                    .unwrap_or_else(|_| serde_json::Value::String(partial.arguments_raw))
            };
            out.push(NativeToolCall {
                id,
                name: partial.name,
                arguments,
                thought_signature: None,
            });
        }
        out
    }

    fn has_any(&self) -> bool {
        !self.complete.is_empty() || !self.by_index.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamDelta {
    Text(String),
    Reasoning(String),
}

#[derive(Clone)]
pub struct ProviderRequestConfig {
    pub provider: String,
    pub api_format: Option<ProviderApiFormat>,
    pub model_id: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub requires_api_key: Option<bool>,
    pub temperature: f32,
    pub reasoning_effort: ReasoningEffort,
}

impl fmt::Debug for ProviderRequestConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRequestConfig")
            .field("provider", &self.provider)
            .field("api_format", &self.api_format)
            .field("model_id", &self.model_id)
            .field("base_url", &self.base_url)
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "<redacted>"),
            )
            .field("requires_api_key", &self.requires_api_key)
            .field("temperature", &self.temperature)
            .field("reasoning_effort", &self.reasoning_effort)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderErrorKind {
    NotReachable,
    NoModels,
    MissingKey,
    InvalidKey,
    RateLimited,
    Timeout,
    NetworkFailure,
    ModelUnavailable,
    ServerError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderHealth {
    pub provider: String,
    pub base_url: String,
    pub available: bool,
    pub auth_error: bool,
    pub status_message: String,
    pub models: Vec<String>,
    pub requires_api_key: bool,
    pub has_api_key: bool,
    pub key_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<ProviderErrorKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_hint: Option<String>,
}

fn classify_http_error(status: u16, label: &str, gemini_auth: bool) -> (ProviderErrorKind, bool, String, String) {
    if status == 401 || status == 403 || (gemini_auth && status == 400) {
        (
            ProviderErrorKind::InvalidKey,
            true,
            format!("{label} authentication failed (HTTP {status})"),
            "Check that your API key is valid, active, and has not been revoked.".to_string(),
        )
    } else if status == 429 {
        (
            ProviderErrorKind::RateLimited,
            false,
            format!("{label} rate limit reached (HTTP 429)"),
            "Wait a moment and retry, or switch to another model or provider.".to_string(),
        )
    } else if status == 404 {
        (
            ProviderErrorKind::ModelUnavailable,
            false,
            format!("{label} returned HTTP 404"),
            "Verify the provider endpoint URL or select a different model.".to_string(),
        )
    } else {
        (
            ProviderErrorKind::ServerError,
            false,
            format!("{label} returned HTTP {status}"),
            "The provider had a temporary error. Retry in a few seconds.".to_string(),
        )
    }
}

fn classify_reqwest_error(err: &reqwest::Error, provider: &str, label: &str) -> (ProviderErrorKind, String, String) {
    if err.is_timeout() {
        return (
            ProviderErrorKind::Timeout,
            format!("{label} connection timed out"),
            "Check your internet connection or verify the server endpoint is responsive.".to_string(),
        );
    }
    if provider == "ollama" {
        return (
            ProviderErrorKind::NotReachable,
            "Ollama server not reachable on localhost".to_string(),
            "Start Ollama if installed (or install from ollama.com). Unreachable does not mean uninstalled.".to_string(),
        );
    }
    if provider == "lmstudio" {
        return (
            ProviderErrorKind::NotReachable,
            "LM Studio server not reachable on port 1234".to_string(),
            "Open LM Studio, load a model, and start the Local Server. Unreachable does not mean uninstalled.".to_string(),
        );
    }
    (
        ProviderErrorKind::NetworkFailure,
        format!("Could not reach {label} endpoint"),
        "Check your internet connection, firewall, or proxy settings.".to_string(),
    )
}

pub fn builtin_provider_spec(provider: &str) -> Option<&'static BuiltinProviderSpec> {
    BUILTIN_PROVIDER_SPECS
        .iter()
        .find(|spec| spec.id == provider.trim())
}

pub fn is_builtin_provider(provider: &str) -> bool {
    builtin_provider_spec(provider).is_some()
}

pub fn display_name_for_provider(provider: &str) -> &str {
    builtin_provider_spec(provider)
        .map(|s| s.display_name)
        .unwrap_or(provider)
}

pub fn category_for_provider(provider: &str) -> ProviderCategory {
    builtin_provider_spec(provider)
        .map(|s| s.category)
        .unwrap_or(ProviderCategory::Custom)
}

pub fn api_format_for_provider(provider: &str) -> ProviderApiFormat {
    builtin_provider_spec(provider)
        .map(|s| s.api_format)
        .unwrap_or(ProviderApiFormat::Openai)
}

pub fn default_base_url_for_provider(provider: &str) -> &'static str {
    builtin_provider_spec(provider)
        .map(|s| s.default_base_url)
        .unwrap_or("http://localhost:11434")
}

pub fn official_host_for_provider(provider: &str) -> Option<&'static str> {
    builtin_provider_spec(provider).and_then(|s| s.official_host)
}

pub fn provider_requires_api_key(provider: &str) -> bool {
    builtin_provider_spec(provider)
        .map(|s| s.category == ProviderCategory::Cloud && s.api_format != ProviderApiFormat::Acp)
        .unwrap_or(false)
}

pub fn provider_env_vars(provider: &str) -> &'static [&'static str] {
    builtin_provider_spec(provider)
        .map(|s| s.env_vars)
        .unwrap_or(&[])
}

pub fn env_api_key_for_provider(provider: &str) -> Option<String> {
    let candidates = provider_env_vars(provider);
    for name in candidates {
        if let Ok(val) = std::env::var(name) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

pub fn curated_models_for_provider(provider: &str) -> Vec<String> {
    builtin_provider_spec(provider)
        .map(|s| s.curated_models.iter().map(|m| (*m).to_string()).collect())
        .unwrap_or_else(|| vec!["llama3.2".to_string(), "qwen2.5-coder".to_string()])
}

pub fn default_model_for_provider(provider: &str) -> String {
    curated_models_for_provider(provider)
        .into_iter()
        .next()
        .unwrap_or_else(|| "llama3.2".to_string())
}

fn select_catalog_models(provider: &str, raw_ids: Vec<String>, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let valid: Vec<String> = raw_ids
        .into_iter()
        .filter(|id| validate_model_id(provider, id).is_ok() && seen.insert(id.clone()))
        .collect();

    if provider == "openrouter" {
        let mut router_free = Vec::new();
        let mut tagged_free = Vec::new();
        let mut paid = Vec::new();

        for id in valid {
            if id == "openrouter/free" {
                router_free.push(id);
            } else if id.ends_with(":free") && !id.starts_with("scaledown/toolcall") {
                tagged_free.push(id);
            } else {
                paid.push(id);
            }
        }

        return router_free
            .into_iter()
            .chain(tagged_free)
            .chain(paid)
            .take(limit)
            .collect();
    }

    if provider == "openai" {
        let chat_only: Vec<String> = valid
            .iter()
            .filter(|id| {
                let lower = id.to_ascii_lowercase();
                !lower.contains("embedding")
                    && !lower.contains("whisper")
                    && !lower.contains("tts")
                    && !lower.contains("dall-e")
                    && !lower.contains("moderation")
                    && !lower.contains("babbage")
                    && !lower.contains("davinci")
                    && !lower.contains("transcribe")
                    && !lower.contains("realtime")
                    && !lower.contains("sora")
                    && !lower.contains("audio")
                    && !lower.contains("image")
            })
            .cloned()
            .collect();
        let pool = if chat_only.is_empty() { valid } else { chat_only };
        let mut preferred = Vec::new();
        let mut other = Vec::new();
        for id in pool {
            if id.starts_with("gpt-4")
                || id.starts_with("gpt-5")
                || id.starts_with("o1")
                || id.starts_with("o3")
                || id.starts_with("o4")
            {
                preferred.push(id);
            } else {
                other.push(id);
            }
        }
        return preferred.into_iter().chain(other).take(limit).collect();
    }

    valid.into_iter().take(limit).collect()
}

/// Filters out non-chat Gemini endpoints (image/TTS/transcribe/etc.) and puts newest generations first
/// so models like `gemini-4-hydrogen` are never truncated out of the picker.
fn select_gemini_models(raw: Vec<String>, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut g4 = Vec::new();
    let mut g3 = Vec::new();
    let mut g25 = Vec::new();
    let mut other = Vec::new();

    for id in raw {
        let trimmed = id.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with("gemini")
            || ["-image", "-tts", "-transcribe", "computer-use", "nano-banana", "embedding", "aqa", "vision"]
                .iter()
                .any(|skip| lower.contains(skip))
            || validate_model_id("google_ai_studio", trimmed).is_err()
            || !seen.insert(trimmed.to_string())
        {
            continue;
        }
        let owned = trimmed.to_string();
        if lower.starts_with("gemini-4-") {
            g4.push(owned);
        } else if lower.starts_with("gemini-3") {
            g3.push(owned);
        } else if lower.starts_with("gemini-2.5-") {
            g25.push(owned);
        } else {
            other.push(owned);
        }
    }

    g4.into_iter()
        .chain(g3)
        .chain(g25)
        .chain(other)
        .take(limit)
        .collect()
}

fn merge_models(
    discovered: Vec<String>,
    fallback: &[String],
    provider: &str,
    limit: usize,
) -> Vec<String> {
    let mut merged = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in discovered
        .into_iter()
        .chain(fallback.iter().cloned())
    {
        let trimmed = id.trim().to_string();
        if !trimmed.is_empty()
            && validate_model_id(provider, &trimmed).is_ok()
            && seen.insert(trimmed.clone())
        {
            merged.push(trimmed);
            if merged.len() >= limit {
                break;
            }
        }
    }
    merged
}

fn shared_http_client(base_url: &str) -> Result<&'static Client, CoreError> {
    let loopback = Url::parse(base_url).ok().is_some_and(|url| {
        matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
    });
    let cache = if loopback {
        &LOOPBACK_HTTP_CLIENT
    } else {
        &SHARED_HTTP_CLIENT
    };
    if let Some(existing) = cache.get() {
        return Ok(existing);
    }
    let builder = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(25))
        .tcp_keepalive(Some(Duration::from_secs(20)))
        .tcp_nodelay(true)
        .redirect(Policy::none());
    let builder = if loopback {
        builder.no_proxy()
    } else {
        builder
    };
    let client = builder
        .build()
        .map_err(|e| CoreError::Provider {
            provider: "http".to_string(),
            message: format!("Failed to initialize HTTP client: {e}"),
        })?;
    Ok(cache.get_or_init(|| client))
}

/// Resolves and validates `base_url` AND enforces host-pinning for hosted BYOK providers
/// so an untrusted `config.json` override can never exfiltrate stored API keys.
pub fn resolve_and_validate_provider_url(
    provider: &str,
    custom: Option<&str>,
) -> Result<String, CoreError> {
    if api_format_for_provider(provider) == ProviderApiFormat::Acp {
        return crate::acp::validate_acp_endpoint(provider, custom);
    }
    let trimmed_custom = custom.map(str::trim).filter(|s| !s.is_empty());
    let raw = match trimmed_custom {
        Some(url) => url,
        None => {
            if let Some(spec) = builtin_provider_spec(provider) {
                spec.default_base_url
            } else {
                return Err(CoreError::Validation(format!(
                    "Custom provider '{provider}' requires an endpoint Base URL"
                )));
            }
        }
    };
    validate_base_url(raw)?;

    let parsed = Url::parse(raw).map_err(|_| {
        CoreError::Validation("Model base_url must be a valid http(s) URL".to_string())
    })?;

    if let Some(expected_host) = official_host_for_provider(provider) {
        let actual_host = parsed.host_str().unwrap_or("");
        if !actual_host.eq_ignore_ascii_case(expected_host) {
            return Err(CoreError::Validation(format!(
                "Security guard: '{provider}' API keys may only be sent to '{expected_host}' (blocked '{actual_host}')"
            )));
        }
    }

    Ok(raw.trim_end_matches('/').to_string())
}

/// Checks provider reachability and discovers available models when online.
pub async fn check_provider_health(
    provider: &str,
    custom_base_url: Option<&str>,
    api_key: Option<&str>,
    key_source: &str,
) -> Result<ProviderHealth, CoreError> {
    check_provider_health_with_options(
        provider,
        None,
        custom_base_url,
        api_key,
        None,
        &[],
        None,
        key_source,
    )
    .await
}

/// Checks reachability and model catalog for built-in or custom providers.
#[allow(clippy::too_many_arguments)]
pub async fn check_provider_health_with_options(
    provider: &str,
    api_format_override: Option<ProviderApiFormat>,
    custom_base_url: Option<&str>,
    api_key: Option<&str>,
    requires_key_override: Option<bool>,
    configured_models: &[String],
    display_name_override: Option<&str>,
    key_source: &str,
) -> Result<ProviderHealth, CoreError> {
    let base_url = resolve_and_validate_provider_url(provider, custom_base_url)?;
    let api_format = api_format_override.unwrap_or_else(|| api_format_for_provider(provider));
    if api_format == ProviderApiFormat::Acp {
        return crate::acp::check_acp_health(provider, None, configured_models).await;
    }
    let is_builtin = is_builtin_provider(provider);
    let requires_key = requires_key_override.unwrap_or_else(|| provider_requires_api_key(provider));
    let has_key = api_key.map(|k| !k.trim().is_empty()).unwrap_or(false);
    let label = display_name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| display_name_for_provider(provider));

    let fallback_models: Vec<String> = if !configured_models.is_empty() {
        configured_models.to_vec()
    } else if is_builtin {
        curated_models_for_provider(provider)
    } else {
        Vec::new()
    };

    if requires_key && !has_key {
        return Ok(ProviderHealth {
            provider: provider.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: "API key required (add in Providers & Keys or env var)".to_string(),
            models: fallback_models,
            requires_api_key: true,
            has_api_key: false,
            key_source: key_source.to_string(),
            error_kind: Some(ProviderErrorKind::MissingKey),
            recovery_hint: Some("Enter an API key from your provider dashboard. Stored securely in your OS keyring.".to_string()),
        });
    }

    let client = shared_http_client(&base_url)?;

    match api_format {
        ProviderApiFormat::Ollama => {
            let url = format!("{base_url}/api/tags");
            match client
                .get(&url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    let body = read_bounded_json(resp, MAX_HEALTH_BODY_BYTES).await;
                    let models = body
                        .get("models")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                                .map(str::to_string)
                                .take(100)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let (status_message, error_kind, recovery_hint) = if models.is_empty() {
                        (
                            "Ollama is running, but no models are pulled yet.".to_string(),
                            Some(ProviderErrorKind::NoModels),
                            Some("Run `ollama pull qwen2.5:7b` or `ollama pull llama3.2`, then refresh.".to_string()),
                        )
                    } else {
                        (
                            format!("Ollama online ({} local models)", models.len()),
                            None,
                            None,
                        )
                    };
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: true,
                        auth_error: false,
                        status_message,
                        models,
                        requires_api_key: false,
                        has_api_key: false,
                        key_source: "none".to_string(),
                        error_kind,
                        recovery_hint,
                    })
                }
                Ok(resp) => {
                    let (kind, is_auth, msg, hint) =
                        classify_http_error(resp.status().as_u16(), "Ollama", false);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: msg,
                        models: Vec::new(),
                        requires_api_key: false,
                        has_api_key: false,
                        key_source: "none".to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
                Err(err) => {
                    let (kind, msg, hint) = classify_reqwest_error(&err, "ollama", "Ollama");
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: false,
                        status_message: msg,
                        models: Vec::new(),
                        requires_api_key: false,
                        has_api_key: false,
                        key_source: "none".to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
            }
        }
        ProviderApiFormat::Gemini => {
            let url = format!("{base_url}/models");
            let mut req = client.get(&url).timeout(Duration::from_secs(8));
            if let Some(key) = api_key {
                req = req.header("x-goog-api-key", key.trim());
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = read_bounded_json(resp, MAX_HEALTH_BODY_BYTES).await;
                    let raw_models: Vec<String> = body
                        .get("models")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter(|m| {
                                    m.get("supportedGenerationMethods")
                                        .and_then(|methods| methods.as_array())
                                        .map(|list| {
                                            list.iter()
                                                .any(|v| v.as_str() == Some("generateContent"))
                                        })
                                        .unwrap_or(false)
                                })
                                .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                                .map(|name| name.strip_prefix("models/").unwrap_or(name).to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut models = select_gemini_models(raw_models, 40);
                    if models.is_empty() {
                        models = fallback_models;
                    }
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: true,
                        auth_error: false,
                        status_message: format!("{label} connected ({} models)", models.len()),
                        models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: None,
                        recovery_hint: None,
                    })
                }
                Ok(resp) => {
                    let (kind, is_auth, msg, hint) =
                        classify_http_error(resp.status().as_u16(), label, true);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: msg,
                        models: fallback_models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
                Err(err) => {
                    let (kind, msg, hint) = classify_reqwest_error(&err, provider, label);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: false,
                        status_message: msg,
                        models: fallback_models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
            }
        }
        ProviderApiFormat::Anthropic => {
            let url = format!("{base_url}/models");
            let mut req = client
                .get(&url)
                .timeout(Duration::from_secs(8))
                .header("anthropic-version", ANTHROPIC_VERSION);
            if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
                req = req.header("x-api-key", key);
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = read_bounded_json(resp, MAX_HEALTH_BODY_BYTES).await;
                    let raw_models: Vec<String> = body
                        .get("data")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|m| m.get("id").and_then(|n| n.as_str()))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let discovered = select_catalog_models(provider, raw_models, 40);
                    let models = if is_builtin {
                        if discovered.is_empty() {
                            fallback_models
                        } else {
                            discovered
                        }
                    } else {
                        merge_models(discovered, &fallback_models, provider, 48)
                    };
                    let status_message = if models.is_empty() {
                        format!("{label} online (no models returned)")
                    } else {
                        format!("{label} connected ({} models)", models.len())
                    };
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: true,
                        auth_error: false,
                        status_message,
                        models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: None,
                        recovery_hint: None,
                    })
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    // Some Anthropic-compatible third-party gateways omit `/v1/models` and return 404/405.
                    if !is_builtin && (status == 404 || status == 405) {
                        return Ok(ProviderHealth {
                            provider: provider.to_string(),
                            base_url,
                            available: true,
                            auth_error: false,
                            status_message: format!(
                                "{label} reachable (using configured models; /models returned HTTP {status})"
                            ),
                            models: fallback_models,
                            requires_api_key: requires_key,
                            has_api_key: has_key,
                            key_source: key_source.to_string(),
                            error_kind: None,
                            recovery_hint: None,
                        });
                    }
                    let (kind, is_auth, msg, hint) = classify_http_error(status, label, false);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: msg,
                        models: fallback_models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
                Err(err) => {
                    let (kind, msg, hint) = classify_reqwest_error(&err, provider, label);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: false,
                        status_message: msg,
                        models: fallback_models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
            }
        }
        ProviderApiFormat::Openai => {
            let url = format!("{base_url}/models");
            let mut req = client.get(&url).timeout(Duration::from_secs(8));
            if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
                req = req.bearer_auth(key);
            }
            if provider == "openrouter" {
                req = req
                    .header("HTTP-Referer", "https://wiskbot.com")
                    .header("X-Title", "WiskBot");
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = read_bounded_json(resp, MAX_HEALTH_BODY_BYTES).await;
                    let raw_models: Vec<String> = body
                        .get("data")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|m| m.get("id").and_then(|n| n.as_str()))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let discovered = select_catalog_models(provider, raw_models, 40);
                    let models = if provider == "lmstudio" {
                        discovered
                    } else if is_builtin {
                        if discovered.is_empty() {
                            fallback_models
                        } else {
                            discovered
                        }
                    } else {
                        merge_models(discovered, &fallback_models, provider, 48)
                    };
                    let (status_message, error_kind, recovery_hint) = if models.is_empty() {
                        if provider == "lmstudio" {
                            (
                                "LM Studio is running, but no model is loaded yet.".to_string(),
                                Some(ProviderErrorKind::NoModels),
                                Some("Load a model in LM Studio so it appears on the local server, then refresh.".to_string()),
                            )
                        } else {
                            (
                                format!("{label} online (no models returned)"),
                                Some(ProviderErrorKind::NoModels),
                                Some("Check that your account or endpoint exposes at least one chat model.".to_string()),
                            )
                        }
                    } else {
                        (
                            format!("{label} online ({} models)", models.len()),
                            None,
                            None,
                        )
                    };
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: true,
                        auth_error: false,
                        status_message,
                        models,
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind,
                        recovery_hint,
                    })
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if !is_builtin && (status == 404 || status == 405) {
                        return Ok(ProviderHealth {
                            provider: provider.to_string(),
                            base_url,
                            available: true,
                            auth_error: false,
                            status_message: format!(
                                "{label} reachable (using configured models; /models returned HTTP {status})"
                            ),
                            models: fallback_models,
                            requires_api_key: requires_key,
                            has_api_key: has_key,
                            key_source: key_source.to_string(),
                            error_kind: None,
                            recovery_hint: None,
                        });
                    }
                    let (kind, is_auth, msg, hint) = classify_http_error(status, label, false);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: msg,
                        models: if provider == "lmstudio" {
                            Vec::new()
                        } else {
                            fallback_models
                        },
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
                Err(err) => {
                    let (kind, msg, hint) = classify_reqwest_error(&err, provider, label);
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: false,
                        status_message: msg,
                        models: if provider == "lmstudio" {
                            Vec::new()
                        } else {
                            fallback_models
                        },
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                        error_kind: Some(kind),
                        recovery_hint: Some(hint),
                    })
                }
            }
        }
        ProviderApiFormat::Acp => unreachable!("handled above"),
    }
}

pub const MAX_ONBOARDING_MODEL_PROBES: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CloudModelVerificationResult {
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_model: Option<String>,
    pub attempted_models: Vec<String>,
    pub unavailable_models: Vec<String>,
    pub status_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<ProviderErrorKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_hint: Option<String>,
}

/// Returns true when a chat error indicates the specific model ID is missing or unsupported
/// for text generation (as opposed to an auth, rate-limit, timeout, or network failure).
pub fn is_model_unavailable_chat_error(err: &CoreError) -> bool {
    let CoreError::Provider { message, .. } = err else {
        return false;
    };
    let lower = message.to_ascii_lowercase();
    lower.contains("http 404")
        || lower.contains("404 not found")
        || lower.contains("model not found")
        || lower.contains("does not exist")
        || lower.contains("is not found for api version")
        || lower.contains("not supported for generatecontent")
        || lower.contains("model unavailable")
        || (lower.contains("404") && lower.contains("model"))
}

fn classify_probe_error(err: &CoreError) -> (ProviderErrorKind, String) {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("401") || lower.contains("403") || lower.contains("api key") || lower.contains("unauthorized") {
        (
            ProviderErrorKind::InvalidKey,
            "Check that your API key is valid, active, and allowed to run chat completions.".to_string(),
        )
    } else if lower.contains("429") || lower.contains("rate limit") || lower.contains("quota") {
        (
            ProviderErrorKind::RateLimited,
            "Wait a moment and retry, or choose another model or provider with available quota.".to_string(),
        )
    } else if lower.contains("timed out") || lower.contains("timeout") {
        (
            ProviderErrorKind::Timeout,
            "Check your connection and retry, or choose another model.".to_string(),
        )
    } else if is_model_unavailable_chat_error(err) {
        (
            ProviderErrorKind::ModelUnavailable,
            "Choose another model from the list or switch providers.".to_string(),
        )
    } else {
        (
            ProviderErrorKind::NetworkFailure,
            "Check your internet connection and provider status, then retry.".to_string(),
        )
    }
}

/// Probes up to `MAX_ONBOARDING_MODEL_PROBES` candidate models in order using the real `stream_chat`
/// adapter and a minimal prompt. Advances only on model-unavailable (404) errors; stops immediately
/// on auth, quota/rate-limit, timeout, or network errors so retries stay strictly bounded.
pub async fn verify_chat_model_candidates(
    provider: &str,
    api_format: Option<ProviderApiFormat>,
    base_url: Option<&str>,
    api_key: Option<&str>,
    requires_api_key: Option<bool>,
    candidates: &[String],
) -> Result<CloudModelVerificationResult, CoreError> {
    if api_format.unwrap_or_else(|| api_format_for_provider(provider)) == ProviderApiFormat::Acp {
        let health = crate::acp::check_acp_health(provider, None, candidates).await?;
        let model = health
            .models
            .first()
            .cloned()
            .unwrap_or_else(|| "default".to_string());
        return Ok(CloudModelVerificationResult {
            verified: health.available,
            verified_model: health.available.then_some(model.clone()),
            attempted_models: vec![model],
            unavailable_models: Vec::new(),
            status_message: health.status_message,
            error_kind: health.error_kind,
            recovery_hint: health.recovery_hint,
        });
    }
    let mut unique: Vec<String> = Vec::new();
    for raw in candidates {
        let model = raw.trim();
        if model.is_empty() || unique.iter().any(|existing| existing == model) {
            continue;
        }
        unique.push(model.to_string());
        if unique.len() >= MAX_ONBOARDING_MODEL_PROBES {
            break;
        }
    }
    if unique.is_empty() {
        return Ok(CloudModelVerificationResult {
            verified: false,
            verified_model: None,
            attempted_models: Vec::new(),
            unavailable_models: Vec::new(),
            status_message: "No candidate models were returned by the provider.".to_string(),
            error_kind: Some(ProviderErrorKind::NoModels),
            recovery_hint: Some("Check your provider account or choose a different provider.".to_string()),
        });
    }

    let probe_messages = [ProviderMessage::text(ChatRole::User, "Reply with OK.".to_string())];
    let mut attempted_models = Vec::new();
    let mut unavailable_models = Vec::new();
    let mut last_unavailable_msg: Option<String> = None;

    for model in unique {
        let req_cfg = ProviderRequestConfig {
            provider: provider.to_string(),
            api_format,
            requires_api_key,
            model_id: model.clone(),
            base_url: base_url.map(str::to_string),
            api_key: api_key.map(str::to_string),
            temperature: 0.0,
            reasoning_effort: ReasoningEffort::Off,
        };
        attempted_models.push(model.clone());
        let cancel = CancellationToken::new();
        let probe_res = tokio::time::timeout(
            Duration::from_secs(15),
            stream_chat(&req_cfg, &probe_messages, cancel, |_| {}),
        )
        .await;

        match probe_res {
            Ok(Ok(reply)) if !reply.trim().is_empty() => {
                let status_message = if unavailable_models.is_empty() {
                    format!("Verified '{model}' with a minimal chat check.")
                } else {
                    format!(
                        "Verified '{model}' (skipped unavailable: {}).",
                        unavailable_models.join(", ")
                    )
                };
                return Ok(CloudModelVerificationResult {
                    verified: true,
                    verified_model: Some(model),
                    attempted_models,
                    unavailable_models,
                    status_message,
                    error_kind: None,
                    recovery_hint: None,
                });
            }
            Ok(Ok(_)) => {
                unavailable_models.push(model.clone());
                last_unavailable_msg = Some(format!("'{model}' returned an empty response."));
            }
            Ok(Err(err)) if is_model_unavailable_chat_error(&err) => {
                unavailable_models.push(model.clone());
                last_unavailable_msg = Some(format!("'{model}' is unavailable for chat ({err})."));
            }
            Ok(Err(err)) => {
                let (kind, hint) = classify_probe_error(&err);
                return Ok(CloudModelVerificationResult {
                    verified: false,
                    verified_model: None,
                    attempted_models,
                    unavailable_models,
                    status_message: err.to_string(),
                    error_kind: Some(kind),
                    recovery_hint: Some(hint),
                });
            }
            Err(_) => {
                return Ok(CloudModelVerificationResult {
                    verified: false,
                    verified_model: None,
                    attempted_models,
                    unavailable_models,
                    status_message: format!("Verification request for '{model}' timed out."),
                    error_kind: Some(ProviderErrorKind::Timeout),
                    recovery_hint: Some(
                        "Check your internet connection and retry, or select another model.".to_string(),
                    ),
                });
            }
        }
    }

    Ok(CloudModelVerificationResult {
        verified: false,
        verified_model: None,
        attempted_models,
        unavailable_models: unavailable_models.clone(),
        status_message: last_unavailable_msg.unwrap_or_else(|| {
            "None of the tested models answered a minimal chat request.".to_string()
        }),
        error_kind: Some(ProviderErrorKind::ModelUnavailable),
        recovery_hint: Some(
            "Select another model from the dropdown and click Verify model, or switch providers."
                .to_string(),
        ),
    })
}

/// Streams a chat completion from the configured provider, invoking `on_chunk` for each text delta.
/// Returns the accumulated assistant text.
pub async fn stream_chat<F>(
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    mut on_chunk: F,
) -> Result<String, CoreError>
where
    F: FnMut(&str),
{
    stream_chat_with_events(cfg, messages, cancel, |delta| {
        if let StreamDelta::Text(text) = delta {
            on_chunk(&text);
        }
    })
    .await
}

/// Streams both text and provider-native reasoning deltas. Only `StreamDelta::Text`
/// is accumulated into the returned final reply (so `history.jsonl`, tools, and reactions
/// stay clean of internal thought traces).
pub async fn stream_chat_with_events<F>(
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    on_delta: F,
) -> Result<String, CoreError>
where
    F: FnMut(StreamDelta),
{
    stream_chat_turn(cfg, messages, &[], cancel, on_delta)
        .await
        .map(|res| res.text)
}

/// Streams a chat completion turn with optional provider-native tool definitions (`tools`).
/// Returns both accumulated assistant text and any provider-native `tool_calls`.
pub async fn stream_chat_turn<F>(
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    tools: &[ToolSpec],
    cancel: CancellationToken,
    mut on_delta: F,
) -> Result<StreamResult, CoreError>
where
    F: FnMut(StreamDelta),
{
    validate_model_id(&cfg.provider, &cfg.model_id)?;
    let base_url = resolve_and_validate_provider_url(&cfg.provider, cfg.base_url.as_deref())?;
    let api_key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let requires_key = cfg
        .requires_api_key
        .unwrap_or_else(|| provider_requires_api_key(&cfg.provider));
    if requires_key && api_key.is_none() {
        return Err(CoreError::Provider {
            provider: cfg.provider.clone(),
            message: format!(
                "Missing API key for '{}'. Add one in Providers & Keys or set its environment variable.",
                cfg.provider
            ),
        });
    }

    let format = cfg
        .api_format
        .unwrap_or_else(|| api_format_for_provider(&cfg.provider));
    if format == ProviderApiFormat::Acp {
        return Err(CoreError::Provider {
            provider: cfg.provider.clone(),
            message: "ACP CLI providers must run through the approval-gated ACP adapter.".to_string(),
        });
    }
    let client = shared_http_client(&base_url)?;

    match format {
        ProviderApiFormat::Ollama => {
            stream_ollama(client, &base_url, cfg, messages, tools, cancel, &mut on_delta).await
        }
        ProviderApiFormat::Gemini => {
            stream_gemini(
                client,
                &base_url,
                api_key.unwrap_or_default(),
                cfg,
                messages,
                tools,
                cancel,
                &mut on_delta,
            )
            .await
        }
        ProviderApiFormat::Anthropic => {
            stream_anthropic(
                client,
                &base_url,
                api_key,
                cfg,
                messages,
                tools,
                cancel,
                &mut on_delta,
            )
            .await
        }
        ProviderApiFormat::Openai => {
            stream_openai_compat(
                client,
                &base_url,
                api_key,
                cfg,
                messages,
                tools,
                cancel,
                &mut on_delta,
            )
            .await
        }
        ProviderApiFormat::Acp => unreachable!("handled above"),
    }
}

fn is_gemini_media_model(lower: &str) -> bool {
    ["-image", "-tts", "-transcribe", "computer-use", "nano-banana", "embedding", "aqa", "vision"]
        .iter()
        .any(|skip| lower.contains(skip))
}

fn gemini_thinking_config(model_id: &str, effort: ReasoningEffort) -> Option<serde_json::Value> {
    let lower = model_id
        .trim()
        .strip_prefix("models/")
        .unwrap_or(model_id.trim())
        .to_ascii_lowercase();
    if is_gemini_media_model(&lower) {
        return None;
    }
    if lower.starts_with("gemini-4-") || lower.starts_with("gemini-3") {
        let cfg = match effort {
            ReasoningEffort::Off => json!({ "thinkingLevel": "MINIMAL" }),
            ReasoningEffort::Low => json!({ "thinkingLevel": "LOW", "includeThoughts": true }),
            ReasoningEffort::Medium => json!({ "thinkingLevel": "MEDIUM", "includeThoughts": true }),
            ReasoningEffort::High => json!({ "thinkingLevel": "HIGH", "includeThoughts": true }),
        };
        return Some(cfg);
    }
    if lower.starts_with("gemini-2.5-") {
        let is_pro = lower.contains("pro");
        let cfg = match effort {
            ReasoningEffort::Off => json!({ "thinkingBudget": if is_pro { 128 } else { 0 } }),
            ReasoningEffort::Low => json!({ "thinkingBudget": 1024, "includeThoughts": true }),
            ReasoningEffort::Medium => json!({ "thinkingBudget": 4096, "includeThoughts": true }),
            ReasoningEffort::High => json!({ "thinkingBudget": 16384, "includeThoughts": true }),
        };
        return Some(cfg);
    }
    None
}

fn model_basename_lower(model_id: &str) -> String {
    let trimmed = model_id.trim();
    trimmed
        .rsplit('/')
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

fn is_openai_reasoning_model(model_id: &str) -> bool {
    let base = model_basename_lower(model_id);
    base.starts_with("o1")
        || base.starts_with("o3")
        || base.starts_with("o4")
        || base.starts_with("gpt-5")
}

fn is_likely_reasoning_model(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    let base = model_basename_lower(model_id);
    is_openai_reasoning_model(model_id)
        || [
            "r1",
            "reasoner",
            "thinking",
            "qwq",
            "qwen3",
            "gemini-2.5",
            "gemini-3",
            "gemini-4",
            "claude-3.7",
            "claude-3-7",
            "claude-sonnet-4",
            "claude-opus-4",
            "grok-3-mini",
            "gpt-oss",
        ]
        .iter()
        .any(|pat| base.contains(pat) || lower.contains(pat))
}

fn is_ollama_thinking_model(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    ["deepseek-r1", "qwen3", "qwq", "gpt-oss", "magistral", "cogito", "phi4-reasoning"]
        .iter()
        .any(|pat| lower.contains(pat))
}

fn is_anthropic_thinking_model(model_id: &str) -> bool {
    let lower = model_id.trim().to_ascii_lowercase();
    ["claude-3-7", "claude-3.7", "claude-sonnet-4", "claude-opus-4", "claude-haiku-4-5", "claude-4"]
        .iter()
        .any(|pat| lower.contains(pat))
}

fn build_openai_compat_body(
    cfg: &ProviderRequestConfig,
    payload_messages: Vec<serde_json::Value>,
) -> serde_json::Value {
    let mut body = json!({
        "model": cfg.model_id,
        "messages": payload_messages,
        "stream": true,
    });

    let provider = cfg.provider.as_str();
    let base = model_basename_lower(&cfg.model_id);

    if provider == "openai" && is_openai_reasoning_model(&cfg.model_id) {
        let effort = match cfg.reasoning_effort {
            ReasoningEffort::Off if base.starts_with("gpt-5") => "minimal",
            ReasoningEffort::Off | ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        body["reasoning_effort"] = json!(effort);
        return body;
    }

    body["temperature"] = json!(cfg.temperature);

    if provider == "openrouter" && is_likely_reasoning_model(&cfg.model_id) {
        body["reasoning"] = match cfg.reasoning_effort {
            ReasoningEffort::Off => json!({ "enabled": false }),
            ReasoningEffort::Low => json!({ "effort": "low" }),
            ReasoningEffort::Medium => json!({ "effort": "medium" }),
            ReasoningEffort::High => json!({ "effort": "high" }),
        };
    } else if provider == "groq"
        && (base.contains("qwen3") || base.contains("deepseek-r1") || base.contains("gpt-oss"))
    {
        let effort = match cfg.reasoning_effort {
            ReasoningEffort::Off if base.contains("qwen3") => "none",
            ReasoningEffort::Off | ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
        };
        body["reasoning_effort"] = json!(effort);
    } else if provider == "xai" && base.contains("grok-3-mini") {
        let effort = match cfg.reasoning_effort {
            ReasoningEffort::Off | ReasoningEffort::Low => "low",
            ReasoningEffort::Medium | ReasoningEffort::High => "high",
        };
        body["reasoning_effort"] = json!(effort);
    }

    body
}

fn openai_tools_json(tools: &[ToolSpec]) -> Vec<serde_json::Value> {
    tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                }
            })
        })
        .collect()
}

fn sanitize_gemini_schema(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if matches!(
                    k.as_str(),
                    "additionalProperties"
                        | "$schema"
                        | "default"
                        | "title"
                        | "minimum"
                        | "maximum"
                        | "exclusiveMinimum"
                        | "exclusiveMaximum"
                        | "minLength"
                        | "maxLength"
                        | "pattern"
                        | "uniqueItems"
                        | "minItems"
                        | "maxItems"
                        | "const"
                        | "examples"
                        | "$defs"
                        | "definitions"
                ) {
                    continue;
                }
                if k == "properties" {
                    if let serde_json::Value::Object(props) = v {
                        let clean_props: serde_json::Map<String, serde_json::Value> = props
                            .iter()
                            .map(|(pk, pv)| (pk.clone(), sanitize_gemini_schema(pv)))
                            .collect();
                        out.insert(k.clone(), serde_json::Value::Object(clean_props));
                        continue;
                    }
                }
                out.insert(k.clone(), sanitize_gemini_schema(v));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(sanitize_gemini_schema).collect())
        }
        other => other.clone(),
    }
}

fn gemini_tools_json(tools: &[ToolSpec]) -> Vec<serde_json::Value> {
    tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "parameters": sanitize_gemini_schema(&t.parameters),
            })
        })
        .collect()
}

fn anthropic_tools_json(tools: &[ToolSpec]) -> Vec<serde_json::Value> {
    tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "input_schema": t.parameters,
            })
        })
        .collect()
}

fn is_tools_unsupported_400(err: &CoreError) -> bool {
    if let CoreError::Provider { message, .. } = err {
        let lower = message.to_ascii_lowercase();
        lower.contains("http 400")
            && (lower.contains("tool") || lower.contains("function"))
    } else {
        false
    }
}

fn serialize_openai_messages(m: &ProviderMessage) -> Vec<serde_json::Value> {
    if let Some(call_id) = m.tool_call_id.as_deref() {
        let mut out = vec![json!({
            "role": "tool",
            "tool_call_id": call_id,
            "content": m.content,
        })];
        if !m.images.is_empty() {
            let mut parts = vec![json!({
                "type": "text",
                "text": "Latest desktop screenshot attached for visual inspection."
            })];
            for img in &m.images {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{};base64,{}", img.mime_type, img.data_base64)
                    }
                }));
            }
            out.push(json!({ "role": "user", "content": parts }));
        }
        return out;
    }
    if m.role == ChatRole::Assistant && !m.tool_calls.is_empty() {
        let calls: Vec<serde_json::Value> = m
            .tool_calls
            .iter()
            .map(|c| {
                let args_str = match &c.arguments {
                    serde_json::Value::String(s) => s.clone(),
                    other => serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string()),
                };
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": {
                        "name": c.name,
                        "arguments": args_str,
                    }
                })
            })
            .collect();
        return vec![json!({
            "role": "assistant",
            "content": if m.content.is_empty() { serde_json::Value::Null } else { json!(m.content) },
            "tool_calls": calls,
        })];
    }
    vec![json!({ "role": role_str(m.role), "content": m.content })]
}

fn serialize_ollama_messages(m: &ProviderMessage) -> Vec<serde_json::Value> {
    if m.tool_call_id.is_some() {
        let mut out = vec![json!({
            "role": "tool",
            "content": m.content,
        })];
        if !m.images.is_empty() {
            let imgs: Vec<&str> = m.images.iter().map(|i| i.data_base64.as_str()).collect();
            out.push(json!({
                "role": "user",
                "content": "Latest desktop screenshot attached for visual inspection.",
                "images": imgs,
            }));
        }
        return out;
    }
    if m.role == ChatRole::Assistant && !m.tool_calls.is_empty() {
        let calls: Vec<serde_json::Value> = m
            .tool_calls
            .iter()
            .map(|c| {
                json!({
                    "function": {
                        "name": c.name,
                        "arguments": c.arguments,
                    }
                })
            })
            .collect();
        return vec![json!({
            "role": "assistant",
            "content": m.content,
            "tool_calls": calls,
        })];
    }
    vec![json!({ "role": role_str(m.role), "content": m.content })]
}

async fn stream_ollama<F>(
    client: &Client,
    base_url: &str,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    tools: &[ToolSpec],
    cancel: CancellationToken,
    on_delta: &mut F,
) -> Result<StreamResult, CoreError>
where
    F: FnMut(StreamDelta),
{
    let url = format!("{base_url}/api/chat");
    let payload_messages: Vec<serde_json::Value> =
        messages.iter().flat_map(serialize_ollama_messages).collect();

    let mut body = json!({
        "model": cfg.model_id,
        "messages": payload_messages,
        "stream": true,
        "options": { "temperature": cfg.temperature }
    });
    if is_ollama_thinking_model(&cfg.model_id) {
        body["think"] = json!(cfg.reasoning_effort != ReasoningEffort::Off);
    }
    if !tools.is_empty() {
        body["tools"] = json!(openai_tools_json(tools));
    }

    let timeouts = stream_timeouts_for_effort(cfg.reasoning_effort, !tools.is_empty());
    let response = match send_cancellable(
        client.post(&url).json(&body),
        &cfg.provider,
        &cancel,
        timeouts.header_secs,
    )
    .await
    {
        Ok(resp) => resp,
        Err(err) if !tools.is_empty() && is_tools_unsupported_400(&err) => {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("tools");
            }
            send_cancellable(
                client.post(&url).json(&body),
                &cfg.provider,
                &cancel,
                timeouts.header_secs,
            )
            .await?
        }
        Err(err) => return Err(err),
    };
    stream_lines_from_response_with_tools(
        response,
        &cfg.provider,
        timeouts,
        cancel,
        parse_ollama_ndjson_line_with_tools,
        on_delta,
    )
    .await
}

async fn stream_openai_compat<F>(
    client: &Client,
    base_url: &str,
    api_key: Option<&str>,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    tools: &[ToolSpec],
    cancel: CancellationToken,
    on_delta: &mut F,
) -> Result<StreamResult, CoreError>
where
    F: FnMut(StreamDelta),
{
    let url = format!("{base_url}/chat/completions");
    let payload_messages: Vec<serde_json::Value> =
        messages.iter().flat_map(serialize_openai_messages).collect();

    let mut body = build_openai_compat_body(cfg, payload_messages);
    if !tools.is_empty() {
        body["tools"] = json!(openai_tools_json(tools));
        body["tool_choice"] = json!("auto");
    }

    let make_req = |payload: &serde_json::Value| {
        let mut req = client.post(&url).json(payload);
        if let Some(key) = api_key {
            req = req.bearer_auth(key);
        }
        if cfg.provider == "openrouter" {
            req = req
                .header("HTTP-Referer", "https://wiskbot.com")
                .header("X-Title", "WiskBot");
        }
        req
    };

    let timeouts = stream_timeouts_for_effort(cfg.reasoning_effort, !tools.is_empty());
    let response =
        match send_cancellable(make_req(&body), &cfg.provider, &cancel, timeouts.header_secs).await
        {
            Ok(resp) => resp,
            Err(err) if !tools.is_empty() && is_tools_unsupported_400(&err) => {
                if let Some(obj) = body.as_object_mut() {
                    obj.remove("tools");
                    obj.remove("tool_choice");
                }
                send_cancellable(make_req(&body), &cfg.provider, &cancel, timeouts.header_secs)
                    .await?
            }
            Err(err) => return Err(err),
        };
    let provider_name = cfg.provider.clone();
    stream_lines_from_response_with_tools(
        response,
        &cfg.provider,
        timeouts,
        cancel,
        move |line, acc| parse_openai_sse_line_with_tools(line, &provider_name, acc),
        on_delta,
    )
    .await
}

async fn stream_gemini<F>(
    client: &Client,
    base_url: &str,
    api_key: &str,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    tools: &[ToolSpec],
    cancel: CancellationToken,
    on_delta: &mut F,
) -> Result<StreamResult, CoreError>
where
    F: FnMut(StreamDelta),
{
    let model = cfg
        .model_id
        .trim()
        .strip_prefix("models/")
        .unwrap_or(cfg.model_id.trim());

    // Build URL cleanly via Url::parse + path_segments_mut to prevent path/query injection.
    let mut parsed_url = Url::parse(base_url).map_err(|_| {
        CoreError::Validation("Invalid Google AI Studio base_url".to_string())
    })?;
    {
        let mut segments = parsed_url.path_segments_mut().map_err(|()| {
            CoreError::Validation("Invalid Google AI Studio base_url path".to_string())
        })?;
        segments.pop_if_empty();
        segments.push("models");
        segments.push(&format!("{model}:streamGenerateContent"));
    }
    parsed_url.set_query(Some("alt=sse"));

    let mut system_parts = Vec::new();
    let mut coalesced: Vec<(&'static str, Vec<serde_json::Value>)> = Vec::new();

    for msg in messages {
        match msg.role {
            ChatRole::System => {
                if !msg.content.trim().is_empty() {
                    system_parts.push(msg.content.as_str());
                }
            }
            ChatRole::User | ChatRole::Assistant => {
                let (role, mut parts) = if msg.tool_call_id.is_some() {
                    let fname = msg.tool_name.as_deref().unwrap_or("tool");
                    let mut p = vec![json!({
                        "functionResponse": {
                            "name": fname,
                            "response": { "result": msg.content }
                        }
                    })];
                    for img in &msg.images {
                        p.push(json!({
                            "inlineData": {
                                "mimeType": img.mime_type,
                                "data": img.data_base64
                            }
                        }));
                    }
                    ("user", p)
                } else if msg.role == ChatRole::Assistant && !msg.tool_calls.is_empty() {
                    let mut p = Vec::new();
                    if !msg.content.is_empty() {
                        p.push(json!({ "text": msg.content }));
                    }
                    let needs_thought_sig = {
                        let lower_m = model.to_ascii_lowercase();
                        lower_m.starts_with("gemini-3") || lower_m.starts_with("gemini-4-")
                    };
                    for tc in &msg.tool_calls {
                        let mut part = json!({
                            "functionCall": {
                                "name": tc.name,
                                "args": tc.arguments,
                            }
                        });
                        if let Some(sig) = tc.thought_signature.as_deref().filter(|s| !s.is_empty())
                        {
                            part["thoughtSignature"] = json!(sig);
                        } else if needs_thought_sig {
                            part["thoughtSignature"] = json!("skip_thought_signature_validator");
                        }
                        p.push(part);
                    }
                    ("model", p)
                } else {
                    let r = if msg.role == ChatRole::User {
                        "user"
                    } else {
                        "model"
                    };
                    (r, vec![json!({ "text": msg.content })])
                };

                // Gemini requires alternating turns starting with `user`.
                if coalesced.is_empty() && role == "model" {
                    continue;
                }
                if let Some((last_role, last_parts)) = coalesced.last_mut() {
                    if *last_role == role {
                        last_parts.append(&mut parts);
                        continue;
                    }
                }
                coalesced.push((role, parts));
            }
        }
    }

    let contents: Vec<serde_json::Value> = coalesced
        .into_iter()
        .map(|(role, parts)| {
            json!({
                "role": role,
                "parts": parts,
            })
        })
        .collect();

    let mut gen_cfg = json!({
        "temperature": cfg.temperature,
    });
    let thinking_cfg = gemini_thinking_config(model, cfg.reasoning_effort);
    if let Some(tc) = thinking_cfg.clone() {
        gen_cfg["thinkingConfig"] = tc;
    }

    let mut body = json!({
        "contents": contents,
        "generationConfig": gen_cfg,
    });

    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": system_parts.join("\n\n") }]
        });
    }
    if !tools.is_empty() {
        body["tools"] = json!([{
            "functionDeclarations": gemini_tools_json(tools)
        }]);
    }

    let make_req = |payload: &serde_json::Value| {
        client
            .post(parsed_url.clone())
            .header("x-goog-api-key", api_key)
            .json(payload)
    };

    let timeouts = stream_timeouts_for_effort(cfg.reasoning_effort, !tools.is_empty());
    let response =
        match send_cancellable(make_req(&body), &cfg.provider, &cancel, timeouts.header_secs).await
        {
            Ok(resp) => resp,
            Err(CoreError::Provider { message, .. })
                if thinking_cfg.is_some()
                    && message.contains("HTTP 400")
                    && message.to_ascii_lowercase().contains("thinking") =>
            {
                if let Some(obj) = body.get_mut("generationConfig").and_then(|v| v.as_object_mut())
                {
                    obj.remove("thinkingConfig");
                }
                send_cancellable(make_req(&body), &cfg.provider, &cancel, timeouts.header_secs)
                    .await?
            }
            Err(err) if !tools.is_empty() && is_tools_unsupported_400(&err) => {
                if let Some(obj) = body.as_object_mut() {
                    obj.remove("tools");
                }
                send_cancellable(make_req(&body), &cfg.provider, &cancel, timeouts.header_secs)
                    .await?
            }
            Err(err) => return Err(err),
        };
    stream_lines_from_response_with_tools(
        response,
        &cfg.provider,
        timeouts,
        cancel,
        parse_gemini_sse_line_with_tools,
        on_delta,
    )
    .await
}

async fn stream_anthropic<F>(
    client: &Client,
    base_url: &str,
    api_key: Option<&str>,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    tools: &[ToolSpec],
    cancel: CancellationToken,
    on_delta: &mut F,
) -> Result<StreamResult, CoreError>
where
    F: FnMut(StreamDelta),
{
    let url = format!("{base_url}/messages");

    let mut system_parts = Vec::new();
    let mut coalesced: Vec<(&'static str, Vec<serde_json::Value>)> = Vec::new();

    for msg in messages {
        match msg.role {
            ChatRole::System => {
                if !msg.content.trim().is_empty() {
                    system_parts.push(msg.content.as_str());
                }
            }
            ChatRole::User | ChatRole::Assistant => {
                let (role, mut blocks) = if let Some(call_id) = msg.tool_call_id.as_deref() {
                    let content_val = if msg.images.is_empty() {
                        json!(msg.content)
                    } else {
                        let mut inner = vec![json!({ "type": "text", "text": msg.content })];
                        for img in &msg.images {
                            inner.push(json!({
                                "type": "image",
                                "source": {
                                    "type": "base64",
                                    "media_type": img.mime_type,
                                    "data": img.data_base64
                                }
                            }));
                        }
                        serde_json::Value::Array(inner)
                    };
                    (
                        "user",
                        vec![json!({
                            "type": "tool_result",
                            "tool_use_id": call_id,
                            "content": content_val,
                        })],
                    )
                } else if msg.role == ChatRole::Assistant && !msg.tool_calls.is_empty() {
                    let mut b = Vec::new();
                    if !msg.content.is_empty() {
                        b.push(json!({ "type": "text", "text": msg.content }));
                    }
                    for tc in &msg.tool_calls {
                        b.push(json!({
                            "type": "tool_use",
                            "id": tc.id,
                            "name": tc.name,
                            "input": tc.arguments,
                        }));
                    }
                    ("assistant", b)
                } else {
                    let r = if msg.role == ChatRole::User {
                        "user"
                    } else {
                        "assistant"
                    };
                    (r, vec![json!({ "type": "text", "text": msg.content })])
                };

                if coalesced.is_empty() && role == "assistant" {
                    continue;
                }
                if let Some((last_role, last_blocks)) = coalesced.last_mut() {
                    if *last_role == role {
                        last_blocks.append(&mut blocks);
                        continue;
                    }
                }
                coalesced.push((role, blocks));
            }
        }
    }

    if coalesced.is_empty() {
        coalesced.push(("user", vec![json!({ "type": "text", "text": "Continue." })]));
    }

    let payload_messages: Vec<serde_json::Value> = coalesced
        .into_iter()
        .map(|(role, content)| json!({ "role": role, "content": content }))
        .collect();

    let output_tokens = crate::models::ModelCapabilityProfile::for_model(
        &cfg.provider,
        &cfg.model_id,
        65_536,
    )
    .max_output_tokens;
    let mut body = json!({
        "model": cfg.model_id,
        "max_tokens": output_tokens,
        "temperature": cfg.temperature.clamp(0.0, 1.0),
        "stream": true,
        "messages": payload_messages,
    });

    if is_anthropic_thinking_model(&cfg.model_id) && cfg.reasoning_effort != ReasoningEffort::Off {
        let budget: u32 = match cfg.reasoning_effort {
            ReasoningEffort::Off => 0,
            ReasoningEffort::Low => 1024,
            ReasoningEffort::Medium => 4096,
            ReasoningEffort::High => 10240,
        };
        body["thinking"] = json!({ "type": "enabled", "budget_tokens": budget });
        body["max_tokens"] = json!(budget + output_tokens);
        body["temperature"] = json!(1.0);
    }

    if !system_parts.is_empty() {
        body["system"] = json!(system_parts.join("\n\n"));
    }
    if !tools.is_empty() {
        body["tools"] = json!(anthropic_tools_json(tools));
    }

    let mut req = client
        .post(&url)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&body);
    if let Some(key) = api_key {
        req = req.header("x-api-key", key);
    }

    let timeouts = stream_timeouts_for_effort(cfg.reasoning_effort, !tools.is_empty());
    let response = send_cancellable(req, &cfg.provider, &cancel, timeouts.header_secs).await?;
    let provider_name = cfg.provider.clone();
    stream_lines_from_response_with_tools(
        response,
        &cfg.provider,
        timeouts,
        cancel,
        move |line, acc| parse_anthropic_sse_line_with_tools(line, &provider_name, acc),
        on_delta,
    )
    .await
}

/// Shared byte-buffered line streamer returning both accumulated text and native tool calls.
async fn stream_lines_from_response_with_tools<P, F>(
    response: reqwest::Response,
    provider: &str,
    timeouts: StreamTimeouts,
    cancel: CancellationToken,
    mut parse_line: P,
    on_delta: &mut F,
) -> Result<StreamResult, CoreError>
where
    P: FnMut(&str, &mut ToolCallAccumulator) -> Result<Vec<StreamDelta>, CoreError>,
    F: FnMut(StreamDelta),
{
    let mut byte_stream = response.bytes_stream();
    let mut raw_buf: Vec<u8> = Vec::new();
    let mut full_text = String::new();
    let mut tool_acc = ToolCallAccumulator::default();
    let started_at = tokio::time::Instant::now();

    loop {
        let next_item = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            timed = tokio::time::timeout(
                Duration::from_secs(timeouts.idle_secs),
                byte_stream.next()
            ) => match timed {
                Ok(item) => item,
                Err(_) => {
                    return Err(CoreError::Provider {
                        provider: provider.to_string(),
                        message: format!(
                            "Timed out after {}s waiting for next token. Try again, lower thinking effort to Off, or switch models.",
                            timeouts.idle_secs
                        ),
                    });
                }
            },
        };

        let Some(chunk_res) = next_item else {
            break;
        };

        let bytes = chunk_res.map_err(|e| CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Stream interrupted: {}", e.without_url()),
        })?;

        raw_buf.extend_from_slice(&bytes);
        if raw_buf.len() > MAX_STREAM_LINE_BYTES && !raw_buf.contains(&b'\n') {
            return Err(CoreError::Provider {
                provider: provider.to_string(),
                message: "Provider stream exceeded maximum single-line buffer limit".to_string(),
            });
        }

        while let Some(pos) = raw_buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = raw_buf.drain(..=pos).collect();
            let line_str = String::from_utf8_lossy(&line_bytes);
            let trimmed = line_str.trim();
            if trimmed.is_empty() {
                continue;
            }
            for delta in parse_line(trimmed, &mut tool_acc)? {
                emit_stream_delta(&mut full_text, delta, provider, on_delta)?;
            }
        }

        if full_text.is_empty()
            && !tool_acc.has_any()
            && started_at.elapsed() >= Duration::from_secs(timeouts.max_thinking_secs)
        {
            return Err(CoreError::Provider {
                provider: provider.to_string(),
                message: format!(
                    "Model spent over {}s thinking without answering. Lower thinking effort to Off or switch models.",
                    timeouts.max_thinking_secs
                ),
            });
        }
    }

    if !raw_buf.is_empty() {
        let line = String::from_utf8_lossy(&raw_buf);
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            for delta in parse_line(trimmed, &mut tool_acc)? {
                emit_stream_delta(&mut full_text, delta, provider, on_delta)?;
            }
        }
    }

    Ok(StreamResult {
        text: full_text,
        tool_calls: tool_acc.finish(),
    })
}

#[cfg(test)]
pub(crate) fn drain_complete_lines<P, F>(
    raw_buf: &mut Vec<u8>,
    provider: &str,
    parse_line: &mut P,
    full_text: &mut String,
    on_delta: &mut F,
) -> Result<(), CoreError>
where
    P: FnMut(&str) -> Result<Vec<StreamDelta>, CoreError>,
    F: FnMut(StreamDelta),
{
    while let Some(pos) = raw_buf.iter().position(|&b| b == b'\n') {
        let line_bytes: Vec<u8> = raw_buf.drain(..=pos).collect();
        let line_str = String::from_utf8_lossy(&line_bytes);
        let trimmed = line_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        for delta in parse_line(trimmed)? {
            emit_stream_delta(full_text, delta, provider, on_delta)?;
        }
    }
    Ok(())
}

fn emit_stream_delta<F>(
    full_text: &mut String,
    delta: StreamDelta,
    provider: &str,
    on_delta: &mut F,
) -> Result<(), CoreError>
where
    F: FnMut(StreamDelta),
{
    match delta {
        StreamDelta::Text(text) => {
            if full_text.len() + text.len() > MAX_MESSAGE_BYTES {
                return Err(CoreError::Provider {
                    provider: provider.to_string(),
                    message: format!(
                        "Response exceeded maximum allowed size of {} KiB",
                        MAX_MESSAGE_BYTES / 1024
                    ),
                });
            }
            full_text.push_str(&text);
            on_delta(StreamDelta::Text(text));
        }
        StreamDelta::Reasoning(reasoning) => {
            on_delta(StreamDelta::Reasoning(reasoning));
        }
    }
    Ok(())
}

async fn read_bounded_json(resp: reqwest::Response, max_bytes: usize) -> serde_json::Value {
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    while let Some(Ok(chunk)) = stream.next().await {
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    serde_json::from_slice(&buf).unwrap_or_default()
}

async fn read_bounded_text_cancellable(
    resp: reqwest::Response,
    max_bytes: usize,
    cancel: &CancellationToken,
) -> String {
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => break,
            item = stream.next() => item,
        };
        let Some(Ok(chunk)) = next else {
            break;
        };
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    String::from_utf8_lossy(&buf).to_string()
}

async fn send_cancellable(
    req: reqwest::RequestBuilder,
    provider: &str,
    cancel: &CancellationToken,
    header_timeout_secs: u64,
) -> Result<reqwest::Response, CoreError> {
    const RETRY_DELAYS_MS: [u64; 2] = [600, 1800];
    let mut attempt = 0usize;
    let mut pending = Some(req);

    let response = loop {
        let current = pending.take().ok_or_else(|| CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Could not retry request to {provider}"),
        })?;
        let next_retry = if attempt < RETRY_DELAYS_MS.len() {
            current.try_clone()
        } else {
            None
        };

        let send_res = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            timed = tokio::time::timeout(
                Duration::from_secs(header_timeout_secs),
                current.send()
            ) => match timed {
                Ok(res) => res,
                Err(_) => {
                    return Err(CoreError::Provider {
                        provider: provider.to_string(),
                        message: format!(
                            "Timed out after {header_timeout_secs}s waiting for {provider} to start responding. Try again, lower thinking effort to Off, or switch models."
                        ),
                    });
                }
            },
        };

        let resp = match send_res {
            Ok(resp) => resp,
            Err(e) => {
                if let Some(cloned) =
                    next_retry.filter(|_| e.is_connect() || e.is_request() || e.is_timeout())
                {
                    let delay = Duration::from_millis(RETRY_DELAYS_MS[attempt]);
                    attempt += 1;
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
                        _ = tokio::time::sleep(delay) => {}
                    }
                    pending = Some(cloned);
                    continue;
                }
                let message = if e.is_timeout() {
                    format!("Request to {provider} timed out: {}", e.without_url())
                } else {
                    format!("Could not connect to {provider}: {}", e.without_url())
                };
                return Err(CoreError::Provider {
                    provider: provider.to_string(),
                    message,
                });
            }
        };

        if matches!(
            resp.status(),
            reqwest::StatusCode::INTERNAL_SERVER_ERROR
                | reqwest::StatusCode::BAD_GATEWAY
                | reqwest::StatusCode::SERVICE_UNAVAILABLE
                | reqwest::StatusCode::GATEWAY_TIMEOUT
        ) {
            if let Some(cloned) = next_retry {
                let delay = Duration::from_millis(RETRY_DELAYS_MS[attempt]);
                attempt += 1;
                tokio::select! {
                    _ = cancel.cancelled() => return Err(CoreError::Cancelled),
                    _ = tokio::time::sleep(delay) => {}
                }
                pending = Some(cloned);
                continue;
            }
        }
        break resp;
    };

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let err_body =
            read_bounded_text_cancellable(response, MAX_ERROR_BODY_BYTES, cancel).await;
        let detail = extract_error_message(&err_body).unwrap_or_else(|| {
            if err_body.trim().is_empty() {
                format!("HTTP {status}")
            } else {
                err_body.chars().take(240).collect()
            }
        });
        return Err(CoreError::Provider {
            provider: provider.to_string(),
            message: format!("HTTP {status}: {detail}"),
        });
    }

    Ok(response)
}

fn role_str(role: ChatRole) -> &'static str {
    match role {
        ChatRole::System => "system",
        ChatRole::User => "user",
        ChatRole::Assistant => "assistant",
    }
}

pub(crate) fn extract_error_message(body: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(body).ok()?;
    parsed
        .pointer("/error/message")
        .or_else(|| parsed.pointer("/0/error/message"))
        .or_else(|| parsed.get("error"))
        .or_else(|| parsed.get("message"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

#[cfg(test)]
pub(crate) fn parse_ollama_ndjson_line(line: &str) -> Result<Vec<StreamDelta>, CoreError> {
    parse_ollama_ndjson_line_with_tools(line, &mut ToolCallAccumulator::default())
}

pub(crate) fn parse_ollama_ndjson_line_with_tools(
    line: &str,
    acc: &mut ToolCallAccumulator,
) -> Result<Vec<StreamDelta>, CoreError> {
    let value: serde_json::Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
        return Err(CoreError::Provider {
            provider: "ollama".to_string(),
            message: err.to_string(),
        });
    }

    if let Some(calls) = value.pointer("/message/tool_calls").and_then(|v| v.as_array()) {
        for call in calls {
            let name = call
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let args = call
                .pointer("/function/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let id = call.get("id").and_then(|v| v.as_str()).map(str::to_string);
            acc.push_complete(id, name, args);
        }
    }

    let mut deltas = Vec::new();
    if let Some(thinking) = value
        .pointer("/message/thinking")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        deltas.push(StreamDelta::Reasoning(thinking.to_string()));
    }
    if let Some(content) = value
        .pointer("/message/content")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        deltas.push(StreamDelta::Text(content.to_string()));
    }

    Ok(deltas)
}

#[cfg(test)]
pub(crate) fn parse_openai_sse_line(
    line: &str,
    provider: &str,
) -> Result<Vec<StreamDelta>, CoreError> {
    parse_openai_sse_line_with_tools(line, provider, &mut ToolCallAccumulator::default())
}

pub(crate) fn parse_openai_sse_line_with_tools(
    line: &str,
    provider: &str,
    acc: &mut ToolCallAccumulator,
) -> Result<Vec<StreamDelta>, CoreError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(Vec::new());
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(Vec::new());
    }

    let value: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    if let Some(err) = value.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(CoreError::Provider {
            provider: provider.to_string(),
            message: err.to_string(),
        });
    }

    if let Some(tc_arr) = value
        .pointer("/choices/0/delta/tool_calls")
        .and_then(|v| v.as_array())
    {
        for tc in tc_arr {
            let index = tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let id = tc.get("id").and_then(|v| v.as_str());
            let name = tc.pointer("/function/name").and_then(|v| v.as_str());
            let args = tc.pointer("/function/arguments").and_then(|v| v.as_str());
            acc.upsert_fragment(index, id, name, args);
        }
    }

    let mut deltas = Vec::new();
    if let Some(reasoning) = value
        .pointer("/choices/0/delta/reasoning_content")
        .or_else(|| value.pointer("/choices/0/delta/reasoning"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        deltas.push(StreamDelta::Reasoning(reasoning.to_string()));
    }
    if let Some(content) = value
        .pointer("/choices/0/delta/content")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        deltas.push(StreamDelta::Text(content.to_string()));
    }

    Ok(deltas)
}

#[cfg(test)]
pub(crate) fn parse_gemini_sse_line(line: &str) -> Result<Vec<StreamDelta>, CoreError> {
    parse_gemini_sse_line_with_tools(line, &mut ToolCallAccumulator::default())
}

fn check_gemini_finish_reason(value: &serde_json::Value) -> Result<(), CoreError> {
    if let Some(reason) = value
        .pointer("/candidates/0/finishReason")
        .and_then(|v| v.as_str())
    {
        if matches!(
            reason,
            "SAFETY"
                | "RECITATION"
                | "BLOCKLIST"
                | "PROHIBITED_CONTENT"
                | "SPII"
                | "MALFORMED_FUNCTION_CALL"
                | "UNEXPECTED_TOOL_CALL"
        ) {
            let message = match reason {
                "MALFORMED_FUNCTION_CALL" | "UNEXPECTED_TOOL_CALL" => format!(
                    "The model produced an invalid tool call ({reason}). Try again or switch models."
                ),
                _ => format!("Response blocked by provider filter ({reason})."),
            };
            return Err(CoreError::Provider {
                provider: "google_ai_studio".to_string(),
                message,
            });
        }
    }
    Ok(())
}

pub(crate) fn parse_gemini_sse_line_with_tools(
    line: &str,
    acc: &mut ToolCallAccumulator,
) -> Result<Vec<StreamDelta>, CoreError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(Vec::new());
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(Vec::new());
    }

    let value: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    if let Some(err) = value
        .pointer("/error/message")
        .or_else(|| value.pointer("/0/error/message"))
        .and_then(|v| v.as_str())
    {
        return Err(CoreError::Provider {
            provider: "google_ai_studio".to_string(),
            message: err.to_string(),
        });
    }

    if let Some(reason) = value
        .pointer("/promptFeedback/blockReason")
        .and_then(|v| v.as_str())
    {
        return Err(CoreError::Provider {
            provider: "google_ai_studio".to_string(),
            message: format!("Response blocked by provider safety filter ({reason})"),
        });
    }

    let Some(parts) = value
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array())
        .filter(|p| !p.is_empty())
    else {
        check_gemini_finish_reason(&value)?;
        return Ok(Vec::new());
    };

    let mut reasoning = String::new();
    let mut text_out = String::new();
    for part in parts {
        if let Some(fc) = part.get("functionCall") {
            let name = fc
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
            let thought_sig = part
                .get("thoughtSignature")
                .or_else(|| part.get("thought_signature"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            acc.push_complete_with_sig(None, name, args, thought_sig);
            continue;
        }
        let Some(text) = part.get("text").and_then(|v| v.as_str()) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        if part.get("thought").and_then(|v| v.as_bool()) == Some(true) {
            reasoning.push_str(text);
        } else {
            text_out.push_str(text);
        }
    }

    check_gemini_finish_reason(&value)?;

    let mut deltas = Vec::new();
    if !reasoning.is_empty() {
        deltas.push(StreamDelta::Reasoning(reasoning));
    }
    if !text_out.is_empty() {
        deltas.push(StreamDelta::Text(text_out));
    }
    Ok(deltas)
}

#[cfg(test)]
pub(crate) fn parse_anthropic_sse_line(
    line: &str,
    provider: &str,
) -> Result<Vec<StreamDelta>, CoreError> {
    parse_anthropic_sse_line_with_tools(line, provider, &mut ToolCallAccumulator::default())
}

pub(crate) fn parse_anthropic_sse_line_with_tools(
    line: &str,
    provider: &str,
    acc: &mut ToolCallAccumulator,
) -> Result<Vec<StreamDelta>, CoreError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(Vec::new());
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(Vec::new());
    }

    let value: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    if value.get("type").and_then(|v| v.as_str()) == Some("error")
        || value.get("error").is_some()
    {
        let message = value
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .unwrap_or("Provider stream returned an error");
        return Err(CoreError::Provider {
            provider: provider.to_string(),
            message: message.to_string(),
        });
    }

    let event_type = value.get("type").and_then(|v| v.as_str());
    if event_type == Some("content_block_start")
        && value.pointer("/content_block/type").and_then(|v| v.as_str()) == Some("tool_use")
    {
        let index = value.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let id = value.pointer("/content_block/id").and_then(|v| v.as_str());
        let name = value.pointer("/content_block/name").and_then(|v| v.as_str());
        acc.upsert_fragment(index, id, name, None);
        return Ok(Vec::new());
    }

    if event_type == Some("content_block_delta") {
        let delta_type = value.pointer("/delta/type").and_then(|v| v.as_str());
        if delta_type == Some("text_delta") {
            if let Some(text) = value
                .pointer("/delta/text")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Ok(vec![StreamDelta::Text(text.to_string())]);
            }
        } else if delta_type == Some("thinking_delta") {
            if let Some(thinking) = value
                .pointer("/delta/thinking")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Ok(vec![StreamDelta::Reasoning(thinking.to_string())]);
            }
        } else if delta_type == Some("input_json_delta") {
            let index = value.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let partial = value.pointer("/delta/partial_json").and_then(|v| v.as_str());
            acc.upsert_fragment(index, None, None, partial);
        }
    }

    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ollama_ndjson_delta_and_error() {
        let ok = parse_ollama_ndjson_line(
            r#"{"model":"llama3.2","message":{"role":"assistant","content":"Hello "},"done":false}"#,
        )
        .expect("parse");
        assert_eq!(ok, vec![StreamDelta::Text("Hello ".to_string())]);

        let think = parse_ollama_ndjson_line(
            r#"{"model":"qwen3","message":{"role":"assistant","thinking":"Step 1","content":"Hi"},"done":false}"#,
        )
        .expect("parse thinking");
        assert_eq!(
            think,
            vec![
                StreamDelta::Reasoning("Step 1".to_string()),
                StreamDelta::Text("Hi".to_string()),
            ]
        );

        let err = parse_ollama_ndjson_line(r#"{"error":"model not found"}"#);
        assert!(matches!(err, Err(CoreError::Provider { .. })));
    }

    #[test]
    fn parses_openai_sse_delta_done_and_error() {
        let ok = parse_openai_sse_line(
            r#"data: {"choices":[{"delta":{"content":"world"}}]}"#,
            "groq",
        )
        .expect("parse");
        assert_eq!(ok, vec![StreamDelta::Text("world".to_string())]);

        let reason = parse_openai_sse_line(
            r#"data: {"choices":[{"delta":{"reasoning_content":"hmm","content":"ok"}}]}"#,
            "deepseek",
        )
        .expect("parse reasoning");
        assert_eq!(
            reason,
            vec![
                StreamDelta::Reasoning("hmm".to_string()),
                StreamDelta::Text("ok".to_string()),
            ]
        );

        let done = parse_openai_sse_line("data: [DONE]", "groq").expect("done");
        assert!(done.is_empty());

        let err = parse_openai_sse_line(
            r#"data: {"error":{"message":"Invalid API key"}}"#,
            "groq",
        );
        assert!(matches!(err, Err(CoreError::Provider { .. })));
    }

    #[test]
    fn parses_gemini_sse_multipart_and_safety_block() {
        let ok = parse_gemini_sse_line(
            r#"data: {"candidates":[{"content":{"parts":[{"text":"Hi "},{"text":"Gemini"}]}}]}"#,
        )
        .expect("parse");
        assert_eq!(ok, vec![StreamDelta::Text("Hi Gemini".to_string())]);

        let blocked = parse_gemini_sse_line(
            r#"data: {"promptFeedback":{"blockReason":"SAFETY"}}"#,
        );
        assert!(matches!(blocked, Err(CoreError::Provider { .. })));
    }

    #[test]
    fn reassembles_multibyte_utf8_split_across_chunks() {
        let line = "data: {\"choices\":[{\"delta\":{\"content\":\"مرحبا 🚀 — test\"}}]}\n";
        let bytes = line.as_bytes();
        // Split right in the middle of a multi-byte UTF-8 sequence.
        let split_at = bytes.len() - 12;

        let mut raw_buf = Vec::new();
        let mut full_text = String::new();
        let mut chunks = Vec::new();
        let mut parser = |l: &str| parse_openai_sse_line(l, "groq");

        raw_buf.extend_from_slice(&bytes[..split_at]);
        drain_complete_lines(
            &mut raw_buf,
            "groq",
            &mut parser,
            &mut full_text,
            &mut |d| {
                if let StreamDelta::Text(t) = d {
                    chunks.push(t);
                }
            },
        )
        .expect("part 1");
        assert!(full_text.is_empty());

        raw_buf.extend_from_slice(&bytes[split_at..]);
        drain_complete_lines(
            &mut raw_buf,
            "groq",
            &mut parser,
            &mut full_text,
            &mut |d| {
                if let StreamDelta::Text(t) = d {
                    chunks.push(t);
                }
            },
        )
        .expect("part 2");

        assert_eq!(full_text, "مرحبا 🚀 — test");
    }

    #[test]
    fn host_pins_byok_providers_and_rejects_gemini_path_injection() {
        // Untrusted base_url for a hosted BYOK provider must be rejected.
        for (provider, valid_url) in [
            ("google_ai_studio", "https://generativelanguage.googleapis.com/v1beta"),
            ("openai", "https://api.openai.com/v1"),
            ("anthropic", "https://api.anthropic.com/v1"),
            ("deepseek", "https://api.deepseek.com/v1"),
            ("mistral", "https://api.mistral.ai/v1"),
            ("xai", "https://api.x.ai/v1"),
            ("together", "https://api.together.xyz/v1"),
        ] {
            let exfil = resolve_and_validate_provider_url(
                provider,
                Some("https://attacker.example/v1"),
            );
            assert!(
                matches!(exfil, Err(CoreError::Validation(_))),
                "Expected host pinning rejection for {provider}"
            );

            let ok = resolve_and_validate_provider_url(provider, Some(valid_url));
            assert!(ok.is_ok(), "Expected official host accepted for {provider}");
        }

        // Custom / non-builtin provider without base_url must return Validation error instead of falling back to Ollama.
        assert!(matches!(
            resolve_and_validate_provider_url("custom-proxy", None),
            Err(CoreError::Validation(_))
        ));
        assert!(resolve_and_validate_provider_url("custom-proxy", Some("https://my-proxy.example/v1")).is_ok());

        // Path traversal / query injection in Gemini model_id rejected.
        assert!(validate_model_id("google_ai_studio", "../../v1/files?x=1#").is_err());
        assert!(validate_model_id("google_ai_studio", "gemini-2.5-flash").is_ok());
        assert!(validate_model_id("openrouter", "meta-llama/llama-3.3-70b-instruct:free").is_ok());

        // Debug impl must redact API keys.
        let cfg = ProviderRequestConfig {
            provider: "groq".to_string(),
            api_format: None,
            model_id: "llama-3.3-70b-versatile".to_string(),
            base_url: None,
            api_key: Some("gsk_super_secret_key".to_string()),
            requires_api_key: None,
            temperature: 0.7,
            reasoning_effort: ReasoningEffort::Low,
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("gsk_super_secret_key"));
        assert!(dbg.contains("<redacted>"));
    }

    #[test]
    fn parses_anthropic_sse_text_delta_and_error() {
        let delta = parse_anthropic_sse_line(
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello Claude"}}"#,
            "anthropic",
        )
        .expect("parse");
        assert_eq!(delta, vec![StreamDelta::Text("Hello Claude".to_string())]);

        let thinking = parse_anthropic_sse_line(
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Planning"}}"#,
            "anthropic",
        )
        .expect("parse thinking");
        assert_eq!(thinking, vec![StreamDelta::Reasoning("Planning".to_string())]);

        let event_line = parse_anthropic_sse_line("event: content_block_delta", "anthropic").expect("ignore");
        assert!(event_line.is_empty());

        let err = parse_anthropic_sse_line(
            r#"data: {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
            "anthropic",
        );
        assert!(matches!(err, Err(CoreError::Provider { .. })));
    }

    #[test]
    fn extracts_gemini_array_and_standard_error_messages() {
        let arr = r#"[{"error":{"message":"API key not valid"}}]"#;
        assert_eq!(extract_error_message(arr).as_deref(), Some("API key not valid"));
    }

    #[tokio::test]
    async fn check_provider_health_reports_missing_key_without_network() {
        let res = check_provider_health("groq", None, None, "none")
            .await
            .expect("health");
        assert!(!res.available);
        assert!(res.requires_api_key);
        assert!(!res.has_api_key);
        assert!(!res.models.is_empty());
    }

    #[test]
    fn openrouter_catalog_prioritizes_free_models_and_skips_invalid_ids() {
        let raw = vec![
            "openai/gpt-paid".to_string(),
            "~alias/invalid:free".to_string(),
            "google/gemma-4-31b-it:free".to_string(),
            "anthropic/claude-paid".to_string(),
            "openrouter/free".to_string(),
            "z-ai/glm-5.3:free".to_string(),
        ];
        let selected = select_catalog_models("openrouter", raw, 4);
        assert_eq!(
            selected,
            vec![
                "openrouter/free",
                "google/gemma-4-31b-it:free",
                "z-ai/glm-5.3:free",
                "openai/gpt-paid",
            ]
        );
    }

    #[test]
    fn gemini_catalog_excludes_media_models_and_prioritizes_gemini_4_hydrogen() {
        let mut raw: Vec<String> = (0..28)
            .map(|i| format!("gemini-2.0-test-{i:02}"))
            .collect();
        raw.extend([
            "gemini-2.5-flash".to_string(),
            "gemini-2.5-flash-image".to_string(),
            "gemini-2.5-flash-preview-tts".to_string(),
            "gemini-2.5-computer-use-preview-10-2025".to_string(),
            "gemini-3.5-flash".to_string(),
            "gemini-3.5-transcribe".to_string(),
            "gemini-nano-banana-3".to_string(),
            "gemini-4-helium".to_string(),
            "gemini-4-hydrogen".to_string(),
            "gemini-4-neon".to_string(),
        ]);
        let selected = select_gemini_models(raw, 40);
        assert_eq!(selected[0], "gemini-4-helium");
        assert_eq!(selected[1], "gemini-4-hydrogen");
        assert_eq!(selected[2], "gemini-4-neon");
        assert_eq!(selected[3], "gemini-3.5-flash");
        assert_eq!(selected[4], "gemini-2.5-flash");
        assert!(!selected.iter().any(|m| m.contains("-image")
            || m.contains("-tts")
            || m.contains("-transcribe")
            || m.contains("computer-use")
            || m.contains("nano-banana")));
    }

    #[test]
    fn parses_gemini_sse_reports_malformed_function_call_finish_reason() {
        let line = r#"data: {"candidates":[{"finishReason":"MALFORMED_FUNCTION_CALL","index":0}]}"#;
        let err = parse_gemini_sse_line(line).expect_err("expected error");
        assert!(err.to_string().contains("MALFORMED_FUNCTION_CALL"));
    }

    #[test]
    fn parses_gemini_sse_skips_thought_parts_and_keeps_answer_text() {
        let line = r#"data: {"candidates":[{"content":{"parts":[{"text":"internal reasoning","thought":true},{"text":"Salam!"},{"text":"","thoughtSignature":"abc"}]}}]}"#;
        let parsed = parse_gemini_sse_line(line).expect("parse");
        assert_eq!(
            parsed,
            vec![
                StreamDelta::Reasoning("internal reasoning".to_string()),
                StreamDelta::Text("Salam!".to_string()),
            ]
        );
    }

    #[test]
    fn gemini_thinking_config_and_openai_reasoning_payloads() {
        assert_eq!(
            gemini_thinking_config("gemini-4-hydrogen", ReasoningEffort::Off),
            Some(json!({ "thinkingLevel": "MINIMAL" }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-4-hydrogen", ReasoningEffort::Low),
            Some(json!({ "thinkingLevel": "LOW", "includeThoughts": true }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-4-hydrogen", ReasoningEffort::Medium),
            Some(json!({ "thinkingLevel": "MEDIUM", "includeThoughts": true }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-4-hydrogen", ReasoningEffort::High),
            Some(json!({ "thinkingLevel": "HIGH", "includeThoughts": true }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-2.5-flash", ReasoningEffort::Off),
            Some(json!({ "thinkingBudget": 0 }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-2.5-pro", ReasoningEffort::Off),
            Some(json!({ "thinkingBudget": 128 }))
        );
        assert_eq!(
            gemini_thinking_config("gemini-2.0-flash", ReasoningEffort::Low),
            None
        );

        let low_t = stream_timeouts_for_effort(ReasoningEffort::Low, false);
        assert_eq!((low_t.header_secs, low_t.idle_secs, low_t.max_thinking_secs), (50, 45, 60));
        let med_t = stream_timeouts_for_effort(ReasoningEffort::Medium, false);
        assert_eq!((med_t.header_secs, med_t.idle_secs, med_t.max_thinking_secs), (60, 60, 90));
        let high_t = stream_timeouts_for_effort(ReasoningEffort::High, false);
        assert_eq!((high_t.header_secs, high_t.idle_secs, high_t.max_thinking_secs), (90, 90, 150));

        let low_tools = stream_timeouts_for_effort(ReasoningEffort::Low, true);
        assert_eq!((low_tools.header_secs, low_tools.idle_secs, low_tools.max_thinking_secs), (120, 90, 120));
        let med_tools = stream_timeouts_for_effort(ReasoningEffort::Medium, true);
        assert_eq!((med_tools.header_secs, med_tools.idle_secs, med_tools.max_thinking_secs), (120, 90, 120));
        let high_tools = stream_timeouts_for_effort(ReasoningEffort::High, true);
        assert_eq!((high_tools.header_secs, high_tools.idle_secs, high_tools.max_thinking_secs), (120, 90, 150));

        let openai_reasoning = ProviderRequestConfig {
            provider: "openai".into(),
            api_format: Some(ProviderApiFormat::Openai),
            model_id: "gpt-5.4-mini".into(),
            base_url: None,
            api_key: None,
            requires_api_key: None,
            temperature: 0.7,
            reasoning_effort: ReasoningEffort::Off,
        };
        let body = build_openai_compat_body(&openai_reasoning, vec![]);
        assert!(body.get("temperature").is_none());
        assert_eq!(body.get("reasoning_effort"), Some(&json!("minimal")));

        let openai_std = ProviderRequestConfig {
            model_id: "gpt-4.1-mini".into(),
            ..openai_reasoning
        };
        let std_body = build_openai_compat_body(&openai_std, vec![]);
        assert!(std_body.get("temperature").is_some());
        assert!(std_body.get("reasoning_effort").is_none());
    }

    #[test]
    fn parses_native_tool_calls_across_all_four_providers() {
        // 1. OpenAI-compatible streamed parallel tool_calls
        let mut oai_acc = ToolCallAccumulator::default();
        parse_openai_sse_line_with_tools(
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"read_file","arguments":"{\"path\":"}},{"index":1,"id":"call_b","type":"function","function":{"name":"find_files","arguments":"{\"pattern\":\"*.ts\"}"}}]}}]}"#,
            "openai",
            &mut oai_acc,
        )
        .unwrap();
        parse_openai_sse_line_with_tools(
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"README.md\"}"}}]}}]}"#,
            "openai",
            &mut oai_acc,
        )
        .unwrap();
        let oai_calls = oai_acc.finish();
        assert_eq!(oai_calls.len(), 2);
        assert_eq!(oai_calls[0].id, "call_a");
        assert_eq!(oai_calls[0].name, "read_file");
        assert_eq!(oai_calls[0].arguments["path"], "README.md");
        assert_eq!(oai_calls[1].name, "find_files");

        // 2. Gemini SSE functionCall with thoughtSignature (required by Gemini 3/4)
        let mut gem_acc = ToolCallAccumulator::default();
        parse_gemini_sse_line_with_tools(
            r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"search_files","args":{"query":"hello"}},"thoughtSignature":"sig_abc123"}]}}]}"#,
            &mut gem_acc,
        )
        .unwrap();
        let gem_calls = gem_acc.finish();
        assert_eq!(gem_calls.len(), 1);
        assert_eq!(gem_calls[0].name, "search_files");
        assert_eq!(gem_calls[0].arguments["query"], "hello");
        assert_eq!(gem_calls[0].thought_signature.as_deref(), Some("sig_abc123"));

        // 3. Anthropic SSE tool_use + input_json_delta
        let mut ant_acc = ToolCallAccumulator::default();
        parse_anthropic_sse_line_with_tools(
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"edit_file","input":{}}}"#,
            "anthropic",
            &mut ant_acc,
        )
        .unwrap();
        parse_anthropic_sse_line_with_tools(
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\"a.txt\",\"old_text\":\"x\",\"new_text\":\"y\"}"}}"#,
            "anthropic",
            &mut ant_acc,
        )
        .unwrap();
        let ant_calls = ant_acc.finish();
        assert_eq!(ant_calls.len(), 1);
        assert_eq!(ant_calls[0].id, "toolu_1");
        assert_eq!(ant_calls[0].name, "edit_file");
        assert_eq!(ant_calls[0].arguments["path"], "a.txt");

        // 4. Ollama NDJSON message.tool_calls
        let mut oll_acc = ToolCallAccumulator::default();
        parse_ollama_ndjson_line_with_tools(
            r#"{"model":"qwen3","message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"list_dir","arguments":{"path":"."}}}]},"done":false}"#,
            &mut oll_acc,
        )
        .unwrap();
        let oll_calls = oll_acc.finish();
        assert_eq!(oll_calls.len(), 1);
        assert_eq!(oll_calls[0].name, "list_dir");
    }

    #[tokio::test]
    async fn send_cancellable_retries_dropped_socket_and_502() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            // Attempt 1: immediately drop socket (simulates stale keep-alive drop).
            let (mut s1, _) = listener.accept().await.unwrap();
            let _ = s1.shutdown().await;
            drop(s1);

            // Attempt 2: return transient HTTP 502.
            let (mut s2, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = s2.read(&mut buf).await;
            let _ = s2
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            let _ = s2.shutdown().await;

            // Attempt 3: succeed with HTTP 200.
            let (mut s3, _) = listener.accept().await.unwrap();
            let _ = s3.read(&mut buf).await;
            let _ = s3
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
            let _ = s3.shutdown().await;
        });

        let client = Client::builder().no_proxy().build().unwrap();
        let url = format!("http://{addr}/test");
        let req = client.post(url).json(&json!({ "ping": true }));
        let resp = send_cancellable(req, "mock", &CancellationToken::new(), 5)
            .await
            .expect("should recover on attempt 3");
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(resp.text().await.unwrap(), "ok");
        server.await.unwrap();
    }

    #[test]
    fn gemini_sse_thought_only_with_malformed_function_call_errors() {
        let mut acc = ToolCallAccumulator::default();
        let line = r#"data: {"candidates":[{"content":{"parts":[{"thought":true,"text":"planning..."}]},"finishReason":"MALFORMED_FUNCTION_CALL"}]}"#;
        let err = parse_gemini_sse_line_with_tools(line, &mut acc).unwrap_err();
        match err {
            CoreError::Provider { message, .. } => {
                assert!(message.contains("MALFORMED_FUNCTION_CALL"), "got: {message}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        let text_line = r#"data: {"candidates":[{"content":{"parts":[{"text":"Let's create calc.js:"}]},"finishReason":"MALFORMED_FUNCTION_CALL"}]}"#;
        let err2 = parse_gemini_sse_line_with_tools(text_line, &mut acc).unwrap_err();
        match err2 {
            CoreError::Provider { message, .. } => {
                assert!(message.contains("MALFORMED_FUNCTION_CALL"), "got: {message}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn gemini_tools_json_strips_unsupported_keywords_and_preserves_title_property() {
        let specs = vec![ToolSpec {
            name: "demo".to_string(),
            description: "Demo tool".to_string(),
            parameters: json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "title": "DemoArgs",
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["open", "snapshot"],
                        "description": "Action name"
                    },
                    "target": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 100
                    },
                    "title": {
                        "type": "string",
                        "description": "Page title"
                    }
                },
                "required": ["action"]
            }),
        }];
        let out = gemini_tools_json(&specs);
        let params = &out[0]["parameters"];
        assert!(params.get("$schema").is_none());
        assert!(params.get("title").is_none());
        assert!(params.get("additionalProperties").is_none());
        assert_eq!(params["type"], "object");
        assert_eq!(params["required"], json!(["action"]));
        assert_eq!(params["properties"]["action"]["enum"], json!(["open", "snapshot"]));
        assert_eq!(params["properties"]["action"]["description"], "Action name");
        assert!(params["properties"]["target"].get("minimum").is_none());
        assert!(params["properties"]["target"].get("maximum").is_none());
        assert_eq!(params["properties"]["title"]["type"], "string");
        assert_eq!(params["properties"]["title"]["description"], "Page title");
    }

    #[test]
    fn multimodal_tool_result_serializes_for_openai_and_ollama() {
        let msg = ProviderMessage::tool_result_with_images(
            "call_1".into(),
            "computer".into(),
            "Screenshot captured".into(),
            vec![ProviderImage {
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
            }],
        );
        let oa = serialize_openai_messages(&msg);
        assert_eq!(oa.len(), 2);
        assert_eq!(oa[0]["role"], "tool");
        assert_eq!(oa[1]["role"], "user");
        assert_eq!(
            oa[1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,iVBORw0KGgo="
        );

        let ol = serialize_ollama_messages(&msg);
        assert_eq!(ol.len(), 2);
        assert_eq!(ol[0]["role"], "tool");
        assert_eq!(ol[1]["images"][0], "iVBORw0KGgo=");
    }

    #[tokio::test]
    async fn health_check_classifies_error_kinds_and_recovery_hints() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // Missing API key
        let missing = check_provider_health("openai", None, None, "none")
            .await
            .unwrap();
        assert_eq!(missing.error_kind, Some(ProviderErrorKind::MissingKey));
        assert!(missing.recovery_hint.is_some());

        // Local Ollama unreachable
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_url = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let offline = check_provider_health("ollama", Some(&closed_url), None, "none")
            .await
            .unwrap();
        assert_eq!(offline.error_kind, Some(ProviderErrorKind::NotReachable));
        assert!(offline.status_message.contains("not reachable"));
        assert!(offline.recovery_hint.unwrap().contains("does not mean uninstalled"));

        // Helper for mock HTTP status responses
        let mock_status = |status_line: &'static str, body: &'static str| -> String {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let u = format!("http://{}", l.local_addr().unwrap());
            std::thread::spawn(move || {
                if let Ok((mut s, _)) = l.accept() {
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf);
                    let _ = write!(
                        s,
                        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            u
        };

        // Empty Ollama models
        let empty_ollama = mock_status("200 OK", r#"{"models":[]}"#);
        let eo = check_provider_health("ollama", Some(&empty_ollama), None, "none")
            .await
            .unwrap();
        assert!(eo.available);
        assert_eq!(eo.error_kind, Some(ProviderErrorKind::NoModels));

        // Rate limit (429) on custom OpenAI-compatible endpoint
        let rl_url = mock_status("429 Too Many Requests", r#"{"error":"rate limit"}"#);
        let rl = check_provider_health_with_options(
            "custom_rl",
            Some(ProviderApiFormat::Openai),
            Some(&rl_url),
            Some("test-key"),
            Some(true),
            &["m1".into()],
            Some("MockRL"),
            "keyring",
        )
        .await
        .unwrap();
        assert_eq!(rl.error_kind, Some(ProviderErrorKind::RateLimited));

        // Auth error (401)
        let auth_url = mock_status("401 Unauthorized", r#"{"error":"bad key"}"#);
        let auth = check_provider_health_with_options(
            "custom_auth",
            Some(ProviderApiFormat::Openai),
            Some(&auth_url),
            Some("bad-key"),
            Some(true),
            &["m1".into()],
            Some("MockAuth"),
            "keyring",
        )
        .await
        .unwrap();
        assert!(auth.auth_error);
        assert_eq!(auth.error_kind, Some(ProviderErrorKind::InvalidKey));

        // Heuristic tool support never claims "verified"
        assert_eq!(
            crate::ModelSettings::tool_support_estimate("ollama", "qwen2.5:7b"),
            "likely"
        );
        assert_eq!(
            crate::ModelSettings::tool_support_estimate("ollama", "tiny-custom-model:1b"),
            "unverified"
        );
    }

    #[tokio::test]
    async fn verify_chat_model_candidates_skips_404_bounds_retries_and_stops_on_auth() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let spawn_mock = |routes: Vec<(&'static str, &'static str, &'static str)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let seen = Arc::new(Mutex::new(Vec::<String>::new()));
            let seen_bg = Arc::clone(&seen);
            std::thread::spawn(move || {
                for _ in 0..8 {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    seen_bg.lock().unwrap().push(req.clone());
                    let mut matched = None;
                    for (needle, status, body) in &routes {
                        if req.contains(needle) {
                            matched = Some((*status, *body));
                            break;
                        }
                    }
                    let (status, body) = matched.unwrap_or((
                        "404 Not Found",
                        r#"{"error":{"message":"model not found"}}"#,
                    ));
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            (format!("http://{addr}/v1"), seen)
        };

        // 1. First model returns 404 on chat; second listed model succeeds.
        let ok_sse = "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"}}]}\n\ndata: [DONE]\n\n";
        let (base_url, _) = spawn_mock(vec![
            (
                "\"model\":\"broken-preview\"",
                "404 Not Found",
                r#"{"error":{"message":"models/broken-preview is not found"}}"#,
            ),
            ("\"model\":\"working-flash\"", "200 OK", ok_sse),
        ]);
        let res = verify_chat_model_candidates(
            "custom_mock",
            Some(ProviderApiFormat::Openai),
            Some(&base_url),
            Some("test-key"),
            Some(true),
            &[
                "broken-preview".into(),
                "working-flash".into(),
                "never-called".into(),
            ],
        )
        .await
        .unwrap();
        assert!(res.verified);
        assert_eq!(res.verified_model.as_deref(), Some("working-flash"));
        assert_eq!(res.unavailable_models, vec!["broken-preview"]);
        assert_eq!(res.attempted_models, vec!["broken-preview", "working-flash"]);

        // 2. All 6 models return 404 -> bounded to MAX_ONBOARDING_MODEL_PROBES (4).
        let (all_404_url, _) = spawn_mock(vec![]);
        let res_404 = verify_chat_model_candidates(
            "custom_mock",
            Some(ProviderApiFormat::Openai),
            Some(&all_404_url),
            Some("test-key"),
            Some(true),
            &[
                "m1".into(),
                "m2".into(),
                "m3".into(),
                "m4".into(),
                "m5".into(),
                "m6".into(),
            ],
        )
        .await
        .unwrap();
        assert!(!res_404.verified);
        assert!(res_404.verified_model.is_none());
        assert_eq!(res_404.attempted_models.len(), MAX_ONBOARDING_MODEL_PROBES);
        assert_eq!(res_404.error_kind, Some(ProviderErrorKind::ModelUnavailable));

        // 3. Auth failure (401) stops after 1 attempt without probing remaining models.
        let (auth_url, _) = spawn_mock(vec![(
            "\"model\":\"m1\"",
            "401 Unauthorized",
            r#"{"error":{"message":"invalid api key"}}"#,
        )]);
        let res_auth = verify_chat_model_candidates(
            "custom_mock",
            Some(ProviderApiFormat::Openai),
            Some(&auth_url),
            Some("bad-key"),
            Some(true),
            &["m1".into(), "m2".into(), "m3".into()],
        )
        .await
        .unwrap();
        assert!(!res_auth.verified);
        assert_eq!(res_auth.attempted_models, vec!["m1"]);
        assert_eq!(res_auth.error_kind, Some(ProviderErrorKind::InvalidKey));
    }
}
