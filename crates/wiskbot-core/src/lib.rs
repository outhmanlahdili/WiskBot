pub mod approvals;
pub mod audit;
pub mod context;
pub mod daemon;
pub mod error;
pub mod history;
pub mod models;
pub mod presets;
pub mod providers;
pub mod rooms;
pub mod schedule;
pub mod storage;
pub mod tools;
pub mod validation;

pub use approvals::{
    validate_request_id, QueuedApproval, QueuedApprovalStatus, PENDING_APPROVALS_FILE,
};
pub use audit::{AuditEntry, AUDIT_FILE};
pub use context::{
    build_system_prompt, compute_context_budget, estimate_tokens, prepare_context_messages,
    ContextBudget, PreparedContext,
};
pub use daemon::{
    constant_time_eq, generate_daemon_token, read_daemon_runtime_info, read_daemon_token_file,
    remove_daemon_runtime_info, remove_daemon_runtime_info_if_pid, validate_bearer_header,
    validate_daemon_token, write_daemon_runtime_info, write_daemon_token_file, DaemonBotStatus,
    DaemonHealthResponse, DaemonRoutineStatus, DaemonRuntimeInfo, DaemonStatusResponse,
    ResolveQueuedApprovalRequest, ResolveQueuedApprovalResponse, ScheduleValidationResult,
    TriggerRunRequest, TriggerRunResponse, DAEMON_KEYRING_ACCOUNT, DAEMON_KEYRING_SERVICE,
    DAEMON_PORT_ENV, DAEMON_RUNTIME_FILE, DAEMON_TOKEN_ENV, DAEMON_TOKEN_FILE,
    DEFAULT_DAEMON_HOST, DEFAULT_DAEMON_PORT,
};
pub use error::{CoreError, ErrorPayload};
pub use history::{ChatMessage, ChatRole, HISTORY_FILE};
pub use models::{
    now_rfc3339, BotConfig, BotDetails, BotLoadStatus, BotSummary, CreateBotRequest,
    CreateRoomRequest, ExecutionTarget, HandoffMode, ModelSettings, PermissionMode, RoomConfig,
    RoomDetails, RoomLoadStatus, RoomMessage, RoomMessageKind, RoomSummary, RoutineConfig,
    ScheduleConfig, SeedReport, ToolPermissions, UpdateBotConfigRequest, UpdateRoomRequest,
    WorkspaceInfo,
};
pub use providers::{
    check_provider_health, default_base_url_for_provider, env_api_key_for_provider,
    official_host_for_provider, provider_requires_api_key, resolve_and_validate_provider_url,
    stream_chat, ProviderHealth, ProviderMessage, ProviderRequestConfig, KNOWN_PROVIDERS,
};
pub use schedule::{
    describe_schedule, is_routine_due, next_run_after, parse_schedule_expr, validate_routine,
    CronSpec, ParsedSchedule,
};
pub use rooms::{
    RoomStore, MAX_ROOM_HISTORY_BYTES, MAX_ROOM_MESSAGE_BYTES, ROOM_FILE, ROOM_HISTORY_FILE,
};
pub use storage::BotStore;
pub use tools::{
    evaluate_tool_policy, execute_command_tool, execute_sync_tool, execute_tool,
    parse_tool_call_from_response, resolve_scoped_path, strip_verbatim_prefix,
    verify_workspace_root, verify_workspace_root_with_data_dir, ApprovalDecision, ApprovalOutcome,
    ParsedToolResponse, PolicyVerdict, ToolCall, ToolCallRecord, ToolRiskLevel,
};
pub use validation::{
    sanitize_bot_id, sanitize_room_id, validate_base_url, validate_bot_id, validate_model_id,
    validate_room_id,
};
