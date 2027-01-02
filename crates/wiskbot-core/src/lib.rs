pub mod acp;
pub mod deliverables;
pub mod run_state;
pub mod rooms;
pub mod workflows;
pub mod scheduler;
mod runner;
pub mod approvals;
pub mod audit;
pub mod browser;
pub mod computer;
pub mod context;
pub mod daemon;
pub mod desktop_sandbox;
pub mod egress_proxy;
pub mod error;
pub mod history;
pub mod mcp;
mod memory;
pub mod models;
pub mod onboarding;
pub mod organizer;
pub mod presets;
pub mod provider_store;
pub mod providers;
pub mod routing;
pub mod schedule;
pub mod storage;
pub mod sandbox;
pub mod telegram;
pub mod tools;
pub mod validation;
pub mod web;
pub mod web_proxy;

pub use acp::{
    acp_preset, check_acp_health, classify_acp_permission_request, detect_acp_agents,
    format_acp_prompt_text, is_acp_provider, resolve_executable, run_acp_prompt,
    select_acp_option_id, validate_acp_endpoint, validate_acp_override, AcpAgentOverride,
    AcpAgentStatus, AcpApprovalFuture, AcpPermissionDecision, AcpPermissionOption,
    AcpPermissionRequest, AcpPolicyVerdict, AcpPresetSpec, AcpRunResult, AcpToolEvent,
    AcpTurnCallbacks, HeadlessAcpCallbacks, ACP_CLAUDE_ID, ACP_CODEX_ID, ACP_GEMINI_ID,
    ACP_OPENCODE_ID, ACP_PRESETS, ACP_PROTOCOL_VERSION,
};
pub use approvals::{
    validate_request_id, QueuedApproval, QueuedApprovalStatus, PENDING_APPROVALS_FILE,
};
pub use audit::{AuditEntry, AUDIT_FILE};
pub use browser::{detect_local_browser, execute_web_browse, LocalBrowserInfo};
pub use computer::{ComputerAction, DESKTOP_HEIGHT, DESKTOP_WIDTH};
pub use context::{
    build_system_prompt, compute_context_budget, estimate_tokens, prepare_chat, prepare_context_messages,
    ContextBudget, PreparedContext,
};
pub use daemon::{
    bot_config_sync_hash, constant_time_eq, generate_daemon_token,
    read_daemon_connection_config, read_daemon_runtime_info, read_daemon_token_file,
    read_sync_state, remove_daemon_runtime_info, remove_daemon_runtime_info_if_pid, sha256_hex,
    validate_bearer_header, validate_daemon_token, validate_remote_daemon_url,
    write_daemon_connection_config, write_daemon_runtime_info, write_daemon_token_file,
    write_sync_state, BotSyncCursor, BotSyncPullResponse, BotSyncPushRequest, BotSyncPushResponse,
    DaemonBotStatus, DaemonConnectionConfig, DaemonConnectionMode, DaemonConnectionSummary,
    DaemonHealthResponse, DaemonRoutineStatus, DaemonRuntimeInfo, DaemonStatusResponse,
    ResolveQueuedApprovalRequest, ResolveQueuedApprovalResponse, ScheduleValidationResult,
    SyncBotMeta, SyncConflict, SyncReport, SyncState, TriggerRunRequest, TriggerRunResponse,
    DAEMON_BIND_ENV, DAEMON_CONNECTION_FILE, DAEMON_KEYRING_ACCOUNT, DAEMON_KEYRING_SERVICE,
    DAEMON_PORT_ENV, DAEMON_REMOTE_KEYRING_ACCOUNT, DAEMON_REMOTE_TOKEN_ENV, DAEMON_RUNTIME_FILE,
    DAEMON_SYNC_STATE_FILE, DAEMON_TOKEN_ENV, DAEMON_TOKEN_FILE, DEFAULT_AUTO_SYNC_SECS,
    DEFAULT_DAEMON_HOST, DEFAULT_DAEMON_PORT,
};
pub use error::{CoreError, ErrorPayload};
pub use history::{ChatMessage, ChatRole, HISTORY_FILE};
pub use mcp::{
    find_legacy_secret_env_keys, is_secret_env_key, mcp_qualified_tool_name,
    parse_mcp_qualified_name, validate_mcp_env_key_name, validate_mcp_http_url,
    validate_mcp_server_id, McpManager, McpServerConfig, McpServerTestResult, McpServersFile,
    McpStore, McpToolAnnotations, McpToolInfo, McpTransport, UpsertMcpServerRequest,
    MCP_BEARER_TOKEN_KEY, MCP_PROTOCOL_FALLBACK_VERSION, MCP_PROTOCOL_VERSION, MCP_SERVERS_FILE,
};
pub use models::{
    now_rfc3339, BotConfig, BotDetails, BotLoadStatus, BotSummary, CreateBotRequest,
    ExecutionTarget, ModelCapabilityProfile, ModelCapabilityTier, ModelSettings, PermissionMode,
    ReasoningEffort, RoutineConfig, ScheduleConfig, SeedReport, ToolPermissions,
    UpdateBotConfigRequest, WorkspaceInfo,
};
pub use provider_store::{
    validate_cloud_workspace_default, validate_custom_provider_id, CustomProviderConfig,
    ProviderStore, ProvidersFile, UpsertCustomProviderRequest, WorkspaceDefaultModel,
    PROVIDERS_FILE,
};
pub use providers::{
    api_format_for_provider, builtin_provider_spec, category_for_provider,
    check_provider_health, check_provider_health_with_options, curated_models_for_provider,
    default_base_url_for_provider, default_model_for_provider, display_name_for_provider,
    env_api_key_for_provider, is_builtin_provider, is_model_unavailable_chat_error,
    official_host_for_provider, provider_env_vars, provider_requires_api_key,
    resolve_and_validate_provider_url, stream_chat, stream_chat_turn, stream_chat_with_events,
    verify_chat_model_candidates, BuiltinProviderSpec, CloudModelVerificationResult,
    ProviderApiFormat, ProviderCategory, ProviderHealth, ProviderImage, ProviderMessage,
    ProviderRequestConfig, StreamDelta, StreamResult, KNOWN_PROVIDERS, MAX_ONBOARDING_MODEL_PROBES,
};
pub use routing::{
    classify_route_transport, is_loopback_endpoint, resolve_bot_effective_routing,
    resolve_model_route, resolve_provider_request, resolve_workspace_default_route,
    route_binding_json, BotEffectiveRouting, EffectiveRouteSummary, ModelOverride,
    PinnedModelRoute, ResolvedRouteStatus, RouteSource, RouteTransport,
};
pub use schedule::{
    describe_schedule, is_routine_due, next_run_after, parse_schedule_expr, validate_routine,
    CronSpec, ParsedSchedule,
};
pub use storage::BotStore;
pub use telegram::{
    approval_callback_tag, build_approval_callback_data, build_approval_inline_keyboard,
    format_approval_message, is_authorized_telegram_sender, parse_approval_callback_data,
    sanitize_telegram_error, truncate_telegram_text, validate_telegram_config,
    validate_telegram_token, verify_approval_callback_tag, TelegramBotInfo, TelegramBridgeConfig,
    TelegramBridgeStore, TelegramBridgeSummary, TelegramCallbackQuery, TelegramChat,
    TelegramClient, TelegramMessage, TelegramTestResult, TelegramUpdate, TelegramUser,
    DEFAULT_TELEGRAM_API_BASE, MAX_ALLOWED_USERS, MAX_NOTIFIED_IDS, MAX_REPLY_CHARS,
    TELEGRAM_BRIDGE_FILE, TELEGRAM_KEYRING_ACCOUNT, TELEGRAM_TOKEN_ENV,
};
pub use tools::{
    builtin_tool_specs, builtin_tool_specs_for_profile, evaluate_tool_policy,
    evaluate_tool_policy_with_task, execute_command_tool, execute_sync_tool,
    execute_sync_tool_with_guard, execute_tool, execute_tool_with_tavily_key, gc_tool_outputs,
    parse_bracket_tool_calls, parse_tool_call_from_response, resolve_scoped_path, snapshot_file,
    strip_verbatim_prefix, truncate_or_spill_tool_output, verify_file_unchanged,
    verify_workspace_root, verify_workspace_root_with_data_dir, ApprovalDecision, ApprovalOutcome,
    FileSnapshot, FileStalenessGuard, NativeToolCall, ParsedToolResponse, PlanStep, PlanStepStatus,
    PolicyVerdict, ToolCall, ToolCallRecord, ToolRiskLevel, ToolSpec, TruncatedToolOutput,
    TOOL_OUTPUTS_DIR, TOOL_OUTPUT_SPILL_THRESHOLD_BYTES, TOOL_OUTPUT_TTL_SECS,
};
pub use validation::{sanitize_bot_id, validate_base_url, validate_bot_id, validate_model_id};
pub use web::{
    execute_web_fetch, execute_web_search, search_web_structured, validate_public_web_url,
    validate_research_citations, CitationValidationReport, CollectedCitationSource,
    StructuredSearchResponse, WebSearchResult,
};
pub use web_proxy::{is_non_public_ip, is_public_ip, start_connect_proxy, ScopedWebProxy};
