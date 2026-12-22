export type ExecutionTarget = "local" | "remote";

export type PermissionMode = "deny" | "ask" | "allow";

export interface ModelSettings {
  provider: string;
  model_id: string;
  base_url: string | null;
  temperature: number;
  context_window: number;
}

export interface ToolPermissions {
  allowed_root: string | null;
  read_files: boolean;
  write_files: PermissionMode;
  shell_exec: PermissionMode;
  update_memory: PermissionMode;
  network: boolean;
}

export interface RoutineConfig {
  id: string;
  name: string;
  prompt: string;
  cron: string;
  enabled: boolean;
  last_run_at: string | null;
}

export interface ScheduleConfig {
  enabled: boolean;
  catch_up_missed: boolean;
  last_run_at: string | null;
  routines: RoutineConfig[];
}

export interface BotConfig {
  schema_version: number;
  id: string;
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  model: ModelSettings;
  permissions: ToolPermissions;
  schedule: ScheduleConfig;
  created_at: string;
  updated_at: string;
}

export type BotLoadStatus =
  | { kind: "ok" }
  | { kind: "invalid_config"; message: string };

export interface BotSummary {
  id: string;
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  status: BotLoadStatus;
  updated_at: string;
  folder_path: string;
}

export interface BotDetails {
  id: string;
  folder_path: string;
  status: BotLoadStatus;
  config: BotConfig | null;
  raw_config: string;
  skill_md: string;
  memory_md: string;
  has_skill_md: boolean;
  has_memory_md: boolean;
}

export interface CreateBotRequest {
  name: string;
  id?: string | null;
  avatar_id?: string | null;
  description?: string | null;
  role?: string | null;
  execution_target?: ExecutionTarget | null;
}

export interface UpdateBotConfigRequest {
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  model: ModelSettings;
  permissions: ToolPermissions;
  schedule: ScheduleConfig;
}

export interface WorkspaceInfo {
  data_dir: string;
  bots_dir: string;
}

export type HandoffMode = "sequential" | "manual";

export interface RoomConfig {
  schema_version: number;
  id: string;
  name: string;
  member_bot_ids: string[];
  handoff_mode: HandoffMode;
  last_speaker_bot_id: string | null;
  turn_index: number;
  permissions: ToolPermissions | null;
  created_at: string;
  updated_at: string;
}

export type RoomLoadStatus =
  | { kind: "ok" }
  | { kind: "invalid_config"; message: string };

export interface RoomSummary {
  id: string;
  name: string;
  member_bot_ids: string[];
  handoff_mode: HandoffMode;
  last_speaker_bot_id: string | null;
  turn_index: number;
  status: RoomLoadStatus;
  updated_at: string;
  folder_path: string;
}

export interface RoomDetails {
  id: string;
  folder_path: string;
  status: RoomLoadStatus;
  config: RoomConfig | null;
  raw_config: string;
  missing_member_bot_ids: string[];
  next_speaker_bot_id: string | null;
}

export type RoomMessageKind = "user" | "bot" | "system";

export interface RoomMessage {
  id: string;
  at: string;
  kind: RoomMessageKind;
  bot_id?: string | null;
  content: string;
}

export interface CreateRoomRequest {
  name: string;
  id?: string | null;
  member_bot_ids?: string[];
  handoff_mode?: HandoffMode | null;
  permissions?: ToolPermissions | null;
}

export interface UpdateRoomRequest {
  name?: string | null;
  member_bot_ids?: string[] | null;
  handoff_mode?: HandoffMode | null;
  permissions?: ToolPermissions | null;
  clear_permissions?: boolean;
}

export interface ErrorPayload {
  code: string;
  message: string;
  details?: string | null;
}

export type InspectorTab = "details" | "skill" | "memory" | "config";

export type ChatRole = "system" | "user" | "assistant";

export type ToolRiskLevel = "low" | "medium" | "high";

export type ApprovalDecision = "approve_once" | "allow_session" | "deny";

export type ApprovalOutcome =
  | "auto_allowed"
  | "approved_once"
  | "allowed_session"
  | "denied"
  | "blocked"
  | "queued";

export interface ToolCallRecord {
  id: string;
  tool: string;
  arguments_preview: string;
  risk_level: ToolRiskLevel;
  decision: ApprovalOutcome;
  ok: boolean;
  output: string;
}

export interface ChatMessage {
  id: string;
  role: ChatRole;
  content: string;
  created_at: string;
  model?: string | null;
  provider?: string | null;
  token_estimate: number;
  tool_calls?: ToolCallRecord[];
}

export interface ContextBudget {
  message_count: number;
  system_tokens: number;
  history_tokens: number;
  estimated_tokens: number;
  context_limit: number;
  compacted_count: number;
}

export interface ProviderHealth {
  provider: string;
  base_url: string;
  available: boolean;
  auth_error: boolean;
  status_message: string;
  models: string[];
  requires_api_key: boolean;
  has_api_key: boolean;
  key_source: string;
}

export interface ProviderSettingsSummary {
  provider: string;
  base_url: string;
  requires_api_key: boolean;
  has_api_key: boolean;
  key_source: string;
}

export interface SendMessageAck {
  stream_id: string;
  user_message: ChatMessage;
  context_budget: ContextBudget;
}

export interface ChatStreamChunkEvent {
  stream_id: string;
  bot_id: string;
  delta: string;
}

export interface ChatStreamDoneEvent {
  stream_id: string;
  bot_id: string;
  message: ChatMessage | null;
  cancelled: boolean;
  context_budget: ContextBudget;
}

export interface ChatStreamErrorEvent {
  stream_id: string;
  bot_id: string;
  error: ErrorPayload;
  partial_message: ChatMessage | null;
  context_budget?: ContextBudget | null;
}

export interface ChatStreamResetEvent {
  stream_id: string;
  bot_id: string;
}

export interface ChatToolEvent {
  stream_id: string;
  bot_id: string;
  record: ToolCallRecord;
}

export interface ToolApprovalRequest {
  request_id: string;
  stream_id: string;
  bot_id: string;
  tool: string;
  arguments_preview: string;
  risk_level: ToolRiskLevel;
  allow_session_option: boolean;
}

export interface ToolApprovalClearedEvent {
  request_id: string;
  bot_id: string;
}

export interface DirectoryCheckResult {
  valid: boolean;
  canonical_path: string | null;
  message: string;
}

export interface AuditEntry {
  id: string;
  timestamp: string;
  bot_id: string;
  tool: string;
  arguments_preview: string;
  risk_level: ToolRiskLevel;
  decision: ApprovalOutcome;
  status: string;
  output_preview: string;
}

export type QueuedApprovalStatus =
  | "pending"
  | "approved"
  | "denied"
  | "executed"
  | "failed";

export interface QueuedApproval {
  request_id: string;
  bot_id: string;
  routine_id?: string | null;
  routine_name?: string | null;
  tool: string;
  arguments_preview: string;
  risk_level: ToolRiskLevel;
  status: QueuedApprovalStatus;
  created_at: string;
  resolved_at?: string | null;
  execution_output?: string | null;
}

export interface DaemonRoutineStatus {
  id: string;
  name: string;
  cron: string;
  description: string;
  enabled: boolean;
  last_run_at: string | null;
  next_run_at: string | null;
}

export interface DaemonBotStatus {
  id: string;
  name: string;
  execution_target: ExecutionTarget;
  schedule_enabled: boolean;
  catch_up_missed: boolean;
  last_run_at: string | null;
  routines: DaemonRoutineStatus[];
  pending_approvals: number;
}

export interface DaemonStatusResponse {
  online: boolean;
  uptime_secs: number;
  port: number;
  data_dir: string;
  active_bots: DaemonBotStatus[];
  total_pending_approvals: number;
  last_tick_at: string | null;
}

export interface TriggerRunResponse {
  bot_id: string;
  routine_id: string | null;
  ran_at: string;
  assistant_message: ChatMessage | null;
  queued_approvals: QueuedApproval[];
  tool_calls: ToolCallRecord[];
  status: string;
}

export interface ResolveQueuedApprovalResponse {
  approval: QueuedApproval;
  executed: boolean;
  output: string;
}

export interface ScheduleValidationResult {
  valid: boolean;
  description: string;
  next_run_at: string | null;
  error: string | null;
}
