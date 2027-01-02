export interface SelectedOnboardingModel {
  provider: string;
  modelId: string;
  mode: "cloud" | "local";
}

export interface OnboardingCompleteResult {
  ok: boolean;
  error?: string;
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

/**
 * Applies the user's onboarding model selection before marking onboarding complete.
 * Returns `{ ok: false, error }` without persisting completion or closing the modal when saving fails.
 */
export async function completeOnboardingFlow(args: {
  selectedModel: SelectedOnboardingModel | null;
  targetBotId: string | null;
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
