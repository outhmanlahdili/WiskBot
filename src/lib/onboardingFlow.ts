import type {
  CloudModelVerificationResult,
  ProviderHealth,
} from "../types/bot";

export interface SelectedOnboardingModel {
  provider: string;
  modelId: string;
  mode: "cloud" | "local";
  /** True only when this exact cloud model already passed a minimal chat check in this session. */
  verified?: boolean;
}

export interface OnboardingCompleteResult {
  ok: boolean;
  error?: string;
}

export interface ResolveOnboardingCloudResult {
  ok: boolean;
  health: ProviderHealth | null;
  verifiedModel: string | null;
  unavailableModels: string[];
  notice: string | null;
  error: string | null;
}

/** Validates cloud key input before triggering a provider health check during onboarding. */
export function validateCloudTestInput(
  keyInput: string,
  hasSavedKey: boolean,
): string | null {
  if (!keyInput.trim() && !hasSavedKey) {
    return "Paste an API key from your provider dashboard first. Keys are stored securely in your OS keyring.";
  }
  return null;
}

function buildCandidateList(listedModels: string[], preferredModel?: string): string[] {
  const ordered: string[] = [];
  const pushUnique = (raw?: string) => {
    const m = raw?.trim();
    if (m && !ordered.includes(m)) ordered.push(m);
  };
  if (preferredModel && listedModels.includes(preferredModel)) {
    pushUnique(preferredModel);
  }
  for (const m of listedModels) pushUnique(m);
  return ordered;
}

function formatHealthError(health: ProviderHealth): string {
  return health.recovery_hint
    ? `${health.status_message}. ${health.recovery_hint}`
    : health.status_message;
}

/**
 * Checks provider health/model list and verifies a candidate model with a minimal chat check
 * before onboarding selects it as the workspace default.
 */
export async function resolveOnboardingCloudModel(args: {
  provider: string;
  preferredModel?: string;
  checkHealth: () => Promise<ProviderHealth>;
  verifyCandidates: (candidates: string[]) => Promise<CloudModelVerificationResult>;
  formatError: (err: unknown) => string;
}): Promise<ResolveOnboardingCloudResult> {
  let health: ProviderHealth;
  try {
    health = await args.checkHealth();
  } catch (err) {
    return {
      ok: false,
      health: null,
      verifiedModel: null,
      unavailableModels: [],
      notice: null,
      error: args.formatError(err),
    };
  }

  if (!health.available || health.models.length === 0) {
    return {
      ok: false,
      health,
      verifiedModel: null,
      unavailableModels: [],
      notice: null,
      error: formatHealthError(health),
    };
  }

  const candidates = buildCandidateList(health.models, args.preferredModel);
  let probe: CloudModelVerificationResult;
  try {
    probe = await args.verifyCandidates(candidates);
  } catch (err) {
    return {
      ok: false,
      health,
      verifiedModel: null,
      unavailableModels: [],
      notice: null,
      error: args.formatError(err),
    };
  }

  if (probe.verified && probe.verified_model) {
    return {
      ok: true,
      health,
      verifiedModel: probe.verified_model,
      unavailableModels: probe.unavailable_models,
      notice: probe.status_message,
      error: null,
    };
  }

  const error = probe.recovery_hint
    ? `${probe.status_message} ${probe.recovery_hint}`
    : probe.status_message;
  return {
    ok: false,
    health,
    verifiedModel: null,
    unavailableModels: probe.unavailable_models,
    notice: null,
    error,
  };
}

/**
 * Applies the user's onboarding model selection before marking onboarding complete.
 * Returns `{ ok: false, error }` without persisting completion or closing the modal when saving fails.
 */
export async function completeOnboardingFlow(args: {
  selectedModel: SelectedOnboardingModel | null;
  targetBotId: string | null;
  verifyCloudModelBeforeSave?: (
    provider: string,
    modelId: string,
  ) => Promise<{ ok: boolean; error?: string }>;
  saveWorkspaceDefault: (provider: string, modelId: string) => Promise<void>;
  saveBotLocalOverride: (botId: string, provider: string, modelId: string) => Promise<void>;
  refreshWorkspace: (preferredBotId?: string | null) => Promise<void>;
  refreshProviderHealth: (provider: string) => void;
  persistCompleted: () => Promise<void>;
  formatError: (err: unknown) => string;
}): Promise<OnboardingCompleteResult> {
  const { selectedModel, targetBotId } = args;

  try {
    if (selectedModel) {
      if (selectedModel.mode === "cloud") {
        if (!selectedModel.verified && args.verifyCloudModelBeforeSave) {
          const check = await args.verifyCloudModelBeforeSave(
            selectedModel.provider,
            selectedModel.modelId,
          );
          if (!check.ok) {
            return {
              ok: false,
              error:
                check.error ||
                `Model '${selectedModel.modelId}' could not be verified for chat. Choose another model and retry.`,
            };
          }
        }
        await args.saveWorkspaceDefault(selectedModel.provider, selectedModel.modelId);
        await args.refreshWorkspace(targetBotId);
        args.refreshProviderHealth(selectedModel.provider);
      } else if (targetBotId) {
        await args.saveBotLocalOverride(
          targetBotId,
          selectedModel.provider,
          selectedModel.modelId,
        );
        await args.refreshWorkspace(targetBotId);
      }
    }
  } catch (err) {
    return { ok: false, error: args.formatError(err) };
  }

  try {
    await args.persistCompleted();
  } catch (err) {
    return { ok: false, error: args.formatError(err) };
  }

  return { ok: true };
}
