use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::acp::{is_acp_provider, validate_acp_override, AcpAgentOverride};
use crate::error::CoreError;
use crate::models::{now_rfc3339, CURRENT_SCHEMA_VERSION};
use crate::providers::{
    category_for_provider, is_builtin_provider, resolve_and_validate_provider_url,
    ProviderApiFormat, ProviderCategory,
};
use crate::storage::{
    ensure_dir, read_optional_string_bounded, with_file_lock, write_string_safely,
};
use crate::validation::{validate_base_url, validate_model_id, validate_single_line_field};

pub const PROVIDERS_FILE: &str = "providers.json";
const PROVIDERS_LOCK_FILE: &str = ".providers.lock";
const MAX_PROVIDERS_FILE_BYTES: usize = 512 * 1024;
const MAX_PROVIDER_ID_LEN: usize = 48;
const MAX_CUSTOM_PROVIDERS: usize = 64;
const MAX_CUSTOM_MODELS: usize = 64;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomProviderConfig {
    pub id: String,
    pub name: String,
    pub api_format: ProviderApiFormat,
    pub base_url: String,
    pub default_model: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub requires_api_key: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Cloud-only workspace default model stored in `providers.json` (never holds credentials).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceDefaultModel {
    pub provider: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvidersFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub local_base_urls: HashMap<String, String>,
    #[serde(default)]
    pub custom_providers: Vec<CustomProviderConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<WorkspaceDefaultModel>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub acp_agents: HashMap<String, AcpAgentOverride>,
}

impl Default for ProvidersFile {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            local_base_urls: HashMap::new(),
            custom_providers: Vec::new(),
            default_model: None,
            acp_agents: HashMap::new(),
        }
    }
}

/// Validates that a workspace default model points to a cloud (non-loopback) provider.
/// Enforced in shared Rust so both desktop IPC and hand-edited daemon `providers.json` obey it.
pub fn validate_cloud_workspace_default(
    data: &ProvidersFile,
    def: &WorkspaceDefaultModel,
) -> Result<WorkspaceDefaultModel, CoreError> {
    let provider = def.provider.trim();
    let model_id = def.model_id.trim();
    if provider.is_empty() {
        return Err(CoreError::Validation(
            "Workspace default provider cannot be empty.".to_string(),
        ));
    }
    if matches!(provider, "ollama" | "lmstudio") {
        return Err(CoreError::Validation(
            "Workspace default must be a cloud provider. Choose Ollama or LM Studio on individual bots instead.".to_string(),
        ));
    }
    validate_model_id(provider, model_id)?;

    let raw_override = def
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let normalized_base = if let Some(custom) = data.custom_providers.iter().find(|p| p.id == provider) {
        let eff = raw_override.unwrap_or(custom.base_url.as_str());
        validate_base_url(eff)?;
        let validated = eff.to_string();
        if crate::routing::is_loopback_endpoint(&validated) {
            return Err(CoreError::Validation(
                "Workspace default must be a cloud provider (non-localhost endpoint). Choose local endpoints on individual bots instead.".to_string(),
            ));
        }
        raw_override.map(|_| validated)
    } else if is_builtin_provider(provider) {
        if category_for_provider(provider) != ProviderCategory::Cloud {
            return Err(CoreError::Validation(
                "Workspace default must be a cloud provider. Choose Ollama or LM Studio on individual bots instead.".to_string(),
            ));
        }
        if let Some(url) = raw_override {
            let validated = resolve_and_validate_provider_url(provider, Some(url))?;
            if crate::routing::is_loopback_endpoint(&validated) {
                return Err(CoreError::Validation(
                    "Workspace default must use a non-localhost cloud endpoint.".to_string(),
                ));
            }
            Some(validated)
        } else {
            None
        }
    } else {
        return Err(CoreError::Validation(format!(
            "Unsupported workspace default provider '{provider}'."
        )));
    };

    Ok(WorkspaceDefaultModel {
        provider: provider.to_string(),
        model_id: model_id.to_string(),
        base_url: normalized_base,
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertCustomProviderRequest {
    pub id: Option<String>,
    pub name: String,
    pub api_format: ProviderApiFormat,
    pub base_url: String,
    pub default_model: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub requires_api_key: bool,
}

#[derive(Debug, Clone)]
pub struct ProviderStore {
    data_dir: PathBuf,
    file_path: PathBuf,
    lock_path: PathBuf,
}

impl ProviderStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let file_path = data_dir.join(PROVIDERS_FILE);
        let lock_path = data_dir.join(PROVIDERS_LOCK_FILE);
        Self {
            data_dir,
            file_path,
            lock_path,
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn load(&self) -> Result<ProvidersFile, CoreError> {
        let Some(raw) = read_optional_string_bounded(&self.file_path, MAX_PROVIDERS_FILE_BYTES)?
        else {
            return Ok(ProvidersFile::default());
        };
        if raw.trim().is_empty() {
            return Ok(ProvidersFile::default());
        }
        serde_json::from_str::<ProvidersFile>(&raw).map_err(|e| CoreError::InvalidJson {
            file: PROVIDERS_FILE.to_string(),
            message: e.to_string(),
        })
    }

    fn write_file_unlocked(&self, data: &ProvidersFile) -> Result<(), CoreError> {
        ensure_dir(&self.data_dir)?;
        let json = serde_json::to_string_pretty(data).map_err(|e| CoreError::InvalidJson {
            file: PROVIDERS_FILE.to_string(),
            message: e.to_string(),
        })?;
        write_string_safely(&self.file_path, &format!("{json}\n"))
    }

    pub fn get_custom_provider(&self, id: &str) -> Result<Option<CustomProviderConfig>, CoreError> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let data = self.load()?;
        Ok(data
            .custom_providers
            .into_iter()
            .find(|p| p.id == trimmed))
    }

    pub fn local_base_url(&self, provider: &str) -> Result<Option<String>, CoreError> {
        let data = self.load()?;
        Ok(data
            .local_base_urls
            .get(provider.trim())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }

    pub fn default_model(&self) -> Result<Option<WorkspaceDefaultModel>, CoreError> {
        Ok(self.load()?.default_model)
    }

    pub fn acp_agent_overrides(&self) -> Result<HashMap<String, AcpAgentOverride>, CoreError> {
        Ok(self.load()?.acp_agents)
    }

    pub fn acp_agent_override(&self, provider: &str) -> Result<Option<AcpAgentOverride>, CoreError> {
        Ok(self.load()?.acp_agents.get(provider.trim()).cloned())
    }

    pub fn set_acp_agent_override(
        &self,
        provider: &str,
        next: Option<AcpAgentOverride>,
    ) -> Result<Option<AcpAgentOverride>, CoreError> {
        let provider_clean = provider.trim();
        if !is_acp_provider(provider_clean) {
            return Err(CoreError::Validation(format!(
                "Unsupported ACP provider '{provider_clean}'."
            )));
        }
        let validated = match next {
            Some(cfg) => Some(validate_acp_override(&cfg)?),
            None => None,
        };
        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            match validated.clone() {
                Some(cfg) => {
                    data.acp_agents.insert(provider_clean.to_string(), cfg);
                }
                None => {
                    data.acp_agents.remove(provider_clean);
                }
            }
            self.write_file_unlocked(&data)?;
            Ok(validated)
        })
    }

    pub fn set_default_model(
        &self,
        next: Option<WorkspaceDefaultModel>,
    ) -> Result<Option<WorkspaceDefaultModel>, CoreError> {
        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let normalized = match next {
                Some(def) => Some(validate_cloud_workspace_default(&data, &def)?),
                None => None,
            };
            data.default_model = normalized.clone();
            self.write_file_unlocked(&data)?;
            Ok(normalized)
        })
    }

    pub fn set_local_base_url(
        &self,
        provider: &str,
        base_url: Option<&str>,
    ) -> Result<(), CoreError> {
        let provider_clean = provider.trim();
        if !matches!(provider_clean, "ollama" | "lmstudio") {
            return Err(CoreError::Validation(format!(
                "Custom endpoint URL overrides are only saved for local runners (not '{provider_clean}')"
            )));
        }

        let next_url = match base_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url) => Some(resolve_and_validate_provider_url(provider_clean, Some(url))?),
            None => None,
        };

        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            match next_url.as_deref() {
                Some(url) => {
                    data.local_base_urls
                        .insert(provider_clean.to_string(), url.to_string());
                }
                None => {
                    data.local_base_urls.remove(provider_clean);
                }
            }
            self.write_file_unlocked(&data)
        })
    }

    pub fn upsert_custom_provider(
        &self,
        req: UpsertCustomProviderRequest,
    ) -> Result<CustomProviderConfig, CoreError> {
        validate_single_line_field("Provider name", &req.name, 1, 80)?;
        let name = req.name.trim().to_string();

        if !matches!(
            req.api_format,
            ProviderApiFormat::Openai | ProviderApiFormat::Anthropic
        ) {
            return Err(CoreError::Validation(
                "Custom providers must use either OpenAI-compatible or Anthropic-compatible format"
                    .to_string(),
            ));
        }

        let raw_url = req.base_url.trim();
        if raw_url.is_empty() {
            return Err(CoreError::Validation(
                "Base URL is required for custom providers".to_string(),
            ));
        }
        validate_base_url(raw_url)?;
        let base_url = raw_url.trim_end_matches('/').to_string();

        let default_model = req.default_model.trim().to_string();
        validate_model_id("custom", &default_model)?;

        let mut models = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(default_model.clone());
        models.push(default_model.clone());

        for candidate in req.models {
            let trimmed = candidate.trim();
            if trimmed.is_empty() {
                continue;
            }
            validate_model_id("custom", trimmed)?;
            if seen.insert(trimmed.to_string()) {
                models.push(trimmed.to_string());
                if models.len() >= MAX_CUSTOM_MODELS {
                    break;
                }
            }
        }

        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let now = now_rfc3339();

            let requested_id = req
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let final_id = if let Some(explicit_id) = requested_id {
                validate_custom_provider_id(explicit_id)?;
                explicit_id.to_string()
            } else {
                generate_unique_custom_provider_id(&name, &data.custom_providers)
            };

            if let Some(existing) = data
                .custom_providers
                .iter_mut()
                .find(|item| item.id == final_id)
            {
                existing.name = name;
                existing.api_format = req.api_format;
                existing.base_url = base_url;
                existing.default_model = default_model;
                existing.models = models;
                existing.requires_api_key = req.requires_api_key;
                existing.updated_at = now;
                let updated = existing.clone();
                self.write_file_unlocked(&data)?;
                return Ok(updated);
            }

            if data.custom_providers.len() >= MAX_CUSTOM_PROVIDERS {
                return Err(CoreError::Validation(format!(
                    "Maximum of {MAX_CUSTOM_PROVIDERS} custom providers reached"
                )));
            }

            let created = CustomProviderConfig {
                id: final_id,
                name,
                api_format: req.api_format,
                base_url,
                default_model,
                models,
                requires_api_key: req.requires_api_key,
                created_at: now.clone(),
                updated_at: now,
            };
            data.custom_providers.push(created.clone());
            self.write_file_unlocked(&data)?;
            Ok(created)
        })
    }

    pub fn delete_custom_provider(&self, id: &str) -> Result<bool, CoreError> {
        let trimmed = id.trim();
        validate_custom_provider_id(trimmed)?;

        with_file_lock(&self.lock_path, || {
            let mut data = self.load()?;
            let before = data.custom_providers.len();
            data.custom_providers.retain(|p| p.id != trimmed);
            let removed = data.custom_providers.len() != before;
            if removed {
                self.write_file_unlocked(&data)?;
            }
            Ok(removed)
        })
    }
}

/// Validates a custom provider ID (safe ASCII slug, cannot collide with built-in provider IDs).
pub fn validate_custom_provider_id(id: &str) -> Result<(), CoreError> {
    if id.is_empty() {
        return Err(CoreError::Validation("Provider ID cannot be empty".to_string()));
    }
    if id.len() > MAX_PROVIDER_ID_LEN {
        return Err(CoreError::Validation(format!(
            "Provider ID must be at most {MAX_PROVIDER_ID_LEN} characters"
        )));
    }
    if id == "." || id == ".." || id.contains("..") || id.contains('/') || id.contains('\\') {
        return Err(CoreError::Validation(
            "Provider ID cannot contain path separators or traversal segments".to_string(),
        ));
    }
    let Some(first) = id.chars().next() else {
        return Err(CoreError::Validation("Provider ID cannot be empty".to_string()));
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(CoreError::Validation(
            "Provider ID must start with a lowercase letter or digit".to_string(),
        ));
    }
    if id.ends_with('-') || id.ends_with('_') {
        return Err(CoreError::Validation(
            "Provider ID cannot end with '-' or '_'".to_string(),
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CoreError::Validation(
            "Provider ID may only contain lowercase letters, digits, '-', and '_'".to_string(),
        ));
    }
    if WINDOWS_RESERVED_NAMES.contains(&id) {
        return Err(CoreError::Validation(
            "Provider ID uses a reserved OS filename".to_string(),
        ));
    }
    if is_builtin_provider(id) {
        return Err(CoreError::Validation(format!(
            "Provider ID '{id}' is reserved for a built-in provider"
        )));
    }
    Ok(())
}

fn generate_unique_custom_provider_id(name: &str, existing: &[CustomProviderConfig]) -> String {
    let mut slug = String::new();
    let mut last_was_sep = false;

    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            last_was_sep = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !slug.is_empty() && !last_was_sep
        {
            slug.push('-');
            last_was_sep = true;
        }
        if slug.len() >= 36 {
            break;
        }
    }

    let mut base = slug.trim_matches(|c| c == '-' || c == '_').to_string();
    if base.is_empty() || WINDOWS_RESERVED_NAMES.contains(&base.as_str()) {
        base = "custom-provider".to_string();
    } else if is_builtin_provider(&base) {
        base = format!("custom-{base}");
    }

    let taken: HashSet<&str> = existing.iter().map(|p| p.id.as_str()).collect();
    if !taken.contains(base.as_str()) && validate_custom_provider_id(&base).is_ok() {
        return base;
    }

    for n in 2..=999 {
        let candidate = format!("{base}-{n}");
        if !taken.contains(candidate.as_str()) && validate_custom_provider_id(&candidate).is_ok() {
            return candidate;
        }
    }

    format!("custom-{}", existing.len() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn custom_provider_crud_persists_without_secrets_and_blocks_builtin_collisions() {
        let dir = tempdir().expect("tempdir");
        let store = ProviderStore::new(dir.path().to_path_buf());

        let created = store
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: None,
                name: "OpenAI".to_string(),
                api_format: ProviderApiFormat::Openai,
                base_url: "https://my-gateway.example/v1/".to_string(),
                default_model: "gpt-4.1-mini".to_string(),
                models: vec!["gpt-4.1-mini".to_string(), "gpt-4.1".to_string()],
                requires_api_key: true,
            })
            .expect("create custom provider");

        assert_eq!(created.id, "custom-openai");
        assert_eq!(created.base_url, "https://my-gateway.example/v1");
        assert_eq!(created.models, vec!["gpt-4.1-mini", "gpt-4.1"]);

        // Updating preserves created_at and updates fields cleanly.
        let updated = store
            .upsert_custom_provider(UpsertCustomProviderRequest {
                id: Some(created.id.clone()),
                name: "My Claude Proxy".to_string(),
                api_format: ProviderApiFormat::Anthropic,
                base_url: "http://127.0.0.1:8080/v1".to_string(),
                default_model: "claude-sonnet-4-5-20250929".to_string(),
                models: vec!["claude-haiku-4-5-20251001".to_string()],
                requires_api_key: false,
            })
            .expect("update");
        assert_eq!(updated.id, "custom-openai");
        assert_eq!(updated.created_at, created.created_at);
        assert_eq!(updated.api_format, ProviderApiFormat::Anthropic);
        assert_eq!(
            updated.models,
            vec!["claude-sonnet-4-5-20250929", "claude-haiku-4-5-20251001"]
        );

        // Collision with built-in provider ID rejected when explicitly passed.
        let collision = store.upsert_custom_provider(UpsertCustomProviderRequest {
            id: Some("anthropic".to_string()),
            name: "Spoof".to_string(),
            api_format: ProviderApiFormat::Anthropic,
            base_url: "https://evil.example/v1".to_string(),
            default_model: "claude-sonnet-4-5-20250929".to_string(),
            models: vec![],
            requires_api_key: true,
        });
        assert!(matches!(collision, Err(CoreError::Validation(_))));

        // Local base URL persistence works and rejects non-local providers.
        store
            .set_local_base_url("ollama", Some("http://127.0.0.1:11435/"))
            .expect("save local override");
        assert_eq!(
            store.local_base_url("ollama").expect("read override").as_deref(),
            Some("http://127.0.0.1:11435")
        );
        assert!(store
            .set_local_base_url("openai", Some("https://evil.example/v1"))
            .is_err());

        assert!(store.delete_custom_provider(&updated.id).expect("delete"));
        assert!(store.get_custom_provider(&updated.id).expect("get").is_none());
    }
}
