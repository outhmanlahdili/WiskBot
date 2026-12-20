import { useEffect, useRef, useState, type CSSProperties } from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Brain,
  Check,
  ChevronDown,
  Copy,
  FileText,
  MoreHorizontal,
  PanelRight,
  Plus,
  RefreshCw,
  SlidersHorizontal,
  Square,
  Trash2,
  X,
} from "@/components/icons";
import type {
  ApprovalDecision,
  BotDetails,
  BotSummary,
  ChatMessage,
  ContextBudget,
  InspectorTab,
  ProviderHealth,
  QueuedApproval,
  ToolApprovalRequest,
  ToolCallRecord,
} from "../types/bot";
import { getBotAccent } from "../utils/botAccent";
import { ContextMeter } from "@/components/ui/chatcn/context-meter";
import { MessageError, type MessageErrorKind } from "@/components/ui/chatcn/message-error";
import {
  GlassLayer,
  GlassSwap,
  type GlassDroplet,
  type GlassOptics,
} from "@/components/liquid-glass/glass-layer";
import {
  GlassMenu,
  GlassMenuContent,
  GlassMenuItem,
  GlassMenuSeparator,
  GlassMenuTrigger,
} from "@/components/liquid-glass/glass-menu";
import {
  GlassPopover,
  GlassPopoverContent,
  GlassPopoverTrigger,
} from "@/components/liquid-glass/glass-popover";
import { GlassSelect } from "@/components/liquid-glass/glass-select";
import { Button } from "@/components/ui/button";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { MessageActions } from "@/components/ui/message-actions-clean";
import { ThinkingLoader } from "@/components/ui/thinking-loader-clean";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ApprovalCard } from "./ApprovalCard";
import { BotAvatar } from "./BotAvatar";
import { MarkdownMessage } from "./MarkdownMessage";
import { ToolCallBlock } from "./ToolCallBlock";

const PROVIDER_OPTIONS = [
  { value: "ollama", label: "Ollama" },
  { value: "lmstudio", label: "LM Studio" },
  { value: "google_ai_studio", label: "Google AI Studio" },
  { value: "groq", label: "Groq" },
  { value: "openrouter", label: "OpenRouter" },
];

const COMPOSER_GLASS_OPTICS: GlassOptics = {
  rim: 1.05,
  inner: 0.45,
  reflection: 0.55,
  caustic: 0.45,
  mirror: 0.35,
  outlineAlpha: 0.14,
  outlineWidth: 0.85,
  shadow: 1.1,
  shadowSoftness: 2.2,
  shadowOffset: 1.2,
  dark: {
    tint: 0.56,
    tintColor: "#1a1a1d",
    outlineColor: "#ffffff",
    outlineAlpha: 0.1,
  },
};

function defaultModelForProvider(provider: string): string {
  switch (provider) {
    case "ollama":
      return "llama3.2";
    case "lmstudio":
      return "local-model";
    case "google_ai_studio":
      return "gemini-2.5-flash";
    case "groq":
      return "llama-3.3-70b-versatile";
    case "openrouter":
      return "openrouter/free";
    default:
      return "llama3.2";
  }
}

function starterPromptsForBot(bot: BotDetails): string[] {
  switch (bot.id) {
    case "code":
      return [
        "Review my current Rust + Tauri architecture for edge cases.",
        "Outline a clean error-handling strategy without panics.",
        "Suggest high-value unit tests for local file I/O.",
      ];
    case "research":
      return [
        "Compare Ollama vs LM Studio for local-first desktop workflows.",
        "Build a concise comparison table I can save into MEMORY.md.",
        "Draft a structured research brief on a topic I choose.",
      ];
    case "wisk":
      return [
        "Summarize my active context and suggest next steps.",
        "Help me organize today's tasks into three clear priorities.",
        "Draft a short preference note to save in MEMORY.md.",
      ];
    default:
      return [
        `Introduce your role as ${bot.config?.name || bot.id} and how we should work together.`,
        "Summarize the instructions in your SKILL.md.",
        "Suggest what preferences to record in MEMORY.md.",
      ];
  }
}

function classifyStreamError(message: string): MessageErrorKind {
  const m = message.toLowerCase();
  if (/429|rate.?limit|too many requests|quota/.test(m)) return "rate-limit";
  if (/context|token.?limit|too long|maximum context/.test(m)) return "context";
  if (/content.?filter|safety|blocked|policy|refus/.test(m)) return "filtered";
  if (/network|connect|econnrefused|offline|timed?\s*out|unreachable|dns|fetch/.test(m))
    return "network";
  return "generic";
}

function formatMessageTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function formatThreadDivider(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const now = new Date();
  const isToday =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  const timeStr = date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (isToday) return `Today ${timeStr}`;
  const dayStr = date.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  return `${dayStr} ${timeStr}`;
}

function shouldShowTimeDivider(messages: ChatMessage[], index: number): boolean {
  if (index === 0) return true;
  const prev = new Date(messages[index - 1].created_at).getTime();
  const cur = new Date(messages[index].created_at).getTime();
  if (Number.isNaN(prev) || Number.isNaN(cur)) return false;
  return cur - prev > 15 * 60 * 1000;
}

function compactModelLabel(modelId: string): string {
  const clean = modelId.trim();
  const slashIdx = clean.lastIndexOf("/");
  const base = slashIdx >= 0 ? clean.slice(slashIdx + 1) : clean;
  const readable = base.replace(/:(free|latest|beta|extended)$/i, "");
  return readable.length > 28 ? `${readable.slice(0, 26)}…` : readable;
}

/** Strips raw fenced `wiskbot_tool` blocks from live streaming preview while an approval card is active. */
function cleanStreamingPreview(text: string, hideToolBlock: boolean): string {
  if (!hideToolBlock) return text;
  const idx = text.indexOf("```wiskbot_tool");
  if (idx === -1) return text;
  return text.slice(0, idx).trim();
}

interface CenterWorkspaceProps {
  bot: BotDetails | null;
  openTabs: BotSummary[];
  theme: "light" | "dark";
  messages: ChatMessage[];
  streamingText: string | null;
  streamingTools: ToolCallRecord[];
  pendingApproval: ToolApprovalRequest | null;
  submittingApprovalId: string | null;
  queuedApprovals: QueuedApproval[];
  resolvingQueuedIds: Record<string, boolean>;
  streamError: { message: string; lastPrompt: string } | null;
  contextBudget: ContextBudget | null;
  providerHealth: ProviderHealth | null;
  checkingHealth: boolean;
  inspectorOpen: boolean;
  busy: boolean;
  loading: boolean;
  runtimeWarning: string | null;
  streamAnnouncement: string;
  onSelectBot: (botId: string) => void;
  onCloseTab: (botId: string) => void;
  onRefresh: () => void;
  onToggleInspector: () => void;
  onOpenNewBot: () => void;
  onOpenProviderSettings: () => void;
  onOpenInspectorTab: (tab: InspectorTab) => void;
  onSendMessage: (content: string) => Promise<boolean>;
  onStopGeneration: () => Promise<void>;
  onClearHistory: () => Promise<void>;
  onSwitchModel: (provider: string, modelId: string) => Promise<void>;
  onRefreshProviderHealth: () => Promise<void>;
  onResolveApproval: (
    requestId: string,
    botId: string,
    decision: ApprovalDecision,
  ) => Promise<void>;
  onResolveQueuedApproval: (
    requestId: string,
    botId: string,
    decision: ApprovalDecision,
  ) => Promise<void>;
  onDismissStreamError: () => void;
}

export function CenterWorkspace({
  bot,
  openTabs,
  theme,
  messages,
  streamingText,
  streamingTools,
  pendingApproval,
  submittingApprovalId,
  queuedApprovals,
  resolvingQueuedIds,
  streamError,
  contextBudget,
  providerHealth,
  checkingHealth,
  inspectorOpen,
  busy,
  loading,
  runtimeWarning,
  streamAnnouncement,
  onSelectBot,
  onCloseTab,
  onRefresh,
  onToggleInspector,
  onOpenNewBot,
  onOpenProviderSettings,
  onOpenInspectorTab,
  onSendMessage,
  onStopGeneration,
  onClearHistory,
  onSwitchModel,
  onRefreshProviderHealth,
  onResolveApproval,
  onResolveQueuedApproval,
  onDismissStreamError,
}: CenterWorkspaceProps) {
  const [draftByBot, setDraftByBot] = useState<Record<string, string>>({});
  const [sending, setSending] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [modelPopoverOpen, setModelPopoverOpen] = useState(false);
  const [editingCustomModel, setEditingCustomModel] = useState(false);
  const [customModelInput, setCustomModelInput] = useState("");
  const [showScrollBottom, setShowScrollBottom] = useState(false);
  const [sendPulse, setSendPulse] = useState(0);
  const [justFinished, setJustFinished] = useState(false);

  const threadRef = useRef<HTMLDivElement>(null);
  const composerHostRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const stickToBottomRef = useRef(true);
  const cancelCustomModelRef = useRef(false);
  const copyTimerRef = useRef<number | null>(null);
  const doneTimerRef = useRef<number | null>(null);
  const prevStreamingRef = useRef(false);

  const isStreaming = streamingText !== null;
  const currentBotId = bot?.id ?? "";
  const draft = currentBotId ? draftByBot[currentBotId] ?? "" : "";

  const setCurrentDraft = (value: string) => {
    if (!currentBotId) return;
    setDraftByBot((prev) => ({ ...prev, [currentBotId]: value }));
  };

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      if (doneTimerRef.current !== null) window.clearTimeout(doneTimerRef.current);
    };
  }, []);

  useEffect(() => {
    setConfirmClear(false);
    setEditingCustomModel(false);
    setModelPopoverOpen(false);
    setJustFinished(false);
    stickToBottomRef.current = true;
    setShowScrollBottom(false);
  }, [bot?.id]);

  useEffect(() => {
    const el = threadRef.current;
    if (!el || !stickToBottomRef.current) return;
    el.scrollTop = el.scrollHeight;
  }, [
    bot?.id,
    messages.length,
    streamingText,
    streamingTools.length,
    pendingApproval?.request_id,
    queuedApprovals.length,
    streamError?.message,
  ]);

  useEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.max(36, Math.min(el.scrollHeight, 152))}px`;
    composerHostRef.current?.dispatchEvent(new Event("glass-measure"));
  }, [draft, bot?.id]);

  useEffect(() => {
    if (prevStreamingRef.current && !isStreaming) {
      setSendPulse((n) => n + 1);
      if (!streamError) {
        setJustFinished(true);
        if (doneTimerRef.current !== null) window.clearTimeout(doneTimerRef.current);
        doneTimerRef.current = window.setTimeout(() => setJustFinished(false), 1600);
      }
    }
    prevStreamingRef.current = isStreaming;
  }, [isStreaming, streamError]);

  function handleThreadScroll() {
    const el = threadRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    stickToBottomRef.current = distanceFromBottom < 48;
    setShowScrollBottom(distanceFromBottom > 180);
  }

  function scrollToBottom() {
    const el = threadRef.current;
    if (!el) return;
    stickToBottomRef.current = true;
    setShowScrollBottom(false);
    el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  }

  async function submitMessage(text: string, fromDraft: boolean) {
    const trimmed = text.trim();
    if (!trimmed || !bot || !bot.config || isStreaming || sending) return;
    setSending(true);
    setSendPulse((n) => n + 1);
    setModelPopoverOpen(false);
    stickToBottomRef.current = true;
    try {
      const ok = await onSendMessage(trimmed);
      if (ok && fromDraft) {
        setCurrentDraft("");
      }
    } finally {
      setSending(false);
    }
  }

  function handleComposerKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submitMessage(draft, true);
    }
  }

  async function handleCopyMessage(msg: ChatMessage) {
    try {
      await navigator.clipboard.writeText(msg.content);
      setCopiedId(msg.id);
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => setCopiedId(null), 1600);
    } catch {
      // Clipboard may be unavailable.
    }
  }

  function commitCustomModel(activeProvider: string, activeModel: string) {
    if (cancelCustomModelRef.current) {
      cancelCustomModelRef.current = false;
      setEditingCustomModel(false);
      return;
    }
    const cleaned = customModelInput.trim();
    setEditingCustomModel(false);
    if (cleaned && cleaned !== activeModel) {
      void onSwitchModel(activeProvider, cleaned);
      setModelPopoverOpen(false);
    }
  }

  if (!bot) {
    return (
      <main className="center-pane">
        <header className="center-pane__topbar">
          <div className="tab-strip">
            <span className="tab-strip__placeholder">Workspace</span>
          </div>
          <div className="center-pane__actions">
            <Button
              type="button"
              variant="ghost" size="icon-sm"
              onClick={onOpenProviderSettings}
              aria-label="Providers and API keys"
              title="Providers & Keys"
            >
              <SlidersHorizontal size={14} aria-hidden="true" />
            </Button>
            <Button
              type="button"
              variant="ghost" size="icon-sm"
              onClick={onRefresh}
              aria-label="Reload bots"
              title="Reload from disk"
            >
              <RefreshCw size={14} aria-hidden="true" />
            </Button>
            <button
              type="button"
              className={`btn btn--icon ${inspectorOpen ? "btn--icon-active" : ""}`}
              onClick={onToggleInspector}
              aria-label={inspectorOpen ? "Hide inspector" : "Show inspector"}
              aria-pressed={inspectorOpen}
              title={inspectorOpen ? "Hide inspector (Ctrl+\\)" : "Show inspector (Ctrl+\\)"}
            >
              <PanelRight size={14} aria-hidden="true" />
            </button>
          </div>
        </header>

        <div className="center-pane__stage">
          <div className="center-pane__body">
            {runtimeWarning && (
              <div className="banner banner--warning" role="status">
                <div className="banner__content">
                  <AlertTriangle size={15} aria-hidden="true" className="banner__icon" />
                  <div>
                    <p className="banner__title">Browser preview mode</p>
                    <p className="banner__text">{runtimeWarning}</p>
                  </div>
                </div>
              </div>
            )}

            <div className="stage-center">
              <BotAvatar avatarId="wisk" name="WiskBot" size="xl" decorative />
              <h2 className="stage-center__name">
                {loading ? "Loading local workspace..." : "No bot selected"}
              </h2>
              <p className="stage-center__desc">
                Every WiskBot agent lives as a local folder on disk with editable{" "}
                <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
              </p>
              {!loading && (
                <div className="stage-center__cta">
                  <ActionButton
                    type="button"
                    variant="primary"
                    size="lg"
                    icon={<Plus size={15} strokeWidth={1.5} />}
                    onClick={onOpenNewBot}
                  >
                    Create bot
                  </ActionButton>
                </div>
              )}
            </div>
          </div>
        </div>
      </main>
    );
  }

  const config = bot.config;
  const displayName = config?.name || bot.id;
  const displayRole = config?.role || "Configuration needs repair";
  const avatarId = config?.avatar_id || "wisk";
  const activeProvider = config?.model.provider || "ollama";
  const activeModel = config?.model.model_id?.trim() || "llama3.2";

  const accent = getBotAccent(avatarId);
  const botThemeStyle = {
    "--bot-accent": theme === "dark" ? accent.accentDark : accent.accentLight,
    "--bot-accent-soft": theme === "dark" ? accent.softDark : accent.softLight,
    "--bot-bubble-bg": theme === "dark" ? accent.bubbleBgDark : accent.bubbleBgLight,
    "--bot-bubble-fg": theme === "dark" ? accent.bubbleFgDark : accent.bubbleFgLight,
  } as CSSProperties;

  const configErrorMessage =
    bot.status.kind === "invalid_config" ? bot.status.message : null;
  const hasConfigError = configErrorMessage !== null;

  const discoveredModels = providerHealth?.models ?? [];
  const modelChoices = Array.from(
    new Set([activeModel, ...discoveredModels].filter((m) => m.trim().length > 0)),
  );

  const budgetRatio =
    contextBudget && contextBudget.context_limit > 0
      ? contextBudget.estimated_tokens / contextBudget.context_limit
      : 0;
  const budgetHigh = budgetRatio > 0.8 || (contextBudget?.compacted_count ?? 0) > 0;

  const isEmptyThread = messages.length === 0 && !isStreaming && !streamError;
  const visibleStreamText =
    streamingText !== null
      ? cleanStreamingPreview(streamingText, Boolean(pendingApproval))
      : "";

  const healthDotClass = checkingHealth
    ? "status-dot--warn"
    : !providerHealth
      ? "status-dot--muted"
      : providerHealth.available
        ? ""
        : "status-dot--error";

  const healthLabel = checkingHealth
    ? "Checking"
    : !providerHealth
      ? "Check"
      : providerHealth.available
        ? "Ready"
        : providerHealth.requires_api_key && !providerHealth.has_api_key
          ? "Add key"
          : providerHealth.auth_error
            ? "Auth error"
            : "Offline";

  const canSend = !hasConfigError && !sending && draft.trim().length > 0;
  const composerDroplet: GlassDroplet =
    hasConfigError || sending || isStreaming ? "merged" : "apart";

  return (
    <main className="center-pane" style={botThemeStyle}>
      <span className="sr-only" role="status" aria-live="polite">
        {streamAnnouncement}
      </span>

      <header className="center-pane__topbar">
        <div className="tab-strip" role="tablist" aria-label="Open bot tabs">
          {openTabs.map((tab) => {
            const active = tab.id === bot.id;
            return (
              <div
                key={tab.id}
                className={`workspace-tab ${active ? "workspace-tab--active" : ""}`}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={active}
                  className="workspace-tab__btn"
                  onClick={() => (active ? onToggleInspector() : onSelectBot(tab.id))}
                  title={
                    active
                      ? `${tab.name} — click to ${inspectorOpen ? "hide" : "show"} inspector`
                      : `Switch to ${tab.name}`
                  }
                >
                  <BotAvatar
                    avatarId={tab.avatar_id}
                    name={tab.name}
                    size="xs"
                    animated={false}
                    decorative
                  />
                  <span className="workspace-tab__name">{tab.name}</span>
                </button>
                {openTabs.length > 1 && (
                  <button
                    type="button"
                    className="workspace-tab__close"
                    aria-label={`Close ${tab.name} tab`}
                    onClick={(e) => {
                      e.stopPropagation();
                      onCloseTab(tab.id);
                    }}
                  >
                    <X size={11} aria-hidden="true" />
                  </button>
                )}
              </div>
            );
          })}

          <button
            type="button"
            className="tab-strip__add"
            onClick={onOpenNewBot}
            aria-label="New bot"
            title="New bot (Ctrl+N)"
          >
            <Plus size={13} aria-hidden="true" />
          </button>
        </div>

        <div className="center-pane__actions">
          <div className="topbar-model-wrap">
            <GlassPopover
              open={modelPopoverOpen}
              onOpenChange={(next) => {
                setModelPopoverOpen(next);
                if (!next) setEditingCustomModel(false);
              }}
              from="top"
              tempo="quick"
            >
              <GlassPopoverTrigger
                disabled={hasConfigError}
                className="wisk-model-trigger"
                title={`${activeProvider} · ${activeModel} (${healthLabel})`}
              >
                <span className={`status-dot ${healthDotClass}`} aria-hidden="true" />
                <span className="composer-pill__model-name">{compactModelLabel(activeModel)}</span>
                <span className="topbar-model-btn__provider">
                  {PROVIDER_OPTIONS.find((p) => p.value === activeProvider)?.label ?? activeProvider}
                </span>
                <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
              </GlassPopoverTrigger>

              <GlassPopoverContent
                over="edge"
                side="bottom"
                align="end"
                sideOffset={8}
                className="wisk-model-popover"
                aria-label="Model & provider selector"
              >
                <div className="wisk-model-popover__head">
                  <button
                    type="button"
                    className="wisk-model-status"
                    onClick={() => void onRefreshProviderHealth()}
                    title={providerHealth?.status_message || "Check provider status"}
                  >
                    <span className={`status-dot ${healthDotClass}`} aria-hidden="true" />
                    <span>{healthLabel}</span>
                    <RefreshCw
                      size={11}
                      strokeWidth={1.5}
                      className={checkingHealth ? "animate-spin opacity-80" : "opacity-50"}
                      aria-hidden="true"
                    />
                  </button>

                  <button
                    type="button"
                    className="wisk-model-link"
                    onClick={() => {
                      setModelPopoverOpen(false);
                      onOpenProviderSettings();
                    }}
                  >
                    <SlidersHorizontal size={13} strokeWidth={1.5} aria-hidden="true" />
                    <span>Providers &amp; Keys</span>
                  </button>
                </div>

                <div className="wisk-model-section">
                  <span className="wisk-model-section__label">Provider</span>
                  <div className="wisk-provider-chips" role="radiogroup" aria-label="Choose provider">
                    {[
                      ...PROVIDER_OPTIONS,
                      ...(!PROVIDER_OPTIONS.some((p) => p.value === activeProvider)
                        ? [{ value: activeProvider, label: activeProvider }]
                        : []),
                    ].map((opt) => {
                      const active = opt.value === activeProvider;
                      const shortLabel =
                        opt.value === "google_ai_studio" ? "Google AI" : opt.label;
                      return (
                        <button
                          key={opt.value}
                          type="button"
                          role="radio"
                          aria-checked={active}
                          disabled={hasConfigError || isStreaming || busy}
                          className={`wisk-provider-chip ${
                            active ? "wisk-provider-chip--active" : ""
                          }`}
                          onClick={() => {
                            if (active) return;
                            setEditingCustomModel(false);
                            void onSwitchModel(opt.value, defaultModelForProvider(opt.value));
                          }}
                        >
                          {shortLabel}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div className="wisk-model-section">
                  <div className="wisk-model-section__head">
                    <span className="wisk-model-section__label">Model</span>
                    <button
                      type="button"
                      className="wisk-model-link"
                      disabled={hasConfigError || isStreaming || busy}
                      onClick={() => {
                        if (editingCustomModel) {
                          setEditingCustomModel(false);
                        } else {
                          cancelCustomModelRef.current = false;
                          setCustomModelInput(activeModel);
                          setEditingCustomModel(true);
                        }
                      }}
                    >
                      {editingCustomModel ? "Back to list" : "Custom ID"}
                    </button>
                  </div>

                  {!editingCustomModel ? (
                    <div className="wisk-model-list" role="listbox" aria-label="Choose model">
                      {modelChoices.map((modelId) => {
                        const selected = modelId === activeModel;
                        return (
                          <button
                            key={modelId}
                            type="button"
                            role="option"
                            aria-selected={selected}
                            disabled={hasConfigError || isStreaming || busy}
                            title={modelId}
                            className={`wisk-model-row ${
                              selected ? "wisk-model-row--active" : ""
                            }`}
                            onClick={() => {
                              void onSwitchModel(activeProvider, modelId);
                              setModelPopoverOpen(false);
                            }}
                          >
                            <span className="wisk-model-row__name">{modelId}</span>
                            {selected && (
                              <Check
                                size={14}
                                strokeWidth={1.75}
                                className="wisk-model-row__check"
                                aria-hidden="true"
                              />
                            )}
                          </button>
                        );
                      })}
                    </div>
                  ) : (
                    <form
                      className="wisk-model-custom"
                      onSubmit={(e) => {
                        e.preventDefault();
                        commitCustomModel(activeProvider, activeModel);
                      }}
                    >
                      <Input
                        id="popover-model"
                        aria-label="Custom model ID"
                        value={customModelInput}
                        onChange={(e) => setCustomModelInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            cancelCustomModelRef.current = true;
                            setEditingCustomModel(false);
                          }
                        }}
                        onBlur={() => commitCustomModel(activeProvider, activeModel)}
                        placeholder="e.g. llama3.2 or openai/gpt-4o-mini"
                        autoFocus
                      />
                      <span className="wisk-model-custom__hint">Press Enter to apply</span>
                    </form>
                  )}
                </div>
              </GlassPopoverContent>
            </GlassPopover>
          </div>

          {contextBudget && (messages.length > 0 || budgetHigh) && (
            <ContextMeter
              limit={contextBudget.context_limit}
              used={contextBudget.estimated_tokens}
              model={activeModel}
              variant="ring"
              breakdown={[
                {
                  key: "system",
                  label: "System, SKILL & MEMORY",
                  tokens: contextBudget.system_tokens,
                },
                {
                  key: "messages",
                  label: `Messages (${contextBudget.message_count})`,
                  tokens: contextBudget.history_tokens,
                },
              ]}
              compacted={
                contextBudget.compacted_count > 0
                  ? {
                      note: `${contextBudget.compacted_count} older message(s) were summarized to stay within the context window.`,
                    }
                  : false
              }
            />
          )}

          {!confirmClear && (
            <GlassMenu tempo="quick">
              <GlassMenuTrigger
                className="wisk-glass-trigger wisk-glass-trigger--sm"
                aria-label="Chat actions"
                title="Chat actions"
              >
                <MoreHorizontal size={16} strokeWidth={1.5} aria-hidden="true" />
              </GlassMenuTrigger>
              <GlassMenuContent
                side="bottom"
                align="end"
                sideOffset={8}
                className="wisk-glass-menu"
              >
                <GlassMenuItem className="wisk-glass-menu__item" onSelect={onRefresh}>
                  <RefreshCw size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Reload from disk</span>
                </GlassMenuItem>
                <GlassMenuSeparator className="wisk-glass-menu__sep" />
                <GlassMenuItem
                  className="wisk-glass-menu__item"
                  destructive
                  disabled={isStreaming || messages.length === 0}
                  onSelect={() => setConfirmClear(true)}
                >
                  <Trash2 size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Clear chat history</span>
                </GlassMenuItem>
              </GlassMenuContent>
            </GlassMenu>
          )}

          {confirmClear && (
            <div className="inline-confirm">
              <ActionButton
                type="button"
                variant="destructive"
                size="md"
                disabled={isStreaming}
                onClick={() => {
                  setConfirmClear(false);
                  void onClearHistory();
                }}
              >
                Clear
              </ActionButton>
              <ActionButton
                type="button"
                variant="ghost"
                size="md"
                onClick={() => setConfirmClear(false)}
              >
                Cancel
              </ActionButton>
            </div>
          )}

          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                type="button"
                variant={inspectorOpen ? "secondary" : "ghost"}
                size="icon-sm"
                onClick={onToggleInspector}
                aria-label={inspectorOpen ? "Hide inspector" : "Show inspector"}
                aria-pressed={inspectorOpen}
              >
                <PanelRight aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent>
              {inspectorOpen ? "Hide inspector" : "Show inspector"} (Ctrl+\)
            </TooltipContent>
          </Tooltip>
        </div>
      </header>

      <div className="center-pane__stage">
        <div
          ref={threadRef}
          className="center-pane__body"
          onScroll={handleThreadScroll}
        >
          {runtimeWarning && (
            <div className="banner banner--warning" role="status">
              <div className="banner__content">
                <AlertTriangle size={15} aria-hidden="true" className="banner__icon" />
                <div>
                  <p className="banner__title">Browser preview mode</p>
                  <p className="banner__text">{runtimeWarning}</p>
                </div>
              </div>
            </div>
          )}

          {configErrorMessage && (
            <div className="banner banner--error" role="alert">
              <div className="banner__content">
                <AlertTriangle size={15} aria-hidden="true" className="banner__icon" />
                <div>
                  <p className="banner__title">Invalid config.json preserved safely</p>
                  <p className="banner__text">{configErrorMessage}</p>
                </div>
              </div>
              <ActionButton
                type="button"
                variant="secondary"
                size="md"
                onClick={() => onOpenInspectorTab("config")}
              >
                Fix config.json
              </ActionButton>
            </div>
          )}

          {isEmptyThread ? (
            <section className="empty-stage" aria-label="Fresh conversation">
              {queuedApprovals.length > 0 && (
                <div
                  className="queued-approvals-stack queued-approvals-stack--inline"
                  role="region"
                  aria-label="Queued 24/7 daemon approvals"
                >
                  {queuedApprovals.map((item) => {
                    const queuedTime = formatMessageTime(item.created_at);
                    const sourceParts = [
                      "24/7 Daemon",
                      item.routine_name || null,
                      queuedTime || null,
                    ].filter(Boolean);
                    return (
                      <ApprovalCard
                        key={item.request_id}
                        request={{
                          request_id: item.request_id,
                          stream_id: "daemon",
                          bot_id: item.bot_id,
                          tool: item.tool,
                          arguments_preview: item.arguments_preview,
                          risk_level: item.risk_level,
                          allow_session_option: false,
                        }}
                        sourceLabel={sourceParts.join(" · ")}
                        submitting={Boolean(resolvingQueuedIds[item.request_id])}
                        onDecide={onResolveQueuedApproval}
                      />
                    );
                  })}
                </div>
              )}

              <div className="empty-stage__hero">
                <BotAvatar
                  avatarId={avatarId}
                  name={displayName}
                  size="lg"
                  mood={
                    hasConfigError || streamError
                      ? "error"
                      : queuedApprovals.length > 0
                        ? "approval"
                        : "idle"
                  }
                  decorative
                />
                <h2 className="empty-stage__greeting">{displayName}</h2>
                <p className="empty-stage__sub">{displayRole}</p>

                <div className="empty-stage__links">
                  <button
                    type="button"
                    className="quiet-link"
                    onClick={() => onOpenInspectorTab("skill")}
                  >
                    <FileText size={14} strokeWidth={1.5} aria-hidden="true" />
                    <span>{bot.has_skill_md ? "SKILL.md" : "Create SKILL.md"}</span>
                  </button>
                  <span className="empty-stage__dot" aria-hidden="true">·</span>
                  <button
                    type="button"
                    className="quiet-link"
                    onClick={() => onOpenInspectorTab("memory")}
                  >
                    <Brain size={14} strokeWidth={1.5} aria-hidden="true" />
                    <span>{bot.has_memory_md ? "MEMORY.md" : "Create MEMORY.md"}</span>
                  </button>
                </div>
              </div>

              {!hasConfigError && (
                <div className="starter-prompts" aria-label="Starter prompts">
                  {starterPromptsForBot(bot).map((prompt) => (
                    <button
                      key={prompt}
                      type="button"
                      className="starter-prompt-btn"
                      disabled={sending || isStreaming}
                      onClick={() => void submitMessage(prompt, false)}
                    >
                      {prompt}
                    </button>
                  ))}
                </div>
              )}
            </section>
          ) : (
            <div className="chat-thread" role="log" aria-label="Conversation">
              {messages.map((msg, idx) => {
                const showDivider = shouldShowTimeDivider(messages, idx);
                return (
                  <div key={msg.id} className="chat-turn">
                    {showDivider && (
                      <div className="chat-divider">
                        <span>{formatThreadDivider(msg.created_at)}</span>
                      </div>
                    )}

                    <article
                      className={`chat-msg ${
                        msg.role === "user" ? "chat-msg--user" : "chat-msg--assistant"
                      }`}
                    >
                      {msg.role === "assistant" && (
                        <div className="chat-msg__avatar">
                          <BotAvatar
                            avatarId={avatarId}
                            name={displayName}
                            size="sm"
                            mood={
                              idx === messages.length - 1
                                ? streamError
                                  ? "error"
                                  : justFinished
                                    ? "done"
                                    : "idle"
                                : "idle"
                            }
                            animated={idx === messages.length - 1}
                            decorative
                          />
                        </div>
                      )}

                      <div className="chat-msg__stack">
                        {msg.role === "assistant" && (
                          <div className="chat-msg__meta">
                            <span className="chat-msg__author">{displayName}</span>
                            {msg.model && (
                              <>
                                <span className="chat-msg__sep" aria-hidden="true">·</span>
                                <span className="chat-msg__model" title={msg.model}>
                                  {compactModelLabel(msg.model)}
                                </span>
                              </>
                            )}
                            {formatMessageTime(msg.created_at) && (
                              <>
                                <span className="chat-msg__sep" aria-hidden="true">·</span>
                                <span className="chat-msg__time">
                                  {formatMessageTime(msg.created_at)}
                                </span>
                              </>
                            )}
                            <GlassMenu tempo="quick">
                              <GlassMenuTrigger
                                className="wisk-glass-trigger wisk-glass-trigger--xs chat-msg__copy"
                                aria-label="Message actions"
                                title={copiedId === msg.id ? "Copied" : "Message actions"}
                              >
                                {copiedId === msg.id ? (
                                  <Check size={14} strokeWidth={1.5} aria-hidden="true" />
                                ) : (
                                  <MoreHorizontal size={14} strokeWidth={1.5} aria-hidden="true" />
                                )}
                              </GlassMenuTrigger>
                              <GlassMenuContent
                                side="bottom"
                                align="start"
                                sideOffset={6}
                                className="wisk-glass-menu"
                              >
                                <GlassMenuItem
                                  className="wisk-glass-menu__item"
                                  onSelect={() => void handleCopyMessage(msg)}
                                >
                                  <Copy size={15} strokeWidth={1.5} aria-hidden="true" />
                                  <span>Copy response</span>
                                </GlassMenuItem>
                                <GlassMenuSeparator className="wisk-glass-menu__sep" />
                                <GlassMenuItem
                                  className="wisk-glass-menu__item"
                                  onSelect={() => onOpenInspectorTab("skill")}
                                >
                                  <FileText size={15} strokeWidth={1.5} aria-hidden="true" />
                                  <span>Edit SKILL.md</span>
                                </GlassMenuItem>
                                <GlassMenuItem
                                  className="wisk-glass-menu__item"
                                  onSelect={() => onOpenInspectorTab("memory")}
                                >
                                  <Brain size={15} strokeWidth={1.5} aria-hidden="true" />
                                  <span>Edit MEMORY.md</span>
                                </GlassMenuItem>
                              </GlassMenuContent>
                            </GlassMenu>
                          </div>
                        )}

                        {msg.role === "user" ? (
                          <div className="chat-bubble chat-bubble--user">
                            <p className="chat-msg__plain">{msg.content}</p>
                          </div>
                        ) : (
                          <div className="chat-msg__assistant-content" data-ui-message>
                            {msg.tool_calls && msg.tool_calls.length > 0 && (
                              <div className="tool-block-list">
                                {msg.tool_calls.map((tc) => (
                                  <ToolCallBlock
                                    key={tc.id}
                                    record={tc}
                                    onOpenMemory={() => onOpenInspectorTab("memory")}
                                  />
                                ))}
                              </div>
                            )}
                            {msg.content && (
                              <>
                                <div className="chat-prose">
                                  <MarkdownMessage content={msg.content} />
                                </div>
                                <MessageActions
                                  text={msg.content}
                                  actions={["copy"]}
                                  quiet={!(idx === messages.length - 1 && !isStreaming)}
                                />
                              </>
                            )}
                          </div>
                        )}
                      </div>
                    </article>
                  </div>
                );
              })}

              {isStreaming && (
                <article className="chat-msg chat-msg--assistant chat-msg--streaming">
                  <div className="chat-msg__avatar">
                    <BotAvatar
                      avatarId={avatarId}
                      name={displayName}
                      size="sm"
                      mood={pendingApproval ? "approval" : "thinking"}
                      decorative
                    />
                  </div>
                  <div className="chat-msg__stack">
                    <div className="chat-msg__meta">
                      <span className="chat-msg__author">{displayName}</span>
                      <span className="chat-msg__sep" aria-hidden="true">·</span>
                      <span className="chat-msg__model" title={activeModel}>
                        {compactModelLabel(activeModel)}
                      </span>
                      {pendingApproval && (
                        <>
                          <span className="chat-msg__sep" aria-hidden="true">·</span>
                          <span className="chat-msg__approval-tag">Needs approval</span>
                        </>
                      )}
                    </div>
                    <div className="chat-msg__assistant-content">
                      {streamingTools.length > 0 && (
                        <div className="tool-block-list">
                          {streamingTools.map((tc) => (
                            <ToolCallBlock
                              key={tc.id}
                              record={tc}
                              onOpenMemory={() => onOpenInspectorTab("memory")}
                            />
                          ))}
                        </div>
                      )}
                      {pendingApproval && (
                        <ApprovalCard
                          request={pendingApproval}
                          submitting={submittingApprovalId === pendingApproval.request_id}
                          onDecide={onResolveApproval}
                        />
                      )}
                      {!pendingApproval && (
                        <div>
                          <ThinkingLoader
                            phases={["Thinking", "Reading tool result"]}
                            phase={streamingTools.length > 0 ? 1 : 0}
                            done={visibleStreamText.length > 0}
                            size="sm"
                            variant="pill"
                          />
                        </div>
                      )}
                      {visibleStreamText.length > 0 && (
                        <div className="chat-prose streaming-body">
                          <MarkdownMessage
                            content={visibleStreamText}
                            streaming={!pendingApproval}
                          />
                        </div>
                      )}
                    </div>
                  </div>
                </article>
              )}

              {streamError && !isStreaming && (
                <div className="flex w-full max-w-[68ch] flex-col gap-2.5">
                  <div className="relative">
                    <MessageError
                      kind={classifyStreamError(streamError.message)}
                      title={`${displayName} couldn't finish`}
                      description={streamError.message}
                      onRetry={
                        streamError.lastPrompt
                          ? () => void submitMessage(streamError.lastPrompt, false)
                          : undefined
                      }
                      onSwitchModel={() => setModelPopoverOpen(true)}
                      className="bg-chatcn-card max-w-none pr-10"
                    />
                    <ActionButton
                      type="button"
                      variant="ghost"
                      size="sm"
                      className="absolute top-3 right-3"
                      icon={<X size={14} strokeWidth={1.5} />}
                      onClick={onDismissStreamError}
                      aria-label="Dismiss error"
                    />
                  </div>

                  <div className="flex flex-wrap items-end gap-2">
                    <div className="min-w-[220px] flex-1">
                      <GlassSelect
                        label="Model"
                        placeholder="Switch model"
                        className="w-full"
                        tempo="quick"
                        disabled={busy}
                        value={activeModel}
                        onValueChange={(v) => {
                          if (v) void onSwitchModel(activeProvider, v);
                        }}
                        options={modelChoices.map((m) => ({
                          value: m,
                          label: <span className="truncate">{m}</span>,
                        }))}
                      />
                    </div>
                    <ActionButton
                      type="button"
                      variant="secondary"
                      size="lg"
                      icon={<SlidersHorizontal size={14} strokeWidth={1.5} />}
                      onClick={onOpenProviderSettings}
                    >
                      Providers &amp; keys
                    </ActionButton>
                  </div>
                </div>
              )}
            </div>
          )}

          {!isEmptyThread && queuedApprovals.length > 0 && (
            <section
              className="queued-approvals-stack"
              role="region"
              aria-label="Queued 24/7 daemon approvals"
            >
              {queuedApprovals.map((item) => {
                const queuedTime = formatMessageTime(item.created_at);
                const sourceParts = [
                  "24/7 Daemon",
                  item.routine_name || null,
                  queuedTime || null,
                ].filter(Boolean);
                return (
                  <ApprovalCard
                    key={item.request_id}
                    request={{
                      request_id: item.request_id,
                      stream_id: "daemon",
                      bot_id: item.bot_id,
                      tool: item.tool,
                      arguments_preview: item.arguments_preview,
                      risk_level: item.risk_level,
                      allow_session_option: false,
                    }}
                    sourceLabel={sourceParts.join(" · ")}
                    submitting={Boolean(resolvingQueuedIds[item.request_id])}
                    onDecide={onResolveQueuedApproval}
                  />
                );
              })}
            </section>
          )}
        </div>

        {showScrollBottom && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                type="button"
                variant="outline"
                size="icon-sm"
                className="scroll-bottom-btn rounded-full"
                onClick={scrollToBottom}
                aria-label="Scroll to latest message"
              >
                <ArrowDown aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Jump to bottom</TooltipContent>
          </Tooltip>
        )}
      </div>

      <div className="composer-wrap">
        <div className="composer-stage">
          <div
            ref={composerHostRef}
            data-glass-host=""
            aria-disabled={hasConfigError || undefined}
            className={`composer-pill ${hasConfigError ? "composer-pill--disabled" : ""} ${
              composerDroplet === "merged" ? "composer-pill--merged" : ""
            }`}
          >
            <GlassLayer
              material="clear"
              tint={0.58}
              blur={2.5}
              droplet={composerDroplet}
              pulse={sendPulse}
              pulseHold={0.32}
              swell={!hasConfigError}
              pull={false}
              restHeight={48}
              optics={COMPOSER_GLASS_OPTICS}
            />

            <GlassMenu tempo="quick">
              <GlassMenuTrigger
                className="wisk-glass-trigger wisk-glass-trigger--composer"
                disabled={hasConfigError}
                aria-label="Workspace shortcuts"
                title="Model & bot files"
              >
                <Plus size={16} strokeWidth={1.5} aria-hidden="true" />
              </GlassMenuTrigger>
              <GlassMenuContent
                side="top"
                align="start"
                sideOffset={10}
                className="wisk-glass-menu"
              >
                <GlassMenuItem
                  className="wisk-glass-menu__item"
                  onSelect={() => setModelPopoverOpen(true)}
                >
                  <SlidersHorizontal size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Switch model</span>
                </GlassMenuItem>
                <GlassMenuSeparator className="wisk-glass-menu__sep" />
                <GlassMenuItem
                  className="wisk-glass-menu__item"
                  onSelect={() => onOpenInspectorTab("skill")}
                >
                  <FileText size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Edit SKILL.md</span>
                </GlassMenuItem>
                <GlassMenuItem
                  className="wisk-glass-menu__item"
                  onSelect={() => onOpenInspectorTab("memory")}
                >
                  <Brain size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Edit MEMORY.md</span>
                </GlassMenuItem>
                <GlassMenuSeparator className="wisk-glass-menu__sep" />
                <GlassMenuItem
                  className="wisk-glass-menu__item"
                  onSelect={onOpenProviderSettings}
                >
                  <SlidersHorizontal size={15} strokeWidth={1.5} aria-hidden="true" />
                  <span>Providers &amp; Keys</span>
                </GlassMenuItem>
              </GlassMenuContent>
            </GlassMenu>

            <textarea
              ref={composerRef}
              className="composer-pill__input"
              rows={1}
              disabled={hasConfigError}
              value={draft}
              onChange={(e) => setCurrentDraft(e.target.value)}
              onKeyDown={handleComposerKeyDown}
              aria-label={`Message ${displayName}`}
              placeholder={
                hasConfigError
                  ? "Repair config.json in the inspector to chat"
                  : `Message ${displayName}`
              }
            />

            <Tooltip>
              <TooltipTrigger asChild>
                <button
                  type="button"
                  data-glass-drop="beside"
                  className={`composer-pill__action ${
                    isStreaming
                      ? "composer-pill__action--stop"
                      : canSend
                        ? "composer-pill__action--ready"
                        : ""
                  }`}
                  disabled={!isStreaming && !canSend}
                  onClick={() => {
                    if (isStreaming) {
                      void onStopGeneration();
                    } else {
                      void submitMessage(draft, true);
                    }
                  }}
                  aria-label={
                    isStreaming ? "Stop generating" : `Send message to ${displayName}`
                  }
                >
                  <span className="composer-pill__action-icon">
                    <GlassSwap>
                      {isStreaming ? (
                        <Square size={15} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <ArrowUp size={16} strokeWidth={1.5} aria-hidden="true" />
                      )}
                    </GlassSwap>
                  </span>
                </button>
              </TooltipTrigger>
              <TooltipContent>
                {isStreaming ? "Stop generating" : "Send (Enter)"}
              </TooltipContent>
            </Tooltip>
          </div>
        </div>
      </div>
    </main>
  );
}
