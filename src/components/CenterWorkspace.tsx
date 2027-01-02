import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type WheelEvent,
} from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Brain,
  ChevronDown,
  Clock,
  FileText,
  FolderOpen,
  Laptop,
  MessageSquare,
  MoreHorizontal,
  PanelRight,
  Plus,
  RefreshCw,
  Search,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Terminal,
  Trash2,
  X,
} from "@/components/icons";
import type {
  ActiveToolActivity,
  ApprovalDecision,
  BotDetails,
  BotEffectiveRouting,
  BotSummary,
  ChatMessage,
  ChatPlanState,
  CitationValidationReport,
  DaemonStatusResponse,
  Reaction,
  ContextBudget,
  InspectorTab,
  ProviderHealth,
  ProviderSettingsSummary,
  SharedBrowserTab,
  QueuedApproval,
  ToolApprovalRequest,
  ToolCallRecord,
} from "../types/bot";
import { getBotAccent } from "../utils/botAccent";
import {
  defaultModelFor,
  formatEffectiveRoute,
  providerOptions,
} from "../utils/providers";
import { ContextMeter } from "@/components/ui/chatcn/context-meter";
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
import { Popover } from "radix-ui";
import { ModelPickerField } from "./ModelPickerField";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Button } from "@/components/ui/button";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import type { ReasoningEffort, Room } from "../types/bot";
import { roomAddress } from "@/lib/rooms";
import { RoomWorkflow } from "./RoomWorkflow";
import { RoomHandoff } from "./RoomHandoff";
import { ApprovalCard } from "./ApprovalCard";
import { GitHubWorkflow } from "./GitHubWorkflow";
import { listen } from "@tauri-apps/api/event";
import { desktopStatus, isTauriRuntime, parseChatReminder } from "../api/bots";
import type { ReminderParseResult } from "../types/bot";
import { ActiveRemindersBar, ReminderConfirmCard } from "./ChatReminderControls";
import { DesktopPreviewPanel } from "./DesktopPreviewPanel";
import { BrowserControls } from "./BrowserControls";
import type { MoodFor } from "./bot-avatar/moods";
import { BotAvatar, type BotMood } from "./BotAvatar";
import { InlineErrorCard } from "./InlineErrorCard";
import { Deliverables } from "./DeliverablePreview";
import { MarkdownMessage } from "./MarkdownMessage";
import { PlanChecklistCard } from "./PlanChecklistCard";
import { MessageActionMenu } from "./MessageActionMenu";
import { ProviderLogo } from "./ProviderLogo";
import type { BubbleAccentMode, SendKeyMode } from "./SettingsModal";
import { deriveWorkingPhase, extractReasoning, ThinkingStatus } from "./ThinkingStatus";
import { ToolActivityTicker } from "./ToolActivityTicker";
import { ToolCallBlock } from "./ToolCallBlock";
import { useSmoothedStreamText } from "../hooks/useSmoothedStreamText";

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

interface StarterCard {
  kicker: string;
  prompt: string;
  icon: typeof Terminal;
}

function starterCardsForBot(bot: BotDetails): StarterCard[] {
  switch (bot.id) {
    case "code":
      return [
        {
          kicker: "Architecture",
          prompt: "Review my Rust + Tauri layout for edge cases.",
          icon: Terminal,
        },
        {
          kicker: "Reliability",
          prompt: "Design panic-free error handling in Rust.",
          icon: ShieldCheck,
        },
        {
          kicker: "Testing",
          prompt: "Suggest unit tests for local file I/O.",
          icon: FileText,
        },
      ];
    case "research":
      return [
        {
          kicker: "Compare",
          prompt: "Compare Ollama vs LM Studio on desktop.",
          icon: Search,
        },
        {
          kicker: "Synthesize",
          prompt: "Draft a table I can save to MEMORY.md.",
          icon: Brain,
        },
        {
          kicker: "Brief",
          prompt: "Outline a research brief on my topic.",
          icon: FileText,
        },
      ];
    case "wisk":
      return [
        {
          kicker: "Next steps",
          prompt: "Summarize my active context and suggest next steps.",
          icon: MessageSquare,
        },
        {
          kicker: "Priorities",
          prompt: "Help me organize today's tasks into three clear priorities.",
          icon: Clock,
        },
        {
          kicker: "Memory",
          prompt: "Draft a short preference note to save in MEMORY.md.",
          icon: Brain,
        },
      ];
    default:
      return [
        {
          kicker: "Overview",
          prompt: `Introduce your role as ${bot.config?.name || bot.id} and how we should work together.`,
          icon: MessageSquare,
        },
        {
          kicker: "Instructions",
          prompt: "Summarize the instructions in your SKILL.md.",
          icon: FileText,
        },
        {
          kicker: "Memory",
          prompt: "Suggest what preferences to record in MEMORY.md.",
          icon: Brain,
        },
      ];
  }
}

function emptyHeadlineForBot(bot: BotDetails, displayName: string): string {
  switch (bot.id) {
    case "code":
      return "Ready to build, review, or debug.";
    case "research":
      return "What are we digging into?";
    case "wisk":
      return "What should we tackle first?";
    default:
      return bot.config?.description?.trim()
        ? displayName
        : `Start a thread with ${displayName}`;
  }
}

function folderLabel(path?: string | null): string {
  const cleaned = path?.trim().replace(/[\\/]+$/, "") ?? "";
  if (!cleaned) return "Default outputs";
  const parts = cleaned.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || cleaned;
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

function findPrecedingUserPrompt(
  messages: ChatMessage[],
  assistantIndex: number,
): string | null {
  for (let i = assistantIndex - 1; i >= 0; i -= 1) {
    if (messages[i].role === "user" && messages[i].content.trim().length > 0) {
      return messages[i].content;
    }
  }
  return null;
}

function compactModelLabel(modelId: string): string {
  const clean = modelId.trim();
  const slashIdx = clean.lastIndexOf("/");
  const base = slashIdx >= 0 ? clean.slice(slashIdx + 1) : clean;
  const readable = base.replace(/:(free|latest|beta|extended)$/i, "");
  return readable.length > 28 ? `${readable.slice(0, 26)}…` : readable;
}

const LEGACY_REACTION_LINE_RE = /^\s*\[\[react:\s*[^A-Za-z0-9\r\n\]]{1,16}\]\][ \t]*(?:\r?\n\s*|$)/;

/** Strips raw fenced `wiskbot_tool` blocks (even while streaming) and leading `[[react: ...]]` tags. */
function cleanStreamingPreview(text: string): string {
  const start = text.trimStart();
  if (start && !start.includes("\n")) {
    if ("[[react:".startsWith(start)) return "";
    if (/^\[\[react:\s*[^A-Za-z0-9\r\n\]]{0,18}\]?\]?$/.test(start)) return "";
  }
  text = text.replace(LEGACY_REACTION_LINE_RE, "");
  const idx = text.indexOf("```wiskbot_tool");
  if (idx !== -1) {
    return text.slice(0, idx).trim();
  }
  // Hide partial trailing fence prefix while streaming (e.g. "```wiskbot_")
  const partialIdx = text.lastIndexOf("```");
  if (partialIdx !== -1) {
    const tail = text.slice(partialIdx);
    if (!tail.includes("\n") && "```wiskbot_tool".startsWith(tail)) {
      return text.slice(0, partialIdx).trim();
    }
  }
  return text;
}

// Two empty lines are an optional pause. Keep one history entry and one copy/retry menu.
function AssistantBubbles({
  text,
  streaming = false,
  animateEnter = false,
  children,
}: {
  text: string;
  streaming?: boolean;
  animateEnter?: boolean;
  children?: ReactNode;
}) {
  const parts = text.length <= 206 ? text.split(/(?:\r?\n){3}/) : [text];
  const bursts = parts.length === 2 && parts.every((part) =>
    part.trim() && part.length <= 100 &&
    !/[\n\r`*_~|<>[\]{}$\\]/.test(part) &&
    !/^(?:\s|#|---|[-+]\s|\d+[.)]\s)/.test(part),
  );
  const bubbles = bursts ? parts : [text];
  return bubbles.map((content, index) => (
    <div
      className="chat-bubble-row chat-bubble-row--assistant"
      key={index}
      style={
        animateEnter && index > 0
          ? { animationDelay: `${index * 70}ms` }
          : undefined
      }
    >
      <div
        className={`chat-bubble chat-bubble--assistant${streaming ? " streaming-body" : ""}${
          animateEnter ? " chat-bubble--enter-assistant" : ""
        }`}
        style={
          animateEnter && index > 0
            ? { animationDelay: `${index * 70}ms` }
            : undefined
        }
      >
        <MarkdownMessage content={content} streaming={streaming && index === bubbles.length - 1} />
      </div>
      {index === bubbles.length - 1 && children}
    </div>
  ));
}

type ReactToMessage = (id: string, emoji: Reaction | null, author?: string) => Promise<void>;

interface ChatMessageItemProps {
  onReact: ReactToMessage;
  msg: ChatMessage;
  citationValidation?: CitationValidationReport;
  showDivider: boolean;
  animateEnter?: boolean;
  avatarId: string;
  displayName: string;
  isLast: boolean;
  mood: BotMood;
  retryPrompt: string | null;
  retryDisabled: boolean;
  onRetry: (prompt: string) => void;
  botId?: string;
  sandbox?: boolean;
  onOpenMemory?: () => void;
  onOpenWorkspace?: () => void;
  onOpenPermissions?: () => void;
  onOpenConnectors?: () => void;
}

const ChatMessageItem = memo(function ChatMessageItem({
  msg,
  citationValidation,
  onReact,
  showDivider,
  animateEnter = false,
  avatarId,
  displayName,
  isLast,
  mood,
  retryPrompt,
  retryDisabled,
  onRetry,
  botId,
  sandbox = false,
  onOpenMemory,
  onOpenWorkspace,
  onOpenPermissions,
  onOpenConnectors,
}: ChatMessageItemProps) {
  const parsed = useMemo(
    () =>
      msg.role === "assistant" && msg.content
        ? extractReasoning(msg.content.replace(LEGACY_REACTION_LINE_RE, ""))
        : null,
    [msg.role, msg.content],
  );

  const enterClass = animateEnter
    ? msg.role === "user"
      ? " chat-turn--enter-user"
      : " chat-turn--enter-assistant"
    : "";

  return (
    <div className={`chat-turn${enterClass}`}>
      {showDivider && (
        <div className="chat-divider">
          <span>{formatThreadDivider(msg.created_at)}</span>
        </div>
      )}

      <article
        className={`chat-msg ${msg.role === "user" ? "chat-msg--user" : "chat-msg--assistant"}`}
      >
        {msg.role === "assistant" && (
          <div className={`chat-msg__avatar${animateEnter ? " chat-msg__avatar--enter" : ""}`}>
            <BotAvatar
              avatarId={avatarId}
              name={displayName}
              size="sm"
              mood={mood}
              animated={isLast}
              decorative
            />
          </div>
        )}

        <div className="chat-msg__stack">
          {msg.room_bot_id && (
            <span className="room-author">
              {msg.role === "assistant" ? displayName : (msg.handoff_from ? "Handoff to @" : "To @") + msg.room_bot_id}
            </span>
          )}
          {msg.role === "user" ? (
            <div className="chat-bubble-row chat-bubble-row--user">
              <MessageActionMenu content={msg.content} placement="left" />
              <div className={`chat-bubble chat-bubble--user${animateEnter ? " chat-bubble--enter-user" : ""}`}>
                <p className="chat-msg__plain">{msg.content}</p>
              </div>
            </div>
          ) : (
            <div className="chat-msg__assistant-content" data-ui-message>
              {(() => {
                const toolCalls = msg.tool_calls ?? [];
                const hasReasoning = Boolean(parsed && parsed.reasoning.length > 0);
                if (toolCalls.length >= 2 || (toolCalls.length === 1 && hasReasoning)) {
                  return (
                    <ToolActivityTicker
                      mode="summary"
                      tools={toolCalls}
                      reasoning={parsed?.reasoning ?? ""}
                      botId={msg.room_bot_id ?? botId}
                      sandbox={sandbox}
                      onOpenMemory={onOpenMemory}
                      onOpenWorkspace={onOpenWorkspace}
                      onOpenPermissions={onOpenPermissions}
                      onOpenConnectors={onOpenConnectors}
                    />
                  );
                }
                return (
                  <>
                    {toolCalls.length === 1 && (
                      <div className="tool-block-list">
                        <ToolCallBlock
                          record={toolCalls[0]}
                          botId={msg.room_bot_id ?? botId}
                          sandbox={sandbox}
                          onOpenMemory={onOpenMemory}
                          onOpenWorkspace={onOpenWorkspace}
                          onOpenPermissions={onOpenPermissions}
                          onOpenConnectors={onOpenConnectors}
                        />
                      </div>
                    )}
                    {hasReasoning && (
                      <ThinkingStatus active={false} reasoning={parsed!.reasoning} />
                    )}
                  </>
                );
              })()}
              {parsed && parsed.answer.length > 0 && (
                <AssistantBubbles text={parsed.answer} animateEnter={animateEnter}>
                  <MessageActionMenu
                    reaction={msg.reaction}
                    onReact={emoji => void onReact(msg.id, emoji, msg.room_bot_id)}
                    content={parsed.answer}
                    placement="right"
                    canRetry={Boolean(retryPrompt)}
                    retryDisabled={retryDisabled}
                    onRetry={retryPrompt ? () => onRetry(retryPrompt) : undefined}
                  />
                </AssistantBubbles>
              )}
              {!sandbox && (
                <Deliverables botId={msg.room_bot_id ?? botId} tools={msg.tool_calls} answer={parsed?.answer ?? ""} />
              )}
              {citationValidation && (() => {
                const { verified, unknown_urls, verified_visited_urls, verified_snippet_urls } =
                  citationValidation;
                if (unknown_urls.length > 0) {
                  return (
                    <div
                      role="alert"
                      className="mt-2 rounded-lg px-3 py-2 text-[12px] space-y-1 min-w-0"
                      style={{
                        background: "var(--danger-bg)",
                        color: "var(--danger-text)",
                        border: "1px solid var(--danger-border)",
                      }}
                    >
                      <div className="flex items-center gap-1.5 font-medium">
                        <AlertTriangle size={13} className="shrink-0" aria-hidden="true" />
                        <span>
                          Unmatched source URLs — {unknown_urls.length} URL
                          {unknown_urls.length === 1 ? "" : "s"} not in this run&apos;s collected sources
                        </span>
                      </div>
                      <ul className="list-disc pl-4 space-y-0.5 break-all">
                        {unknown_urls.map((u) => (
                          <li key={u}>{u}</li>
                        ))}
                      </ul>
                    </div>
                  );
                }
                if (verified) {
                  return (
                    <div
                      className="mt-2 inline-flex flex-wrap items-center gap-1.5 rounded-lg px-2.5 py-1 text-[11.5px]"
                      style={{
                        background: "var(--brand-emerald-soft)",
                        color: "var(--brand-emerald-ink)",
                        border: "1px solid var(--success-border)",
                      }}
                    >
                      <ShieldCheck size={13} className="shrink-0" aria-hidden="true" />
                      <span>
                        URLs matched collected sources · {verified_visited_urls.length} visited page
                        {verified_visited_urls.length === 1 ? "" : "s"},{" "}
                        {verified_snippet_urls.length} snippet-only
                      </span>
                    </div>
                  );
                }
                return (
                  <div
                    className="mt-2 inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-[11.5px]"
                    style={{
                      background: "var(--bg-sidebar)",
                      color: "var(--text-secondary)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  >
                    <AlertTriangle size={13} className="shrink-0" aria-hidden="true" />
                    <span>No collected source URLs were linked in this report.</span>
                  </div>
                );
              })()}
            </div>
          )}
          {msg.reaction && (msg.role === "assistant" ? (
            <button type="button" className="reaction-pill" aria-label={`Remove your ${msg.reaction} reaction`}
              onClick={() => void onReact(msg.id, null, msg.room_bot_id)}>
              {msg.reaction}
            </button>
          ) : (
            <span className="reaction-pill" role="img" aria-label={`${displayName} reacted ${msg.reaction}`}>
              {msg.reaction}
            </span>
          ))}
        </div>
      </article>
    </div>
  );
});

interface CenterWorkspaceProps {
  room: Room | null;
  members: BotSummary[];
  bot: BotDetails | null;
  catchUpBanner: ReactNode;
  reviewRequest: { botId: string } | null;
  moodFor: MoodFor;
  openTabs: BotSummary[];
  theme: "light" | "dark";
  bubbleAccent: BubbleAccentMode;
  sendKeyMode: SendKeyMode;
  messages: ChatMessage[];
  citationValidationByMsgId?: Record<string, CitationValidationReport>;
  streamingText: string | null;
  streamingReasoning?: string;
  streamingTools: ToolCallRecord[];
  streamingActiveTool?: ActiveToolActivity | null;
  activePlan?: ChatPlanState | null;
  pendingApproval: ToolApprovalRequest | null;
  submittingApprovalId: string | null;
  queuedApprovals: QueuedApproval[];
  resolvingQueuedIds: Record<string, boolean>;
  streamError: { message: string; lastPrompt: string } | null;
  sharedBrowserTab?: SharedBrowserTab | null;
  onClearSharedBrowserTab?: () => void;
  contextBudget: ContextBudget | null;
  providers?: ProviderSettingsSummary[];
  effectiveRouting?: BotEffectiveRouting | null;
  daemonStatus?: DaemonStatusResponse | null;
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
  onOpenConnectors: () => void;
  onOpenWorkflow?: (kind: "research" | "organize" | "inbox") => void;
  onOpenInspectorTab: (tab: InspectorTab) => void;
  onOpenWorkspaceSettings: () => void;
  onOpenPermissionsSettings: () => void;
  desktopPreviewOpen?: boolean;
  onOpenDesktopPreview?: () => void;
  onCloseDesktopPreview?: () => void;
  onReact: ReactToMessage;
  onSendMessage: (content: string, handoffFrom?: string) => Promise<boolean>;
  onStopGeneration: () => Promise<void>;
  onClearHistory: () => Promise<void>;
  onSwitchModel: (provider: string, modelId: string, reasoningEffort?: ReasoningEffort) => Promise<void>;
  onUseWorkspaceDefault?: () => void;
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
  room,
  members,
  catchUpBanner,
  reviewRequest,
  moodFor,
  openTabs,
  theme,
  bubbleAccent,
  sendKeyMode,
  messages,
  citationValidationByMsgId,
  streamingText,
  streamingReasoning = "",
  streamingTools,
  streamingActiveTool = null,
  activePlan = null,
  pendingApproval,
  submittingApprovalId,
  queuedApprovals,
  resolvingQueuedIds,
  streamError,
  sharedBrowserTab = null,
  onClearSharedBrowserTab,
  contextBudget,
  providers,
  effectiveRouting = null,
  daemonStatus = null,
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
  onOpenConnectors,
  onOpenWorkflow,
  onOpenInspectorTab,
  onOpenWorkspaceSettings,
  onOpenPermissionsSettings,
  desktopPreviewOpen = false,
  onOpenDesktopPreview,
  onCloseDesktopPreview,
  onReact,
  onSendMessage,
  onStopGeneration,
  onClearHistory,
  onSwitchModel,
  onUseWorkspaceDefault,
  onRefreshProviderHealth,
  onResolveApproval,
  onResolveQueuedApproval,
  onDismissStreamError,
}: CenterWorkspaceProps) {
  const [draftByBot, setDraftByBot] = useState<Record<string, string>>({});
  const [sending, setSending] = useState(false);
  const [pendingReminder, setPendingReminder] = useState<{
    botId: string;
    originalText: string;
    parsed: Exclude<ReminderParseResult, { kind: "none" }>;
  } | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const [modelPopoverOpen, setModelPopoverOpen] = useState(false);
  const [editingCustomModel, setEditingCustomModel] = useState(false);
  const [customModelInput, setCustomModelInput] = useState("");
  const [showScrollBottom, setShowScrollBottom] = useState(false);
  const [desktopExpanded, setDesktopExpanded] = useState(false);
  const [sendPulse, setSendPulse] = useState(0);
  const [greetPulse, setGreetPulse] = useState(false);

  const threadRef = useRef<HTMLDivElement>(null);
  const composerHostRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const stickToBottomRef = useRef(true);
  const lastScrollTopRef = useRef(0);
  const scrollRafRef = useRef<number | null>(null);
  const submitMessageRef = useRef<(text: string, fromDraft: boolean) => Promise<void>>(
    async () => {},
  );
  const cancelCustomModelRef = useRef(false);
  const greetTimerRef = useRef<number | null>(null);
  const prevStreamingRef = useRef(false);

  useEffect(() => {
    setDesktopExpanded(false);
    if (!bot || room || !isTauriRuntime()) return;
    if (
      bot.config?.execution_target !== "local" ||
      !bot.config.permissions.sandbox ||
      !bot.config.permissions.sandbox_desktop
    ) {
      return;
    }
    let live = true;
    const stop = listen<string>("desktop-session", (event) => {
      if (!live || event.payload !== bot.id) return;
      void desktopStatus(bot.id)
        .then((st) => {
          if (live && (st.running || st.paused_reason)) {
            onOpenDesktopPreview?.();
          }
        })
        .catch(() => {});
    });
    return () => {
      live = false;
      void stop.then((unlisten) => unlisten());
    };
  }, [bot?.id, bot?.config?.execution_target, bot?.config?.permissions.sandbox, bot?.config?.permissions.sandbox_desktop, room, onOpenDesktopPreview]);

  useEffect(() => {
    setGreetPulse(false);
    if (greetTimerRef.current !== null) {
      window.clearTimeout(greetTimerRef.current);
      greetTimerRef.current = null;
    }
    return () => {
      if (greetTimerRef.current !== null) {
        window.clearTimeout(greetTimerRef.current);
        greetTimerRef.current = null;
      }
    };
  }, [bot?.id, room?.id]);

  function triggerAvatarGreet() {
    setGreetPulse(true);
    if (greetTimerRef.current !== null) {
      window.clearTimeout(greetTimerRef.current);
    }
    greetTimerRef.current = window.setTimeout(() => {
      setGreetPulse(false);
      greetTimerRef.current = null;
    }, 1400);
  }

  const isStreaming = streamingText !== null;
  const currentBotId = room ? "room:" + room.id : bot?.id ?? "";
  const draft = currentBotId ? draftByBot[currentBotId] ?? "" : "";

  const visibleStreamTextRaw =
    streamingText !== null ? cleanStreamingPreview(streamingText) : "";
  const rawStreamParsed = useMemo(
    () => extractReasoning(visibleStreamTextRaw),
    [visibleStreamTextRaw],
  );
  const combinedStreamReasoning = useMemo(() => {
    const a = streamingReasoning.trim();
    const b = rawStreamParsed.reasoning.trim();
    if (a && b) return `${a}\n\n${b}`;
    return a || b;
  }, [streamingReasoning, rawStreamParsed.reasoning]);
  const streamReasoningActive =
    (streamingReasoning.length > 0 && rawStreamParsed.answer.length === 0) ||
    rawStreamParsed.reasoningActive;
  const smoothedStreamAnswer = useSmoothedStreamText(
    rawStreamParsed.answer,
    isStreaming && !pendingApproval,
  );
  const smoothedStreamReasoning = useSmoothedStreamText(
    combinedStreamReasoning,
    isStreaming && streamReasoningActive && !pendingApproval,
  );

  const setCurrentDraft = (value: string) => {
    if (!currentBotId) return;
    setDraftByBot((prev) => ({ ...prev, [currentBotId]: value }));
  };

  useEffect(() => {
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, []);

  const hydratedThreadRef = useRef<string | null>(null);
  const seenMessageIdsRef = useRef<Set<string>>(new Set());
  const animatedIdsRef = useRef<Set<string>>(new Set());
  const skipNextAssistantAnimRef = useRef(false);

  if (hydratedThreadRef.current !== currentBotId) {
    seenMessageIdsRef.current.clear();
    animatedIdsRef.current.clear();
    skipNextAssistantAnimRef.current = false;
    if (!loading) {
      for (const m of messages) {
        seenMessageIdsRef.current.add(m.id);
      }
      hydratedThreadRef.current = currentBotId;
    }
  } else {
    for (const m of messages) {
      if (!seenMessageIdsRef.current.has(m.id)) {
        seenMessageIdsRef.current.add(m.id);
        if (m.role === "assistant" && skipNextAssistantAnimRef.current) {
          skipNextAssistantAnimRef.current = false;
        } else {
          animatedIdsRef.current.add(m.id);
        }
      }
    }
  }
  if (isStreaming) {
    skipNextAssistantAnimRef.current = true;
  }

  useEffect(() => {
    setConfirmClear(false);
    setEditingCustomModel(false);
    setModelPopoverOpen(false);
    stickToBottomRef.current = true;
    lastScrollTopRef.current = 0;
    setShowScrollBottom(false);
  }, [currentBotId]);

  useEffect(() => {
    if (reviewRequest && reviewRequest.botId === currentBotId) {
      stickToBottomRef.current = true;
      const thread = threadRef.current;
      if (thread) thread.scrollTop = thread.scrollHeight;
    }
  }, [reviewRequest, currentBotId]);

  useEffect(() => {
    if (!stickToBottomRef.current) return;
    if (scrollRafRef.current !== null) return;
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      const el = threadRef.current;
      if (!el || !stickToBottomRef.current) return;
      el.scrollTop = el.scrollHeight;
      lastScrollTopRef.current = el.scrollTop;
    });
  }, [
    currentBotId,
    messages.length,
    smoothedStreamAnswer,
    smoothedStreamReasoning,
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
  }, [draft, currentBotId]);

  useEffect(() => {
    if (prevStreamingRef.current && !isStreaming) {
      setSendPulse((n) => n + 1);
    }
    prevStreamingRef.current = isStreaming;
  }, [isStreaming]);

  function handleThreadWheel(e: WheelEvent<HTMLDivElement>) {
    if (e.deltaY < 0) {
      stickToBottomRef.current = false;
    }
  }

  function handleThreadTouchMove() {
    const el = threadRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (distanceFromBottom > 12) {
      stickToBottomRef.current = false;
    }
  }

  function handleThreadScroll() {
    const el = threadRef.current;
    if (!el) return;
    const currentTop = el.scrollTop;
    const distanceFromBottom = el.scrollHeight - currentTop - el.clientHeight;
    if (currentTop < lastScrollTopRef.current - 1) {
      stickToBottomRef.current = false;
    } else if (distanceFromBottom < 36) {
      stickToBottomRef.current = true;
    }
    lastScrollTopRef.current = currentTop;
    setShowScrollBottom(distanceFromBottom > 180);
  }

  function scrollToBottom() {
    const el = threadRef.current;
    if (!el) return;
    stickToBottomRef.current = true;
    setShowScrollBottom(false);
    el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
    lastScrollTopRef.current = Math.max(0, el.scrollHeight - el.clientHeight);
  }

  const handleOpenMemory = useCallback(() => {
    onOpenInspectorTab("memory");
  }, [onOpenInspectorTab]);

  const handleOpenWorkspace = useCallback(() => {
    onOpenWorkspaceSettings();
  }, [onOpenWorkspaceSettings]);

  const handleRetryPrompt = useCallback((prompt: string) => {
    void submitMessageRef.current(prompt, false);
  }, []);

  async function submitMessage(text: string, fromDraft: boolean, bypassReminderParse = false) {
    const trimmed = text.trim();
    if (!trimmed || (!room && !bot?.config) || isStreaming || sending) return;
    if (!bypassReminderParse && !room && bot && isTauriRuntime()) {
      const lower = trimmed.toLowerCase();
      if (
        lower.startsWith("remind me ") ||
        lower.startsWith("set a reminder ") ||
        lower.startsWith("set reminder ") ||
        lower.startsWith("create a reminder ") ||
        lower.startsWith("reminder: ")
      ) {
        try {
          const parsed = await parseChatReminder(trimmed);
          if (parsed.kind !== "none") {
            setPendingReminder({ botId: bot.id, originalText: trimmed, parsed });
            return;
          }
        } catch {
          // Fall through to normal chat if local parser is unavailable.
        }
      }
    }
    setPendingReminder(null);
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
  submitMessageRef.current = submitMessage;

  function handleComposerKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    const shouldSend =
      sendKeyMode === "shift_enter"
        ? e.key === "Enter" && e.shiftKey
        : e.key === "Enter" && !e.shiftKey;
    if (shouldSend) {
      e.preventDefault();
      void submitMessage(draft, true);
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

  if (!bot && !room) {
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

  const config = room ? null : bot?.config;
  const latest = messages.at(-1);
  const speaker = members.find((member) => member.id === latest?.room_bot_id) ?? members[0];
  const recipient = room && draft.trim().startsWith("@") ? roomAddress(draft, members)?.bot : speaker;
  const displayName = room ? speaker?.name ?? room.name : config?.name || bot?.id || "";
  const displayRole = config?.role || "Configuration needs repair";
  const avatarId = speaker?.avatar_id || config?.avatar_id || "wisk";
  const displayRoute = formatEffectiveRoute(
    effectiveRouting?.interactive,
    providers,
    "interactive",
  );
  const daemonRoute =
    config?.execution_target === "remote" && effectiveRouting?.daemon_scheduled
      ? formatEffectiveRoute(effectiveRouting.daemon_scheduled, providers, "daemon")
      : null;
  const activeProvider = displayRoute.provider;
  const activeModel = displayRoute.modelId;

  const accent = getBotAccent(avatarId);
  const botThemeStyle = {
    "--bot-accent": theme === "dark" ? accent.accentDark : accent.accentLight,
    "--bot-accent-soft": theme === "dark" ? accent.softDark : accent.softLight,
    "--bot-bubble-bg":
      bubbleAccent === "neutral"
        ? theme === "dark"
          ? "#27272c"
          : "#18181b"
        : theme === "dark"
          ? accent.bubbleBgDark
          : accent.bubbleBgLight,
    "--bot-bubble-fg":
      bubbleAccent === "neutral"
        ? theme === "dark"
          ? "#f0f0f2"
          : "#ffffff"
        : theme === "dark"
          ? accent.bubbleFgDark
          : accent.bubbleFgLight,
  } as CSSProperties;

  const configErrorMessage =
    !room && bot?.status.kind === "invalid_config" ? bot.status.message : null;
  const hasConfigError = configErrorMessage !== null || Boolean(room && !members.length);

  const allProviders = providerOptions(providers);
  const activeProviderOption = allProviders.find((p) => p.value === activeProvider);
  const discoveredModels = providerHealth?.models ?? [];
  const modelChoices = Array.from(
    new Set(
      [activeModel, ...discoveredModels, ...(activeProviderOption?.models ?? [])].filter(
        (m) => m.trim().length > 0,
      ),
    ),
  );

  const budgetRatio =
    contextBudget && contextBudget.context_limit > 0
      ? contextBudget.estimated_tokens / contextBudget.context_limit
      : 0;
  const budgetHigh = budgetRatio > 0.8 || (contextBudget?.compacted_count ?? 0) > 0;

  const isEmptyThread = messages.length === 0 && !isStreaming && !streamError;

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

      {room ? (
        <header className="center-pane__topbar room-topbar">
          <h2 className="truncate"># {room.name}</h2>
          <span>{members.length} of {room.members.length} available</span>
          <RoomWorkflow key={room.id} roomId={room.id} members={members}
            streaming={isStreaming} approval={pendingApproval?.request_id} />
        </header>
      ) : (
      <header className="center-pane__topbar">
        <div className="tab-strip" role="tablist" aria-label="Open bot tabs">
          {openTabs.map((tab) => {
            const active = tab.id === bot?.id;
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
                    mood={moodFor(tab.id)}
                    animated={tab.id === currentBotId}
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
            <Popover.Root
              open={modelPopoverOpen}
              onOpenChange={(next) => {
                setModelPopoverOpen(next);
                if (!next) setEditingCustomModel(false);
              }}
            >
              <Popover.Trigger
                disabled={hasConfigError}
                className="topbar-model-btn"
                title={`${displayRoute.label} (${displayRoute.badge} · ${healthLabel})`}
              >
                <span className={`status-dot ${healthDotClass}`} aria-hidden="true" />
                {activeProvider && <ProviderLogo provider={activeProvider} size={13} />}
                <span className="composer-pill__model-name">
                  {activeModel ? compactModelLabel(activeModel) : displayRoute.badge}
                </span>
                <span className="topbar-model-btn__provider">
                  {displayRoute.badge}
                </span>
                <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
              </Popover.Trigger>

              <Popover.Portal>
                <Popover.Content
                  side="bottom"
                  align="end"
                  sideOffset={10}
                  className="model-popover"
                  aria-label="Model & provider selector"
                >
                  <div className="model-popover__header">
                    <button
                      type="button"
                      className="health-pill"
                      onClick={() => void onRefreshProviderHealth()}
                      title={providerHealth?.status_message || "Check provider status"}
                    >
                      <span className={`status-dot ${healthDotClass}`} aria-hidden="true" />
                      <span>{healthLabel}</span>
                    </button>
                    <button
                      type="button"
                      className="quiet-link"
                      onClick={() => {
                        setModelPopoverOpen(false);
                        onOpenProviderSettings();
                      }}
                    >
                      <SlidersHorizontal size={14} strokeWidth={1.5} aria-hidden="true" />
                      <span>Providers &amp; Keys</span>
                    </button>
                  </div>

                  <div className="model-popover__fields">
                    {config && (
                      <div className="flex flex-col gap-1 pb-1">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-[11px] text-[var(--text-muted)] truncate" title={displayRoute.label}>
                            {daemonRoute
                              ? `Interactive chat (this PC): ${displayRoute.status === "resolved" ? displayRoute.label : displayRoute.badge}`
                              : displayRoute.source === "workspace_default"
                                ? "Using desktop cloud default"
                                : displayRoute.status === "unconfigured"
                                  ? "No desktop cloud default configured"
                                  : displayRoute.status === "unavailable"
                                    ? displayRoute.label
                                    : displayRoute.status === "unknown"
                                      ? displayRoute.label
                                      : "Custom bot model"}
                          </span>
                          {onUseWorkspaceDefault && displayRoute.source === "bot_override" && (
                            <button
                              type="button"
                              className="quiet-link shrink-0"
                              disabled={hasConfigError || isStreaming || busy}
                              onClick={() => {
                                onUseWorkspaceDefault();
                                setModelPopoverOpen(false);
                              }}
                            >
                              Use workspace default
                            </button>
                          )}
                        </div>
                        {daemonRoute && (
                          <span
                            className="text-[11px] text-[var(--text-muted)] truncate"
                            title={daemonRoute.label}
                          >
                            {`24/7 Daemon scheduled: ${
                              daemonRoute.status === "resolved"
                                ? `${daemonRoute.label} (${daemonRoute.badge})`
                                : daemonRoute.label
                            }${daemonStatus?.online ? "" : " · offline"}`}
                          </span>
                        )}
                      </div>
                    )}
                    <ModelPickerField
                      label="Provider"
                      providers={providers}
                      disabled={hasConfigError || isStreaming || busy}
                      value={activeProvider}
                      onValueChange={(next) => void onSwitchModel(next, defaultModelFor(providers, next))}
                    />
                    <div className="field min-w-0">
                      {!editingCustomModel ? (
                        <ModelPickerField
                          label="Model"
                          models={modelChoices}
                          allowCustom
                          disabled={hasConfigError || isStreaming || busy}
                          value={activeModel}
                          onValueChange={(value) => {
                            if (!value) return;
                            if (value === "__custom__") {
                              cancelCustomModelRef.current = false;
                              setCustomModelInput(activeModel);
                              setEditingCustomModel(true);
                            } else {
                              void onSwitchModel(activeProvider, value);
                              setModelPopoverOpen(false);
                            }
                          }}
                        />
                      ) : (
                        <>
                          <label className="field__label" htmlFor="popover-model">
                            Model
                          </label>
                          <form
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
                              placeholder="model-id (Enter)"
                              autoFocus
                            />
                          </form>
                        </>
                      )}
                    </div>
                    <div className="field min-w-0">
                      <span className="field__label">Thinking</span>
                      <SegmentedControl<ReasoningEffort>
                        size="sm"
                        variant="tray"
                        fullWidth
                        disabled={hasConfigError || isStreaming || busy || !activeProvider || !activeModel}
                        aria-label="Thinking effort"
                        value={bot?.config?.model.reasoning_effort ?? "low"}
                        onChange={(next) =>
                          void onSwitchModel(activeProvider, activeModel, next)
                        }
                        options={[
                          { value: "off", label: "Off" },
                          { value: "low", label: "Low" },
                          { value: "medium", label: "Med" },
                          { value: "high", label: "High" },
                        ]}
                      />
                    </div>
                  </div>
                </Popover.Content>
              </Popover.Portal>
            </Popover.Root>
          </div>

          {contextBudget && (messages.length > 0 || budgetHigh) && (
            <ContextMeter
              limit={contextBudget.context_limit}
              used={contextBudget.estimated_tokens}
              model={
                contextBudget.capability_tier === "frontier"
                  ? `${activeModel} · Frontier`
                  : contextBudget.capability_tier === "local_compact"
                    ? `${activeModel} · Compact`
                    : activeModel
              }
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

          {!room &&
            bot?.config?.execution_target === "local" &&
            bot.config.permissions.sandbox &&
            bot.config.permissions.sandbox_desktop && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    type="button"
                    variant={desktopPreviewOpen ? "secondary" : "ghost"}
                    size="icon-sm"
                    onClick={() =>
                      desktopPreviewOpen
                        ? onCloseDesktopPreview?.()
                        : onOpenDesktopPreview?.()
                    }
                    aria-label={desktopPreviewOpen ? "Hide live desktop" : "Open live desktop"}
                    aria-pressed={desktopPreviewOpen}
                  >
                    <Laptop aria-hidden="true" />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>
                  {desktopPreviewOpen ? "Hide live desktop" : "Open live desktop"}
                </TooltipContent>
              </Tooltip>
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
      )}

      <div className="center-pane__workspace-split">
        <div className="center-pane__chat-col">
      {catchUpBanner}
      <div className="center-pane__stage">
        <div
          ref={threadRef}
          className="center-pane__body"
          onScroll={handleThreadScroll}
          onWheel={handleThreadWheel}
          onTouchMove={handleThreadTouchMove}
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

          {isEmptyThread && room ? (
            <section className="empty-stage room-welcome" aria-label="Fresh room">
              <div className="empty-stage__hero">
                {members.length > 0 && (
                  <div className="room-welcome__avatars" aria-hidden="true">
                    {members.slice(0, 4).map((m) => (
                      <span key={m.id} className="room-welcome__avatar-slot">
                        <BotAvatar
                          avatarId={m.avatar_id}
                          name={m.name}
                          size="md"
                          decorative
                        />
                      </span>
                    ))}
                    {members.length > 4 && (
                      <span className="room-welcome__overflow">+{members.length - 4}</span>
                    )}
                  </div>
                )}
                <p className="empty-stage__identity">
                  <span>{members.length} {members.length === 1 ? "member" : "members"}</span>
                  <span className="empty-stage__dot" aria-hidden="true">·</span>
                  <span>Group room</span>
                </p>
                <h2 className="empty-stage__greeting">{room.name}</h2>
                <p className="empty-stage__sub">
                  {speaker
                    ? "Pick a member below or type @ to mention one. Only the bot you address replies."
                    : "No members are available. Check their bot folders and configuration."}
                </p>
              </div>
            </section>
          ) : isEmptyThread && bot ? (
            <section className="empty-stage" aria-label="Fresh conversation">
              {queuedApprovals.length > 0 && (
                <div
                  className="queued-approvals-stack queued-approvals-stack--inline"
                  role="region"
                  aria-label="Queued routine approvals"
                >
                  {queuedApprovals.map((item) => {
                    const queuedTime = formatMessageTime(item.created_at);
                    const sourceParts = [
                      item.execution_target === "local" ? "Local routine" : "24/7 Daemon",
                      item.trigger === "catch_up" ? "Catch-up" : null,
                      item.routine_name || null,
                      queuedTime || null,
                    ].filter(Boolean);
                    return (
                      <ApprovalCard
                        key={item.request_id}
                        request={{
                          request_id: item.request_id,
                          stream_id: item.run_id ?? "daemon",
                          bot_id: item.bot_id,
                          tool: item.tool,
                          arguments_preview: item.arguments_preview,
                          risk_level: item.risk_level,
                          allow_session_option: false,
                        }}
                        sourceLabel={sourceParts.join(" · ")}
                        sandbox={Boolean(item.sandbox)}
                        submitting={Boolean(resolvingQueuedIds[item.request_id])}
                        onDecide={onResolveQueuedApproval}
                      />
                    );
                  })}
                </div>
              )}

              <div className="empty-stage__hero">
                <button
                  type="button"
                  className="empty-stage__avatar-btn"
                  onClick={triggerAvatarGreet}
                  aria-label={`Say hello to ${displayName}`}
                  title={`Say hi to ${displayName}`}
                >
                  <span className="empty-stage__avatar-ring" aria-hidden="true" />
                  <BotAvatar
                    avatarId={avatarId}
                    name={displayName}
                    size="xl"
                    mood={
                      hasConfigError || streamError
                        ? "error"
                        : queuedApprovals.length > 0
                          ? "approval"
                          : greetPulse
                            ? "done"
                            : "idle"
                    }
                    decorative
                  />
                </button>

                <p className="empty-stage__identity">
                  <span className="empty-stage__bot-name">{displayName}</span>
                  <span className="empty-stage__dot" aria-hidden="true">·</span>
                  <span>{displayRole}</span>
                  <span className="empty-stage__dot" aria-hidden="true">·</span>
                  <span className="empty-stage__mode">
                    {config?.execution_target === "remote" ? (
                      <>
                        <Server size={12} strokeWidth={1.5} aria-hidden="true" />
                        <span>24/7</span>
                      </>
                    ) : (
                      <>
                        <Laptop size={12} strokeWidth={1.5} aria-hidden="true" />
                        <span>Local</span>
                      </>
                    )}
                  </span>
                </p>

                <h2 className="empty-stage__greeting">
                  {emptyHeadlineForBot(bot, displayName)}
                </h2>

                <div className="empty-stage__brain-bar" aria-label="Local bot files">
                  <button
                    type="button"
                    className="brain-chip"
                    onClick={() => onOpenInspectorTab("skill")}
                  >
                    <FileText size={13} strokeWidth={1.5} aria-hidden="true" />
                    <span>{bot.has_skill_md ? "SKILL.md" : "Add SKILL.md"}</span>
                    {bot.has_skill_md && <span className="brain-chip__dot" aria-hidden="true" />}
                  </button>
                  <button
                    type="button"
                    className="brain-chip"
                    onClick={() => onOpenInspectorTab("memory")}
                  >
                    <Brain size={13} strokeWidth={1.5} aria-hidden="true" />
                    <span>{bot.has_memory_md ? "MEMORY.md" : "Add MEMORY.md"}</span>
                    {bot.has_memory_md && <span className="brain-chip__dot" aria-hidden="true" />}
                  </button>
                  <button
                    type="button"
                    className="brain-chip"
                    onClick={onOpenWorkspaceSettings}
                    title={
                      config?.permissions.sandbox
                        ? "Linux computer (/work)"
                        : config?.permissions.allowed_root || "Default outputs folder"
                    }
                  >
                    {config?.permissions.sandbox ? (
                      <Terminal size={13} strokeWidth={1.5} aria-hidden="true" />
                    ) : (
                      <FolderOpen size={13} strokeWidth={1.5} aria-hidden="true" />
                    )}
                    <span className="brain-chip__truncate">
                      {config?.permissions.sandbox
                        ? "Linux /work"
                        : folderLabel(config?.permissions.allowed_root)}
                    </span>
                    {Boolean(config?.permissions.sandbox || config?.permissions.allowed_root?.trim()) && (
                      <span className="brain-chip__dot" aria-hidden="true" />
                    )}
                  </button>
                </div>
              </div>

              {!hasConfigError && (
                <div className="starter-deck" aria-label="Ready-to-run workflows">
                  {onOpenWorkflow ? (
                    (
                      [
                        {
                          kind: "research" as const,
                          name: "Research",
                          title: "Sourced report with real links",
                          status: providerHealth?.available ? "Ready" : "Select model",
                          ready: Boolean(providerHealth?.available),
                          icon: Search,
                        },
                        {
                          kind: "organize" as const,
                          name: "File Organizer",
                          title: "Safe before/after folder preview",
                          status: "Offline-ready",
                          ready: true,
                          icon: FolderOpen,
                        },
                        {
                          kind: "inbox" as const,
                          name: "Inbox",
                          title: "Review Gmail & draft replies",
                          status: "Approval-gated",
                          ready: false,
                          icon: MessageSquare,
                        },
                      ]
                    ).map((card, index) => {
                      const CardIcon = card.icon;
                      return (
                        <button
                          key={card.kind}
                          type="button"
                          className="starter-card"
                          style={{ animationDelay: `${60 + index * 55}ms` }}
                          disabled={sending || isStreaming}
                          onClick={() => onOpenWorkflow(card.kind)}
                        >
                          <span className="starter-card__top">
                            <span className="starter-card__meta">
                              <CardIcon size={14} strokeWidth={1.5} aria-hidden="true" />
                              <span className="starter-card__kicker">{card.name}</span>
                            </span>
                            <ArrowUp
                              size={13}
                              strokeWidth={1.5}
                              className="starter-card__go"
                              aria-hidden="true"
                            />
                          </span>
                          <span className="starter-card__prompt">{card.title}</span>
                          <span className="starter-card__status">
                            <span
                              className={`starter-card__dot${card.ready ? " starter-card__dot--ready" : ""}`}
                              aria-hidden="true"
                            />
                            <span>{card.status}</span>
                          </span>
                        </button>
                      );
                    })
                  ) : (
                    starterCardsForBot(bot).map((card, index) => {
                      const CardIcon = card.icon;
                      return (
                        <button
                          key={card.prompt}
                          type="button"
                          className="starter-card"
                          style={{ animationDelay: `${60 + index * 55}ms` }}
                          disabled={sending || isStreaming}
                          onClick={() => void submitMessage(card.prompt, false)}
                        >
                          <span className="starter-card__top">
                            <span className="starter-card__meta">
                              <CardIcon size={14} strokeWidth={1.5} aria-hidden="true" />
                              <span className="starter-card__kicker">{card.kicker}</span>
                            </span>
                            <ArrowUp
                              size={13}
                              strokeWidth={1.5}
                              className="starter-card__go"
                              aria-hidden="true"
                            />
                          </span>
                          <span className="starter-card__prompt">{card.prompt}</span>
                        </button>
                      );
                    })
                  )}
                </div>
              )}
            </section>
          ) : (
            <div className="chat-thread" role="log" aria-label="Conversation">
              {messages.map((msg, idx) => {
                const author = members.find((m) => m.id === msg.room_bot_id);
                return <ChatMessageItem
                  key={msg.id}
                  msg={msg}
                  citationValidation={citationValidationByMsgId?.[msg.id]}
                  botId={bot?.id}
                  sandbox={!room && Boolean(config?.permissions.sandbox)}
                  onReact={onReact}
                  showDivider={shouldShowTimeDivider(messages, idx)}
                  animateEnter={animatedIdsRef.current.has(msg.id)}
                  avatarId={author?.avatar_id ?? avatarId}
                  displayName={author?.name ?? msg.room_bot_id ?? displayName}
                  isLast={idx === messages.length - 1}
                  mood={idx === messages.length - 1 ? moodFor(currentBotId, msg.room_bot_id) : "idle"}
                  retryPrompt={
                    !room && msg.role === "assistant"
                      ? findPrecedingUserPrompt(messages, idx)
                      : null
                  }
                  retryDisabled={isStreaming || sending || hasConfigError}
                  onRetry={handleRetryPrompt}
                  onOpenMemory={room ? undefined : handleOpenMemory}
                  onOpenWorkspace={room ? undefined : handleOpenWorkspace}
                  onOpenPermissions={room ? undefined : onOpenPermissionsSettings}
                  onOpenConnectors={onOpenConnectors}
                />;
              })}
              {room && latest?.role === "assistant" && !isStreaming && !streamError && (
                <RoomHandoff key={latest.id} members={members} reply={latest} onConfirm={onSendMessage} />
              )}

              {isStreaming && (() => {
                const workingPhase = deriveWorkingPhase({
                  streamingText,
                  streamingTools,
                  reasoningActive: streamReasoningActive,
                });
                const showTicker =
                  !pendingApproval ||
                  streamingTools.length > 0 ||
                  smoothedStreamReasoning.length > 0;

                return (
                  <article className="chat-msg chat-msg--assistant chat-msg--streaming">
                    <div className="chat-msg__avatar chat-msg__avatar--enter">
                      <BotAvatar
                        avatarId={avatarId}
                        name={displayName}
                        size="sm"
                        mood={pendingApproval ? "approval" : "thinking"}
                        decorative
                      />
                    </div>
                    <div className="chat-msg__stack">
                      {room && <span className="room-author">{displayName}</span>}
                      <div className="chat-msg__assistant-content">
                        {showTicker && (
                          <ToolActivityTicker
                            mode="live"
                            tools={streamingTools}
                            activeTool={pendingApproval ? null : streamingActiveTool}
                            phase={workingPhase}
                            reasoning={smoothedStreamReasoning}
                            reasoningActive={streamReasoningActive}
                            answerStarted={smoothedStreamAnswer.length > 0}
                            paused={Boolean(pendingApproval)}
                            botId={bot?.id}
                            sandbox={!room && Boolean(config?.permissions.sandbox)}
                            onOpenMemory={room ? undefined : handleOpenMemory}
                            onOpenWorkspace={room ? undefined : handleOpenWorkspace}
                            onOpenPermissions={room ? undefined : onOpenPermissionsSettings}
                            onOpenConnectors={onOpenConnectors}
                          />
                        )}
                        {activePlan && activePlan.steps.length > 0 && (
                          <PlanChecklistCard plan={activePlan} />
                        )}
                        {pendingApproval && (
                          <ApprovalCard
                            request={pendingApproval}
                            sourceLabel={room ? room.name + " · @" + pendingApproval.bot_id : undefined}
                            sandbox={!room && Boolean(config?.permissions.sandbox)}
                            submitting={submittingApprovalId === pendingApproval.request_id}
                            onDecide={onResolveApproval}
                          />
                        )}
                        {smoothedStreamAnswer.length > 0 && (
                          <AssistantBubbles text={smoothedStreamAnswer} streaming={!pendingApproval} />
                        )}
                      </div>
                    </div>
                  </article>
                );
              })()}

              {streamError && !isStreaming && (() => {
                const retryPrompt =
                  streamError.lastPrompt.trim() ||
                  [...messages]
                    .reverse()
                    .find((m) => m.role === "user" && m.content.trim().length > 0)
                    ?.content.trim() ||
                  "";
                return (
                  <InlineErrorCard
                    botName={displayName}
                    message={streamError.message}
                    busy={busy}
                    canRetry={Boolean(retryPrompt)}
                    providers={providers}
                    activeProvider={activeProvider}
                    activeModel={activeModel}
                    modelChoices={modelChoices}
                    onRetry={() => {
                      if (retryPrompt) {
                        void submitMessage(retryPrompt, false);
                      }
                    }}
                    onDismiss={onDismissStreamError}
                    onSwitchModel={room ? undefined : (provider, modelId) => void onSwitchModel(provider, modelId)}
                    onOpenProviderSettings={onOpenProviderSettings}
                  />
                );
              })()}
            </div>
          )}

          {!isEmptyThread && queuedApprovals.length > 0 && (
            <section
              className="queued-approvals-stack"
              role="region"
              aria-label="Queued routine approvals"
            >
              {queuedApprovals.map((item) => {
                const queuedTime = formatMessageTime(item.created_at);
                const sourceParts = [
                  item.execution_target === "local" ? "Local routine" : "24/7 Daemon",
                  item.trigger === "catch_up" ? "Catch-up" : null,
                  item.routine_name || null,
                  queuedTime || null,
                ].filter(Boolean);
                return (
                  <ApprovalCard
                    key={item.request_id}
                    request={{
                      request_id: item.request_id,
                      stream_id: item.run_id ?? "daemon",
                      bot_id: item.bot_id,
                      tool: item.tool,
                      arguments_preview: item.arguments_preview,
                      risk_level: item.risk_level,
                      allow_session_option: false,
                    }}
                    sourceLabel={sourceParts.join(" · ")}
                    sandbox={Boolean(item.sandbox)}
                    enableShortcuts={false}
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
        {sharedBrowserTab && (
          <div
            className="mb-2 flex items-center justify-between gap-2 rounded-full px-3 py-1.5 text-[12px]"
            style={{
              background: "var(--bg-surface-hover)",
              color: "var(--text-primary)",
            }}
            role="status"
          >
            <div className="flex items-center gap-2 min-w-0">
              <span
                className="inline-flex h-1.5 w-1.5 shrink-0 rounded-full"
                style={{ background: "var(--brand-emerald)" }}
                aria-hidden="true"
              />
              <span className="truncate">
                <strong className="font-medium">
                  Tab:{" "}
                  {(() => {
                    try {
                      return new URL(sharedBrowserTab.url).hostname;
                    } catch {
                      return "page";
                    }
                  })()}
                </strong>
                {sharedBrowserTab.title ? ` · ${sharedBrowserTab.title}` : ""}
                {sharedBrowserTab.selection ? " (selection)" : ""}
              </span>
            </div>
            {onClearSharedBrowserTab && (
              <button
                type="button"
                aria-label="Remove attached browser tab"
                onClick={onClearSharedBrowserTab}
                className="appearance-none border-0 bg-transparent text-current inline-flex size-5 shrink-0 items-center justify-center rounded-full p-0 cursor-pointer opacity-70 transition-opacity hover:bg-[var(--bg-surface)] hover:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--border-focus)]"
              >
                <X size={12} strokeWidth={1.6} aria-hidden="true" />
              </button>
            )}
          </div>
        )}
        {!room && bot && (
          <>
            {pendingReminder?.botId === bot.id && (
              <ReminderConfirmCard
                botId={bot.id}
                originalText={pendingReminder.originalText}
                parsed={pendingReminder.parsed}
                onSaved={() => {
                  setPendingReminder(null);
                  setCurrentDraft("");
                }}
                onCancel={() => setPendingReminder(null)}
                onSendAsChat={(text) => {
                  setPendingReminder(null);
                  void submitMessage(text, true, true);
                }}
              />
            )}
            <ActiveRemindersBar botId={bot.id} />
          </>
        )}
        {!room && bot && (
          <BrowserControls
            key={`browser-${bot.id}`}
            bot={bot.id}
            botName={config?.name || bot.id}
            effectiveRouting={effectiveRouting}
            onResumeTask={(prompt) => void submitMessage(prompt, false)}
          />
        )}
        {!room && bot && <GitHubWorkflow key={bot.id} bot={bot.id} onOpenConnectors={onOpenConnectors} />}
        {room && (
          <div className="room-members" role="group" aria-label="Address a room member">
            {room.members.map((id) => {
              const member = members.find((m) => m.id === id);
              return (
                <button type="button" key={id} disabled={!member || sending || isStreaming}
                  aria-pressed={id === recipient?.id}
                  title={member ? member.name + " · " + member.role : "Member unavailable"}
                  onClick={() => {
                    const text = roomAddress(draft, members)?.task ?? draft;
                    setCurrentDraft("@" + id + " " + text);
                    composerRef.current?.focus();
                  }}>
                  {member && <BotAvatar name={member.name} avatarId={member.avatar_id} size="sm" decorative />}
                  @{id}
                </button>
              );
            })}
          </div>
        )}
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

            {!room && <GlassMenu tempo="quick">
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
                {onOpenWorkflow && (
                  <>
                    <GlassMenuSeparator className="wisk-glass-menu__sep" />
                    <GlassMenuItem
                      className="wisk-glass-menu__item"
                      onSelect={() => onOpenWorkflow("research")}
                    >
                      <Search size={15} strokeWidth={1.5} aria-hidden="true" />
                      <span>Research Assistant</span>
                    </GlassMenuItem>
                    <GlassMenuItem
                      className="wisk-glass-menu__item"
                      onSelect={() => onOpenWorkflow("organize")}
                    >
                      <FolderOpen size={15} strokeWidth={1.5} aria-hidden="true" />
                      <span>File Organizer</span>
                    </GlassMenuItem>
                    <GlassMenuItem
                      className="wisk-glass-menu__item"
                      onSelect={() => onOpenWorkflow("inbox")}
                    >
                      <MessageSquare size={15} strokeWidth={1.5} aria-hidden="true" />
                      <span>Inbox Assistant</span>
                    </GlassMenuItem>
                  </>
                )}
              </GlassMenuContent>
            </GlassMenu>}

            <textarea
              ref={composerRef}
              className="composer-pill__input"
              rows={1}
              disabled={hasConfigError}
              value={draft}
              onChange={(e) => setCurrentDraft(e.target.value)}
              onKeyDown={handleComposerKeyDown}
              aria-label={room ? "Message " + room.name : "Message " + displayName}
              placeholder={
                room ? (speaker ? "Message @" + speaker.id + " or mention another bot" : "No available members") :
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
                    isStreaming ? "Stop generating" : "Send message to " + (recipient?.name ?? displayName)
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
                {isStreaming
                  ? "Stop generating"
                  : sendKeyMode === "shift_enter"
                    ? "Send (Shift+Enter)"
                    : "Send (Enter)"}
              </TooltipContent>
            </Tooltip>
          </div>
        </div>
      </div>
        </div>
        {!room && bot && desktopPreviewOpen && (
          <DesktopPreviewPanel
            botId={bot.id}
            expanded={desktopExpanded}
            onToggleExpand={() => setDesktopExpanded((prev) => !prev)}
            onClose={() => {
              setDesktopExpanded(false);
              onCloseDesktopPreview?.();
            }}
          />
        )}
      </div>
    </main>
  );
}
