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
use crate::validation::{validate_base_url, validate_model_id};

pub const KNOWN_PROVIDERS: &[&str] = &[
    "ollama",
    "lmstudio",
    "google_ai_studio",
    "groq",
    "openrouter",
];

const MAX_STREAM_LINE_BYTES: usize = 256 * 1024;
const MAX_HEALTH_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 32 * 1024;
const STREAM_IDLE_TIMEOUT_SECS: u64 = 90;

static SHARED_HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Clone)]
pub struct ProviderRequestConfig {
    pub provider: String,
    pub model_id: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub temperature: f32,
}

impl fmt::Debug for ProviderRequestConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRequestConfig")
            .field("provider", &self.provider)
            .field("model_id", &self.model_id)
            .field("base_url", &self.base_url)
            .field(
                "api_key",
                &self.api_key.as_ref().map(|_| "<redacted>"),
            )
            .field("temperature", &self.temperature)
            .finish()
    }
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
}

pub fn default_base_url_for_provider(provider: &str) -> &'static str {
    match provider {
        "ollama" => "http://localhost:11434",
        "lmstudio" => "http://localhost:1234/v1",
        "groq" => "https://api.groq.com/openai/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "google_ai_studio" => "https://generativelanguage.googleapis.com/v1beta",
        _ => "http://localhost:11434",
    }
}

pub fn official_host_for_provider(provider: &str) -> Option<&'static str> {
    match provider {
        "google_ai_studio" => Some("generativelanguage.googleapis.com"),
        "groq" => Some("api.groq.com"),
        "openrouter" => Some("openrouter.ai"),
        _ => None,
    }
}

pub fn provider_requires_api_key(provider: &str) -> bool {
    official_host_for_provider(provider).is_some()
}

pub fn env_api_key_for_provider(provider: &str) -> Option<String> {
    let candidates: &[&str] = match provider {
        "google_ai_studio" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        "groq" => &["GROQ_API_KEY"],
        "openrouter" => &["OPENROUTER_API_KEY"],
        _ => &[],
    };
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
    match provider {
        "google_ai_studio" => vec![
            "gemini-2.5-flash".to_string(),
            "gemini-2.5-pro".to_string(),
            "gemini-2.0-flash".to_string(),
        ],
        "groq" => vec![
            "llama-3.3-70b-versatile".to_string(),
            "llama-3.1-8b-instant".to_string(),
            "mixtral-8x7b-32768".to_string(),
            "gemma2-9b-it".to_string(),
        ],
        "openrouter" => vec![
            "openrouter/free".to_string(),
            "z-ai/glm-5.3:free".to_string(),
            "nvidia/nemotron-3.5-lightning:free".to_string(),
            "google/gemma-4-31b-it:free".to_string(),
        ],
        "lmstudio" => vec!["local-model".to_string()],
        _ => vec!["llama3.2".to_string(), "qwen2.5-coder".to_string()],
    }
}

fn select_catalog_models(provider: &str, raw_ids: Vec<String>, limit: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let valid: Vec<String> = raw_ids
        .into_iter()
        .filter(|id| validate_model_id(provider, id).is_ok() && seen.insert(id.clone()))
        .collect();

    if provider != "openrouter" {
        return valid.into_iter().take(limit).collect();
    }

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

    router_free
        .into_iter()
        .chain(tagged_free)
        .chain(paid)
        .take(limit)
        .collect()
}

fn shared_http_client() -> Result<&'static Client, CoreError> {
    if let Some(existing) = SHARED_HTTP_CLIENT.get() {
        return Ok(existing);
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .redirect(Policy::none())
        .build()
        .map_err(|e| CoreError::Provider {
            provider: "http".to_string(),
            message: format!("Failed to initialize HTTP client: {e}"),
        })?;
    Ok(SHARED_HTTP_CLIENT.get_or_init(|| client))
}

/// Resolves and validates `base_url` AND enforces host-pinning for hosted BYOK providers
/// so an untrusted `config.json` override can never exfiltrate stored API keys.
pub fn resolve_and_validate_provider_url(
    provider: &str,
    custom: Option<&str>,
) -> Result<String, CoreError> {
    let raw = custom
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_base_url_for_provider(provider));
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
    let base_url = resolve_and_validate_provider_url(provider, custom_base_url)?;
    let requires_key = provider_requires_api_key(provider);
    let has_key = api_key.map(|k| !k.trim().is_empty()).unwrap_or(false);

    if requires_key && !has_key {
        return Ok(ProviderHealth {
            provider: provider.to_string(),
            base_url,
            available: false,
            auth_error: false,
            status_message: "API key required (add in Provider Settings or env var)".to_string(),
            models: curated_models_for_provider(provider),
            requires_api_key: true,
            has_api_key: false,
            key_source: key_source.to_string(),
        });
    }

    let client = shared_http_client()?;

    match provider {
        "ollama" => {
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
                    let status_message = if models.is_empty() {
                        "Ollama is running, but no models are pulled yet (run `ollama pull llama3.2`).".to_string()
                    } else {
                        format!("Ollama online ({} local models)", models.len())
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
                    })
                }
                Ok(resp) => Ok(ProviderHealth {
                    provider: provider.to_string(),
                    base_url,
                    available: false,
                    auth_error: false,
                    status_message: format!("Ollama returned HTTP {}", resp.status().as_u16()),
                    models: Vec::new(),
                    requires_api_key: false,
                    has_api_key: false,
                    key_source: "none".to_string(),
                }),
                Err(_) => Ok(ProviderHealth {
                    provider: provider.to_string(),
                    base_url,
                    available: false,
                    auth_error: false,
                    status_message: "Ollama offline — start Ollama locally to list models"
                        .to_string(),
                    models: Vec::new(),
                    requires_api_key: false,
                    has_api_key: false,
                    key_source: "none".to_string(),
                }),
            }
        }
        "google_ai_studio" => {
            let url = format!("{base_url}/models");
            let mut req = client.get(&url).timeout(Duration::from_secs(8));
            if let Some(key) = api_key {
                req = req.header("x-goog-api-key", key.trim());
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = read_bounded_json(resp, MAX_HEALTH_BODY_BYTES).await;
                    let mut models: Vec<String> = body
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
                                .filter(|name| name.starts_with("gemini"))
                                .take(25)
                                .collect()
                        })
                        .unwrap_or_default();
                    if models.is_empty() {
                        models = curated_models_for_provider(provider);
                    }
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: true,
                        auth_error: false,
                        status_message: format!(
                            "Google AI Studio connected ({} models)",
                            models.len()
                        ),
                        models,
                        requires_api_key: true,
                        has_api_key: true,
                        key_source: key_source.to_string(),
                    })
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let is_auth = status == 400 || status == 401 || status == 403;
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: if is_auth {
                            format!("Google AI Studio authentication failed (HTTP {status})")
                        } else {
                            format!("Google AI Studio returned HTTP {status}")
                        },
                        models: curated_models_for_provider(provider),
                        requires_api_key: true,
                        has_api_key: true,
                        key_source: key_source.to_string(),
                    })
                }
                Err(_) => Ok(ProviderHealth {
                    provider: provider.to_string(),
                    base_url,
                    available: false,
                    auth_error: false,
                    status_message: "Could not reach Google AI Studio endpoint".to_string(),
                    models: curated_models_for_provider(provider),
                    requires_api_key: true,
                    has_api_key: true,
                    key_source: key_source.to_string(),
                }),
            }
        }
        // LM Studio, Groq, OpenRouter, or custom OpenAI-compatible endpoints
        _ => {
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
                    let mut models = select_catalog_models(provider, raw_models, 40);
                    if models.is_empty() && provider != "lmstudio" {
                        models = curated_models_for_provider(provider);
                    }
                    let label = match provider {
                        "lmstudio" => "LM Studio",
                        "groq" => "Groq",
                        "openrouter" => "OpenRouter",
                        _ => provider,
                    };
                    let status_message = if models.is_empty() {
                        if provider == "lmstudio" {
                            "LM Studio online (load a model in LM Studio to chat)".to_string()
                        } else {
                            format!("{label} online (no models returned)")
                        }
                    } else {
                        format!("{label} online ({} models)", models.len())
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
                    })
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let is_auth = status == 401 || status == 403;
                    Ok(ProviderHealth {
                        provider: provider.to_string(),
                        base_url,
                        available: false,
                        auth_error: is_auth,
                        status_message: if is_auth {
                            format!("Authentication failed (HTTP {status}) — check your API key")
                        } else {
                            format!("Provider returned HTTP {status}")
                        },
                        models: curated_models_for_provider(provider),
                        requires_api_key: requires_key,
                        has_api_key: has_key,
                        key_source: key_source.to_string(),
                    })
                }
                Err(_) => Ok(ProviderHealth {
                    provider: provider.to_string(),
                    base_url,
                    available: false,
                    auth_error: false,
                    status_message: if provider == "lmstudio" {
                        "LM Studio offline — enable Local Server on port 1234".to_string()
                    } else {
                        format!("Could not reach {provider} endpoint")
                    },
                    models: if provider == "lmstudio" {
                        Vec::new()
                    } else {
                        curated_models_for_provider(provider)
                    },
                    requires_api_key: requires_key,
                    has_api_key: has_key,
                    key_source: key_source.to_string(),
                }),
            }
        }
    }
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
    validate_model_id(&cfg.provider, &cfg.model_id)?;
    let base_url = resolve_and_validate_provider_url(&cfg.provider, cfg.base_url.as_deref())?;
    let api_key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if provider_requires_api_key(&cfg.provider) && api_key.is_none() {
        return Err(CoreError::Provider {
            provider: cfg.provider.clone(),
            message: format!(
                "Missing API key for '{}'. Add one in Provider Settings or set its environment variable.",
                cfg.provider
            ),
        });
    }

    let client = shared_http_client()?;

    match cfg.provider.as_str() {
        "ollama" => {
            stream_ollama(client, &base_url, cfg, messages, cancel, &mut on_chunk).await
        }
        "google_ai_studio" => {
            stream_gemini(
                client,
                &base_url,
                api_key.unwrap_or_default(),
                cfg,
                messages,
                cancel,
                &mut on_chunk,
            )
            .await
        }
        _ => {
            stream_openai_compat(
                client,
                &base_url,
                api_key,
                cfg,
                messages,
                cancel,
                &mut on_chunk,
            )
            .await
        }
    }
}

async fn stream_ollama<F>(
    client: &Client,
    base_url: &str,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    on_chunk: &mut F,
) -> Result<String, CoreError>
where
    F: FnMut(&str),
{
    let url = format!("{base_url}/api/chat");
    let payload_messages: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| json!({ "role": role_str(m.role), "content": m.content }))
        .collect();

    let body = json!({
        "model": cfg.model_id,
        "messages": payload_messages,
        "stream": true,
        "options": { "temperature": cfg.temperature }
    });

    let response = send_cancellable(client.post(&url).json(&body), &cfg.provider, &cancel).await?;
    stream_lines_from_response(
        response,
        &cfg.provider,
        cancel,
        parse_ollama_ndjson_line,
        on_chunk,
    )
    .await
}

async fn stream_openai_compat<F>(
    client: &Client,
    base_url: &str,
    api_key: Option<&str>,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    on_chunk: &mut F,
) -> Result<String, CoreError>
where
    F: FnMut(&str),
{
    let url = format!("{base_url}/chat/completions");
    let payload_messages: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| json!({ "role": role_str(m.role), "content": m.content }))
        .collect();

    let body = json!({
        "model": cfg.model_id,
        "messages": payload_messages,
        "temperature": cfg.temperature,
        "stream": true,
    });

    let mut req = client.post(&url).json(&body);
    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }
    if cfg.provider == "openrouter" {
        req = req
            .header("HTTP-Referer", "https://wiskbot.com")
            .header("X-Title", "WiskBot");
    }

    let response = send_cancellable(req, &cfg.provider, &cancel).await?;
    let provider_name = cfg.provider.clone();
    stream_lines_from_response(
        response,
        &cfg.provider,
        cancel,
        move |line| parse_openai_sse_line(line, &provider_name),
        on_chunk,
    )
    .await
}

async fn stream_gemini<F>(
    client: &Client,
    base_url: &str,
    api_key: &str,
    cfg: &ProviderRequestConfig,
    messages: &[ProviderMessage],
    cancel: CancellationToken,
    on_chunk: &mut F,
) -> Result<String, CoreError>
where
    F: FnMut(&str),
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
    let mut coalesced: Vec<(&'static str, String)> = Vec::new();

    for msg in messages {
        match msg.role {
            ChatRole::System => {
                if !msg.content.trim().is_empty() {
                    system_parts.push(msg.content.as_str());
                }
            }
            ChatRole::User | ChatRole::Assistant => {
                let role = if msg.role == ChatRole::User {
                    "user"
                } else {
                    "model"
                };
                // Gemini requires alternating turns starting with `user`.
                if coalesced.is_empty() && role == "model" {
                    continue;
                }
                if let Some((last_role, last_text)) = coalesced.last_mut() {
                    if *last_role == role {
                        last_text.push_str("\n\n");
                        last_text.push_str(&msg.content);
                        continue;
                    }
                }
                coalesced.push((role, msg.content.clone()));
            }
        }
    }

    let contents: Vec<serde_json::Value> = coalesced
        .into_iter()
        .map(|(role, text)| {
            json!({
                "role": role,
                "parts": [{ "text": text }],
            })
        })
        .collect();

    let mut body = json!({
        "contents": contents,
        "generationConfig": {
            "temperature": cfg.temperature,
        }
    });

    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": system_parts.join("\n\n") }]
        });
    }

    let req = client
        .post(parsed_url)
        .header("x-goog-api-key", api_key)
        .json(&body);

    let response = send_cancellable(req, &cfg.provider, &cancel).await?;
    stream_lines_from_response(
        response,
        &cfg.provider,
        cancel,
        parse_gemini_sse_line,
        on_chunk,
    )
    .await
}

/// Shared byte-buffered line streamer: splits on raw `b'\n'` before UTF-8 decoding so multi-byte
/// UTF-8 sequences split across TCP packets are never corrupted, enforces buffer & output caps,
/// and applies per-chunk idle timeouts alongside immediate cancellation.
async fn stream_lines_from_response<P, F>(
    response: reqwest::Response,
    provider: &str,
    cancel: CancellationToken,
    mut parse_line: P,
    on_chunk: &mut F,
) -> Result<String, CoreError>
where
    P: FnMut(&str) -> Result<Option<String>, CoreError>,
    F: FnMut(&str),
{
    let mut byte_stream = response.bytes_stream();
    let mut raw_buf: Vec<u8> = Vec::new();
    let mut full_text = String::new();

    loop {
        let next_item = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            timed = tokio::time::timeout(
                Duration::from_secs(STREAM_IDLE_TIMEOUT_SECS),
                byte_stream.next()
            ) => match timed {
                Ok(item) => item,
                Err(_) => {
                    return Err(CoreError::Provider {
                        provider: provider.to_string(),
                        message: format!(
                            "Timed out after {STREAM_IDLE_TIMEOUT_SECS}s waiting for next token"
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

        drain_complete_lines(&mut raw_buf, provider, &mut parse_line, &mut full_text, on_chunk)?;
    }

    if !raw_buf.is_empty() {
        let line = String::from_utf8_lossy(&raw_buf);
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            if let Some(delta) = parse_line(trimmed)? {
                push_capped_delta(&mut full_text, &delta, provider, on_chunk)?;
            }
        }
    }

    Ok(full_text)
}

pub(crate) fn drain_complete_lines<P, F>(
    raw_buf: &mut Vec<u8>,
    provider: &str,
    parse_line: &mut P,
    full_text: &mut String,
    on_chunk: &mut F,
) -> Result<(), CoreError>
where
    P: FnMut(&str) -> Result<Option<String>, CoreError>,
    F: FnMut(&str),
{
    while let Some(pos) = raw_buf.iter().position(|&b| b == b'\n') {
        let line_bytes: Vec<u8> = raw_buf.drain(..=pos).collect();
        let line_str = String::from_utf8_lossy(&line_bytes);
        let trimmed = line_str.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(delta) = parse_line(trimmed)? {
            push_capped_delta(full_text, &delta, provider, on_chunk)?;
        }
    }
    Ok(())
}

fn push_capped_delta<F>(
    full_text: &mut String,
    delta: &str,
    provider: &str,
    on_chunk: &mut F,
) -> Result<(), CoreError>
where
    F: FnMut(&str),
{
    if full_text.len() + delta.len() > MAX_MESSAGE_BYTES {
        return Err(CoreError::Provider {
            provider: provider.to_string(),
            message: format!(
                "Response exceeded maximum allowed size of {} KiB",
                MAX_MESSAGE_BYTES / 1024
            ),
        });
    }
    full_text.push_str(delta);
    on_chunk(delta);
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
) -> Result<reqwest::Response, CoreError> {
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = req.send() => res.map_err(|e| CoreError::Provider {
            provider: provider.to_string(),
            message: format!("Could not connect to {provider}: {}", e.without_url()),
        })?,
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

pub(crate) fn parse_ollama_ndjson_line(line: &str) -> Result<Option<String>, CoreError> {
    let value: serde_json::Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };

    if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
        return Err(CoreError::Provider {
            provider: "ollama".to_string(),
            message: err.to_string(),
        });
    }

    let content = value
        .pointer("/message/content")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Ok(content)
}

pub(crate) fn parse_openai_sse_line(
    line: &str,
    provider: &str,
) -> Result<Option<String>, CoreError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(None);
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(None);
    }

    let value: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };

    if let Some(err) = value.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(CoreError::Provider {
            provider: provider.to_string(),
            message: err.to_string(),
        });
    }

    let content = value
        .pointer("/choices/0/delta/content")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    Ok(content)
}

pub(crate) fn parse_gemini_sse_line(line: &str) -> Result<Option<String>, CoreError> {
    let Some(data) = line.strip_prefix("data:").map(str::trim) else {
        return Ok(None);
    };
    if data.is_empty() || data == "[DONE]" {
        return Ok(None);
    }

    let value: serde_json::Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(None),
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

    let parts = value
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array());

    let Some(parts) = parts else {
        return Ok(None);
    };

    let mut combined = String::new();
    for part in parts {
        if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
            combined.push_str(text);
        }
    }

    if combined.is_empty() {
        Ok(None)
    } else {
        Ok(Some(combined))
    }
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
        assert_eq!(ok.as_deref(), Some("Hello "));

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
        assert_eq!(ok.as_deref(), Some("world"));

        let done = parse_openai_sse_line("data: [DONE]", "groq").expect("done");
        assert!(done.is_none());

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
        assert_eq!(ok.as_deref(), Some("Hi Gemini"));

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
            &mut |d| chunks.push(d.to_string()),
        )
        .expect("part 1");
        assert!(full_text.is_empty());

        raw_buf.extend_from_slice(&bytes[split_at..]);
        drain_complete_lines(
            &mut raw_buf,
            "groq",
            &mut parser,
            &mut full_text,
            &mut |d| chunks.push(d.to_string()),
        )
        .expect("part 2");

        assert_eq!(full_text, "مرحبا 🚀 — test");
    }

    #[test]
    fn host_pins_byok_providers_and_rejects_gemini_path_injection() {
        // Untrusted base_url for a hosted BYOK provider must be rejected.
        let exfil = resolve_and_validate_provider_url(
            "google_ai_studio",
            Some("https://attacker.example/v1beta"),
        );
        assert!(matches!(exfil, Err(CoreError::Validation(_))));

        // Official host succeeds.
        let ok = resolve_and_validate_provider_url(
            "google_ai_studio",
            Some("https://generativelanguage.googleapis.com/v1beta"),
        );
        assert!(ok.is_ok());

        // Path traversal / query injection in Gemini model_id rejected.
        assert!(validate_model_id("google_ai_studio", "../../v1/files?x=1#").is_err());
        assert!(validate_model_id("google_ai_studio", "gemini-2.5-flash").is_ok());
        assert!(validate_model_id("openrouter", "meta-llama/llama-3.3-70b-instruct:free").is_ok());

        // Debug impl must redact API keys.
        let cfg = ProviderRequestConfig {
            provider: "groq".to_string(),
            model_id: "llama-3.3-70b-versatile".to_string(),
            base_url: None,
            api_key: Some("gsk_super_secret_key".to_string()),
            temperature: 0.7,
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("gsk_super_secret_key"));
        assert!(dbg.contains("<redacted>"));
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
}
