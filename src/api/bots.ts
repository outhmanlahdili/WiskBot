import { invoke } from "@tauri-apps/api/core";
import type {
  BotDetails,
  BotSummary,
  CreateBotRequest,
  ErrorPayload,
  UpdateBotConfigRequest,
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
