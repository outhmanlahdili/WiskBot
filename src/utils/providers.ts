import type { ProviderCategory, ProviderSettingsSummary } from "../types/bot";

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
  return providerOptions(providers).find((p) => p.value === id)?.defaultModel || "llama3.2";
}

export const CATEGORY_LABEL: Record<ProviderCategory, string> = {
  local: "Local runners",
  cloud: "Cloud & BYOK",
  custom: "Custom providers",
};

export function groupProviderOptions(
  options: ProviderOption[],
): Array<{ category: ProviderCategory; items: ProviderOption[] }> {
  const order: ProviderCategory[] = ["local", "cloud", "custom"];
  return order
    .map((category) => ({ category, items: options.filter((o) => o.category === category) }))
    .filter((g) => g.items.length > 0);
}
