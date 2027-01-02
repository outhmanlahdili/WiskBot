export type ExecutionTarget = "local" | "remote";

export type PermissionMode = "deny" | "ask" | "allow";

export type ReasoningEffort = "off" | "low" | "medium" | "high";

export interface ModelSettings {
  inherit_workspace_default?: boolean;
  provider: string;
  model_id: string;
  base_url: string | null;
  temperature: number;
  context_window: number;
  reasoning_effort?: ReasoningEffort;
}

export type RouteSource = "run_override" | "bot_override" | "workspace_default";
export type RouteTransport = "cloud" | "local";

export interface WorkspaceDefaultModel {
  provider: string;
  model_id: string;
  base_url?: string | null;
}

export interface PinnedModelRoute {
  provider: string;
  model_id: string;
  base_url: string;
  api_format?: ProviderApiFormat | null;
  requires_api_key: boolean;
  transport: RouteTransport;
  source: RouteSource;
  reasoning_effort?: ReasoningEffort;
}

export type ResolvedRouteStatus = "resolved" | "unconfigured" | "unknown" | "unavailable";

export interface EffectiveRouteSummary {
  status: ResolvedRouteStatus;
  route?: PinnedModelRoute | null;
  reason?: string | null;
}

export interface BotEffectiveRouting {
  interactive: EffectiveRouteSummary;
  daemon_scheduled?: EffectiveRouteSummary | null;
}

export interface ToolPermissions {
  allowed_root: string | null;
  read_files: boolean;
  write_files: PermissionMode;
  shell_exec: PermissionMode;
  update_memory: PermissionMode;
  network: boolean;
  persist_browser_session?: boolean;
  sandbox?: boolean;
  sandbox_desktop?: boolean;
  sandbox_allowed_domains?: string[];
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
  model?: ModelSettings | null;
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

export interface ErrorPayload {
  code: string;
  message: string;
  details?: string | null;
}

export type InspectorTab = "details" | "skill" | "memory" | "config";

export type ChatRole = "system" | "user" | "assistant";

export type ToolRiskLevel = "low" | "medium" | "high";

export type ApprovalDecision = "approve_once" | "allow_session" | "allow_task_edits" | "deny";

export type ApprovalOutcome =
  | "auto_allowed"
  | "approved_once"
  | "allowed_session"
  | "allowed_task"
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

export interface Room {
  id: string;
  name: string;
  members: string[];
}

export const reactions = ["👍", "🔥", "😂", "👀", "✅", "❤️"] as const;
export type Reaction = (typeof reactions)[number];

export interface ChatMessage {
  reaction?: Reaction;
  room_bot_id?: string;
  handoff_from?: string;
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
  capability_tier?: ModelCapabilityTier;
  max_tool_turns?: number;
}

export type ProviderErrorKind =
  | "not_reachable"
  | "no_models"
  | "missing_key"
  | "invalid_key"
  | "rate_limited"
  | "timeout"
  | "network_failure"
  | "model_unavailable"
  | "server_error";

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
  error_kind?: ProviderErrorKind | null;
  recovery_hint?: string | null;
}

export interface CloudModelVerificationResult {
  verified: boolean;
  verified_model?: string | null;
  attempted_models: string[];
  unavailable_models: string[];
  status_message: string;
  error_kind?: ProviderErrorKind | null;
  recovery_hint?: string | null;
}

export type OnboardingStep = "welcome" | "provider" | "goal";
export type OnboardingGoal =
  | "research"
  | "organize"
  | "inbox"
  | "briefing"
  | "coding"
  | "blank";

export interface OnboardingState {
  version: number;
  completed: boolean;
  skipped: boolean;
  last_step: OnboardingStep;
  selected_goal?: OnboardingGoal | null;
  completed_at?: string | null;
  migrated_existing_user: boolean;
}

export type OrganizeMode = "by_type" | "by_date" | "custom_rules";

export interface CustomCategoryRule {
  folder: string;
  extensions: string[];
}

export interface PlannedMove {
  id: string;
  from: string;
  to: string;
  category: string;
  reason: string;
  conflict: boolean;
  source_size: number;
  source_modified_nanos: number;
  source_sha256: string;
}

export interface SkippedFile {
  name: string;
  reason: string;
}

export interface FolderOrganizationPlan {
  preview_id: string;
  root: string;
  mode: OrganizeMode;
  plan_digest_sha256: string;
  items: PlannedMove[];
  skipped: SkippedFile[];
}

export interface MoveOutcome {
  id: string;
  from: string;
  to: string;
  status: "moved" | "skipped" | "rejected" | "failed";
  message: string;
}

export interface ApplyOrganizationReport {
  moved: number;
  skipped: number;
  rejected: number;
  failed: number;
  outcomes: MoveOutcome[];
}

export interface ResearchSource {
  title: string;
  url: string;
  snippet: string;
  page_excerpt?: string | null;
  visited: boolean;
  fetch_note?: string | null;
}

export interface ResearchSourcesBundle {
  topic: string;
  provider_used: string;
  sources: ResearchSource[];
  error?: string | null;
}

export interface CollectedCitationSource {
  url: string;
  visited: boolean;
}

export interface CitationValidationReport {
  verified: boolean;
  cited_urls: string[];
  verified_visited_urls: string[];
  verified_snippet_urls: string[];
  unknown_urls: string[];
}

export type ProviderApiFormat = "ollama" | "gemini" | "openai" | "anthropic" | "acp";
export type ProviderCategory = "local" | "cloud" | "custom";

export interface AcpAgentStatus {
  provider: string;
  name: string;
  installed: boolean;
  resolved_command?: string | null;
  command: string;
  args: string[];
  using_override: boolean;
  login_hint: string;
  install_hint: string;
}

export interface TelegramBridgeConfig {
  enabled: boolean;
  allowed_user_ids: number[];
  chat_id?: number | null;
  notify_approvals: boolean;
  notify_completions: boolean;
  allow_chat_trigger: boolean;
  last_update_id: number;
  notified_approval_ids: string[];
}

export interface TelegramBridgeSummary {
  config: TelegramBridgeConfig;
  has_token: boolean;
  token_source: string;
}

export interface TelegramTestResult {
  ok: boolean;
  bot_username?: string | null;
  message: string;
  ping_sent: boolean;
}

export interface ProviderSettingsSummary {
  provider: string;
  name: string;
  category: ProviderCategory;
  api_format: ProviderApiFormat;
  is_custom: boolean;
  base_url: string;
  default_base_url: string;
  default_model: string;
  models: string[];
  requires_api_key: boolean;
  has_api_key: boolean;
  key_source: string;
}

export interface UpsertCustomProviderRequest {
  id?: string | null;
  name: string;
  api_format: "openai" | "anthropic";
  base_url: string;
  default_model: string;
  models: string[];
  requires_api_key: boolean;
}

export interface SendMessageAck {
  stream_id: string;
  user_message: ChatMessage;
  context_budget: ContextBudget;
}

export interface ChatStreamChunkEvent {
  conversation_id: string;
  stream_id: string;
  bot_id: string;
  delta: string;
  reasoning_delta?: string;
}

export interface ChatStreamDoneEvent {
  reaction: [string, Reaction] | null;
  conversation_id: string;
  stream_id: string;
  bot_id: string;
  message: ChatMessage | null;
  cancelled: boolean;
  context_budget: ContextBudget;
}

export interface ChatStreamErrorEvent {
  conversation_id: string;
  stream_id: string;
  bot_id: string;
  error: ErrorPayload;
  partial_message: ChatMessage | null;
  context_budget?: ContextBudget | null;
}

export interface ChatStreamResetEvent {
  conversation_id: string;
  stream_id: string;
  bot_id: string;
}

export interface ChatToolEvent {
  conversation_id: string;
  stream_id: string;
  bot_id: string;
  record: ToolCallRecord;
}

export interface ActiveToolActivity {
  tool: string;
  arguments_preview: string;
  startedAt: number;
}

export interface ChatToolStartedEvent {
  conversation_id: string;
  stream_id: string;
  bot_id: string;
  tool: string;
  arguments_preview: string;
}

export interface ToolApprovalRequest {
  conversation_id?: string;
  request_id: string;
  stream_id: string;
  bot_id: string;
  tool: string;
  arguments_preview: string;
  risk_level: ToolRiskLevel;
  allow_session_option: boolean;
  sandbox?: boolean;
  allow_task_edits_option?: boolean;
}

export interface ToolApprovalClearedEvent {
  conversation_id: string;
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

export type RoutineTrigger = "scheduled" | "catch_up" | "manual";
export type RoutineRunStatus =
  | "idle" | "queued" | "running" | "awaiting_approval"
  | "completed" | "failed" | "denied" | "cancelled" | "interrupted";

export interface BotRoutineStatus {
  needs_activation: boolean;
  error: string | null;
  routines: Record<string, {
    name: string;
    catch_up_slot: string | null;
    status: RoutineRunStatus;
    trigger: RoutineTrigger;
    last_completed_at: string | null;
    next_run_at: string | null;
    retry_after: string | null;
    last_error: string | null;
  }>;
}

export interface QueuedApproval {
  sandbox?: boolean;
  run_id?: string | null;
  room_id?: string | null;
  workflow_key?: string | null;
  context_tag?: string | null;
  execution_target?: ExecutionTarget | null;
  trigger?: RoutineTrigger | null;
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

export interface LocalBrowserInfo {
  available: boolean;
  name: string | null;
  path: string | null;
}

export type McpTransport = "stdio" | "http";

export interface McpServerConfig {
  id: string;
  name: string;
  transport?: McpTransport;
  command: string;
  args: string[];
  url?: string | null;
  headers?: Record<string, string>;
  env: Record<string, string>;
  env_secret_keys?: string[];
  enabled: boolean;
  auto_approve_read_only: boolean;
  created_at: string;
  updated_at: string;
}

export interface McpToolAnnotations {
  read_only_hint?: boolean | null;
  destructive_hint?: boolean | null;
  idempotent_hint?: boolean | null;
  open_world_hint?: boolean | null;
}

export interface McpToolInfo {
  server_id: string;
  server_name: string;
  name: string;
  qualified_name: string;
  description: string;
  input_schema: Record<string, unknown>;
  read_only_hint: boolean;
  annotations?: McpToolAnnotations;
}

export interface McpServerSummary {
  config: McpServerConfig;
  discovered_tools: McpToolInfo[];
  running: boolean;
  keyring_secret_keys?: string[];
  legacy_plaintext_secret_keys?: string[];
}

export interface UpsertMcpServerRequest {
  id?: string | null;
  name: string;
  transport?: McpTransport;
  command: string;
  args: string[];
  url?: string | null;
  headers?: Record<string, string>;
  env: Record<string, string>;
  env_secret_keys?: string[];
  enabled: boolean;
  auto_approve_read_only: boolean;
}

export type ModelCapabilityTier = "local_compact" | "balanced" | "frontier";

export type PlanStepStatus = "pending" | "in_progress" | "done" | "skipped";

export interface PlanStep {
  title: string;
  status: PlanStepStatus;
}

export interface ChatPlanState {
  stream_id: string;
  bot_id: string;
  title: string | null;
  steps: PlanStep[];
}

export interface ChatPlanUpdatedEvent extends ChatPlanState {
  conversation_id?: string;
}

export interface McpServerTestResult {
  ok: boolean;
  server_id: string;
  tool_count: number;
  tools: McpToolInfo[];
  message: string;
}

export interface BrowserBlockedRedirect {
  attempted_target: string;
  reason: string;
  recorded_at: string;
}

export interface BrowserUncertainOutcome {
  action: string;
  destination: string;
  reason: string;
  recorded_at: string;
}

export interface BrowserDownloadOutcome {
  ok: boolean;
  filename: string;
  relative_path?: string | null;
  full_path?: string | null;
  bytes?: number | null;
  sha256_prefix?: string | null;
  error?: string | null;
  recorded_at: string;
}

export type BrowserPhase =
  | "idle"
  | "running"
  | "waiting_approval"
  | "recovering"
  | "manual_takeover"
  | "stopped"
  | "uncertain"
  | "failed"
  | "completed";

export interface BrowserSessionStatus {
  bot_id: string;
  phase?: BrowserPhase;
  manual: boolean;
  stopped: boolean;
  activity: string;
  pause_reason?: string | null;
  recovery_note?: string | null;
  last_error?: string | null;
  task_prompt?: string | null;
  completed_steps?: string[];
  rejected_actions?: string[];
  ended_on_rejection?: boolean;
  title: string;
  domain: string;
  origin: string;
  persisted_session: boolean;
  active_route?: PinnedModelRoute | null;
  last_blocked_redirect?: BrowserBlockedRedirect | null;
  uncertain_outcome?: BrowserUncertainOutcome | null;
  last_download?: BrowserDownloadOutcome | null;
  session_cleanup_warning?: string | null;
}

export interface DaemonStatusResponse {
  online: boolean;
  uptime_secs: number;
  port: number;
  data_dir: string;
  active_bots: DaemonBotStatus[];
  total_pending_approvals: number;
  last_tick_at: string | null;
  default_model?: WorkspaceDefaultModel | null;
  default_route?: PinnedModelRoute | null;
}

export type DaemonConnectionMode = "local" | "remote";

export interface DaemonConnectionSummary {
  mode: DaemonConnectionMode;
  remote_url: string | null;
  has_remote_token: boolean;
  auto_sync_secs: number;
  last_synced_at: string | null;
  last_sync_error: string | null;
}

export interface DaemonHealthResponse {
  status: string;
  version: string;
  uptime_secs: number;
  data_dir: string;
  pid: number;
  port: number;
}

export interface SyncConflict {
  bot_id: string;
  file: string;
  message: string;
}

export interface SyncReport {
  synced_at: string;
  pushed_bots: string[];
  pulled_bots: string[];
  messages_merged: number;
  audit_entries_merged: number;
  conflicts: SyncConflict[];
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

export interface DesktopSessionStatus {
  running: boolean;
  manual: boolean;
  session_approved: boolean;
  novnc_url: string | null;
  active_window: string;
  paused_reason: string | null;
  allowed_domains: string[];
  docker_available: boolean;
  vision_supported: boolean;
  error: string | null;
}

export interface ScheduleValidationResult {
  valid: boolean;
  description: string;
  next_run_at: string | null;
  error: string | null;
}

export type ProposedActionKind =
  | "open_chat"
  | "draft_gmail_reply"
  | "save_memory_note"
  | "create_deliverable"
  | "sandbox_check";

export interface ProposedAction {
  kind: ProposedActionKind;
  target: string;
  args: Record<string, unknown>;
}

export type ProposalOutcomeStatus = "executed" | "failed" | "stale" | "dismissed";

export interface ProposalOutcome {
  status: ProposalOutcomeStatus;
  message: string;
  at: string;
  detail?: string | null;
}

export interface InitiativeDecisionResponse {
  status: string;
  message: string;
  outcome?: ProposalOutcome | null;
  open_chat_prompt?: string | null;
  deliverable_path?: string | null;
}

export interface GmailDraftSendResult {
  sent_id: string;
  to: string;
  subject: string;
  thread_id: string | null;
  message: string;
}

export interface SandboxFileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  is_symlink?: boolean;
}

export interface SandboxFileListResponse {
  path: string;
  entries: SandboxFileEntry[];
  truncated?: boolean;
}

export interface SandboxFileReadResponse {
  path: string;
  size: number;
  truncated: boolean;
  is_binary: boolean;
  content: string;
  mime_hint: string;
}

export interface SandboxExportResponse {
  exported: boolean;
  destination: string | null;
  bytes: number;
}

export type SyncConflictResolution = "local" | "remote";

export interface ResolveSyncConflictResponse {
  bot_id: string;
  file: string;
  resolution: SyncConflictResolution;
  new_sha256: string;
  message: string;
}

export interface TavilyKeyStatus {
  configured: boolean;
  source: "keyring" | "env" | "none";
}

export interface SharedBrowserTab {
  url: string;
  title: string;
  selection: string;
  text: string;
  received_at: string;
  prompt: string | null;
  bot_id: string | null;
}

export interface ExtensionBridgeStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  has_token: boolean;
  error: string | null;
  latest_tab: SharedBrowserTab | null;
}

export type ReminderKind = "reminder" | "follow_up";

export type ReminderStatus =
  | "scheduled"
  | "delivered"
  | "snoozed"
  | "dismissed"
  | "done";

export interface Reminder {
  id: string;
  bot_id: string;
  kind?: ReminderKind;
  title: string;
  due_at: string;
  timezone_label: string;
  status: ReminderStatus;
  created_at: string;
  delivered_at?: string | null;
  snoozed_until?: string | null;
  source_message_id?: string | null;
  delivery_message_id?: string | null;
}

export interface ReminderCandidate {
  due_at: string;
  local_date: string;
  local_time: string;
  timezone: string;
  label: string;
}

export type ReminderParseResult =
  | { kind: "none" }
  | {
      kind: "resolved";
      item_kind: ReminderKind;
      title: string;
      candidate: ReminderCandidate;
      remaining_draft?: string | null;
      matched_text?: string | null;
    }
  | {
      kind: "ambiguous";
      item_kind: ReminderKind;
      title: string;
      question: string;
      options: ReminderCandidate[];
      remaining_draft?: string | null;
      matched_text?: string | null;
    };

export interface ProactiveCheckInSettings {
  enabled: boolean;
  local_time: string;
  initiative?: boolean;
  initiative_paused?: boolean;
  quiet_hours_enabled?: boolean;
  quiet_start?: string;
  quiet_end?: string;
  max_nudges_per_day?: number;
}

export interface WatchedSource {
  id: string;
  label: string;
  status: "active" | "off" | "privacy_blocked";
  detail: string;
}
