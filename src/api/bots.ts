import { invoke } from "@tauri-apps/api/core";
import type {
  ApprovalDecision,
  AuditEntry,
  BotDetails,
  BotSummary,
  ChatMessage,
  ContextBudget,
  CreateBotRequest,
  CreateRoomRequest,
  DaemonStatusResponse,
  DirectoryCheckResult,
  ErrorPayload,
  ProviderHealth,
  ProviderSettingsSummary,
  QueuedApproval,
  ResolveQueuedApprovalResponse,
  RoomDetails,
  RoomMessage,
  RoomMessageKind,
  RoomSummary,
  ScheduleValidationResult,
  SendMessageAck,
  TriggerRunResponse,
  UpdateBotConfigRequest,
  UpdateRoomRequest,
  WorkspaceInfo,
} from "../types/bot";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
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

export async function checkProviderHealth(
  provider: string,
  baseUrl?: string | null,
): Promise<ProviderHealth> {
  return invoke<ProviderHealth>("check_provider_health", {
    provider,
    baseUrl: baseUrl ?? null,
  });
}

export async function sendChatMessage(
  botId: string,
  content: string,
): Promise<SendMessageAck> {
  return invoke<SendMessageAck>("send_chat_message", { botId, content });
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
): Promise<boolean> {
  return invoke<boolean>("resolve_tool_approval", { requestId, botId, decision });
}

export async function verifyDirectoryPath(path: string): Promise<DirectoryCheckResult> {
  return invoke<DirectoryCheckResult>("verify_directory_path", { path });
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

export async function listRooms(): Promise<RoomSummary[]> {
  return invoke<RoomSummary[]>("list_rooms");
}

export async function getRoom(roomId: string): Promise<RoomDetails> {
  return invoke<RoomDetails>("get_room", { roomId });
}

export async function createRoom(request: CreateRoomRequest): Promise<RoomDetails> {
  return invoke<RoomDetails>("create_room", { request });
}

export async function updateRoom(
  roomId: string,
  update: UpdateRoomRequest,
): Promise<RoomDetails> {
  return invoke<RoomDetails>("update_room", { roomId, update });
}

export async function deleteRoom(roomId: string): Promise<void> {
  return invoke<void>("delete_room", { roomId });
}

export async function loadRoomHistory(roomId: string): Promise<RoomMessage[]> {
  return invoke<RoomMessage[]>("load_room_history", { roomId });
}

export async function appendRoomMessage(
  roomId: string,
  kind: RoomMessageKind,
  content: string,
  botId?: string | null,
): Promise<RoomMessage> {
  return invoke<RoomMessage>("append_room_message", {
    roomId,
    kind,
    botId: botId ?? null,
    content,
  });
}
