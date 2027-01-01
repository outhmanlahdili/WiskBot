import { useCallback, useEffect, useState } from "react";
import {
  checkProviderHealth,
  estimateToolSupport,
  formatBackendError,
  saveProviderSettings,
} from "../api/bots";
import type {
  OnboardingGoal,
  OnboardingState,
  OnboardingStep,
  ProviderHealth,
  ProviderSettingsSummary,
} from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { ProviderLogo } from "./ProviderLogo";
import {
  AlertTriangle,
  Brain,
  Check,
  Clock,
  FolderOpen,
  MessageSquare,
  RefreshCw,
  Search,
  Terminal,
} from "./icons";
import { Button } from "./ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog";
import { Input } from "./ui/input";

export interface SelectedOnboardingModel {
  provider: string;
  modelId: string;
}

interface OnboardingModalProps {
  open: boolean;
  initialState: OnboardingState;
  providers: ProviderSettingsSummary[];
  onSaveProgress: (next: OnboardingState) => Promise<void>;
  onSkip: (step: OnboardingStep) => Promise<void>;
  onComplete: (goal: OnboardingGoal, selectedModel: SelectedOnboardingModel | null) => Promise<void>;
  onProvidersChanged: () => Promise<void>;
}

const CLOUD_PROVIDERS = [
  "google_ai_studio",
  "openrouter",
  "groq",
  "openai",
  "anthropic",
  "deepseek",
  "mistral",
  "xai",
];

const GOALS: Array<{
  id: OnboardingGoal;
  title: string;
  subtitle: string;
  icon: typeof Search;
}> = [
  {
    id: "research",
    title: "Research a topic",
    subtitle: "Sourced report with real links and preview",
    icon: Search,
  },
  {
    id: "organize",
    title: "Organize my files",
    subtitle: "Safe before/after preview (works offline)",
    icon: FolderOpen,
  },
  {
    id: "inbox",
    title: "Manage my inbox",
    subtitle: "Review Gmail and prepare editable drafts",
    icon: MessageSquare,
  },
  {
    id: "briefing",
    title: "Prepare a daily briefing",
    subtitle: "Configure existing daily check-in schedule",
    icon: Clock,
  },
  {
    id: "coding",
    title: "Help with coding",
    subtitle: "Architecture, debugging, and file reviews",
    icon: Terminal,
  },
  {
    id: "blank",
    title: "Start with a blank workspace",
    subtitle: "Go straight to your bots and files",
    icon: Brain,
  },
];

export function OnboardingModal({
  open,
  initialState,
  providers,
  onSaveProgress,
  onSkip,
  onComplete,
  onProvidersChanged,
}: OnboardingModalProps) {
  const [step, setStep] = useState<OnboardingStep>(initialState.last_step || "welcome");
  const [providerMode, setProviderMode] = useState<"local" | "cloud" | "explore">("local");
  const [ollamaHealth, setOllamaHealth] = useState<ProviderHealth | null>(null);
  const [lmStudioHealth, setLmStudioHealth] = useState<ProviderHealth | null>(null);
  const [detectingLocal, setDetectingLocal] = useState(false);

  const [selectedLocalProvider, setSelectedLocalProvider] = useState<"ollama" | "lmstudio">("ollama");
  const [selectedLocalModel, setSelectedLocalModel] = useState("");

  const [selectedCloudProvider, setSelectedCloudProvider] = useState("google_ai_studio");
  const [cloudKeyInput, setCloudKeyInput] = useState("");
  const [cloudTesting, setCloudTesting] = useState(false);
  const [cloudHealth, setCloudHealth] = useState<ProviderHealth | null>(null);
  const [selectedCloudModel, setSelectedCloudModel] = useState("");
  const [cloudError, setCloudError] = useState("");

  const [selectedGoal, setSelectedGoal] = useState<OnboardingGoal>(
    initialState.selected_goal || "research",
  );
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (open) {
      setStep(initialState.completed ? "welcome" : initialState.last_step || "welcome");
      setSelectedGoal(initialState.selected_goal || "research");
      setCloudError("");
    }
  }, [open, initialState]);

  const detectLocalRunners = useCallback(async () => {
    setDetectingLocal(true);
    try {
      const [ol, lm] = await Promise.all([
        checkProviderHealth("ollama", null).catch(() => null),
        checkProviderHealth("lmstudio", null).catch(() => null),
      ]);
      if (ol) setOllamaHealth(ol);
      if (lm) setLmStudioHealth(lm);

      if (ol?.available && ol.models.length > 0) {
        setSelectedLocalProvider("ollama");
        setSelectedLocalModel((prev) => (prev && ol.models.includes(prev) ? prev : ol.models[0]));
      } else if (lm?.available && lm.models.length > 0) {
        setSelectedLocalProvider("lmstudio");
        setSelectedLocalModel((prev) => (prev && lm.models.includes(prev) ? prev : lm.models[0]));
      }
    } finally {
      setDetectingLocal(false);
    }
  }, []);

  useEffect(() => {
    if (open && step === "provider") {
      void detectLocalRunners();
    }
  }, [open, step, detectLocalRunners]);

  const goToStep = useCallback(
    async (nextStep: OnboardingStep) => {
      setStep(nextStep);
      await onSaveProgress({
        ...initialState,
        completed: false,
        skipped: false,
        last_step: nextStep,
        selected_goal: selectedGoal,
      });
    },
    [initialState, onSaveProgress, selectedGoal],
  );

  const handleTestCloud = async () => {
    setCloudTesting(true);
    setCloudError("");
    try {
      const key = cloudKeyInput.trim() || null;
      if (key) {
        await saveProviderSettings(selectedCloudProvider, null, key);
        setCloudKeyInput("");
        await onProvidersChanged();
      }
      const health = await checkProviderHealth(selectedCloudProvider, null);
      setCloudHealth(health);
      if (health.available && health.models.length > 0) {
        setSelectedCloudModel((prev) =>
          prev && health.models.includes(prev) ? prev : health.models[0],
        );
      } else if (!health.available) {
        setCloudError(
          health.recovery_hint
            ? `${health.status_message}. ${health.recovery_hint}`
            : health.status_message,
        );
      }
    } catch (err) {
      setCloudError(formatBackendError(err));
    } finally {
      setCloudTesting(false);
    }
  };

  const activeLocalHealth = selectedLocalProvider === "ollama" ? ollamaHealth : lmStudioHealth;
  const localReady = Boolean(activeLocalHealth?.available && selectedLocalModel);
  const cloudReady = Boolean(cloudHealth?.available && selectedCloudModel);

  const resolvedModel: SelectedOnboardingModel | null =
    providerMode === "local" && localReady
      ? { provider: selectedLocalProvider, modelId: selectedLocalModel }
      : providerMode === "cloud" && cloudReady
        ? { provider: selectedCloudProvider, modelId: selectedCloudModel }
        : null;

  const canContinueFromProvider =
    providerMode === "explore" ||
    (providerMode === "local" && localReady) ||
    (providerMode === "cloud" && cloudReady);

  const handleFinish = async () => {
    setSubmitting(true);
    try {
      await onComplete(selectedGoal, resolvedModel);
    } finally {
      setSubmitting(false);
    }
  };

  const stepIndex = step === "welcome" ? 1 : step === "provider" ? 2 : 3;
  const providerSummary = (id: string) => providers.find((p) => p.provider === id);

  return (
    <Dialog open={open} onOpenChange={(next) => { if (!next && !submitting) void onSkip(step); }}>
      <DialogContent showCloseButton={false} className="max-w-[640px] max-h-[90vh] overflow-y-auto p-6">
        <div className="flex items-center justify-between gap-3 mb-2">
          <span className="text-[12px]" style={{ color: "var(--text-muted)" }}>
            Step {stepIndex} of 3
          </span>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={submitting}
            onClick={() => void onSkip(step)}
          >
            Skip setup
          </Button>
        </div>

        {step === "welcome" && (
          <div className="flex flex-col items-center text-center py-6 space-y-5">
            <BotAvatar avatarId="wisk" name="Wisk" size="lg" mood="idle" animated />
            <DialogHeader className="items-center space-y-2">
              <DialogTitle className="text-[24px] font-semibold tracking-tight">
                Meet your local AI team
              </DialogTitle>
              <DialogDescription className="max-w-[420px] text-[14px] leading-relaxed">
                Your bots, memory, and files stay on your computer. Run local models offline, or bring your own API keys—no WiskBot account required.
              </DialogDescription>
            </DialogHeader>
            <div className="pt-2">
              <Button type="button" onClick={() => void goToStep("provider")}>
                Get started
              </Button>
            </div>
          </div>
        )}

        {step === "provider" && (
          <div className="space-y-4">
            <DialogHeader>
              <DialogTitle className="text-[20px]">Choose your AI</DialogTitle>
              <DialogDescription>
                Use a local model offline, connect an API provider, or explore WiskBot first.
              </DialogDescription>
            </DialogHeader>

            <div className="grid grid-cols-3 gap-2" role="tablist" aria-label="AI mode">
              {[
                { id: "local" as const, label: "Run locally", note: "Offline · free" },
                { id: "cloud" as const, label: "Cloud provider", note: "BYO API key" },
                { id: "explore" as const, label: "Explore first", note: "No model needed" },
              ].map((opt) => {
                const active = providerMode === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    onClick={() => setProviderMode(opt.id)}
                    className="rounded-xl p-3 text-left transition-colors"
                    style={{
                      background: active ? "var(--brand-emerald-soft)" : "var(--bg-sidebar)",
                      color: active ? "var(--brand-emerald-ink)" : "var(--text-primary)",
                    }}
                  >
                    <div className="text-[13px] font-semibold">{opt.label}</div>
                    <div className="text-[11.5px] opacity-80">{opt.note}</div>
                  </button>
                );
              })}
            </div>

            {providerMode === "local" && (
              <div className="space-y-3 rounded-xl p-4" style={{ background: "var(--bg-sidebar)" }}>
                <div className="flex items-center justify-between">
                  <span className="text-[12.5px] font-medium" style={{ color: "var(--text-secondary)" }}>
                    Local model runners (works offline once installed)
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={detectingLocal}
                    onClick={() => void detectLocalRunners()}
                  >
                    <RefreshCw size={13} aria-hidden="true" />
                    {detectingLocal ? "Checking…" : "Refresh"}
                  </Button>
                </div>

                {(["ollama", "lmstudio"] as const).map((id) => {
                  const h = id === "ollama" ? ollamaHealth : lmStudioHealth;
                  const label = id === "ollama" ? "Ollama" : "LM Studio";
                  const chosen = selectedLocalProvider === id;
                  return (
                    <div
                      key={id}
                      className="rounded-lg p-3 space-y-2"
                      style={{
                        background: "var(--bg-surface)",
                        outline: chosen ? "1.5px solid var(--brand-emerald)" : "none",
                      }}
                      onClick={() => {
                        setSelectedLocalProvider(id);
                        if (h?.models[0]) setSelectedLocalModel(h.models[0]);
                      }}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2">
                          <ProviderLogo provider={id} size={18} />
                          <span className="text-[13.5px] font-semibold">{label}</span>
                        </div>
                        <span
                          className="text-[11.5px] font-medium"
                          style={{
                            color: h?.available && h.models.length > 0
                              ? "var(--brand-emerald-ink)"
                              : "var(--text-muted)",
                          }}
                        >
                          {detectingLocal && !h
                            ? "Checking…"
                            : h?.available && h.models.length > 0
                              ? `${h.models.length} model${h.models.length === 1 ? "" : "s"}`
                              : h?.available
                                ? "No models loaded"
                                : "Server not reachable"}
                        </span>
                      </div>
                      {h && h.models.length === 0 && h.recovery_hint && (
                        <p className="text-[12px]" style={{ color: "var(--text-muted)" }}>
                          {h.recovery_hint}
                        </p>
                      )}
                      {chosen && h?.available && h.models.length > 0 && (
                        <div className="flex items-center gap-2 pt-1">
                          <select
                            className="flex-1 rounded-md px-2.5 py-1.5 text-[13px]"
                            style={{ background: "var(--bg-sidebar)", color: "var(--text-primary)" }}
                            value={selectedLocalModel}
                            onChange={(e) => setSelectedLocalModel(e.target.value)}
                            aria-label={`Choose ${label} model`}
                          >
                            {h.models.map((m) => (
                              <option key={m} value={m}>
                                {m}
                              </option>
                            ))}
                          </select>
                          <span className="text-[11.5px] whitespace-nowrap" style={{ color: "var(--text-muted)" }}>
                            Tools: {estimateToolSupport(id, selectedLocalModel) === "likely" ? "likely" : "unverified"}
                          </span>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            {providerMode === "cloud" && (
              <div className="space-y-3 rounded-xl p-4" style={{ background: "var(--bg-sidebar)" }}>
                <p className="text-[12px]" style={{ color: "var(--text-muted)" }}>
                  Cloud API calls leave your computer and may incur provider charges. Keys are stored in your OS keyring—never inside `onboarding.json`.
                </p>
                <div className="grid grid-cols-4 gap-1.5">
                  {CLOUD_PROVIDERS.map((id) => {
                    const spec = providerSummary(id);
                    const active = selectedCloudProvider === id;
                    return (
                      <button
                        key={id}
                        type="button"
                        onClick={() => {
                          setSelectedCloudProvider(id);
                          setCloudHealth(null);
                          setCloudError("");
                          setSelectedCloudModel("");
                        }}
                        className="flex items-center gap-1.5 rounded-lg px-2 py-2 text-[12px] font-medium truncate"
                        style={{
                          background: active ? "var(--brand-emerald-soft)" : "var(--bg-surface)",
                          color: active ? "var(--brand-emerald-ink)" : "var(--text-primary)",
                        }}
                      >
                        <ProviderLogo provider={id} size={14} />
                        <span className="truncate">{spec?.name ?? id}</span>
                      </button>
                    );
                  })}
                </div>
                <div className="flex gap-2">
                  <Input
                    type="password"
                    autoComplete="off"
                    value={cloudKeyInput}
                    onChange={(e) => setCloudKeyInput(e.target.value)}
                    placeholder={
                      providerSummary(selectedCloudProvider)?.has_api_key
                        ? "Saved in keyring (enter new key to replace)"
                        : "Paste API key"
                    }
                    aria-label="Provider API key"
                  />
                  <Button
                    type="button"
                    variant="secondary"
                    disabled={cloudTesting}
                    onClick={() => void handleTestCloud()}
                  >
                    {cloudTesting ? "Testing…" : "Test"}
                  </Button>
                </div>
                {cloudError && (
                  <div
                    role="alert"
                    className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12px]"
                    style={{ background: "var(--danger-bg)", color: "var(--danger-text)" }}
                  >
                    <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <span>{cloudError}</span>
                  </div>
                )}
                {cloudHealth?.available && cloudHealth.models.length > 0 && (
                  <div className="space-y-1.5">
                    <div className="flex items-center gap-1.5 text-[12px]" style={{ color: "var(--brand-emerald-ink)" }}>
                      <Check size={14} aria-hidden="true" />
                      <span>{cloudHealth.status_message}</span>
                    </div>
                    <select
                      className="w-full rounded-md px-2.5 py-1.5 text-[13px]"
                      style={{ background: "var(--bg-surface)", color: "var(--text-primary)" }}
                      value={selectedCloudModel}
                      onChange={(e) => setSelectedCloudModel(e.target.value)}
                      aria-label="Choose cloud model"
                    >
                      {cloudHealth.models.map((m) => (
                        <option key={m} value={m}>
                          {m}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>
            )}

            {providerMode === "explore" && (
              <div className="rounded-xl p-4 text-[13px] space-y-1.5" style={{ background: "var(--bg-sidebar)" }}>
                <p className="font-medium">No problem—look around first.</p>
                <p style={{ color: "var(--text-secondary)" }}>
                  File Organizer works immediately without a model. Chat, Research, and Inbox drafts will ask you to pick a model when you&apos;re ready. WiskBot never simulates fake AI replies.
                </p>
              </div>
            )}

            <div className="flex items-center justify-between pt-2">
              <Button type="button" variant="ghost" onClick={() => void goToStep("welcome")}>
                Back
              </Button>
              <Button
                type="button"
                disabled={!canContinueFromProvider}
                onClick={() => void goToStep("goal")}
              >
                Continue
              </Button>
            </div>
          </div>
        )}

        {step === "goal" && (
          <div className="space-y-4">
            <DialogHeader>
              <DialogTitle className="text-[20px]">What do you want to accomplish first?</DialogTitle>
              <DialogDescription>
                Pick a starting point. You can switch or open any workflow later from the composer menu.
              </DialogDescription>
            </DialogHeader>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              {GOALS.map((g) => {
                const Icon = g.icon;
                const active = selectedGoal === g.id;
                return (
                  <button
                    key={g.id}
                    type="button"
                    onClick={() => setSelectedGoal(g.id)}
                    className="flex items-start gap-3 rounded-xl p-3 text-left transition-colors"
                    style={{
                      background: active ? "var(--brand-emerald-soft)" : "var(--bg-sidebar)",
                      color: active ? "var(--brand-emerald-ink)" : "var(--text-primary)",
                    }}
                  >
                    <Icon size={17} strokeWidth={1.5} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <div className="min-w-0">
                      <div className="text-[13px] font-semibold">{g.title}</div>
                      <div className="text-[12px] opacity-80">{g.subtitle}</div>
                    </div>
                  </button>
                );
              })}
            </div>

            <div className="flex items-center justify-between pt-2">
              <Button type="button" variant="ghost" onClick={() => void goToStep("provider")}>
                Back
              </Button>
              <Button type="button" disabled={submitting} onClick={() => void handleFinish()}>
                {submitting ? "Opening…" : "Open workspace"}
              </Button>
            </div>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
