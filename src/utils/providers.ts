import type {
  EffectiveRouteSummary,
  ProviderCategory,
  ProviderSettingsSummary,
  ResolvedRouteStatus,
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
  baseUrl: string;
  transport: "cloud" | "local" | "unknown";
  status: ResolvedRouteStatus;
  source: "bot_override" | "workspace_default" | "daemon_default" | "run_override" | "unconfigured";
  label: string;
  badge: string;
  reason: string | null;
}

/**
 * Pure presentation formatter for Rust's authoritative `EffectiveRouteSummary`.
 * Never guesses transport, loopback status, or cloud-proxy tags in the browser.
 */
export function formatEffectiveRoute(
  summary: EffectiveRouteSummary | null | undefined,
  providers?: ProviderSettingsSummary[],
  context: "interactive" | "daemon" = "interactive",
): DisplayRouteInfo {
  if (!summary) {
    return {
      provider: "",
      modelId: "",
      baseUrl: "",
      transport: "unknown",
      status: "unknown",
      source: "unconfigured",
      label: context === "daemon" ? "Daemon route unavailable" : "Route unavailable",
      badge: "Unknown",
      reason: null,
    };
  }

  if (summary.status === "resolved" && summary.route) {
    const r = summary.route;
    const isDefault = r.source === "workspace_default";
    const source = isDefault
      ? context === "daemon"
        ? "daemon_default"
        : "workspace_default"
      : r.source;
    const isAcp = r.api_format === "acp";
    const badge =
      r.transport === "local"
        ? "Local"
        : isAcp
          ? isDefault
            ? context === "daemon"
              ? "CLI · Daemon"
              : "CLI · Default"
            : "CLI · Cloud"
          : isDefault
            ? context === "daemon"
              ? "Cloud · Daemon"
              : "Cloud · Default"
            : "Cloud";
    return {
      provider: r.provider,
      modelId: r.model_id,
      baseUrl: r.base_url,
      transport: r.transport,
      status: "resolved",
      source,
      label: `${providerLabel(providers, r.provider)} · ${r.model_id}`,
      badge,
      reason: null,
    };
  }

  if (summary.status === "unconfigured") {
    return {
      provider: "",
      modelId: "",
      baseUrl: "",
      transport: "unknown",
      status: "unconfigured",
      source: "unconfigured",
      label:
        context === "daemon"
          ? "No daemon cloud default configured"
          : "No desktop cloud default configured",
      badge: "Unconfigured",
      reason: summary.reason ?? null,
    };
  }

  if (summary.status === "unavailable") {
    return {
      provider: "",
      modelId: "",
      baseUrl: "",
      transport: "unknown",
      status: "unavailable",
      source: "unconfigured",
      label: summary.reason || "Model route unavailable",
      badge: "Unavailable",
      reason: summary.reason ?? null,
    };
  }

  return {
    provider: "",
    modelId: "",
    baseUrl: "",
    transport: "unknown",
    status: "unknown",
    source: context === "daemon" ? "daemon_default" : "unconfigured",
    label:
      context === "daemon"
        ? "Daemon default unknown (offline)"
        : summary.reason || "Route unknown",
    badge: "Unknown",
    reason: summary.reason ?? null,
  };
}
