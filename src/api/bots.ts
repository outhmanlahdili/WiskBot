import { invoke } from "@tauri-apps/api/core";
import type {
  AcpAgentStatus,
  ApprovalDecision,
  TelegramBridgeConfig,
  TelegramBridgeSummary,
  TelegramTestResult,
  AuditEntry,
  BotEffectiveRouting,
  BotDetails,
  BotRoutineStatus,
  BotSummary,
  ChatMessage,
  Reaction,
  ContextBudget,
  CreateBotRequest,
  DaemonConnectionMode,
  DaemonConnectionSummary,
  DaemonHealthResponse,
  DaemonStatusResponse,
  DesktopSessionStatus,
  ExtensionBridgeStatus,
  LocalBrowserInfo,
  McpServerConfig,
  McpServerSummary,
  McpServerTestResult,
  SyncReport,
  DirectoryCheckResult,
  ErrorPayload,
  PinnedModelRoute,
  ProviderHealth,
  CloudModelVerificationResult,
  ProviderSettingsSummary,
  QueuedApproval,
  Reminder,
  ReminderKind,
  ReminderParseResult,
  Room,
  WatchedSource,
  ResolveQueuedApprovalResponse,
  ResolveSyncConflictResponse,
  SandboxExportResponse,
  SandboxFileListResponse,
  SandboxFileReadResponse,
  ScheduleValidationResult,
  SendMessageAck,
  SyncConflictResolution,
  TavilyKeyStatus,
  TriggerRunResponse,
  UpdateBotConfigRequest,
  UpsertCustomProviderRequest,
  ApplyOrganizationReport,
  CitationValidationReport,
  CollectedCitationSource,
  CustomCategoryRule,
  ExecutionTarget,
  FolderOrganizationPlan,
  OnboardingState,
  ModelSettings,
  OrganizeMode,
  ResearchSourcesBundle,
  UpsertMcpServerRequest,
  WorkspaceDefaultModel,
  WorkspaceInfo,
} from "../types/bot";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export interface DesktopSettings {
  close_to_tray: boolean;
  startup: boolean;
  notifications: boolean;
  tray_ready: boolean;
  startup_error: string | null;
}

export type DesktopSetting = "close_to_tray" | "startup" | "notifications";

export function getDesktopSettings() {
  return invoke<DesktopSettings>("desktop_settings");
}

export function setDesktopSetting(setting: DesktopSetting, enabled: boolean) {
  return invoke<DesktopSettings>("set_desktop_setting", { setting, enabled });
}

export function formatBackendError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object") {
    const maybe = err as Partial<ErrorPayload> & { message?: string };
    if (typeof maybe.message === "string" && maybe.message.length > 0) {
      if (
        typeof maybe.details === "string" &&
        maybe.details.length > 0 &&
        !maybe.message.includes(maybe.details)
      ) {
        return `${maybe.message} (${maybe.details})`;
      }
      return maybe.message;
    }
  }
  return "An unexpected error occurred while accessing the local bot workspace.";
}

export async function getWorkspaceInfo(): Promise<WorkspaceInfo> {
  return invoke<WorkspaceInfo>("get_workspace_info");
}

export async function listBots(): Promise<BotSummary[]> {
  return invoke<BotSummary[]>("list_bots");
}

export async function getBot(botId: string): Promise<BotDetails> {
  return invoke<BotDetails>("get_bot", { botId });
}

export async function createBot(request: CreateBotRequest): Promise<BotDetails> {
  return invoke<BotDetails>("create_bot", { request });
}

export async function updateBotConfig(
  botId: string,
  update: UpdateBotConfigRequest,
): Promise<BotDetails> {
  return invoke<BotDetails>("update_bot_config", { botId, update });
}

export async function saveRawConfig(
  botId: string,
  rawJson: string,
): Promise<BotDetails> {
  return invoke<BotDetails>("save_raw_config", { botId, rawJson });
}

export async function saveSkill(
  botId: string,
  content: string,
): Promise<BotDetails> {
  return invoke<BotDetails>("save_skill", { botId, content });
}

export async function saveMemory(
  botId: string,
  content: string,
): Promise<BotDetails> {
  return invoke<BotDetails>("save_memory", { botId, content });
}

export async function deleteBot(botId: string): Promise<void> {
  return invoke<void>("delete_bot", { botId });
}

export function setMessageReaction(thread: string, messageId: string, emoji: Reaction | null) {
  return invoke<void>("set_message_reaction", { thread, messageId, emoji });
}

export async function loadChatHistory(botId: string): Promise<ChatMessage[]> {
  return invoke<ChatMessage[]>("load_chat_history", { botId });
}

export async function clearChatHistory(botId: string): Promise<void> {
  return invoke<void>("clear_chat_history", { botId });
}

export async function getContextBudget(botId: string): Promise<ContextBudget> {
  return invoke<ContextBudget>("get_context_budget", { botId });
}

export async function getProviderSettings(): Promise<ProviderSettingsSummary[]> {
  return invoke<ProviderSettingsSummary[]>("get_provider_settings");
}

export async function detectAcpAgents(): Promise<AcpAgentStatus[]> {
  return invoke<AcpAgentStatus[]>("detect_acp_agents");
}

export async function saveAcpAgentConfig(
  provider: string,
  command: string | null,
  args: string[] | null,
): Promise<AcpAgentStatus> {
  return invoke<AcpAgentStatus>("save_acp_agent_config", {
    provider,
    command,
    args,
  });
}

export async function getTelegramBridgeSettings(): Promise<TelegramBridgeSummary> {
  return invoke<TelegramBridgeSummary>("get_telegram_bridge_settings");
}

export async function saveTelegramBridgeSettings(
  config: TelegramBridgeConfig,
  botToken: string | null,
  clearToken = false,
): Promise<TelegramBridgeSummary> {
  return invoke<TelegramBridgeSummary>("save_telegram_bridge_settings", {
    config,
    botToken,
    clearToken,
  });
}

export async function testTelegramBridge(
  botToken: string | null,
  chatId: number | null,
): Promise<TelegramTestResult> {
  return invoke<TelegramTestResult>("test_telegram_bridge", {
    botToken,
    chatId,
  });
}

export async function saveProviderSettings(
  provider: string,
  baseUrl: string | null,
  apiKey: string | null,
): Promise<ProviderSettingsSummary> {
  return invoke<ProviderSettingsSummary>("save_provider_settings", {
    provider,
    baseUrl,
    apiKey,
  });
}

export async function upsertCustomProvider(
  request: UpsertCustomProviderRequest,
  apiKey: string | null,
): Promise<ProviderSettingsSummary> {
  return invoke<ProviderSettingsSummary>("upsert_custom_provider", { request, apiKey });
}

export async function deleteCustomProvider(provider: string): Promise<boolean> {
  return invoke<boolean>("delete_custom_provider", { provider });
}

export async function checkProviderHealth(
  provider: string,
  baseUrl?: string | null,
): Promise<ProviderHealth> {
  return invoke<ProviderHealth>("check_provider_health", {
    provider,
    baseUrl: baseUrl ?? null,
  });
}

export async function verifyCloudModel(
  provider: string,
  candidateModels: string[],
  baseUrl?: string | null,
): Promise<CloudModelVerificationResult> {
  return invoke<CloudModelVerificationResult>("verify_cloud_model", {
    provider,
    baseUrl: baseUrl ?? null,
    candidateModels,
  });
}

export function listRooms() {
  return invoke<{ rooms: Room[]; errors: string[] }>("list_rooms");
}

export function createRoom(name: string, members: string[]) {
  return invoke<Room>("create_room", { name, members });
}

export function updateRoom(roomId: string, name: string, members: string[]) {
  return invoke<Room>("update_room", { roomId, name, members });
}

export function deleteRoom(roomId: string) {
  return invoke<boolean>("delete_room", { roomId });
}

export function loadRoomHistory(roomId: string) {
  return invoke<ChatMessage[]>("load_room_history", { roomId });
}

export interface WorkflowStep {
  member: string;
  status: RoomRun["status"];
  started_at?: string | null;
  finished_at?: string | null;
  handoff_summary?: string | null;
  deliverables: string[];
  missing_deliverables: string[];
  tool_calls_count: number;
  error?: string | null;
}

export interface RoomRun {
  version?: number;
  id: string;
  members: string[];
  task: string;
  current: number;
  outputs: string[];
  status:
    | "queued"
    | "running"
    | "waiting_approval"
    | "paused"
    | "interrupted"
    | "completed"
    | "failed"
    | "cancelled";
  in_flight: boolean;
  pause_after: boolean;
  pending_approval_id?: string | null;
  steps?: WorkflowStep[];
  turns_used?: number;
  max_total_turns?: number;
  created_at?: string | null;
  updated_at?: string | null;
  error: string | null;
}

export type WorkflowControl =
  | { action: "read" | "pause" | "resume" | "cancel" }
  | { action: "start"; task: string; members: string[] }
  | { action: "fail"; reason: string };

export function roomWorkflow(roomId: string, control: WorkflowControl, key?: string) {
  return invoke<RoomRun | null>("room_workflow", { roomId, control, key });
}

export async function sendChatMessage(
  botId: string,
  content: string,
  roomId?: string,
  handoffFrom?: string,
): Promise<SendMessageAck> {
  return invoke<SendMessageAck>("send_chat_message", { botId, content, roomId, handoffFrom });
}

export async function stopGeneration(botId: string): Promise<boolean> {
  return invoke<boolean>("stop_generation", { botId });
}

export async function deleteProviderApiKey(
  provider: string,
): Promise<ProviderSettingsSummary> {
  return invoke<ProviderSettingsSummary>("delete_provider_api_key", { provider });
}

export async function resolveToolApproval(
  requestId: string,
  botId: string,
  decision: ApprovalDecision,
  feedback?: string | null,
): Promise<boolean> {
  return invoke<boolean>("resolve_tool_approval", {
    requestId,
    botId,
    decision,
    feedback: feedback ?? null,
  });
}

export async function verifyDirectoryPath(path: string): Promise<DirectoryCheckResult> {
  return invoke<DirectoryCheckResult>("verify_directory_path", { path });
}

export async function openWorkspacePath(
  botId: string,
  relativePath: string,
  reveal = false,
): Promise<void> {
  return invoke<void>("open_workspace_path", {
    botId,
    relativePath,
    reveal,
  });
}

export type SandboxAction = "status" | "start" | "stop" | "restart" | "files";

export async function sandboxControl(
  botId: string,
  action: SandboxAction,
): Promise<string> {
  return invoke<string>("sandbox_control", { botId, action });
}

export async function sandboxListFiles(
  botId: string,
  path?: string | null,
): Promise<SandboxFileListResponse> {
  return invoke<SandboxFileListResponse>("sandbox_list_files", {
    botId,
    path: path ?? null,
  });
}

export async function sandboxReadFile(
  botId: string,
  path: string,
  maxBytes?: number | null,
): Promise<SandboxFileReadResponse> {
  return invoke<SandboxFileReadResponse>("sandbox_read_file", {
    botId,
    path,
    maxBytes: maxBytes ?? null,
  });
}

export async function sandboxExportFile(
  botId: string,
  path: string,
): Promise<SandboxExportResponse> {
  return invoke<SandboxExportResponse>("sandbox_export_file", {
    botId,
    path,
  });
}

export async function loadAuditLog(botId: string): Promise<AuditEntry[]> {
  return invoke<AuditEntry[]>("load_audit_log", { botId });
}

export async function getDaemonStatus(): Promise<DaemonStatusResponse> {
  return invoke<DaemonStatusResponse>("get_daemon_status");
}

export async function startDaemon(): Promise<DaemonStatusResponse> {
  return invoke<DaemonStatusResponse>("start_daemon");
}

export async function stopDaemon(): Promise<DaemonStatusResponse> {
  return invoke<DaemonStatusResponse>("stop_daemon");
}

export async function getDaemonConnection(): Promise<DaemonConnectionSummary> {
  return invoke<DaemonConnectionSummary>("get_daemon_connection");
}

export async function saveDaemonConnection(params: {
  mode: DaemonConnectionMode;
  remoteUrl: string | null;
  remoteToken: string | null;
  clearRemoteToken?: boolean;
  autoSyncSecs?: number;
}): Promise<DaemonConnectionSummary> {
  return invoke<DaemonConnectionSummary>("save_daemon_connection", {
    mode: params.mode,
    remoteUrl: params.remoteUrl,
    remoteToken: params.remoteToken,
    clearRemoteToken: params.clearRemoteToken ?? false,
    autoSyncSecs: params.autoSyncSecs ?? null,
  });
}

export async function testDaemonConnection(
  remoteUrl: string,
  remoteToken: string | null,
): Promise<DaemonHealthResponse> {
  return invoke<DaemonHealthResponse>("test_daemon_connection", {
    remoteUrl,
    remoteToken,
  });
}

export async function syncRemoteDaemon(botId?: string | null): Promise<SyncReport> {
  return invoke<SyncReport>("sync_remote_daemon", {
    botId: botId ?? null,
  });
}

export async function resolveSyncConflict(
  botId: string,
  file: string,
  resolution: SyncConflictResolution,
): Promise<ResolveSyncConflictResponse> {
  return invoke<ResolveSyncConflictResponse>("resolve_sync_conflict", {
    botId,
    file,
    resolution,
  });
}

export async function getTavilyKeyStatus(): Promise<TavilyKeyStatus> {
  return invoke<TavilyKeyStatus>("tavily_key_status");
}

export async function saveTavilyKey(apiKey: string): Promise<TavilyKeyStatus> {
  return invoke<TavilyKeyStatus>("tavily_key_save", { apiKey });
}

export async function clearTavilyKey(): Promise<TavilyKeyStatus> {
  return invoke<TavilyKeyStatus>("tavily_key_clear");
}

export function getRoutineStatus() {
  return invoke<Record<string, BotRoutineStatus>>("get_routine_status");
}

export function activateLocalSchedules(botId: string) {
  return invoke<void>("activate_local_schedules", { botId });
}

export function cancelRoutineRun(botId: string, routineId: string) {
  return invoke<void>("cancel_routine_run", { botId, routineId });
}

export async function triggerBotRoutine(
  botId: string,
  routineId?: string | null,
  prompt?: string | null,
): Promise<TriggerRunResponse> {
  return invoke<TriggerRunResponse>("trigger_bot_routine", {
    botId,
    routineId: routineId ?? null,
    prompt: prompt ?? null,
  });
}

export async function listQueuedApprovals(botId?: string | null): Promise<QueuedApproval[]> {
  return invoke<QueuedApproval[]>("list_queued_approvals", { botId: botId ?? null });
}

export async function resolveQueuedApproval(
  requestId: string,
  botId: string,
  decision: ApprovalDecision,
): Promise<ResolveQueuedApprovalResponse> {
  return invoke<ResolveQueuedApprovalResponse>("resolve_queued_approval", {
    requestId,
    botId,
    decision,
  });
}

export async function validateScheduleExpression(
  expr: string,
): Promise<ScheduleValidationResult> {
  return invoke<ScheduleValidationResult>("validate_schedule_expression", { expr });
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(url, "_blank", "noopener,noreferrer");
    return;
  }
  return invoke<void>("open_external_url", { url });
}

export async function getBrowserStatus(): Promise<LocalBrowserInfo> {
  return invoke<LocalBrowserInfo>("get_browser_status");
}

export async function listMcpServers(): Promise<McpServerSummary[]> {
  return invoke<McpServerSummary[]>("list_mcp_servers");
}

export async function upsertMcpServer(
  request: UpsertMcpServerRequest,
): Promise<McpServerConfig> {
  return invoke<McpServerConfig>("upsert_mcp_server", { request });
}

export async function deleteMcpServer(serverId: string): Promise<boolean> {
  return invoke<boolean>("delete_mcp_server", { serverId });
}

export async function setMcpServerEnabled(
  serverId: string,
  enabled: boolean,
): Promise<McpServerConfig> {
  return invoke<McpServerConfig>("set_mcp_server_enabled", { serverId, enabled });
}

export async function testMcpServer(serverId: string): Promise<McpServerTestResult> {
  return invoke<McpServerTestResult>("test_mcp_server", { serverId });
}

export async function desktopStatus(botId: string): Promise<DesktopSessionStatus> {
  return invoke<DesktopSessionStatus>("desktop_status", { botId });
}

export async function desktopControl(
  botId: string,
  command: "start" | "stop" | "restart" | "take_over" | "hand_back",
): Promise<DesktopSessionStatus> {
  return invoke<DesktopSessionStatus>("desktop_control", { botId, command });
}

/** Matches `ModelSettings::supports_vision()` in `wiskbot-core/src/models.rs`. */
export function modelSupportsVision(provider: string, modelId: string): boolean {
  const p = provider.trim().toLowerCase();
  const m = modelId.trim().toLowerCase();
  if (!m) return false;
  if (p === "google_ai_studio" && m.includes("gemini")) return true;
  if (
    /llava|qwen2(?:\.5)?-vl|qwen3-vl|llama-?3\.2-vision|gemma-?3|minicpm-v|pixtral|moondream|internvl|bakllava|vision|-vl/.test(
      m,
    )
  ) {
    return true;
  }
  return (
    m.startsWith("gpt-4o") ||
    m.startsWith("gpt-4.1") ||
    m.startsWith("gpt-5") ||
    m.startsWith("chatgpt-4o") ||
    m.startsWith("o3") ||
    m.startsWith("o4") ||
    m.startsWith("claude-3") ||
    m.startsWith("claude-4") ||
    m.startsWith("claude-sonnet") ||
    m.startsWith("claude-opus") ||
    m.startsWith("claude-haiku") ||
    m.includes("grok-2-vision") ||
    m.includes("grok-3") ||
    m.includes("grok-4") ||
    m.includes("gemini-")
  );
}

/** Matches `ModelSettings::tool_support_estimate()` in `wiskbot-core/src/models.rs`. Never returns "verified". */
export function estimateToolSupport(provider: string, modelId: string): "likely" | "unverified" {
  const p = provider.trim().toLowerCase();
  const m = modelId.trim().toLowerCase();
  if (!m || /embed|whisper|tts/.test(m)) return "unverified";
  const likely =
    m.startsWith("gpt-4") ||
    m.startsWith("gpt-5") ||
    m.startsWith("o3") ||
    m.startsWith("o4") ||
    m.startsWith("claude-3") ||
    m.startsWith("claude-4") ||
    m.startsWith("claude-sonnet") ||
    m.startsWith("claude-opus") ||
    m.startsWith("claude-haiku") ||
    /gemini-[234]|qwen2\.5|qwen3|llama-?3\.[123]|mistral|deepseek|grok-/.test(m);
  if ((p === "ollama" || p === "lmstudio") && /:(0\.5|1|1\.5|2)b\b/.test(m)) {
    return "unverified";
  }
  return likely ? "likely" : "unverified";
}

export function getOnboardingState(): Promise<OnboardingState> {
  return invoke<OnboardingState>("get_onboarding_state");
}

export function saveOnboardingState(nextState: OnboardingState): Promise<OnboardingState> {
  return invoke<OnboardingState>("save_onboarding_state", { nextState });
}

export function pickFolder(): Promise<string | null> {
  return invoke<string | null>("pick_watch_folder");
}

export function previewFolderOrganization(
  root: string,
  mode: OrganizeMode,
  customRules: CustomCategoryRule[] = [],
): Promise<FolderOrganizationPlan> {
  return invoke<FolderOrganizationPlan>("preview_folder_organization", {
    root,
    mode,
    customRules,
  });
}

export function applyFolderOrganization(params: {
  botId?: string | null;
  previewId: string;
  selectedIds: string[];
  expectedDigest: string;
}): Promise<ApplyOrganizationReport> {
  return invoke<ApplyOrganizationReport>("apply_folder_organization", {
    botId: params.botId ?? null,
    previewId: params.previewId,
    selectedIds: params.selectedIds,
    expectedDigest: params.expectedDigest,
  });
}

export function gatherResearchSources(
  topic: string,
  depth: "quick" | "standard" | "deep",
): Promise<ResearchSourcesBundle> {
  return invoke<ResearchSourcesBundle>("gather_research_sources", { topic, depth });
}

export function validateResearchCitations(
  report: string,
  sources: CollectedCitationSource[],
): Promise<CitationValidationReport> {
  return invoke<CitationValidationReport>("validate_research_citations", { report, sources });
}

export function getWorkspaceDefaultModel(): Promise<WorkspaceDefaultModel | null> {
  return invoke<WorkspaceDefaultModel | null>("get_workspace_default_model");
}

export function setWorkspaceDefaultModel(
  defaultModel: WorkspaceDefaultModel | null,
): Promise<WorkspaceDefaultModel | null> {
  return invoke<WorkspaceDefaultModel | null>("set_workspace_default_model", { defaultModel });
}

export function resolveBotRouting(params: {
  botId?: string | null;
  draftModel?: ModelSettings | null;
  executionTarget?: ExecutionTarget | null;
  daemonOnline?: boolean | null;
  daemonDefaultModel?: WorkspaceDefaultModel | null;
  daemonDefaultRoute?: PinnedModelRoute | null;
}): Promise<BotEffectiveRouting> {
  return invoke<BotEffectiveRouting>("resolve_bot_routing", {
    botId: params.botId ?? null,
    draftModel: params.draftModel ?? null,
    executionTarget: params.executionTarget ?? null,
    daemonOnline: params.daemonOnline ?? null,
    daemonDefaultModel: params.daemonDefaultModel ?? null,
    daemonDefaultRoute: params.daemonDefaultRoute ?? null,
  });
}

export function getExtensionBridgeStatus(): Promise<ExtensionBridgeStatus> {
  return invoke<ExtensionBridgeStatus>("get_extension_bridge_status");
}

export function setExtensionBridgeEnabled(
  enabled: boolean,
  port?: number,
): Promise<ExtensionBridgeStatus> {
  return invoke<ExtensionBridgeStatus>("set_extension_bridge_enabled", {
    enabled,
    port: port ?? null,
  });
}

export function revealExtensionBridgeToken(): Promise<string> {
  return invoke<string>("reveal_extension_bridge_token");
}

export function rotateExtensionBridgeToken(): Promise<string> {
  return invoke<string>("rotate_extension_bridge_token");
}

export function clearSharedBrowserTab(): Promise<void> {
  return invoke<void>("clear_shared_browser_tab");
}

export function parseChatReminder(text: string): Promise<ReminderParseResult> {
  return invoke<ReminderParseResult>("parse_chat_reminder", { text });
}

export function listReminders(bot?: string | null): Promise<Reminder[]> {
  return invoke<Reminder[]>("list_reminders", { bot: bot ?? null });
}

export function createReminder(params: {
  bot: string;
  title: string;
  dueAt: string;
  kind?: ReminderKind;
  sourceText?: string | null;
  sourceMessageId?: string | null;
}): Promise<Reminder> {
  return invoke<Reminder>("create_reminder", {
    bot: params.bot,
    title: params.title,
    dueAt: params.dueAt,
    kind: params.kind ?? null,
    sourceText: params.sourceText ?? null,
    sourceMessageId: params.sourceMessageId ?? null,
  });
}

export function updateReminder(params: {
  bot: string;
  id: string;
  title: string;
  dueAt: string;
}): Promise<Reminder> {
  return invoke<Reminder>("update_reminder", {
    bot: params.bot,
    id: params.id,
    title: params.title,
    dueAt: params.dueAt,
  });
}

export function snoozeReminder(params: {
  bot: string;
  id: string;
  until: string;
}): Promise<Reminder> {
  return invoke<Reminder>("snooze_reminder", {
    bot: params.bot,
    id: params.id,
    until: params.until,
  });
}

export function dismissReminder(params: {
  bot: string;
  id: string;
  status?: "dismissed" | "done";
}): Promise<Reminder> {
  return invoke<Reminder>("dismiss_reminder", {
    bot: params.bot,
    id: params.id,
    status: params.status ?? "dismissed",
  });
}

export function getProactiveSources(bot: string): Promise<WatchedSource[]> {
  return invoke<WatchedSource[]>("get_proactive_sources", { bot });
}
