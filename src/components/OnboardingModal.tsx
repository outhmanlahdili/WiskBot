import { useCallback, useEffect, useState } from "react";
import {
  checkProviderHealth,
  detectAcpAgents,
  estimateToolSupport,
  formatBackendError,
  saveProviderSettings,
  verifyCloudModel,
} from "../api/bots";
import {
  resolveOnboardingCloudModel,
  validateCloudTestInput,
  type SelectedOnboardingModel,
} from "../lib/onboardingFlow";
import type {
  AcpAgentStatus,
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
import { SegmentedControl } from "./ui/segmented-control-clean";

export type { SelectedOnboardingModel };

interface OnboardingModalProps {
  open: boolean;
  initialState: OnboardingState;
  providers: ProviderSettingsSummary[];
  onSaveProgress: (next: OnboardingState) => Promise<void>;
  onSkip: (step: OnboardingStep) => Promise<void>;
  onComplete: (goal: OnboardingGoal, selectedModel: SelectedOnboardingModel | null) => Promise<boolean>;
  onProvidersChanged: () => Promise<void>;
}

const CLOUD_PROVIDERS: Array<{ id: string; shortName: string }> = [
  { id: "google_ai_studio", shortName: "Google AI" },
  { id: "openrouter", shortName: "OpenRouter" },
  { id: "groq", shortName: "Groq" },
  { id: "openai", shortName: "OpenAI" },
  { id: "anthropic", shortName: "Anthropic" },
  { id: "deepseek", shortName: "DeepSeek" },
  { id: "mistral", shortName: "Mistral" },
  { id: "xai", shortName: "xAI" },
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
    subtitle: "Sourced report with real links",
    icon: Search,
  },
  {
    id: "organize",
    title: "Organize my files",
    subtitle: "Safe preview, works offline",
    icon: FolderOpen,
  },
  {
    id: "inbox",
    title: "Manage my inbox",
    subtitle: "Review Gmail and draft replies",
    icon: MessageSquare,
  },
  {
    id: "briefing",
    title: "Prepare a daily briefing",
    subtitle: "Set up a daily check-in routine",
    icon: Clock,
  },
  {
    id: "coding",
    title: "Help with coding",
    subtitle: "Debugging and code reviews",
    icon: Terminal,
  },
  {
    id: "blank",
    title: "Blank workspace",
    subtitle: "Go straight to your bots",
    icon: Brain,
  },
];

const AI_MODE_OPTIONS = [
  { value: "cloud" as const, label: "Cloud API" },
  { value: "cli" as const, label: "CLI (ACP)" },
  { value: "local" as const, label: "Local" },
  { value: "explore" as const, label: "Explore first" },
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
  const [providerMode, setProviderMode] = useState<"local" | "cloud" | "cli" | "explore">("cloud");
  const [acpAgents, setAcpAgents] = useState<AcpAgentStatus[]>([]);
  const [detectingAcp, setDetectingAcp] = useState(false);
  const [selectedAcpProvider, setSelectedAcpProvider] = useState("acp_claude");
  const [acpHealthById, setAcpHealthById] = useState<Record<string, ProviderHealth>>({});
  const [acpTestingId, setAcpTestingId] = useState<string | null>(null);
  const [acpError, setAcpError] = useState("");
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
  const [verifiedCloudModels, setVerifiedCloudModels] = useState<string[]>([]);
  const [unavailableCloudModels, setUnavailableCloudModels] = useState<string[]>([]);
  const [cloudVerifyNotice, setCloudVerifyNotice] = useState("");
  const [cloudError, setCloudError] = useState("");

  const [selectedGoal, setSelectedGoal] = useState<OnboardingGoal>(
    initialState.selected_goal || "research",
  );
  const [submitting, setSubmitting] = useState(false);
  const [finishError, setFinishError] = useState("");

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

  const detectAcpRunners = useCallback(async () => {
    setDetectingAcp(true);
    try {
      const list = await detectAcpAgents();
      setAcpAgents(list);
      const firstInstalled = list.find((a) => a.installed);
      if (firstInstalled) {
        setSelectedAcpProvider((prev) =>
          list.some((a) => a.provider === prev && a.installed) ? prev : firstInstalled.provider,
        );
      }
    } catch {
      // Non-fatal outside desktop shell.
    } finally {
      setDetectingAcp(false);
    }
  }, []);

  useEffect(() => {
    if (open && step === "provider") {
      void detectLocalRunners();
      void detectAcpRunners();
    }
  }, [open, step, detectLocalRunners, detectAcpRunners]);

  const handleTestAcp = async (providerId: string) => {
    setAcpTestingId(providerId);
    setAcpError("");
    try {
      const res = await checkProviderHealth(providerId, null);
      setAcpHealthById((prev) => ({ ...prev, [providerId]: res }));
      if (!res.available) {
        setAcpError(
          res.recovery_hint ? `${res.status_message} ${res.recovery_hint}` : res.status_message,
        );
      }
    } catch (err) {
      setAcpError(formatBackendError(err));
    } finally {
      setAcpTestingId(null);
    }
  };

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

  const runCloudVerification = async (preferredModel?: string) => {
    setCloudTesting(true);
    setCloudError("");
    setCloudVerifyNotice("");
    try {
      const key = cloudKeyInput.trim() || null;
      if (key) {
        await saveProviderSettings(selectedCloudProvider, null, key);
        setCloudKeyInput("");
        setVerifiedCloudModels([]);
        setUnavailableCloudModels([]);
        await onProvidersChanged();
      }
      const res = await resolveOnboardingCloudModel({
        provider: selectedCloudProvider,
        preferredModel: key ? undefined : preferredModel,
        checkHealth: () =>
          !key && cloudHealth?.available && cloudHealth.models.length > 0 && preferredModel
            ? Promise.resolve(cloudHealth)
            : checkProviderHealth(selectedCloudProvider, null),
        verifyCandidates: (candidates) =>
          verifyCloudModel(selectedCloudProvider, candidates, null),
        formatError: formatBackendError,
      });
      if (res.health) setCloudHealth(res.health);
      if (res.unavailableModels.length > 0) {
        setUnavailableCloudModels((prev) => [
          ...new Set([...prev, ...res.unavailableModels]),
        ]);
      }
      if (res.ok && res.verifiedModel) {
        setSelectedCloudModel(res.verifiedModel);
        setVerifiedCloudModels((prev) =>
          prev.includes(res.verifiedModel!) ? prev : [...prev, res.verifiedModel!],
        );
        setCloudVerifyNotice(res.notice ?? `Verified '${res.verifiedModel}'.`);
      } else {
        if (res.health?.models.length && !selectedCloudModel) {
          setSelectedCloudModel(res.health.models[0]);
        }
        setCloudError(res.error ?? "Could not verify a working chat model.");
      }
    } catch (err) {
      setCloudError(formatBackendError(err));
    } finally {
      setCloudTesting(false);
    }
  };

  const handleTestCloud = async () => {
    if (cloudTesting) return;
    const hasSaved = Boolean(providerSummary(selectedCloudProvider)?.has_api_key);
    const inputErr = validateCloudTestInput(cloudKeyInput, hasSaved);
    if (inputErr) {
      setCloudError(inputErr);
      return;
    }
    const explicitPick =
      cloudHealth?.available &&
      selectedCloudModel &&
      !verifiedCloudModels.includes(selectedCloudModel)
        ? selectedCloudModel
        : undefined;
    await runCloudVerification(explicitPick);
  };

  const activeLocalHealth = selectedLocalProvider === "ollama" ? ollamaHealth : lmStudioHealth;
  const localReady = Boolean(activeLocalHealth?.available && selectedLocalModel);
  const selectedCloudVerified = Boolean(
    cloudHealth?.available &&
      selectedCloudModel &&
      verifiedCloudModels.includes(selectedCloudModel),
  );
  const selectedAcpReady = Boolean(acpHealthById[selectedAcpProvider]?.available);
  const cloudReady = selectedCloudVerified;

  const resolvedModel: SelectedOnboardingModel | null =
    providerMode === "cloud" && cloudReady
      ? {
          provider: selectedCloudProvider,
          modelId: selectedCloudModel,
          mode: "cloud",
          verified: true,
        }
      : providerMode === "cli" && selectedAcpReady
        ? {
            provider: selectedAcpProvider,
            modelId: acpHealthById[selectedAcpProvider]?.models[0] || "default",
            mode: "cloud",
            verified: true,
          }
        : providerMode === "local" && localReady
          ? { provider: selectedLocalProvider, modelId: selectedLocalModel, mode: "local" }
          : null;

  const canContinueFromProvider =
    providerMode === "explore" ||
    (providerMode === "local" && localReady) ||
    (providerMode === "cloud" && cloudReady) ||
    (providerMode === "cli" && selectedAcpReady);

  const continueHint =
    providerMode === "local" && !localReady
      ? "Start a local runner or pick Explore first"
      : providerMode === "cli" && !selectedAcpReady
        ? "Test an installed CLI to continue"
        : providerMode === "cloud" && !cloudReady
          ? cloudHealth?.available && selectedCloudModel
            ? "Verify selected model to continue"
            : "Test your key to continue"
          : null;

  const handleFinish = async () => {
    setSubmitting(true);
    setFinishError("");
    try {
      await onComplete(selectedGoal, resolvedModel);
    } catch (err) {
      setFinishError(formatBackendError(err));
    } finally {
      setSubmitting(false);
    }
  };

  const stepIndex = step === "welcome" ? 1 : step === "provider" ? 2 : 3;
  const providerSummary = (id: string) => providers.find((p) => p.provider === id);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !submitting) void onSkip(step);
      }}
    >
      <DialogContent
        showCloseButton={false}
        className="w-[calc(100vw-2rem)] sm:max-w-[580px] max-h-[88vh] overflow-y-auto overflow-x-hidden p-6 gap-5"
      >
        <div className="flex items-center justify-between gap-4">
          <div className="flex items-center gap-3 min-w-0">
            <div className="flex items-center gap-1" aria-hidden="true">
              {[1, 2, 3].map((i) => (
                <span
                  key={i}
                  className="h-1 w-5 rounded-full transition-colors duration-150"
                  style={{
                    background:
                      i <= stepIndex ? "var(--brand-emerald)" : "var(--border-subtle)",
                  }}
                />
              ))}
            </div>
            <span
              className="text-[12px] tabular-nums whitespace-nowrap"
              style={{ color: "var(--text-muted)" }}
            >
              Step {stepIndex} of 3
            </span>
          </div>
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
              <DialogDescription className="max-w-[400px] text-[13.5px] leading-relaxed">
                Your bots, memory, and files stay on your computer. Connect your own cloud API key in under a minute—or run local models offline whenever you want. No WiskBot account required.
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
          <div className="space-y-4 min-w-0">
            <DialogHeader>
              <DialogTitle className="text-[20px]">Choose your AI</DialogTitle>
              <DialogDescription>
                Connect your own cloud API key (recommended), optionally run offline models locally, or explore first.
              </DialogDescription>
            </DialogHeader>

            <SegmentedControl
              kind="tabs"
              variant="tray"
              size="lg"
              fullWidth
              aria-label="AI mode"
              value={providerMode}
              onChange={(val) => setProviderMode(val)}
              options={AI_MODE_OPTIONS}
            />

            {providerMode === "cli" && (
              <div
                className="space-y-2.5 rounded-xl p-4 min-w-0"
                style={{ background: "var(--bg-sidebar)" }}
              >
                <div className="flex items-center justify-between gap-2">
                  <span
                    className="text-[12px] font-medium"
                    style={{ color: "var(--text-secondary)" }}
                  >
                    Reuse an existing CLI login (no API key needed)
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    disabled={detectingAcp}
                    onClick={() => void detectAcpRunners()}
                  >
                    <RefreshCw size={12} aria-hidden="true" />
                    {detectingAcp ? "Checking…" : "Refresh"}
                  </Button>
                </div>

                {acpAgents.map((agent) => {
                  const chosen = selectedAcpProvider === agent.provider;
                  const h = acpHealthById[agent.provider];
                  const isTesting = acpTestingId === agent.provider;
                  const ok = Boolean(h?.available);
                  return (
                    <div
                      key={agent.provider}
                      role="button"
                      tabIndex={0}
                      onClick={() => {
                        setSelectedAcpProvider(agent.provider);
                        setAcpError("");
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          setSelectedAcpProvider(agent.provider);
                          setAcpError("");
                        }
                      }}
                      className="rounded-lg p-3 space-y-1.5 cursor-pointer transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                      style={{
                        background: "var(--bg-surface)",
                        border: `1px solid ${chosen ? "var(--brand-emerald)" : "var(--border-subtle)"}`,
                      }}
                    >
                      <div className="flex items-center justify-between gap-3">
                        <div className="flex items-center gap-2.5 min-w-0">
                          <ProviderLogo provider={agent.provider} size={17} />
                          <span className="text-[13px] font-medium truncate">{agent.name}</span>
                        </div>
                        <div
                          className="flex items-center gap-2 shrink-0"
                          onClick={(e) => e.stopPropagation()}
                        >
                          <span
                            className="inline-flex items-center gap-1.5 text-[11.5px] whitespace-nowrap"
                            style={{
                              color:
                                ok || agent.installed
                                  ? "var(--brand-emerald-ink)"
                                  : "var(--text-muted)",
                            }}
                          >
                            <span
                              className="size-1.5 rounded-full"
                              style={{
                                background:
                                  ok || agent.installed
                                    ? "var(--brand-emerald)"
                                    : "var(--text-muted)",
                                opacity: ok || agent.installed ? 1 : 0.45,
                              }}
                            />
                            {ok ? "Ready" : agent.installed ? "Installed" : "Not found"}
                          </span>
                          <Button
                            type="button"
                            variant="secondary"
                            size="xs"
                            disabled={isTesting}
                            onClick={() => {
                              setSelectedAcpProvider(agent.provider);
                              void handleTestAcp(agent.provider);
                            }}
                          >
                            {isTesting ? "Testing…" : "Test"}
                          </Button>
                        </div>
                      </div>
                      {chosen && h?.available && (
                        <p className="text-[11.5px]" style={{ color: "var(--brand-emerald-ink)" }}>
                          {h.status_message}
                        </p>
                      )}
                      {chosen && !agent.installed && !h && (
                        <p className="text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                          {agent.install_hint}
                        </p>
                      )}
                    </div>
                  );
                })}

                {acpError && (
                  <div
                    role="alert"
                    className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12px] leading-relaxed"
                    style={{
                      background: "var(--danger-bg)",
                      color: "var(--danger-text)",
                      border: "1px solid var(--danger-border)",
                    }}
                  >
                    <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <span className="min-w-0 break-words">{acpError}</span>
                  </div>
                )}
              </div>
            )}

            {providerMode === "local" && (
              <div
                className="space-y-2.5 rounded-xl p-4 min-w-0"
                style={{ background: "var(--bg-sidebar)" }}
              >
                <div className="flex items-center justify-between gap-2">
                  <span
                    className="text-[12px] font-medium"
                    style={{ color: "var(--text-secondary)" }}
                  >
                    Offline model runners on this computer
                  </span>
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    disabled={detectingLocal}
                    onClick={() => void detectLocalRunners()}
                  >
                    <RefreshCw size={12} aria-hidden="true" />
                    {detectingLocal ? "Checking…" : "Refresh"}
                  </Button>
                </div>

                {(["ollama", "lmstudio"] as const).map((id) => {
                  const h = id === "ollama" ? ollamaHealth : lmStudioHealth;
                  const label = id === "ollama" ? "Ollama" : "LM Studio";
                  const chosen = selectedLocalProvider === id;
                  const ready = Boolean(h?.available && h.models.length > 0);
                  return (
                    <div
                      key={id}
                      role="button"
                      tabIndex={0}
                      onClick={() => {
                        setSelectedLocalProvider(id);
                        if (h?.models[0]) setSelectedLocalModel(h.models[0]);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          setSelectedLocalProvider(id);
                          if (h?.models[0]) setSelectedLocalModel(h.models[0]);
                        }
                      }}
                      className="rounded-lg p-3.5 space-y-2 cursor-pointer transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                      style={{
                        background: "var(--bg-surface)",
                        border: `1px solid ${chosen ? "var(--brand-emerald)" : "var(--border-subtle)"}`,
                      }}
                    >
                      <div className="flex items-center justify-between gap-3">
                        <div className="flex items-center gap-2.5 min-w-0">
                          <ProviderLogo provider={id} size={18} />
                          <span className="text-[13.5px] font-medium">{label}</span>
                        </div>
                        <span
                          className="inline-flex items-center gap-1.5 text-[11.5px] font-medium whitespace-nowrap shrink-0"
                          style={{
                            color: ready ? "var(--brand-emerald-ink)" : "var(--text-muted)",
                          }}
                        >
                          <span
                            className="size-1.5 rounded-full shrink-0"
                            style={{
                              background: ready
                                ? "var(--brand-emerald)"
                                : "var(--text-muted)",
                              opacity: ready ? 1 : 0.45,
                            }}
                          />
                          {detectingLocal && !h
                            ? "Checking…"
                            : ready
                              ? `${h!.models.length} model${h!.models.length === 1 ? "" : "s"}`
                              : h?.available
                                ? "No models loaded"
                                : "Not running"}
                        </span>
                      </div>
                      {h && h.models.length === 0 && h.recovery_hint && (
                        <p className="text-[12px] leading-relaxed" style={{ color: "var(--text-muted)" }}>
                          {h.recovery_hint}
                        </p>
                      )}
                      {chosen && ready && (
                        <div
                          className="flex flex-wrap items-center gap-2.5 pt-1"
                          onClick={(e) => e.stopPropagation()}
                        >
                          <select
                            className="flex-1 min-w-[160px] h-8 rounded-lg px-2.5 text-[12.5px] appearance-auto outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                            style={{
                              background: "var(--bg-sidebar)",
                              color: "var(--text-primary)",
                              border: "1px solid var(--border-subtle)",
                            }}
                            value={selectedLocalModel}
                            onChange={(e) => setSelectedLocalModel(e.target.value)}
                            aria-label={`Choose ${label} model`}
                          >
                            {h!.models.map((m) => (
                              <option key={m} value={m}>
                                {m}
                              </option>
                            ))}
                          </select>
                          <span
                            className="text-[11.5px] whitespace-nowrap"
                            style={{ color: "var(--text-muted)" }}
                          >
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
              <div
                className="space-y-3.5 rounded-xl p-4 min-w-0"
                style={{ background: "var(--bg-sidebar)" }}
              >
                <p className="text-[12px] leading-relaxed" style={{ color: "var(--text-muted)" }}>
                  Cloud requests leave your computer and may incur provider charges. Keys stay in your OS keyring.
                </p>

                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {CLOUD_PROVIDERS.map(({ id, shortName }) => {
                    const saved = Boolean(providerSummary(id)?.has_api_key);
                    const active = selectedCloudProvider === id;
                    return (
                      <button
                        key={id}
                        type="button"
                        onClick={() => {
                          setSelectedCloudProvider(id);
                          setCloudHealth(null);
                          setCloudError("");
                          setCloudVerifyNotice("");
                          setSelectedCloudModel("");
                          setVerifiedCloudModels([]);
                          setUnavailableCloudModels([]);
                        }}
                        className="flex items-center gap-2 h-9 rounded-lg px-2.5 text-[12.5px] font-medium cursor-pointer transition-colors duration-150 min-w-0 outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                        style={{
                          background: active
                            ? "var(--brand-emerald-soft)"
                            : "var(--bg-surface)",
                          color: active
                            ? "var(--brand-emerald-ink)"
                            : "var(--text-primary)",
                          border: `1px solid ${active ? "var(--brand-emerald)" : "var(--border-subtle)"}`,
                        }}
                      >
                        <ProviderLogo provider={id} size={15} />
                        <span className="truncate">{shortName}</span>
                        {saved && (
                          <span
                            className="ml-auto size-1.5 rounded-full shrink-0"
                            style={{ background: "var(--brand-emerald)" }}
                            title="Key saved in OS keyring"
                          />
                        )}
                      </button>
                    );
                  })}
                </div>

                <div className="flex items-center gap-2">
                  <Input
                    type="password"
                    autoComplete="off"
                    value={cloudKeyInput}
                    onChange={(e) => setCloudKeyInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleTestCloud();
                      }
                    }}
                    placeholder={
                      providerSummary(selectedCloudProvider)?.has_api_key
                        ? "Saved in keyring — enter a new key to replace"
                        : "Paste API key"
                    }
                    aria-label="Provider API key"
                    className="flex-1"
                    style={{
                      background: "var(--bg-surface)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  />
                  <Button
                    type="button"
                    variant="secondary"
                    disabled={cloudTesting}
                    onClick={() => void handleTestCloud()}
                  >
                    {cloudTesting
                      ? "Verifying…"
                      : cloudHealth?.available && selectedCloudModel && !selectedCloudVerified
                        ? "Verify model"
                        : "Test & load models"}
                  </Button>
                </div>

                {cloudError && (
                  <div
                    role="alert"
                    className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12px] leading-relaxed"
                    style={{
                      background: "var(--danger-bg)",
                      color: "var(--danger-text)",
                      border: "1px solid var(--danger-border)",
                    }}
                  >
                    <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                    <span className="min-w-0 break-words">{cloudError}</span>
                  </div>
                )}

                {cloudHealth?.available && cloudHealth.models.length > 0 && (
                  <div className="space-y-2">
                    <div
                      className="flex items-center gap-1.5 text-[12px]"
                      style={{
                        color: selectedCloudVerified
                          ? "var(--brand-emerald-ink)"
                          : "var(--text-muted)",
                      }}
                    >
                      <Check size={14} aria-hidden="true" />
                      <span>
                        {selectedCloudVerified && cloudVerifyNotice
                          ? cloudVerifyNotice
                          : cloudHealth.status_message}
                      </span>
                    </div>
                    <select
                      className="w-full h-9 rounded-lg px-2.5 text-[13px] appearance-auto outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                      style={{
                        background: "var(--bg-surface)",
                        color: "var(--text-primary)",
                        border: "1px solid var(--border-subtle)",
                      }}
                      value={selectedCloudModel}
                      onChange={(e) => {
                        setSelectedCloudModel(e.target.value);
                        setCloudError("");
                        setCloudVerifyNotice("");
                      }}
                      aria-label="Choose cloud model"
                    >
                      {cloudHealth.models.map((m) => (
                        <option key={m} value={m}>
                          {unavailableCloudModels.includes(m)
                            ? `${m} (unavailable)`
                            : verifiedCloudModels.includes(m)
                              ? `${m} (verified)`
                              : m}
                        </option>
                      ))}
                    </select>
                  </div>
                )}
              </div>
            )}

            {providerMode === "explore" && (
              <div
                className="rounded-xl p-4 text-[13px] space-y-1.5 leading-relaxed"
                style={{ background: "var(--bg-sidebar)" }}
              >
                <p className="font-medium">Look around first</p>
                <p style={{ color: "var(--text-secondary)" }}>
                  File Organizer works immediately without a model. Chat, Research, and Inbox drafts will prompt you to pick a model when you&apos;re ready. WiskBot never simulates fake AI replies.
                </p>
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
              <Button type="button" variant="ghost" onClick={() => void goToStep("welcome")}>
                Back
              </Button>
              <div className="flex items-center gap-3">
                {continueHint && (
                  <span className="text-[12px]" style={{ color: "var(--text-muted)" }}>
                    {continueHint}
                  </span>
                )}
                <Button
                  type="button"
                  disabled={!canContinueFromProvider}
                  onClick={() => void goToStep("goal")}
                >
                  Continue
                </Button>
              </div>
            </div>
          </div>
        )}

        {step === "goal" && (
          <div className="space-y-4 min-w-0">
            <DialogHeader>
              <DialogTitle className="text-[20px]">What do you want to start with?</DialogTitle>
              <DialogDescription>
                Pick a starting point. You can open any workflow anytime from the composer menu.
              </DialogDescription>
            </DialogHeader>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              {GOALS.map((g) => {
                const Icon = g.icon;
                const active = selectedGoal === g.id;
                return (
                  <button
                    key={g.id}
                    type="button"
                    onClick={() => setSelectedGoal(g.id)}
                    className="flex items-start gap-3 rounded-xl p-3.5 text-left cursor-pointer transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
                    style={{
                      background: active
                        ? "var(--brand-emerald-soft)"
                        : "var(--bg-sidebar)",
                      color: active
                        ? "var(--brand-emerald-ink)"
                        : "var(--text-primary)",
                      border: `1px solid ${active ? "var(--brand-emerald)" : "var(--border-subtle)"}`,
                    }}
                  >
                    <Icon
                      size={16}
                      strokeWidth={1.5}
                      className="mt-0.5 shrink-0 opacity-85"
                      aria-hidden="true"
                    />
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-[13px] font-medium">{g.title}</div>
                      <div
                        className="text-[12px] leading-snug"
                        style={{
                          color: active ? "var(--brand-emerald-ink)" : "var(--text-muted)",
                          opacity: active ? 0.85 : 1,
                        }}
                      >
                        {g.subtitle}
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>

            {finishError && (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12px] leading-relaxed"
                style={{
                  background: "var(--danger-bg)",
                  color: "var(--danger-text)",
                  border: "1px solid var(--danger-border)",
                }}
              >
                <AlertTriangle size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
                <span className="min-w-0 break-words">{finishError}</span>
              </div>
            )}

            <div className="flex items-center justify-between pt-1">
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
