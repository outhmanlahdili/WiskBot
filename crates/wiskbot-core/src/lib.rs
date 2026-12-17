pub mod context;
pub mod error;
pub mod history;
pub mod models;
pub mod presets;
pub mod providers;
pub mod storage;
pub mod validation;

pub use context::{
    build_system_prompt, compute_context_budget, estimate_tokens, prepare_context_messages,
    ContextBudget, PreparedContext,
};
pub use error::{CoreError, ErrorPayload};
pub use history::{ChatMessage, ChatRole, HISTORY_FILE};
pub use models::{
    BotConfig, BotDetails, BotLoadStatus, BotSummary, CreateBotRequest, ExecutionTarget,
    ModelSettings, PermissionMode, RoutineConfig, ScheduleConfig, SeedReport, ToolPermissions,
    UpdateBotConfigRequest, WorkspaceInfo,
};
pub use providers::{
    check_provider_health, default_base_url_for_provider, env_api_key_for_provider,
    official_host_for_provider, provider_requires_api_key, resolve_and_validate_provider_url,
    stream_chat, ProviderHealth, ProviderMessage, ProviderRequestConfig, KNOWN_PROVIDERS,
};
pub use storage::BotStore;
pub use validation::{sanitize_bot_id, validate_base_url, validate_bot_id, validate_model_id};
