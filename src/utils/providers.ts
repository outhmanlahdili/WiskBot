import type {
  DaemonStatusResponse,
  ModelSettings,
  ProviderCategory,
  ProviderSettingsSummary,
  WorkspaceDefaultModel,
} from "../types/bot";

/** Static fallbacks used before `get_provider_settings` resolves (or outside Tauri). */
const BUILTIN_FALLBACK: Array<{ id: string; name: string; category: ProviderCategory; model: string }> = [
  { id: "ollama", name: "Ollama", category: "local", model: "llama3.2" },
  { id: "lmstudio", name: "LM Studio", category: "local", model: "local-model" },
  { id: "openrouter", name: "OpenRouter", category: "cloud", model: "openrouter/free" },
  { id: "groq", name: "Groq", category: "cloud", model: "llama-3.3-70b-versatile" },
  { id: "google_ai_studio", name: "Google AI Studio", category: "cloud", model: "gemini-2.5-flash" },
  { id: "openai", name: "OpenAI", category: "cloud", model: "gpt-4.1-mini" },
  { id: "anthropic", name: "Anthropic", category: "cloud", model: "claude-sonnet-4-5-20250929" },
  { id: "deepseek", name: "DeepSeek", category: "cloud", model: "deepseek-chat" },
  { id: "mistral", name: "Mistral", category: "cloud", model: "mistral-small-latest" },
  { id: "xai", name: "xAI", category: "cloud", model: "grok-3-mini" },
  { id: "together", name: "Together AI", category: "cloud", model: "meta-llama/Llama-3.3-70B-Instruct-Turbo" },
];

export interface ProviderOption {
  value: string;
  label: string;
  category: ProviderCategory;
  defaultModel: string;
  models: string[];
}

export function providerOptions(providers: ProviderSettingsSummary[] | undefined): ProviderOption[] {
  if (providers && providers.length > 0) {
    return providers.map((p) => ({
      value: p.provider,
      label: p.name || p.provider,
      category: p.category,
      defaultModel: p.default_model || p.models?.[0] || "",
      models: p.models ?? [],
    }));
  }
  return BUILTIN_FALLBACK.map((p) => ({
    value: p.id,
    label: p.name,
    category: p.category,
    defaultModel: p.model,
    models: [p.model],
  }));
}

export function providerLabel(providers: ProviderSettingsSummary[] | undefined, id: string): string {
  return providerOptions(providers).find((p) => p.value === id)?.label ?? id;
}

export function defaultModelFor(providers: ProviderSettingsSummary[] | undefined, id: string): string {
  return providerOptions(providers).find((p) => p.value === id)?.defaultModel || "";
}

export const CATEGORY_LABEL: Record<ProviderCategory, string> = {
  cloud: "Cloud & BYOK",
  local: "Local runners",
  custom: "Custom providers",
};

export function groupProviderOptions(
  options: ProviderOption[],
): Array<{ category: ProviderCategory; items: ProviderOption[] }> {
  const order: ProviderCategory[] = ["cloud", "local", "custom"];
  return order
    .map((category) => ({ category, items: options.filter((o) => o.category === category) }))
    .filter((g) => g.items.length > 0);
}

export interface DisplayRouteInfo {
  provider: string;
  modelId: string;
  transport: "cloud" | "local" | "unknown";
  source: "bot_override" | "workspace_default" | "daemon_default" | "unconfigured";
  label: string;
  badge: string;
}

/**
 * Resolves the effective display route for a bot, keeping desktop defaults distinct from
 * inherited daemon defaults and never hiding when a daemon's effective route is unknown.
 */
export function resolveDisplayRoute(
  model: ModelSettings | null | undefined,
  executionTarget: "local" | "remote",
  workspaceDefault: WorkspaceDefaultModel | null | undefined,
  daemonStatus: DaemonStatusResponse | null | undefined,
  providers?: ProviderSettingsSummary[],
): DisplayRouteInfo {
  if (!model) {
    return {
      provider: "",
      modelId: "",
      transport: "unknown",
      source: "unconfigured",
      label: "No model configured",
      badge: "Unconfigured",
    };
  }

  const inherits = Boolean(model.inherit_workspace_default) || (!model.provider.trim() && !model.model_id.trim());
  if (!inherits) {
    const prov = model.provider.trim();
    const isLocalRunner = prov === "ollama" || prov === "lmstudio";
    const base = model.base_url?.trim() ?? "";
    const isLoopback = !base || /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/i.test(base);
    const isCloudProxy = model.model_id.toLowerCase().includes("cloud");
    const transport: "cloud" | "local" = isLocalRunner && isLoopback && !isCloudProxy ? "local" : "cloud";
    return {
      provider: prov,
      modelId: model.model_id,
      transport,
      source: "bot_override",
      label: `${providerLabel(providers, prov)} · ${model.model_id}`,
      badge: transport === "local" ? "Local" : "Cloud",
    };
  }

  if (executionTarget === "remote") {
    if (!daemonStatus?.online) {
      return {
        provider: "",
        modelId: "",
        transport: "unknown",
        source: "daemon_default",
        label: "Daemon default unknown (offline)",
        badge: "Unknown",
      };
    }
    const d = daemonStatus.default_model;
    if (!d) {
      return {
        provider: "",
        modelId: "",
        transport: "unknown",
        source: "unconfigured",
        label: "No daemon default configured",
        badge: "Unconfigured",
      };
    }
    return {
      provider: d.provider,
      modelId: d.model_id,
      transport: "cloud",
      source: "daemon_default",
      label: `${providerLabel(providers, d.provider)} · ${d.model_id}`,
      badge: "Cloud · Daemon",
    };
  }

  if (!workspaceDefault) {
    return {
      provider: "",
      modelId: "",
      transport: "unknown",
      source: "unconfigured",
      label: "No cloud default configured",
      badge: "Unconfigured",
    };
  }
  return {
    provider: workspaceDefault.provider,
    modelId: workspaceDefault.model_id,
    transport: "cloud",
    source: "workspace_default",
    label: `${providerLabel(providers, workspaceDefault.provider)} · ${workspaceDefault.model_id}`,
    badge: "Cloud · Default",
  };
}
