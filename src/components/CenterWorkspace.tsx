import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Brain,
  Check,
  Copy,
  FileCode,
  FileText,
  Plus,
  RefreshCw,
  Send,
  SlidersHorizontal,
  Square,
  Trash2,
} from "lucide-react";
import type {
  ApprovalDecision,
  BotDetails,
  ChatMessage,
  ContextBudget,
  InspectorTab,
  ProviderHealth,
  QueuedApproval,
  ToolApprovalRequest,
  ToolCallRecord,
} from "../types/bot";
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

function starterPromptsForBot(bot: BotDetails): string[] {
  switch (bot.id) {
    case "code":
      return [
        "Review my current Rust + Tauri architecture for pitfalls.",
        "Explain how to structure error handling without panics.",
        "Help me write unit tests for edge cases in file I/O.",
      ];
    case "research":
      return [
        "Compare Ollama vs LM Studio for local-first desktop workflows.",
        "Summarize key trade-offs into a clean table I can save in MEMORY.md.",
        "Help me outline a structured research brief on a topic.",
      ];
    case "wisk":
      return [
        "Summarize my active context and suggest next steps.",
        "Help me organize today's tasks into clear priorities.",
        "Draft a concise note I can store in MEMORY.md.",
      ];
    default:
      return [
        `Introduce your role as ${bot.config?.name || bot.id} and how we should work together.`,
        "Summarize the instructions in your SKILL.md.",
        "Suggest what preferences I should add to MEMORY.md.",
      ];
  }
}

function formatTokenCount(n: number): string {
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

function formatMessageTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

interface CenterWorkspaceProps {
  bot: BotDetails | null;
  messages: ChatMessage[];
  streamingText: string | null;
  streamingTools: ToolCallRecord[];
  pendingApproval: ToolApprovalRequest | null;
  submittingApprovalId: string | null;
  queuedApprovals: QueuedApproval[];
  resolvingQueuedIds: Record<string, boolean>;
  contextBudget: ContextBudget | null;
  providerHealth: ProviderHealth | null;
  checkingHealth: boolean;
  busy: boolean;
  loading: boolean;
  runtimeWarning: string | null;
  streamAnnouncement: string;
  onRefresh: () => void;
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
}

export function CenterWorkspace({
  bot,
  messages,
  streamingText,
  streamingTools,
  pendingApproval,
  submittingApprovalId,
  queuedApprovals,
  resolvingQueuedIds,
  contextBudget,
  providerHealth,
  checkingHealth,
  busy,
  loading,
  runtimeWarning,
  streamAnnouncement,
  onRefresh,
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
}: CenterWorkspaceProps) {
  const [draftByBot, setDraftByBot] = useState<Record<string, string>>({});
  const [sending, setSending] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [editingCustomModel, setEditingCustomModel] = useState(false);
  const [customModelInput, setCustomModelInput] = useState("");

  const threadRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const stickToBottomRef = useRef(true);
  const cancelCustomModelRef = useRef(false);
  const copyTimerRef = useRef<number | null>(null);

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
    };
  }, []);

  useEffect(() => {
    setConfirmClear(false);
    setEditingCustomModel(false);
    stickToBottomRef.current = true;
  }, [bot?.id]);

  // Smart auto-scroll when switching bots or receiving new messages/stream chunks/approvals.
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
  ]);

  // Auto-resize composer textarea gently up to 160px.
  useEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }, [draft, bot?.id]);

  function handleThreadScroll() {
    const el = threadRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    stickToBottomRef.current = distanceFromBottom < 48;
  }

  async function submitMessage(text: string, fromDraft: boolean) {
    const trimmed = text.trim();
    if (!trimmed || !bot || !bot.config || isStreaming || sending) return;
    setSending(true);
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
    }
  }

  if (!bot) {
    return (
      <main className="center-pane">
        <header className="center-pane__header">
          <div className="center-pane__identity">
            <h1 className="center-pane__title">Workspace</h1>
          </div>
          <div className="center-pane__actions">
            <button
              type="button"
              className="btn btn--icon"
              onClick={onOpenProviderSettings}
              aria-label="Model provider settings"
              title="Model providers & API keys"
            >
              <SlidersHorizontal size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="btn btn--icon"
              onClick={onRefresh}
              aria-label="Reload bots"
              title="Reload bots from disk"
            >
              <RefreshCw size={14} aria-hidden="true" />
            </button>
          </div>
        </header>

        <div className="center-pane__body">
          {runtimeWarning && (
            <div className="banner banner--warning" role="status">
              <div className="banner__content">
                <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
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
              Every WiskBot agent lives as a plain local folder on disk containing{" "}
              <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
            </p>
            {!loading && (
              <div className="stage-center__cta">
                <button type="button" className="btn btn--primary" onClick={onOpenNewBot}>
                  <Plus size={15} aria-hidden="true" />
                  <span>Create Bot</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </main>
    );
  }

  const config = bot.config;
  const displayName = config?.name || bot.id;
  const displayRole = config?.role || "Configuration needs repair";
  const displayDesc =
    config?.description ||
    "Local folder-based agent. Edit instructions and persistent memory in the right inspector.";
  const avatarId = config?.avatar_id || "wisk";
  const executionTarget = config?.execution_target || "local";
  const activeProvider = config?.model.provider || "ollama";
  const activeModel = config?.model.model_id?.trim() || "llama3.2";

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

  const isEmptyThread = messages.length === 0 && !isStreaming;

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
          ? "Add Key"
          : providerHealth.auth_error
            ? "Auth Error"
            : "Offline";

  return (
    <main className="center-pane">
      <span className="sr-only" role="status" aria-live="polite">
        {streamAnnouncement}
      </span>

      <header className="center-pane__header">
        <div className="center-pane__identity">
          <BotAvatar avatarId={avatarId} name={displayName} size="md" decorative />
          <div className="center-pane__title-group">
            <div className="center-pane__title-row">
              <h1 className="center-pane__title">{displayName}</h1>
              <span
                className={`badge ${
                  executionTarget === "remote" ? "badge--remote" : "badge--local"
                }`}
              >
                {executionTarget === "remote" ? "24/7" : "Local"}
              </span>
            </div>
            <p className="center-pane__role">{displayRole}</p>
          </div>
        </div>

        <div className="center-pane__actions">
          {contextBudget && (
            <span
              className={`badge badge--mono ${budgetHigh ? "badge--warn" : ""}`}
              title={`Context estimate: ${contextBudget.estimated_tokens} / ${contextBudget.context_limit} tokens (system: ${contextBudget.system_tokens}, history: ${contextBudget.history_tokens}${
                contextBudget.compacted_count > 0
                  ? `, compacted ${contextBudget.compacted_count} earlier msgs`
                  : ""
              })`}
            >
              {formatTokenCount(contextBudget.estimated_tokens)} /{" "}
              {formatTokenCount(contextBudget.context_limit)}
              {contextBudget.compacted_count > 0 ? " · compacted" : ""}
            </span>
          )}

          {messages.length > 0 && !confirmClear && (
            <button
              type="button"
              className="btn btn--icon"
              disabled={isStreaming}
              onClick={() => setConfirmClear(true)}
              aria-label="Clear chat history"
              title="Clear chat history"
            >
              <Trash2 size={14} aria-hidden="true" />
            </button>
          )}

          {confirmClear && (
            <div className="inline-confirm">
              <button
                type="button"
                className="btn btn--danger btn--sm"
                disabled={isStreaming}
                onClick={() => {
                  setConfirmClear(false);
                  void onClearHistory();
                }}
              >
                Clear
              </button>
              <button
                type="button"
                className="btn btn--sm"
                onClick={() => setConfirmClear(false)}
              >
                Cancel
              </button>
            </div>
          )}

          <button
            type="button"
            className="btn btn--icon"
            onClick={onOpenProviderSettings}
            aria-label="Model provider settings"
            title="Model providers & API keys"
          >
            <SlidersHorizontal size={14} aria-hidden="true" />
          </button>

          <button
            type="button"
            className="btn btn--icon"
            onClick={onRefresh}
            aria-label="Reload bot files from disk"
            title="Reload from disk"
          >
            <RefreshCw size={14} aria-hidden="true" />
          </button>
        </div>
      </header>

      <div
        ref={threadRef}
        className="center-pane__body"
        onScroll={handleThreadScroll}
      >
        {runtimeWarning && (
          <div className="banner banner--warning" role="status">
            <div className="banner__content">
              <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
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
              <AlertTriangle size={16} aria-hidden="true" className="banner__icon" />
              <div>
                <p className="banner__title">Invalid config.json preserved safely</p>
                <p className="banner__text">{configErrorMessage}</p>
              </div>
            </div>
            <button
              type="button"
              className="btn"
              onClick={() => onOpenInspectorTab("config")}
            >
              Fix JSON
            </button>
          </div>
        )}

        {isEmptyThread && queuedApprovals.length > 0 && (
          <section
            className="queued-approvals-stack queued-approvals-stack--top"
            role="region"
            aria-label="Queued 24/7 daemon approvals"
          >
            {queuedApprovals.map((item) => {
              const queuedTime = formatMessageTime(item.created_at);
              const sourceParts = [
                "Queued by 24/7 Daemon",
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

        {isEmptyThread ? (
          <section className="stage-center" aria-label="Bot workspace overview">
            <BotAvatar avatarId={avatarId} name={displayName} size="xl" decorative />
            <h2 className="stage-center__name">{displayName}</h2>
            <p className="stage-center__desc">{displayDesc}</p>

            <div className="file-strip" role="group" aria-label="Local bot files">
              <button
                type="button"
                className="file-chip"
                title={hasConfigError ? "config.json has errors — click to repair" : "config.json valid"}
                onClick={() => onOpenInspectorTab(hasConfigError ? "config" : "details")}
              >
                <span
                  className={`status-dot ${hasConfigError ? "status-dot--error" : ""}`}
                  aria-hidden="true"
                />
                <FileCode size={13} aria-hidden="true" />
                <span>config.json</span>
              </button>

              <button
                type="button"
                className="file-chip"
                title={bot.has_skill_md ? "SKILL.md injected in system prompt" : "SKILL.md missing on disk"}
                onClick={() => onOpenInspectorTab("skill")}
              >
                <span
                  className={`status-dot ${bot.has_skill_md ? "" : "status-dot--warn"}`}
                  aria-hidden="true"
                />
                <FileText size={13} aria-hidden="true" />
                <span>SKILL.md</span>
              </button>

              <button
                type="button"
                className="file-chip"
                title={bot.has_memory_md ? "MEMORY.md injected in system prompt" : "MEMORY.md missing on disk"}
                onClick={() => onOpenInspectorTab("memory")}
              >
                <span
                  className={`status-dot ${bot.has_memory_md ? "" : "status-dot--warn"}`}
                  aria-hidden="true"
                />
                <Brain size={13} aria-hidden="true" />
                <span>MEMORY.md</span>
              </button>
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
            {messages.map((msg) => (
              <article
                key={msg.id}
                className={`chat-msg ${
                  msg.role === "user" ? "chat-msg--user" : "chat-msg--assistant"
                }`}
              >
                {msg.role === "assistant" && (
                  <BotAvatar avatarId={avatarId} name={displayName} size="sm" decorative />
                )}

                <div className="chat-msg__card">
                  <div className="chat-msg__meta">
                    <span className="chat-msg__author">
                      {msg.role === "user" ? "You" : displayName}
                    </span>
                    {msg.role === "assistant" && msg.model && (
                      <span className="chat-msg__model">{msg.model}</span>
                    )}
                    <span className="chat-msg__time">{formatMessageTime(msg.created_at)}</span>
                    {msg.role === "assistant" && (
                      <button
                        type="button"
                        className="chat-msg__copy"
                        onClick={() => void handleCopyMessage(msg)}
                        aria-label="Copy assistant response"
                        title="Copy response"
                      >
                        {copiedId === msg.id ? (
                          <Check size={12} aria-hidden="true" />
                        ) : (
                          <Copy size={12} aria-hidden="true" />
                        )}
                      </button>
                    )}
                  </div>

                  {msg.role === "user" ? (
                    <p className="chat-msg__plain">{msg.content}</p>
                  ) : (
                    <>
                      {msg.tool_calls && msg.tool_calls.length > 0 && (
                        <div className="tool-block-list">
                          {msg.tool_calls.map((tc) => (
                            <ToolCallBlock key={tc.id} record={tc} />
                          ))}
                        </div>
                      )}
                      {msg.content && <MarkdownMessage content={msg.content} />}
                    </>
                  )}
                </div>
              </article>
            ))}

            {isStreaming && (
              <article className="chat-msg chat-msg--assistant">
                <BotAvatar avatarId={avatarId} name={displayName} size="sm" decorative />
                <div className="chat-msg__card">
                  <div className="chat-msg__meta">
                    <span className="chat-msg__author">{displayName}</span>
                    <span className="chat-msg__model">{activeModel}</span>
                    <span className="chat-msg__streaming-tag">Generating</span>
                  </div>
                  {streamingTools.length > 0 && (
                    <div className="tool-block-list">
                      {streamingTools.map((tc) => (
                        <ToolCallBlock key={tc.id} record={tc} />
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
                  {!pendingApproval && streamingText.length === 0 ? (
                    <div className="thinking-indicator">
                      <span className="thinking-indicator__dot" />
                      <span>
                        {streamingTools.length > 0
                          ? `Continuing after tool result with ${activeProvider} · ${activeModel}...`
                          : `Thinking with ${activeProvider} · ${activeModel}...`}
                      </span>
                    </div>
                  ) : streamingText.length > 0 ? (
                    <div className="streaming-body">
                      <MarkdownMessage content={streamingText} />
                      <span className="stream-cursor" aria-hidden="true" />
                    </div>
                  ) : null}
                </div>
              </article>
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
                "Queued by 24/7 Daemon",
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

      <div className="composer-wrap">
        <div className={`composer-box ${hasConfigError ? "composer-box--disabled" : ""}`}>
          <textarea
            ref={composerRef}
            className="composer-box__input composer-box__input--live"
            rows={1}
            disabled={hasConfigError}
            value={draft}
            onChange={(e) => setCurrentDraft(e.target.value)}
            onKeyDown={handleComposerKeyDown}
            aria-label={`Message ${displayName}`}
            placeholder={
              hasConfigError
                ? "Repair config.json in the inspector to chat..."
                : `Message ${displayName}... (Enter to send, Shift+Enter for newline)`
            }
          />

          <div className="composer-box__footer">
            <div className="composer-model-bar">
              <button
                type="button"
                className="health-pill"
                onClick={() =>
                  !providerHealth || providerHealth.available
                    ? void onRefreshProviderHealth()
                    : onOpenProviderSettings()
                }
                title={
                  providerHealth?.status_message ||
                  "Click to check provider status or configure keys"
                }
              >
                <span className={`status-dot ${healthDotClass}`} aria-hidden="true" />
                <span>{healthLabel}</span>
              </button>

              <select
                className="composer-select"
                aria-label="Active model provider"
                disabled={hasConfigError || isStreaming || busy}
                value={activeProvider}
                onChange={(e) => {
                  const nextProvider = e.target.value;
                  const fallbackModel =
                    nextProvider === "ollama"
                      ? "llama3.2"
                      : nextProvider === "lmstudio"
                        ? "local-model"
                        : nextProvider === "google_ai_studio"
                          ? "gemini-2.5-flash"
                          : nextProvider === "groq"
                            ? "llama-3.3-70b-versatile"
                            : "meta-llama/llama-3.3-70b-instruct:free";
                  void onSwitchModel(nextProvider, fallbackModel);
                }}
              >
                {PROVIDER_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
                {!PROVIDER_OPTIONS.some((p) => p.value === activeProvider) && (
                  <option value={activeProvider}>{activeProvider}</option>
                )}
              </select>

              {!editingCustomModel ? (
                <select
                  className="composer-select composer-select--model"
                  aria-label="Active model"
                  disabled={hasConfigError || isStreaming || busy}
                  value={activeModel}
                  onChange={(e) => {
                    if (e.target.value === "__custom__") {
                      cancelCustomModelRef.current = false;
                      setCustomModelInput(activeModel);
                      setEditingCustomModel(true);
                    } else {
                      void onSwitchModel(activeProvider, e.target.value);
                    }
                  }}
                >
                  {modelChoices.map((m) => (
                    <option key={m} value={m}>
                      {m}
                    </option>
                  ))}
                  <option value="__custom__">Custom model ID...</option>
                </select>
              ) : (
                <form
                  className="custom-model-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    commitCustomModel(activeProvider, activeModel);
                  }}
                >
                  <input
                    className="composer-select composer-select--model"
                    aria-label="Custom model ID"
                    title="Press Enter to apply or Escape to cancel"
                    value={customModelInput}
                    onChange={(e) => setCustomModelInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        cancelCustomModelRef.current = true;
                        setEditingCustomModel(false);
                      }
                    }}
                    onBlur={() => commitCustomModel(activeProvider, activeModel)}
                    placeholder="model-id (Enter)"
                    autoFocus
                  />
                </form>
              )}
            </div>

            {isStreaming ? (
              <button
                type="button"
                className="btn btn--danger"
                onClick={() => void onStopGeneration()}
              >
                <Square size={12} aria-hidden="true" />
                <span>Stop</span>
              </button>
            ) : (
              <button
                type="button"
                className="btn btn--primary"
                disabled={hasConfigError || sending || !draft.trim()}
                onClick={() => void submitMessage(draft, true)}
              >
                <Send size={13} aria-hidden="true" />
                <span>{sending ? "Sending..." : "Send"}</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
