import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { NewRoomModal } from "./components/NewRoomModal";
import {
  OnboardingModal,
  type SelectedOnboardingModel,
} from "./components/OnboardingModal";
import { completeOnboardingFlow } from "./lib/onboardingFlow";
import {
  WorkflowLauncherModal,
  type WorkflowKind,
} from "./components/WorkflowLauncherModal";
import { roomAddress } from "./lib/rooms";
import {
  ResearchCitationCoordinator,
  type PendingCitationValidation,
} from "./lib/researchCitations";
import {
  clearSharedBrowserTab,
  deleteRoom,
  getExtensionBridgeStatus,
  getOnboardingState,
  getWorkspaceDefaultModel,
  listRooms,
  loadRoomHistory,
  resolveBotRouting,
  saveOnboardingState,
  setWorkspaceDefaultModel,
  updateRoom,
  validateResearchCitations,
  verifyCloudModel,
} from "./api/bots";
import type {
  BotEffectiveRouting,
  CitationValidationReport,
  CollectedCitationSource,
  OnboardingGoal,
  OnboardingState,
  OnboardingStep,
  Room,
  SharedBrowserTab,
  SyncConflict,
  SyncConflictResolution,
  WorkspaceDefaultModel,
} from "./types/bot";
import { CatchUpBanner } from "./components/CatchUpBanner";
import { listen } from "@tauri-apps/api/event";
import {
  checkProviderHealth,
  clearChatHistory,
  createBot,
  deleteBot,
  deleteCustomProvider,
  deleteProviderApiKey,
  formatBackendError,
  getBot,
  getContextBudget,
  getDaemonConnection,
  getDaemonStatus,
  getRoutineStatus,
  activateLocalSchedules,
  cancelRoutineRun,
  getProviderSettings,
  getWorkspaceInfo,
  isTauriRuntime,
  listBots,
  listQueuedApprovals,
  loadChatHistory,
  resolveQueuedApproval,
  resolveSyncConflict,
  resolveToolApproval,
  saveDaemonConnection,
  saveMemory,
  saveProviderSettings,
  saveRawConfig,
  saveSkill,
  sendChatMessage,
  setMessageReaction,
  startDaemon,
  stopDaemon,
  stopGeneration,
  syncRemoteDaemon,
  testDaemonConnection,
  triggerBotRoutine,
  updateBotConfig,
  upsertCustomProvider,
} from "./api/bots";
import { CenterWorkspace } from "./components/CenterWorkspace";
import { CommandPalette } from "./components/CommandPalette";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { TooltipProvider } from "@/components/ui/tooltip";
import { IconRail } from "./components/IconRail";
import { ProactiveInbox } from "./components/ProactiveInbox";
import { NewBotModal } from "./components/NewBotModal";
import { RightInspector } from "./components/RightInspector";
import {
  SettingsModal,
  type BubbleAccentMode,
  type ChatDensity,
  type SendKeyMode,
  type SettingsSection,
  type ThemePreference,
} from "./components/SettingsModal";
import { completionMood, reactionMood, useMoodPulses, type MoodFor } from "./components/bot-avatar/moods";
import { Sidebar } from "./components/Sidebar";
import {
  ToastViewport,
  type ToastAction,
  type ToastItem,
  type ToastKind,
} from "./components/ToastViewport";
import type {
  ActiveToolActivity,
  ApprovalDecision,
  BotDetails,
  BotSummary,
  ChatMessage,
  ChatPlanState,
  ChatPlanUpdatedEvent,
  Reaction,
  ChatStreamChunkEvent,
  ChatStreamDoneEvent,
  ChatStreamErrorEvent,
  ChatStreamResetEvent,
  ChatToolEvent,
  ChatToolStartedEvent,
  ContextBudget,
  CreateBotRequest,
  DaemonConnectionMode,
  DaemonConnectionSummary,
  DaemonHealthResponse,
  DaemonStatusResponse,
  BotRoutineStatus,
  InspectorTab,
  ProviderHealth,
  ProviderSettingsSummary,
  QueuedApproval,
  ReasoningEffort,
  ToolApprovalClearedEvent,
  ToolApprovalRequest,
  ToolCallRecord,
  UpdateBotConfigRequest,
  UpsertCustomProviderRequest,
  WorkspaceInfo,
} from "./types/bot";

interface StreamBuffer {
  streamId: string;
  text: string;
  reasoning: string;
  tools: ToolCallRecord[];
  activeTool?: ActiveToolActivity | null;
}

function withReaction(messages: ChatMessage[] = [], id: string, emoji: Reaction | null) {
  return messages.map(m => m.id === id ? { ...m, reaction: emoji ?? undefined } : m);
}

function appendOnce(messages: ChatMessage[] = [], next: ChatMessage) {
  return messages.some((msg) => msg.id === next.id) ? messages : [...messages, next];
}

type PendingNavigation =
  | { type: "room"; room: Room }
  | { type: "select"; botId: string }
  | { type: "refresh" };

export function App() {
  const [themePref, setThemePref] = useState<ThemePreference>(() => {
    const saved = window.localStorage.getItem("wiskbot-theme");
    return saved === "dark" || saved === "system" ? saved : "light";
  });
  const [systemDark, setSystemDark] = useState<boolean>(() =>
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-color-scheme: dark)").matches
      : false,
  );
  const resolvedTheme: "light" | "dark" =
    themePref === "system" ? (systemDark ? "dark" : "light") : themePref;
  const [bubbleAccent, setBubbleAccent] = useState<BubbleAccentMode>(() => {
    const saved = window.localStorage.getItem("wiskbot-bubble-accent");
    return saved === "neutral" ? "neutral" : "bot";
  });
  const [sendKeyMode, setSendKeyMode] = useState<SendKeyMode>(() => {
    const saved = window.localStorage.getItem("wiskbot-send-key");
    return saved === "shift_enter" ? "shift_enter" : "enter";
  });
  const [chatDensity, setChatDensity] = useState<ChatDensity>(() => {
    const saved = window.localStorage.getItem("wiskbot-density");
    return saved === "compact" ? "compact" : "comfortable";
  });
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(() => {
    const saved = window.localStorage.getItem("wiskbot-inspector");
    if (saved === "open") return true;
    if (saved === "closed") return false;
    return typeof window !== "undefined" ? window.innerWidth >= 1220 : true;
  });
  const [sidebarOpen, setSidebarOpen] = useState<boolean>(true);
  const [openTabIds, setOpenTabIds] = useState<string[]>([]);
  const [streamErrorByBot, setStreamErrorByBot] = useState<
    Record<string, { message: string; lastPrompt: string } | undefined>
  >({});
  const lastPromptByBotRef = useRef<Record<string, string>>({});

  const [workspaceInfo, setWorkspaceInfo] = useState<WorkspaceInfo | null>(null);
  const [bots, setBots] = useState<BotSummary[]>([]);
  const [selectedBotId, setSelectedBotId] = useState<string | null>(null);
  const [activeBot, setActiveBot] = useState<BotDetails | null>(null);
  const [rooms, setRooms] = useState<Room[]>([]);
  const [activeRoom, setActiveRoom] = useState<Room | null>(null);
  const [creatingRoom, setCreatingRoom] = useState(false);
  const thread = activeRoom ? "room:" + activeRoom.id : activeBot?.id ?? "";
  const members = (activeRoom?.members ?? []).flatMap((id) =>
    bots.filter((b) => b.id === id && b.status.kind === "ok"),
  );
  // Private threads use the bot ID. Room keys cannot collide with validated bot IDs.
  const [messagesByBot, setMessagesByBot] = useState<Record<string, ChatMessage[]>>({});
  const { pulses, pulse } = useMoodPulses();
  const [streamingByBot, setStreamingByBot] = useState<Record<string, StreamBuffer>>({});
  const [planByBot, setPlanByBot] = useState<Record<string, ChatPlanState>>({});
  const [approvalByBot, setApprovalByBot] = useState<Record<string, ToolApprovalRequest>>({});
  const [submittingApprovalId, setSubmittingApprovalId] = useState<string | null>(null);
  const [queuedApprovals, setQueuedApprovals] = useState<QueuedApproval[]>([]);
  const [resolvingQueuedIds, setResolvingQueuedIds] = useState<Record<string, boolean>>({});
  const [routineStatus, setRoutineStatus] = useState<Record<string, BotRoutineStatus>>({});
  const [reviewRequest, setReviewRequest] = useState<{ botId: string; routines?: boolean } | null>(null);
  const [daemonStatus, setDaemonStatus] = useState<DaemonStatusResponse | null>(null);
  const [daemonConnection, setDaemonConnection] = useState<DaemonConnectionSummary | null>(null);
  const [daemonBusy, setDaemonBusy] = useState(false);
  const [daemonSyncing, setDaemonSyncing] = useState(false);
  const [syncConflicts, setSyncConflicts] = useState<SyncConflict[]>([]);
  const [resolvingConflictKey, setResolvingConflictKey] = useState<string | null>(null);
  const [runningRoutines, setRunningRoutines] = useState<Record<string, boolean>>({});
  const [budgetByBot, setBudgetByBot] = useState<Record<string, ContextBudget>>({});
  const [streamAnnouncement, setStreamAnnouncement] = useState("");

  const [providerSettings, setProviderSettings] = useState<ProviderSettingsSummary[]>([]);
  const [workspaceDefaultModel, setWorkspaceDefaultModelState] =
    useState<WorkspaceDefaultModel | null>(null);
  const [activeBotRouting, setActiveBotRouting] = useState<BotEffectiveRouting | null>(null);
  const [healthByProvider, setHealthByProvider] = useState<
    Record<string, ProviderHealth | undefined>
  >({});
  const [checkingHealthByProvider, setCheckingHealthByProvider] = useState<
    Record<string, boolean>
  >({});
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("general");
  const [desktopPreviewOpen, setDesktopPreviewOpen] = useState(false);
  const [onboardingState, setOnboardingState] = useState<OnboardingState | null>(null);
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [openWorkflow, setOpenWorkflow] = useState<WorkflowKind | null>(null);
  const [sharedBrowserTab, setSharedBrowserTab] = useState<SharedBrowserTab | null>(null);
  const sharedBrowserTabRef = useRef<SharedBrowserTab | null>(null);

  const [reloadVersion, setReloadVersion] = useState(0);
  const [configSyncVersion, setConfigSyncVersion] = useState(0);
  const [memorySyncVersion, setMemorySyncVersion] = useState(0);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>("details");
  const [inspectorFocusRequest, setInspectorFocusRequest] = useState<{
    target: "workspace" | "permissions" | "routines";
    nonce: number;
  } | null>(null);
  const [inspectorDirty, setInspectorDirty] = useState(false);
  const [rawConfigError, setRawConfigError] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");

  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [modalError, setModalError] = useState<string | null>(null);
  const [pendingNav, setPendingNav] = useState<PendingNavigation | null>(null);
  const [runtimeWarning, setRuntimeWarning] = useState<string | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeqRef = useRef(0);

  const selectReqRef = useRef(0);
  const selectedBotIdRef = useRef<string | null>(null);
  const streamingByBotRef = useRef<Record<string, StreamBuffer>>({});
  const daemonPollSeqRef = useRef(0);
  const prevQueuedCountRef = useRef(0);
  const healthReqByProviderRef = useRef<Record<string, number>>({});
  const historyEpochByBotRef = useRef<Record<string, number>>({});
  const finishedStreamsRef = useRef<Set<string>>(new Set());
  const researchCitationsRef = useRef(new ResearchCitationCoordinator());
  const [citationValidationByMsgId, setCitationValidationByMsgId] = useState<
    Record<string, CitationValidationReport>
  >({});
  const searchInputRef = useRef<HTMLInputElement>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);

  useEffect(() => {
    selectedBotIdRef.current = selectedBotId;
  }, [selectedBotId]);

  useEffect(() => {
    sharedBrowserTabRef.current = sharedBrowserTab;
  }, [sharedBrowserTab]);

  useEffect(() => {
    setDesktopPreviewOpen(false);
  }, [thread]);

  useEffect(() => {
    streamingByBotRef.current = streamingByBot;
  }, [streamingByBot]);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    setSystemDark(mq.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolvedTheme);
    window.localStorage.setItem("wiskbot-theme", themePref);
  }, [resolvedTheme, themePref]);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const showToast = useCallback(
    (kind: ToastKind, message: string, action?: ToastAction) => {
      const id = ++toastSeqRef.current;
      setToasts((prev) => [...prev.slice(-2), { id, kind, message, action }]);
    },
    [],
  );

  const refreshProviderHealth = useCallback(
    async (provider: string, baseUrl?: string | null) => {
      if (!isTauriRuntime()) return;
      const reqSeq = (healthReqByProviderRef.current[provider] ?? 0) + 1;
      healthReqByProviderRef.current[provider] = reqSeq;
      setCheckingHealthByProvider((prev) => ({ ...prev, [provider]: true }));
      try {
        const health = await checkProviderHealth(provider, baseUrl);
        if (healthReqByProviderRef.current[provider] === reqSeq) {
          setHealthByProvider((prev) => ({ ...prev, [provider]: health }));
        }
      } catch (err) {
        if (healthReqByProviderRef.current[provider] === reqSeq) {
          showToast("error", formatBackendError(err));
        }
      } finally {
        if (healthReqByProviderRef.current[provider] === reqSeq) {
          setCheckingHealthByProvider((prev) => ({ ...prev, [provider]: false }));
        }
      }
    },
    [showToast],
  );

  const loadBotChatState = useCallback(
    async (botId: string) => {
      if (!isTauriRuntime()) return;
      const startEpoch = historyEpochByBotRef.current[botId] ?? 0;
      try {
        const [history, budget] = await Promise.all([
          loadChatHistory(botId),
          getContextBudget(botId),
        ]);
        // Do not overwrite fresher messages appended while this load was in flight.
        if ((historyEpochByBotRef.current[botId] ?? 0) !== startEpoch) return;
        setMessagesByBot((prev) => ({ ...prev, [botId]: history }));
        setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
      } catch (err) {
        showToast("error", formatBackendError(err));
      }
    },
    [showToast],
  );

  const refreshWorkspace = useCallback(
    async (preferredBotId?: string | null) => {
      if (!isTauriRuntime()) {
        setRuntimeWarning(
          "Tauri desktop runtime was not detected. Run `npm run tauri dev` to chat and edit local bot folders on disk.",
        );
        setLoading(false);
        return;
      }

      const reqId = ++selectReqRef.current;
      setRuntimeWarning(null);
      setRawConfigError(null);
      setLoading(true);
      try {
        const [info, botList, providers, groups, wsDefault] = await Promise.all([
          getWorkspaceInfo(),
          listBots(),
          getProviderSettings(),
          listRooms().catch((err) => ({ rooms: [], errors: [formatBackendError(err)] })),
          getWorkspaceDefaultModel().catch(() => null),
        ]);
        if (reqId !== selectReqRef.current) return;

        setWorkspaceInfo(info);
        setBots(botList);
        setRooms(groups.rooms);
        if (groups.errors.length) showToast("warning", groups.errors.join(" · "));
        setProviderSettings(providers);
        setWorkspaceDefaultModelState(wsDefault);

        const targetId =
          preferredBotId && botList.some((b) => b.id === preferredBotId)
            ? preferredBotId
            : botList[0]?.id ?? null;

        setSelectedBotId(targetId);
        if (targetId) {
          const details = await getBot(targetId);
          if (reqId !== selectReqRef.current) return;
          setActiveBot(details);
          setReloadVersion((v) => v + 1);
          if (details.status.kind === "invalid_config") {
            setInspectorTab("config");
          }
          await loadBotChatState(targetId);
          if (details.config) {
            void refreshProviderHealth(
              details.config.model.provider,
              details.config.model.base_url,
            );
          }
        } else {
          setActiveBot(null);
        }
      } catch (err) {
        if (reqId === selectReqRef.current) {
          showToast("error", formatBackendError(err));
        }
      } finally {
        if (reqId === selectReqRef.current) {
          setLoading(false);
        }
      }
    },
    [loadBotChatState, refreshProviderHealth, showToast],
  );

  const lastRunState = useRef<Record<string, string>>({});
  const dirtyRef = useRef(inspectorDirty);
  dirtyRef.current = inspectorDirty;
  const pollError = useRef("");

  const refreshDaemonState = useCallback(async () => {
    if (!isTauriRuntime()) return;
    const pollSeq = ++daemonPollSeqRef.current;
    try {
      const [status, pending, runtime, conn] = await Promise.all([
        getDaemonStatus(),
        listQueuedApprovals(null),
        getRoutineStatus(),
        getDaemonConnection(),
      ]);
      // Drop stale poll results if a newer poll or start/stop action ran in the meantime.
      if (daemonPollSeqRef.current !== pollSeq) return pending;

      pollError.current = "";
      setRoutineStatus(runtime);
      setDaemonStatus(status);
      setDaemonConnection(conn);
      setQueuedApprovals(pending);

      if (pending.length > prevQueuedCountRef.current) {
        setStreamAnnouncement(
          `${pending.length} queued routine approval${pending.length === 1 ? "" : "s"} awaiting review.`,
        );
      }
      prevQueuedCountRef.current = pending.length;

      const currentId = selectedBotIdRef.current;
      for (const [id, snapshot] of Object.entries(runtime)) {
        const signature = JSON.stringify(snapshot.routines);
        if (lastRunState.current[id] !== signature && id === currentId && !streamingByBotRef.current[id]) {
          void loadBotChatState(id);
        }
        lastRunState.current[id] = signature;
      }
      return pending;
    } catch (err) {
      const message = formatBackendError(err);
      if (message !== pollError.current) showToast("error", message);
      pollError.current = message;
    }
  }, [loadBotChatState, showToast]);

  const handleRoutineControl = useCallback(async (botId: string, routineId?: string) => {
    try {
      if (routineId) await cancelRoutineRun(botId, routineId);
      else await activateLocalSchedules(botId);
      await refreshDaemonState();
      showToast("info", routineId ? "Cancellation requested" : "Local schedules activated");
    } catch (err) {
      showToast("error", formatBackendError(err));
    }
  }, [refreshDaemonState, showToast]);

  useEffect(() => {
    void refreshWorkspace();
    if (!isTauriRuntime()) return;
    void getOnboardingState()
      .then((state) => {
        setOnboardingState(state);
        if (!state.completed && !state.skipped) {
          setOnboardingOpen(true);
        }
      })
      .catch((err) => {
        console.warn("Onboarding state unavailable:", err);
      });
  }, [refreshWorkspace]);

  const refreshRoomHistory = useCallback(async (roomId: string) => {
    const key = "room:" + roomId;
    // Room selection and workflow events can overlap. Only publish the latest read.
    const epoch = (historyEpochByBotRef.current[key] ?? 0) + 1;
    historyEpochByBotRef.current[key] = epoch;
    const history = await loadRoomHistory(roomId);
    if (epoch === historyEpochByBotRef.current[key]) {
      setMessagesByBot((prev) => ({ ...prev, [key]: history }));
    }
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void refreshDaemonState();
    const timer = window.setInterval(() => {
      void refreshDaemonState();
    }, 10000);
    const unlisten = listen<string>("routine-state-changed", () => void refreshDaemonState());
    const unworkflow = listen<string>("workflow-state-changed", ({ payload: rid }) => {
      void refreshDaemonState();
      if (rid) {
        void refreshRoomHistory(rid).catch((err) => showToast("error", formatBackendError(err)));
      }
    });
    const unwatch = listen<string>("folder-watch-finished", ({ payload: id }) => {
      if (selectedBotIdRef.current === id && !streamingByBotRef.current[id]) {
        void loadBotChatState(id);
      }
    });
    return () => {
      window.clearInterval(timer);
      void unlisten.then((stop) => stop());
      void unworkflow.then((stop) => stop());
      void unwatch.then((stop) => stop());
    };
  }, [refreshDaemonState, loadBotChatState, refreshRoomHistory, showToast]);

  // Listen for streamed chat tokens & completion events from Tauri backend (StrictMode leak-safe).
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    const unlisteners: Array<() => void> = [];
    const pendingDeltas: Record<string, { streamId: string; delta: string; reasoning: string }> = {};
    let deltaRafId: number | null = null;

    const flushPendingDeltas = () => {
      if (deltaRafId !== null) {
        window.cancelAnimationFrame(deltaRafId);
        deltaRafId = null;
      }
      const entries = Object.entries(pendingDeltas);
      if (entries.length === 0) return;
      for (const key of Object.keys(pendingDeltas)) {
        delete pendingDeltas[key];
      }
      setStreamingByBot((prev) => {
        let next: typeof prev | null = null;
        for (const [botId, { streamId, delta, reasoning }] of entries) {
          const base = next ?? prev;
          const current = base[botId];
          if (current && current.streamId !== streamId) continue;
          if (!next) next = { ...prev };
          next[botId] = {
            streamId,
            text: (current?.text ?? "") + delta,
            reasoning: (current?.reasoning ?? "") + reasoning,
            tools: current?.tools ?? [],
            activeTool: current?.activeTool ?? null,
          };
        }
        return next ?? prev;
      });
    };

    async function subscribe() {
      const u1 = await listen<ChatStreamChunkEvent>("chat-stream-chunk", (event) => {
        if (!active) return;
        const { conversation_id, stream_id, delta, reasoning_delta } = event.payload;
        if (finishedStreamsRef.current.has(stream_id)) return;
        const queued = pendingDeltas[conversation_id];
        if (queued && queued.streamId !== stream_id) return;
        pendingDeltas[conversation_id] = {
          streamId: stream_id,
          delta: (queued?.delta ?? "") + delta,
          reasoning: (queued?.reasoning ?? "") + (reasoning_delta ?? ""),
        };
        if (deltaRafId === null) {
          deltaRafId = window.requestAnimationFrame(flushPendingDeltas);
        }
      });
      if (!active) {
        u1();
        return;
      }
      unlisteners.push(u1);

      const uReset = await listen<ChatStreamResetEvent>("chat-stream-reset", (event) => {
        if (!active) return;
        flushPendingDeltas();
        const { conversation_id, stream_id } = event.payload;
        delete pendingDeltas[conversation_id];
        setStreamingByBot((prev) => {
          const current = prev[conversation_id];
          if (!current || current.streamId !== stream_id) return prev;
          return {
            ...prev,
            [conversation_id]: { ...current, text: "", reasoning: "", activeTool: null },
          };
        });
      });
      if (!active) {
        uReset();
        return;
      }
      unlisteners.push(uReset);

      const uToolStart = await listen<ChatToolStartedEvent>("chat-tool-started", (event) => {
        if (!active) return;
        flushPendingDeltas();
        const { conversation_id, stream_id, tool, arguments_preview } = event.payload;
        if (finishedStreamsRef.current.has(stream_id)) return;
        setStreamingByBot((prev) => {
          const current = prev[conversation_id];
          if (current && current.streamId !== stream_id) return prev;
          return {
            ...prev,
            [conversation_id]: {
              streamId: stream_id,
              text: current?.text ?? "",
              reasoning: current?.reasoning ?? "",
              tools: current?.tools ?? [],
              activeTool: { tool, arguments_preview, startedAt: Date.now() },
            },
          };
        });
      });
      if (!active) {
        uToolStart();
        return;
      }
      unlisteners.push(uToolStart);

      const uTool = await listen<ChatToolEvent>("chat-tool-event", (event) => {
        if (!active) return;
        flushPendingDeltas();
        const { conversation_id, stream_id, record } = event.payload;
        if (finishedStreamsRef.current.has(stream_id)) return;
        setStreamingByBot((prev) => {
          const current = prev[conversation_id];
          if (current && current.streamId !== stream_id) return prev;
          return {
            ...prev,
            [conversation_id]: {
              streamId: stream_id,
              text: current?.text ?? "",
              reasoning: current?.reasoning ?? "",
              tools: [...(current?.tools ?? []), record],
              activeTool: null,
            },
          };
        });
        if (
          record.tool === "update_memory" &&
          record.ok &&
          selectedBotIdRef.current === conversation_id
        ) {
          void getBot(conversation_id)
            .then((fresh) => {
              if (!active || selectedBotIdRef.current !== conversation_id) return;
              setActiveBot(fresh);
              setMemorySyncVersion((v) => v + 1);
            })
            .catch(() => {
              // Non-fatal; disk file was still updated.
            });
        }
      });
      if (!active) {
        uTool();
        return;
      }
      unlisteners.push(uTool);

      const uPlan = await listen<ChatPlanUpdatedEvent>("chat-plan-updated", (event) => {
        if (!active) return;
        const p = event.payload;
        if (finishedStreamsRef.current.has(p.stream_id)) return;
        const key = p.conversation_id ?? p.bot_id;
        setPlanByBot((prev) => ({
          ...prev,
          [key]: {
            stream_id: p.stream_id,
            bot_id: p.bot_id,
            title: p.title,
            steps: p.steps,
          },
        }));
      });
      if (!active) {
        uPlan();
        return;
      }
      unlisteners.push(uPlan);

      const uAppr = await listen<ToolApprovalRequest>("tool-approval-required", (event) => {
        if (!active) return;
        const req = event.payload;
        setApprovalByBot((prev) => ({ ...prev, [req.conversation_id ?? req.bot_id]: req }));
        setStreamAnnouncement(`Approval required for ${req.tool}.`);
      });
      if (!active) {
        uAppr();
        return;
      }
      unlisteners.push(uAppr);

      const uApprCleared = await listen<ToolApprovalClearedEvent>(
        "tool-approval-cleared",
        (event) => {
          if (!active) return;
          const { conversation_id, request_id } = event.payload;
          setApprovalByBot((prev) => {
            if (prev[conversation_id]?.request_id !== request_id) return prev;
            const next = { ...prev };
            delete next[conversation_id];
            return next;
          });
        },
      );
      if (!active) {
        uApprCleared();
        return;
      }
      unlisteners.push(uApprCleared);

      const u2 = await listen<ChatStreamDoneEvent>("chat-stream-done", (event) => {
        if (!active) return;
        flushPendingDeltas();
        const { conversation_id, stream_id, message, reaction, cancelled, context_budget } = event.payload;
        delete pendingDeltas[conversation_id];
        finishedStreamsRef.current.add(stream_id);
        setStreamingByBot((prev) => {
          if (prev[conversation_id] && prev[conversation_id].streamId !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        setApprovalByBot((prev) => {
          if (prev[conversation_id]?.stream_id !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        setPlanByBot((prev) => {
          if (prev[conversation_id]?.stream_id !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        if (message || reaction) {
          historyEpochByBotRef.current[conversation_id] =
            (historyEpochByBotRef.current[conversation_id] ?? 0) + 1;
          setMessagesByBot((prev) => {
            const history = reaction ? withReaction(prev[conversation_id], ...reaction) : prev[conversation_id];
            return { ...prev, [conversation_id]: message ? appendOnce(history, message) : history };
          });
        }
        const pendingCitation = researchCitationsRef.current.recordDone(
          stream_id,
          message?.id ?? null,
          message?.content ?? "",
          Boolean(cancelled),
        );
        if (pendingCitation) {
          void validateResearchCitations(pendingCitation.content, pendingCitation.sources)
            .then((report) => {
              if (!active) return;
              setCitationValidationByMsgId((prev) => ({
                ...prev,
                [pendingCitation.messageId]: report,
              }));
            })
            .catch(() => {});
        }
        setBudgetByBot((prev) => ({ ...prev, [conversation_id]: context_budget }));
        pulse(conversation_id, event.payload.bot_id, completionMood(event.payload));
        setStreamAnnouncement(cancelled ? "Generation stopped." : "Response complete.");
        if (cancelled) {
          showToast("info", "Generation stopped");
        }
      });
      if (!active) {
        u2();
        return;
      }
      unlisteners.push(u2);

      const u3 = await listen<ChatStreamErrorEvent>("chat-stream-error", (event) => {
        if (!active) return;
        flushPendingDeltas();
        const { conversation_id, stream_id, error, partial_message, context_budget } = event.payload;
        delete pendingDeltas[conversation_id];
        researchCitationsRef.current.recordError(stream_id);
        finishedStreamsRef.current.add(stream_id);
        setStreamingByBot((prev) => {
          if (prev[conversation_id] && prev[conversation_id].streamId !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        setApprovalByBot((prev) => {
          if (prev[conversation_id]?.stream_id !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        setPlanByBot((prev) => {
          if (prev[conversation_id]?.stream_id !== stream_id) return prev;
          const next = { ...prev };
          delete next[conversation_id];
          return next;
        });
        if (partial_message) {
          historyEpochByBotRef.current[conversation_id] =
            (historyEpochByBotRef.current[conversation_id] ?? 0) + 1;
          setMessagesByBot((prev) => ({
            ...prev,
            [conversation_id]: appendOnce(prev[conversation_id], partial_message),
          }));
        }
        if (context_budget) {
          setBudgetByBot((prev) => ({ ...prev, [conversation_id]: context_budget }));
        }
        setStreamAnnouncement("Response failed.");
        const errMsg = formatBackendError(error);
        setStreamErrorByBot((prev) => ({
          ...prev,
          [conversation_id]: {
            message: errMsg,
            lastPrompt: lastPromptByBotRef.current[conversation_id] ?? "",
          },
        }));
      });
      if (!active) {
        u3();
        return;
      }
      unlisteners.push(u3);

      void getExtensionBridgeStatus()
        .then((extStatus) => {
          if (active && extStatus.latest_tab) {
            setSharedBrowserTab(extStatus.latest_tab);
          }
        })
        .catch(() => {});

      const uExt = await listen<SharedBrowserTab>("extension-tab-shared", (event) => {
        if (!active) return;
        const tab = event.payload;
        setSharedBrowserTab(tab);
        let host = "page";
        try {
          host = new URL(tab.url).hostname || "page";
        } catch {
          // keep fallback label
        }
        showToast(
          "info",
          tab.prompt
            ? `Tab from ${host} attached with prompt`
            : `Tab from ${host} attached above composer`,
        );
      });
      if (!active) {
        uExt();
        return;
      }
      unlisteners.push(uExt);

      const uHist = await listen<string>("bot-history-updated", (event) => {
        if (!active) return;
        const updatedBotId = event.payload;
        if (!updatedBotId) return;
        const epoch = historyEpochByBotRef.current[updatedBotId];
        void loadChatHistory(updatedBotId)
          .then((history) => {
            if (!active) return;
            if (epoch === historyEpochByBotRef.current[updatedBotId]) {
              setMessagesByBot((prev) => ({ ...prev, [updatedBotId]: history }));
            }
          })
          .catch(() => {});
      });
      if (!active) {
        uHist();
        return;
      }
      unlisteners.push(uHist);
    }

    void subscribe();
    return () => {
      active = false;
      if (deltaRafId !== null) {
        window.cancelAnimationFrame(deltaRafId);
        deltaRafId = null;
      }
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [pulse, showToast]);

  const openRoom = useCallback(async (room: Room) => {
    const reqId = ++selectReqRef.current;
    try {
      await refreshRoomHistory(room.id);
      if (reqId !== selectReqRef.current) return;
      setActiveRoom(room);
      setSearchQuery("");
    } catch (err) {
      showToast("error", formatBackendError(err));
    } finally {
      if (reqId === selectReqRef.current) setLoading(false);
    }
  }, [refreshRoomHistory, showToast]);

  function requestRoom(room: Room) {
    if (inspectorDirty) setPendingNav({ type: "room", room });
    else void openRoom(room);
  }

  const executeSelectBot = useCallback(
    async (botId: string) => {
      const reqId = ++selectReqRef.current;
      setActiveRoom(null);
      const previousId = selectedBotId;
      setSelectedBotId(botId);
      setRawConfigError(null);

      if (!isTauriRuntime()) return;

      try {
        const details = await getBot(botId);
        if (reqId !== selectReqRef.current) return;
        setActiveBot(details);
        if (details.status.kind === "invalid_config") {
          setInspectorTab("config");
          setInspectorOpen(true);
        }
        await loadBotChatState(botId);
        if (details.config) {
          void refreshProviderHealth(
            details.config.model.provider,
            details.config.model.base_url,
          );
        }
      } catch (err) {
        if (reqId === selectReqRef.current) {
          setSelectedBotId(previousId);
          showToast("error", formatBackendError(err));
        }
      }
    },
    [loadBotChatState, refreshProviderHealth, selectedBotId, showToast],
  );

  const handleRequestSelectBot = useCallback(
    (botId: string) => {
      if (!activeRoom && botId === selectedBotId && botId === activeBot?.id) {
        ++selectReqRef.current;
        setLoading(false);
        return;
      }
      if (inspectorDirty) {
        setPendingNav({ type: "select", botId });
        return;
      }
      void executeSelectBot(botId);
    },
    [activeRoom, activeBot?.id, selectedBotId, inspectorDirty, executeSelectBot],
  );

  function reviewBot(botId: string) {
    setReviewRequest({ botId });
    handleRequestSelectBot(botId);
  }

  function openInboxItem(botId: string, destination: "review" | "chat" | "routines" | "memory") {
    const room = rooms.find((r) => "room:" + r.id === botId);
    if (room) {
      setReviewRequest({ botId });
      requestRoom(room);
    } else if (destination === "routines") {
      setReviewRequest({ botId, routines: true });
      setInspectorOpen(true);
      handleRequestSelectBot(botId);
    } else if (destination === "memory") {
      setInspectorTab("memory");
      setInspectorOpen(true);
      window.localStorage.setItem("wiskbot-inspector", "open");
      handleRequestSelectBot(botId);
    } else reviewBot(botId);
  }

  const reviewPending = useEffectEvent((pending: QueuedApproval[]) => {
    const botId = Object.keys(approvalByBot)[0] ?? pending[0]?.bot_id;
    if (botId) openInboxItem(botId, "review");
    else showToast("info", "No pending approvals.");
  });

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const stop = listen("review-approvals", async () => {
      setSettingsOpen(false);
      setPaletteOpen(false);
      const pending = await refreshDaemonState();
      if (pending) reviewPending(pending);
    });
    return () => { void stop.then((unlisten) => unlisten()); };
  }, [refreshDaemonState]);

  const handleRequestRefresh = useCallback(() => {
    if (inspectorDirty) {
      setPendingNav({ type: "refresh" });
      return;
    }
    void refreshWorkspace(selectedBotId);
  }, [inspectorDirty, refreshWorkspace, selectedBotId]);

  const confirmDiscardAndProceed = useCallback(() => {
    const action = pendingNav;
    setPendingNav(null);
    setInspectorDirty(false);
    if (!action) return;
    if (action.type === "room") {
      void openRoom(action.room);
    } else if (action.type === "select") {
      void executeSelectBot(action.botId);
    } else {
      void refreshWorkspace(selectedBotId);
    }
  }, [pendingNav, openRoom, executeSelectBot, refreshWorkspace, selectedBotId]);

  const handleCreateBot = useCallback(
    async (request: CreateBotRequest) => {
      if (!isTauriRuntime()) {
        setModalError("Creating local bot folders requires the Tauri desktop app.");
        return;
      }

      setBusy(true);
      setModalError(null);
      try {
        const created = await createBot(request);
        setModalOpen(false);
        setInspectorTab("details");
        setActiveRoom(null);
        await refreshWorkspace(created.id);
        showToast("success", `Created ${created.config?.name || created.id}`);
      } catch (err) {
        setModalError(formatBackendError(err));
      } finally {
        setBusy(false);
      }
    },
    [refreshWorkspace, showToast],
  );

  const handleSyncRemoteDaemon = useCallback(
    async (botId?: string | null, silent = false): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setDaemonSyncing(true);
      try {
        const report = await syncRemoteDaemon(botId ?? null);
        const conn = await getDaemonConnection();
        setDaemonConnection(conn);
        if (report.pulled_bots.length > 0 || report.messages_merged > 0) {
          const list = await listBots();
          setBots(list);
          const current = selectedBotIdRef.current;
          if (current && report.pulled_bots.includes(current)) {
            await loadBotChatState(current);
            if (!dirtyRef.current) {
              const fresh = await getBot(current);
              if (selectedBotIdRef.current === current && !dirtyRef.current) {
                setActiveBot(fresh);
                setConfigSyncVersion((v) => v + 1);
                setMemorySyncVersion((v) => v + 1);
              }
            }
          }
        }
        await refreshDaemonState();
        setSyncConflicts(report.conflicts);
        if (report.conflicts.length > 0) {
          showToast(
            "warning",
            `${report.conflicts.length} sync conflict(s) (${report.conflicts.map((c) => `${c.bot_id}/${c.file}`).join(", ")})`,
            { label: "Resolve", onClick: () => openSettings("daemon") },
          );
        } else if (!silent) {
          const summary =
            report.pushed_bots.length === 0 &&
            report.pulled_bots.length === 0 &&
            report.messages_merged === 0
              ? "Already up to date"
              : `Synced (${report.pushed_bots.length} pushed, ${report.pulled_bots.length} pulled)`;
          showToast("success", summary);
        }
        return true;
      } catch (err) {
        if (!silent) showToast("error", formatBackendError(err));
        return false;
      } finally {
        setDaemonSyncing(false);
      }
    },
    [loadBotChatState, refreshDaemonState, showToast],
  );

  const handleSaveConfig = useCallback(
    async (botId: string, update: UpdateBotConfigRequest): Promise<boolean> => {
      setBusy(true);
      setRawConfigError(null);
      try {
        const updated = await updateBotConfig(botId, update);
        setActiveBot(updated);
        setConfigSyncVersion((v) => v + 1);
        const [botList, budget] = await Promise.all([listBots(), getContextBudget(botId)]);
        setBots(botList);
        setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
        if (updated.config) {
          void refreshProviderHealth(
            updated.config.model.provider,
            updated.config.model.base_url,
          );
        }
        void refreshDaemonState();
        if (
          daemonConnection?.mode === "remote" &&
          updated.config?.execution_target === "remote"
        ) {
          void handleSyncRemoteDaemon(botId, true);
        }
        showToast("success", "Bot settings saved");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [daemonConnection?.mode, handleSyncRemoteDaemon, refreshDaemonState, refreshProviderHealth, showToast],
  );

  const handleSaveRawConfig = useCallback(
    async (botId: string, rawJson: string): Promise<boolean> => {
      setBusy(true);
      setRawConfigError(null);
      try {
        const updated = await saveRawConfig(botId, rawJson);
        setActiveBot(updated);
        setConfigSyncVersion((v) => v + 1);
        const [botList, budget] = await Promise.all([listBots(), getContextBudget(botId)]);
        setBots(botList);
        setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
        if (updated.config) {
          void refreshProviderHealth(
            updated.config.model.provider,
            updated.config.model.base_url,
          );
        }
        void refreshDaemonState();
        if (daemonConnection?.mode === "remote" && updated.config?.execution_target === "remote") {
          void handleSyncRemoteDaemon(botId, true);
        }
        showToast("success", "Config validated and saved");
        return true;
      } catch (err) {
        const msg = formatBackendError(err);
        setRawConfigError(msg);
        showToast("error", msg);
        return false;
      } finally {
        setBusy(false);
      }
    },
    [daemonConnection?.mode, handleSyncRemoteDaemon, refreshDaemonState, refreshProviderHealth, showToast],
  );

  const handleSaveSkill = useCallback(
    async (botId: string, content: string): Promise<boolean> => {
      setBusy(true);
      try {
        const updated = await saveSkill(botId, content);
        if (selectedBotIdRef.current === botId) setActiveBot(updated);
        const budget = await getContextBudget(botId);
        setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
        if (
          daemonConnection?.mode === "remote" &&
          updated.config?.execution_target === "remote"
        ) {
          void handleSyncRemoteDaemon(botId, true);
        }
        showToast("success", "Instructions saved");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [daemonConnection?.mode, handleSyncRemoteDaemon, showToast],
  );

  const handleSaveMemory = useCallback(
    async (botId: string, content: string): Promise<boolean> => {
      setBusy(true);
      try {
        const updated = await saveMemory(botId, content);
        if (selectedBotIdRef.current === botId) setActiveBot(updated);
        const budget = await getContextBudget(botId);
        setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
        if (
          daemonConnection?.mode === "remote" &&
          updated.config?.execution_target === "remote"
        ) {
          void handleSyncRemoteDaemon(botId, true);
        }
        showToast("success", "Memory saved");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [daemonConnection?.mode, handleSyncRemoteDaemon, showToast],
  );

  const handleDeleteBot = useCallback(
    async (botId: string) => {
      setBusy(true);
      try {
        await deleteBot(botId);
        setInspectorDirty(false);
        historyEpochByBotRef.current[botId] =
          (historyEpochByBotRef.current[botId] ?? 0) + 1;
        setMessagesByBot((prev) => {
          const next = { ...prev };
          delete next[botId];
          return next;
        });
        setStreamingByBot((prev) => {
          const next = { ...prev };
          delete next[botId];
          return next;
        });
        setApprovalByBot((prev) => {
          const next = { ...prev };
          delete next[botId];
          return next;
        });
        setBudgetByBot((prev) => {
          const next = { ...prev };
          delete next[botId];
          return next;
        });
        await refreshWorkspace(null);
        void refreshDaemonState();
        setInspectorTab("details");
        showToast("success", "Bot deleted");
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setBusy(false);
      }
    },
    [refreshDaemonState, refreshWorkspace, showToast],
  );

  const handleReaction = useCallback(async (id: string, emoji: Reaction | null, author?: string) => {
    try {
      await setMessageReaction(thread, id, emoji);
      pulse(thread, author ?? thread, emoji ? reactionMood(emoji) : "idle");
      historyEpochByBotRef.current[thread] = (historyEpochByBotRef.current[thread] ?? 0) + 1;
      setMessagesByBot(prev => ({ ...prev, [thread]: withReaction(prev[thread], id, emoji) }));
    } catch (err) {
      showToast("error", formatBackendError(err));
    }
  }, [thread, showToast, pulse]);

  const handleSendMessage = useCallback(
    async (content: string, handoffFrom?: string): Promise<boolean> => {
      if (!thread || !isTauriRuntime()) return false;
      const address = activeRoom ? roomAddress(content, members) : null;
      const last = messagesByBot[thread]?.at(-1)?.room_bot_id;
      const recipient = activeRoom
        ? address?.bot ?? (content.startsWith("@") ? undefined : members.find((m) => m.id === last) ?? members[0])
        : activeBot;
      const task = address?.task ?? content;
      if (!recipient || !task.trim()) {
        showToast("warning", "Choose a room member and add a message after the @mention.");
        return false;
      }
      const attachedTab = sharedBrowserTabRef.current;
      const outboundTask = attachedTab
        ? [
            "[UNTRUSTED WEB PAGE CONTEXT — user-shared from browser extension]",
            `URL: ${attachedTab.url}`,
            attachedTab.title ? `Title: ${attachedTab.title}` : null,
            attachedTab.selection ? `Selection:\n${attachedTab.selection}` : null,
            attachedTab.text ? `Visible text:\n${attachedTab.text}` : null,
            "[/UNTRUSTED WEB PAGE CONTEXT]",
            task,
          ]
            .filter((part): part is string => Boolean(part))
            .join("\n\n")
        : task;
      pulse(thread, recipient.id, "idle");
      lastPromptByBotRef.current[thread] = content;
      setStreamErrorByBot((prev) => {
        if (!prev[thread]) return prev;
        const next = { ...prev };
        delete next[thread];
        return next;
      });
      try {
        const ack = await sendChatMessage(recipient.id, outboundTask, activeRoom?.id, handoffFrom);
        if (attachedTab) {
          setSharedBrowserTab(null);
          sharedBrowserTabRef.current = null;
          void clearSharedBrowserTab().catch(() => {});
        }
        // A fast local reply can finish before the IPC acknowledgement. In that
        // case use the persisted order, so a handoff points at the latest reply.
        if (finishedStreamsRef.current.has(ack.stream_id)) {
          const epoch = historyEpochByBotRef.current[thread];
          try {
            const history = activeRoom ? await loadRoomHistory(activeRoom.id) : await loadChatHistory(recipient.id);
            if (epoch === historyEpochByBotRef.current[thread]) {
              setMessagesByBot((prev) => ({ ...prev, [thread]: history }));
            }
          } catch (err) {
            showToast("error", formatBackendError(err));
          }
          return true;
        }
        historyEpochByBotRef.current[thread] =
          (historyEpochByBotRef.current[thread] ?? 0) + 1;
        setMessagesByBot((prev) => ({
          ...prev,
          [thread]: appendOnce(prev[thread], ack.user_message),
        }));
        setBudgetByBot((prev) => ({ ...prev, [thread]: ack.context_budget }));
        setStreamAnnouncement("Generating response.");

        // Guard against the event-before-ACK race: never initialize a buffer for an already-finished
        // stream, and never overwrite chunks that arrived before `ack` resolved.
        if (!finishedStreamsRef.current.has(ack.stream_id)) {
          setStreamingByBot((prev) => {
            const existing = prev[thread];
            if (existing && existing.streamId === ack.stream_id) {
              return prev;
            }
            return {
              ...prev,
              [thread]: { streamId: ack.stream_id, text: "", reasoning: "", tools: [] },
            };
          });
        }
        return true;
      } catch (err) {
        const errMsg = formatBackendError(err);
        if (activeRoom) {
          showToast("error", errMsg);
          return false;
        }
        setStreamErrorByBot((prev) => ({
          ...prev,
          [thread]: { message: errMsg, lastPrompt: content },
        }));
        return false;
      }
    },
    [activeBot, activeRoom, thread, members, messagesByBot, showToast, pulse],
  );

  const handleStopGeneration = useCallback(async () => {
    if (!thread || !isTauriRuntime()) return;
    try {
      const stopped = await stopGeneration(thread);
      if (!stopped) {
        setStreamingByBot((prev) => {
          const next = { ...prev };
          delete next[thread];
          return next;
        });
        setApprovalByBot((prev) => {
          const next = { ...prev };
          delete next[thread];
          return next;
        });
      }
    } catch (err) {
      showToast("error", formatBackendError(err));
    }
  }, [thread, showToast]);

  const handleClearHistory = useCallback(async () => {
    if (!activeBot || !isTauriRuntime()) return;
    const botId = activeBot.id;
    try {
      await clearChatHistory(botId);
      historyEpochByBotRef.current[botId] =
        (historyEpochByBotRef.current[botId] ?? 0) + 1;
      setStreamingByBot((prev) => {
        const next = { ...prev };
        delete next[botId];
        return next;
      });
      setApprovalByBot((prev) => {
        const next = { ...prev };
        delete next[botId];
        return next;
      });
      setMessagesByBot((prev) => ({ ...prev, [botId]: [] }));
      const budget = await getContextBudget(botId);
      setBudgetByBot((prev) => ({ ...prev, [botId]: budget }));
      showToast("success", "Cleared chat history");
    } catch (err) {
      showToast("error", formatBackendError(err));
    }
  }, [activeBot, showToast]);

  const handleSaveWorkspaceDefault = useCallback(
    async (next: WorkspaceDefaultModel | null): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setBusy(true);
      try {
        const saved = await setWorkspaceDefaultModel(next);
        setWorkspaceDefaultModelState(saved);
        if (saved) {
          void refreshProviderHealth(saved.provider, saved.base_url ?? null);
          showToast("success", `Workspace default set to ${saved.provider} · ${saved.model_id}`);
        } else {
          showToast("info", "Workspace cloud default cleared");
        }
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshProviderHealth, showToast],
  );

  const handleUseWorkspaceDefault = useCallback(
    async (reasoningEffort?: ReasoningEffort) => {
      if (!activeBot?.config || !isTauriRuntime()) return;
      const cfg = activeBot.config;
      await handleSaveConfig(activeBot.id, {
        name: cfg.name,
        avatar_id: cfg.avatar_id,
        description: cfg.description,
        role: cfg.role,
        execution_target: cfg.execution_target,
        model: {
          ...cfg.model,
          inherit_workspace_default: true,
          provider: "",
          model_id: "",
          base_url: null,
          reasoning_effort: reasoningEffort ?? cfg.model.reasoning_effort ?? "low",
        },
        permissions: cfg.permissions,
        schedule: cfg.schedule,
      });
    },
    [activeBot, handleSaveConfig],
  );

  const handleSwitchModel = useCallback(
    async (provider: string, modelId: string, reasoningEffort?: ReasoningEffort) => {
      if (!activeBot?.config || !isTauriRuntime()) return;
      const cfg = activeBot.config;
      const switchingProvider = provider !== cfg.model.provider;
      const nextBaseUrl = switchingProvider ? null : cfg.model.base_url;

      await handleSaveConfig(activeBot.id, {
        name: cfg.name,
        avatar_id: cfg.avatar_id,
        description: cfg.description,
        role: cfg.role,
        execution_target: cfg.execution_target,
        model: {
          ...cfg.model,
          inherit_workspace_default: false,
          provider,
          model_id: modelId,
          base_url: nextBaseUrl,
          reasoning_effort: reasoningEffort ?? cfg.model.reasoning_effort ?? "low",
        },
        permissions: cfg.permissions,
        schedule: cfg.schedule,
      });
    },
    [activeBot, handleSaveConfig],
  );

  const handleSaveProvider = useCallback(
    async (
      provider: string,
      baseUrl: string | null,
      apiKey: string | null,
    ): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setBusy(true);
      try {
        const updated = await saveProviderSettings(provider, baseUrl, apiKey);
        setProviderSettings((prev) =>
          prev.map((item) => (item.provider === provider ? updated : item)),
        );
        await refreshProviderHealth(provider, updated.base_url);
        showToast("success", `Updated ${provider} settings`);
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshProviderHealth, showToast],
  );

  const handleDeleteProviderKey = useCallback(
    async (provider: string): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setBusy(true);
      try {
        const updated = await deleteProviderApiKey(provider);
        setProviderSettings((prev) =>
          prev.map((item) => (item.provider === provider ? updated : item)),
        );
        await refreshProviderHealth(provider, updated.base_url);
        showToast("success", `Removed ${provider} key`);
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshProviderHealth, showToast],
  );

  const handleUpsertCustomProvider = useCallback(
    async (
      request: UpsertCustomProviderRequest,
      apiKey: string | null,
    ): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setBusy(true);
      try {
        const saved = await upsertCustomProvider(request, apiKey);
        setProviderSettings((prev) => {
          const exists = prev.some((item) => item.provider === saved.provider);
          return exists
            ? prev.map((item) => (item.provider === saved.provider ? saved : item))
            : [...prev, saved];
        });
        await refreshProviderHealth(saved.provider, saved.base_url);
        showToast("success", `Saved ${saved.name}`);
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [refreshProviderHealth, showToast],
  );

  const handleDeleteCustomProvider = useCallback(
    async (provider: string): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setBusy(true);
      try {
        await deleteCustomProvider(provider);
        setProviderSettings((prev) => prev.filter((item) => item.provider !== provider));
        setHealthByProvider((prev) => {
          if (!(provider in prev)) return prev;
          const next = { ...prev };
          delete next[provider];
          return next;
        });
        showToast("success", "Removed custom provider");
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [showToast],
  );

  const handleResolveApproval = useCallback(
    async (requestId: string, botId: string, decision: ApprovalDecision) => {
      if (!isTauriRuntime()) return;
      setSubmittingApprovalId(requestId);
      try {
        const resolved = await resolveToolApproval(requestId, botId, decision);
        if (!resolved) {
          setApprovalByBot((prev) => {
            const key = Object.keys(prev).find((key) => prev[key].request_id === requestId);
            if (!key) return prev;
            const next = { ...prev };
            delete next[key];
            return next;
          });
          showToast("warning", "Approval expired or was already cancelled");
        }
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setSubmittingApprovalId(null);
      }
    },
    [showToast],
  );
  const handleSaveDaemonConnection = useCallback(
    async (params: {
      mode: DaemonConnectionMode;
      remoteUrl: string | null;
      remoteToken: string | null;
      clearRemoteToken?: boolean;
    }): Promise<boolean> => {
      if (!isTauriRuntime()) return false;
      setDaemonBusy(true);
      try {
        const next = await saveDaemonConnection(params);
        setDaemonConnection(next);
        await refreshDaemonState();
        showToast(
          "success",
          next.mode === "remote"
            ? "Connected to remote daemon host"
            : "Switched to local daemon on this PC",
        );
        if (next.mode === "remote" && next.has_remote_token && next.remote_url) {
          void handleSyncRemoteDaemon(null, true);
        }
        return true;
      } catch (err) {
        showToast("error", formatBackendError(err));
        return false;
      } finally {
        setDaemonBusy(false);
      }
    },
    [handleSyncRemoteDaemon, refreshDaemonState, showToast],
  );

  const handleResolveSyncConflict = useCallback(
    async (botId: string, file: string, resolution: SyncConflictResolution) => {
      if (!isTauriRuntime()) return;
      const key = `${botId}:${file}`;
      setResolvingConflictKey(key);
      try {
        const res = await resolveSyncConflict(botId, file, resolution);
        setSyncConflicts((prev) =>
          prev.filter((c) => !(c.bot_id === botId && c.file === file)),
        );
        if (resolution === "remote") {
          const list = await listBots();
          setBots(list);
          if (selectedBotIdRef.current === botId && !dirtyRef.current) {
            const fresh = await getBot(botId);
            if (selectedBotIdRef.current === botId && !dirtyRef.current) {
              setActiveBot(fresh);
              setConfigSyncVersion((v) => v + 1);
              setMemorySyncVersion((v) => v + 1);
            }
          }
        }
        await refreshDaemonState();
        showToast("success", res.message || `Resolved ${botId}/${file} (${resolution})`);
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setResolvingConflictKey((curr) => (curr === key ? null : curr));
      }
    },
    [refreshDaemonState, showToast],
  );

  const handleUpdateRoom = useCallback(
    async (roomId: string, name: string, nextMembers: string[]): Promise<string | null> => {
      if (!isTauriRuntime()) return "Desktop runtime required.";
      try {
        const updated = await updateRoom(roomId, name, nextMembers);
        setRooms((prev) => prev.map((r) => (r.id === updated.id ? updated : r)));
        setActiveRoom((prev) => (prev?.id === updated.id ? updated : prev));
        showToast("success", `Updated room "${updated.name}"`);
        return null;
      } catch (err) {
        const msg = formatBackendError(err);
        showToast("error", msg);
        return msg;
      }
    },
    [showToast],
  );

  const handleDeleteRoom = useCallback(
    async (roomId: string): Promise<string | null> => {
      if (!isTauriRuntime()) return "Desktop runtime required.";
      try {
        await deleteRoom(roomId);
        const key = "room:" + roomId;
        setRooms((prev) => prev.filter((r) => r.id !== roomId));
        setActiveRoom((prev) => (prev?.id === roomId ? null : prev));
        setMessagesByBot((prev) => {
          if (!(key in prev)) return prev;
          const next = { ...prev };
          delete next[key];
          return next;
        });
        showToast("success", "Room deleted");
        return null;
      } catch (err) {
        const msg = formatBackendError(err);
        showToast("error", msg);
        return msg;
      }
    },
    [showToast],
  );

  const handleTestDaemonConnection = useCallback(
    async (
      remoteUrl: string,
      remoteToken: string | null,
    ): Promise<DaemonHealthResponse> => {
      return testDaemonConnection(remoteUrl, remoteToken);
    },
    [],
  );

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void (async () => {
      try {
        const conn = await getDaemonConnection();
        setDaemonConnection(conn);
        if (conn.mode === "remote" && conn.has_remote_token && conn.remote_url) {
          void handleSyncRemoteDaemon(null, true);
        }
      } catch {
        // Ignore initial preview/read errors.
      }
    })();
    // Only run once on mount to auto-sync remote daemon state when opening Desktop.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleToggleDaemon = useCallback(async () => {
    if (!isTauriRuntime()) {
      showToast("warning", "Open the desktop app to start the daemon");
      return;
    }
    if (daemonConnection?.mode === "remote") {
      openSettings("daemon");
      return;
    }
    setDaemonBusy(true);
    // Invalidate any in-flight 10s poll so it cannot overwrite the transition result.
    daemonPollSeqRef.current += 1;
    try {
      if (daemonStatus?.online) {
        const next = await stopDaemon();
        setDaemonStatus(next);
        if (next.online) {
          showToast("warning", "External daemon is still running");
        } else {
          showToast("info", "Daemon stopped");
        }
      } else {
        const next = await startDaemon();
        setDaemonStatus(next);
        showToast("success", `Daemon running on port ${next.port}`);
      }
      await refreshDaemonState();
    } catch (err) {
      showToast("error", formatBackendError(err));
    } finally {
      setDaemonBusy(false);
    }
  }, [daemonConnection?.mode, daemonStatus?.online, refreshDaemonState, showToast]);

  const handleTriggerRoutine = useCallback(
    async (botId: string, routineId: string) => {
      if (!isTauriRuntime()) return;
      const key = `${botId}:${routineId}`;
      setRunningRoutines((prev) => ({ ...prev, [key]: true }));
      try {
        const result = await triggerBotRoutine(botId, routineId);
        await Promise.all([loadBotChatState(botId), refreshDaemonState()]);
        if (result.queued_approvals.length > 0 || result.status === "awaiting_approval") {
          showToast(
            "warning",
            `Routine paused — ${result.queued_approvals.length} action(s) need approval`,
          );
        } else {
          if (result.status === "completed") showToast("success", "Routine finished");
          else showToast("error", "Routine stopped. Check its status in Routines.");
        }
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setRunningRoutines((prev) => {
          const next = { ...prev };
          delete next[key];
          return next;
        });
      }
    },
    [loadBotChatState, refreshDaemonState, showToast],
  );

  const handleResolveQueuedApproval = useCallback(
    async (requestId: string, botId: string, decision: ApprovalDecision) => {
      if (!isTauriRuntime()) return;
      setResolvingQueuedIds((prev) => ({ ...prev, [requestId]: true }));
      daemonPollSeqRef.current += 1;
      try {
        const res = await resolveQueuedApproval(requestId, botId, decision);
        if (daemonConnection?.mode === "remote") {
          await handleSyncRemoteDaemon(botId, true);
        }
        await Promise.all([loadBotChatState(botId), refreshDaemonState()]);
        if (selectedBotIdRef.current === botId) {
          const fresh = await getBot(botId);
          // Re-check after await so switching bots mid-request never overwrites activeBot.
          if (selectedBotIdRef.current === botId && !dirtyRef.current) {
            setActiveBot(fresh);
            setMemorySyncVersion((v) => v + 1);
          }
        }
        if (decision === "deny") {
          showToast("info", `Denied queued ${res.approval.tool}`);
        } else if (res.executed) {
          showToast("success", `Ran queued ${res.approval.tool}`);
        } else {
          showToast("error", res.output || `Queued ${res.approval.tool} failed`);
        }
      } catch (err) {
        showToast("error", formatBackendError(err));
      } finally {
        setResolvingQueuedIds((prev) => {
          const next = { ...prev };
          delete next[requestId];
          return next;
        });
      }
    },
    [daemonConnection?.mode, handleSyncRemoteDaemon, loadBotChatState, refreshDaemonState, showToast],
  );

  const handleChangeChatDensity = useCallback((density: ChatDensity) => {
    setChatDensity(density);
    window.localStorage.setItem("wiskbot-density", density);
  }, []);

  const handleChangeBubbleAccent = useCallback((mode: BubbleAccentMode) => {
    setBubbleAccent(mode);
    window.localStorage.setItem("wiskbot-bubble-accent", mode);
  }, []);

  const handleChangeSendKeyMode = useCallback((mode: SendKeyMode) => {
    setSendKeyMode(mode);
    window.localStorage.setItem("wiskbot-send-key", mode);
  }, []);

  const handleToggleInspector = useCallback(() => {
    setInspectorOpen((prev) => {
      const next = !prev;
      window.localStorage.setItem("wiskbot-inspector", next ? "open" : "closed");
      return next;
    });
  }, []);

  const handleDismissStreamError = useCallback((botId: string) => {
    setStreamErrorByBot((prev) => {
      if (!prev[botId]) return prev;
      const next = { ...prev };
      delete next[botId];
      return next;
    });
  }, []);

  const openSettings = useCallback((section: SettingsSection = "general") => {
    setSettingsSection(section);
    setSettingsOpen(true);
  }, []);

  const anyModalOpen =
    creatingRoom ||
    modalOpen ||
    settingsOpen ||
    paletteOpen ||
    pendingNav !== null ||
    onboardingOpen ||
    openWorkflow !== null;
  useEffect(() => {
    if (anyModalOpen) return;
    function onKeyDown(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        openSettings("general");
      } else if ((e.ctrlKey || e.metaKey) && e.key === "\\") {
        e.preventDefault();
        handleToggleInspector();
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        setModalError(null);
        setModalOpen(true);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen(true);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f" && searchInputRef.current) {
        e.preventDefault();
        searchInputRef.current.focus();
        searchInputRef.current.select();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [anyModalOpen, openSettings, handleToggleInspector]);

  // Keep open tab list synced with selected bot & surviving workspace bots.
  useEffect(() => {
    setOpenTabIds((prev) => {
      const validIds = new Set(bots.map((b) => b.id));
      const next = prev.filter((id) => validIds.has(id));
      if (selectedBotId && validIds.has(selectedBotId) && !next.includes(selectedBotId)) {
        next.push(selectedBotId);
      }
      if (next.length === 0 && bots.length > 0) {
        next.push(bots[0].id);
      }
      return next;
    });
  }, [bots, selectedBotId]);

  const handleCloseTab = useCallback(
    (botId: string) => {
      setOpenTabIds((prev) => {
        if (prev.length <= 1) return prev;
        const idx = prev.indexOf(botId);
        const next = prev.filter((id) => id !== botId);
        if (botId === selectedBotId && next.length > 0) {
          const fallback = next[Math.min(idx, next.length - 1)];
          handleRequestSelectBot(fallback);
        }
        return next;
      });
    },
    [handleRequestSelectBot, selectedBotId],
  );

  const openTabs = openTabIds
    .map((id) => bots.find((b) => b.id === id))
    .filter((b): b is BotSummary => Boolean(b));

  const activeMessages = messagesByBot[thread] ?? [];
  const activeStream = streamingByBot[thread] ?? null;
  const activeStreamingText = activeStream ? activeStream.text : null;
  const activeStreamingReasoning = activeStream ? activeStream.reasoning : "";
  const activeStreamingTools = activeStream ? activeStream.tools : [];
  const activeStreamingTool = activeStream?.activeTool ?? null;
  const rawActivePlan = planByBot[thread] ?? null;
  const activePlan =
    rawActivePlan && activeStream && rawActivePlan.stream_id === activeStream.streamId
      ? rawActivePlan
      : null;
  const rawPendingApproval = approvalByBot[thread] ?? null;
  const activePendingApproval =
    rawPendingApproval && activeStream && rawPendingApproval.stream_id === activeStream.streamId
      ? rawPendingApproval
      : null;
  const activeQueuedApprovals = activeRoom
    ? queuedApprovals.filter((q) => q.room_id === activeRoom.id)
    : activeBot
      ? queuedApprovals.filter((q) => q.bot_id === activeBot.id && !q.room_id)
      : [];
  const activeBudget = budgetByBot[thread] ?? null;
  useEffect(() => {
    if (!isTauriRuntime() || !activeBot?.config) {
      setActiveBotRouting(null);
      return;
    }
    let cancelled = false;
    void resolveBotRouting({
      botId: activeBot.id,
      daemonOnline: daemonStatus?.online ?? false,
      daemonDefaultModel: daemonStatus?.default_model ?? null,
      daemonDefaultRoute: daemonStatus?.default_route ?? null,
    })
      .then((res) => {
        if (!cancelled) setActiveBotRouting(res);
      })
      .catch(() => {
        if (!cancelled) setActiveBotRouting(null);
      });
    return () => {
      cancelled = true;
    };
  }, [
    activeBot?.id,
    activeBot?.config,
    workspaceDefaultModel,
    providerSettings,
    daemonStatus?.online,
    daemonStatus?.default_model,
    daemonStatus?.default_route,
  ]);

  const activeInteractiveRoute = activeBotRouting?.interactive.route ?? null;
  const activeProviderName = activeInteractiveRoute?.provider ?? "";
  const activeProviderHealth = activeProviderName ? healthByProvider[activeProviderName] ?? null : null;
  const activeCheckingHealth = Boolean(activeProviderName && checkingHealthByProvider[activeProviderName]);
  const streamingBotIds = Object.keys(streamingByBot);
  const pendingApprovalBotIds = Array.from(
    new Set([
      ...Object.keys(approvalByBot),
      ...queuedApprovals.map((q) => q.bot_id),
    ]),
  );
  const moodFor: MoodFor = (key, botId = key) => {
    const liveMood = pendingApprovalBotIds.includes(key) ? "approval"
      : streamingByBot[key] ? "thinking"
      : streamErrorByBot[key] ? "error" : null;
    if (liveMood) {
      const recipient = approvalByBot[key]?.bot_id ?? messagesByBot[key]?.at(-1)?.room_bot_id ?? key;
      return botId === recipient ? liveMood : "idle";
    }
    const pulse = pulses[key];
    return pulse?.botId === botId ? pulse.mood : "idle";
  };
  const lastPreviewByBot: Record<string, string | undefined> = {};
  for (const [botId, msgs] of Object.entries(messagesByBot)) {
    const last = msgs[msgs.length - 1];
    if (last?.content) {
      lastPreviewByBot[botId] = last.content.replace(/\s+/g, " ").trim().slice(0, 72);
    }
  }
  const activeStreamError = streamErrorByBot[thread] ?? null;

  const workspaceShellClass = [
    "workspace-shell",
    !sidebarOpen ? "workspace-shell--sidebar-closed" : "",
    !inspectorOpen || activeRoom ? "workspace-shell--inspector-closed" : "",
  ]
    .filter(Boolean)
    .join(" ");

  const handleSaveOnboardingProgress = useCallback(async (next: OnboardingState) => {
    setOnboardingState(next);
    if (!isTauriRuntime()) return;
    try {
      const saved = await saveOnboardingState(next);
      setOnboardingState(saved);
    } catch (err) {
      showToast("error", formatBackendError(err));
    }
  }, [showToast]);

  const handleSkipOnboarding = useCallback(
    async (lastStep: OnboardingStep) => {
      setOnboardingOpen(false);
      const next: OnboardingState = {
        version: 1,
        completed: onboardingState?.completed ?? false,
        skipped: true,
        last_step: lastStep,
        selected_goal: onboardingState?.selected_goal ?? null,
        completed_at: onboardingState?.completed_at ?? null,
        migrated_existing_user: onboardingState?.migrated_existing_user ?? false,
      };
      await handleSaveOnboardingProgress(next);
    },
    [onboardingState, handleSaveOnboardingProgress],
  );

  const handleCompleteOnboarding = useCallback(
    async (
      goal: OnboardingGoal,
      selectedModel: SelectedOnboardingModel | null,
    ): Promise<boolean> => {
      const healthyBots = bots.filter((b) => b.status.kind === "ok");
      const preferredId =
        goal === "research"
          ? "research"
          : goal === "coding"
            ? "code"
            : "wisk";
      const targetBot =
        healthyBots.find((b) => b.id === preferredId) ?? healthyBots[0] ?? null;

      const next: OnboardingState = {
        version: 1,
        completed: true,
        skipped: false,
        last_step: "goal",
        selected_goal: goal,
        completed_at: new Date().toISOString(),
        migrated_existing_user: false,
      };

      const result = isTauriRuntime()
        ? await completeOnboardingFlow({
            selectedModel,
            targetBotId: targetBot?.id ?? null,
            verifyCloudModelBeforeSave: async (provider, modelId) => {
              const probe = await verifyCloudModel(provider, [modelId], null);
              if (probe.verified && probe.verified_model === modelId) {
                return { ok: true };
              }
              return {
                ok: false,
                error: probe.recovery_hint
                  ? `${probe.status_message} ${probe.recovery_hint}`
                  : probe.status_message,
              };
            },
            saveWorkspaceDefault: async (provider, modelId) => {
              const saved = await setWorkspaceDefaultModel({
                provider,
                model_id: modelId,
              });
              setWorkspaceDefaultModelState(saved);
            },
            saveBotLocalOverride: async (botId, provider, modelId) => {
              const details = await getBot(botId);
              if (!details.config) {
                throw new Error(
                  "Repair config.json before applying a local model to this bot.",
                );
              }
              await updateBotConfig(botId, {
                name: details.config.name,
                avatar_id: details.config.avatar_id,
                description: details.config.description,
                role: details.config.role,
                execution_target: details.config.execution_target,
                model: {
                  ...details.config.model,
                  inherit_workspace_default: false,
                  provider,
                  model_id: modelId,
                },
                permissions: details.config.permissions,
                schedule: details.config.schedule,
              });
            },
            refreshWorkspace: async (id) => {
              await refreshWorkspace(id);
            },
            refreshProviderHealth: (provider) => {
              void refreshProviderHealth(provider, null);
            },
            persistCompleted: async () => {
              await handleSaveOnboardingProgress(next);
            },
            formatError: formatBackendError,
          })
        : { ok: true as const };

      if (!result.ok) {
        const message = result.error || "Could not finish setup. Please try again.";
        showToast("error", message);
        throw new Error(message);
      }

      setOnboardingOpen(false);
      if (targetBot) {
        handleRequestSelectBot(targetBot.id);
      }

      if (goal === "research" || goal === "organize" || goal === "inbox") {
        setOpenWorkflow(goal);
      } else if (goal === "briefing") {
        setSidebarOpen(true);
      }
      return true;
    },
    [
      bots,
      handleSaveOnboardingProgress,
      handleRequestSelectBot,
      refreshProviderHealth,
      refreshWorkspace,
      showToast,
    ],
  );

  const runCitationValidation = useCallback((job: PendingCitationValidation) => {
    void validateResearchCitations(job.content, job.sources)
      .then((report) => {
        setCitationValidationByMsgId((prev) => ({
          ...prev,
          [job.messageId]: report,
        }));
      })
      .catch(() => {});
  }, []);

  const handleStartWorkflowPrompt = useCallback(
    async (
      botId: string,
      prompt: string,
      researchSources?: CollectedCitationSource[],
    ) => {
      if (!isTauriRuntime()) return;
      try {
        const ack = await sendChatMessage(botId, prompt);
        if (researchSources && researchSources.length > 0) {
          const pendingCitation = researchCitationsRef.current.registerSources(
            ack.stream_id,
            researchSources,
          );
          if (pendingCitation) {
            runCitationValidation(pendingCitation);
          }
        }
        setMessagesByBot((prev) => ({
          ...prev,
          [botId]: appendOnce(prev[botId], ack.user_message),
        }));
        setBudgetByBot((prev) => ({ ...prev, [botId]: ack.context_budget }));
        if (!finishedStreamsRef.current.has(ack.stream_id)) {
          setStreamingByBot((prev) => ({
            ...prev,
            [botId]: { streamId: ack.stream_id, text: "", reasoning: "", tools: [] },
          }));
        }
      } catch (err) {
        showToast("error", formatBackendError(err));
      }
    },
    [runCitationValidation, showToast],
  );

  return (
    <TooltipProvider delayDuration={300}>
    <div className={workspaceShellClass} data-density={chatDensity}>
      <IconRail
        theme={resolvedTheme}
        sidebarOpen={sidebarOpen}
        daemonOnline={Boolean(daemonStatus?.online)}
        pendingCount={pendingApprovalBotIds.length}
        inbox={<ProactiveInbox bots={bots} active={approvalByBot} queued={queuedApprovals}
          routines={routineStatus} onOpen={openInboxItem} onNotify={showToast} />}
        settingsOpen={settingsOpen}
        activeSettingsSection={settingsSection}
        onToggleSidebar={() => setSidebarOpen((v) => !v)}
        onOpenSettings={(sec) => openSettings(sec)}
        onToggleTheme={() => setThemePref(resolvedTheme === "light" ? "dark" : "light")}
      />

      {sidebarOpen && (
        <Sidebar
          moodFor={moodFor}
          bots={bots}
          selectedBotId={activeRoom ? null : selectedBotId}
          rooms={rooms}
          roomId={activeRoom?.id}
          onRoom={requestRoom}
          onNewRoom={() => setCreatingRoom(true)}
          onUpdateRoom={handleUpdateRoom}
          onDeleteRoom={handleDeleteRoom}
          streamingBotIds={streamingBotIds}
          pendingApprovalBotIds={pendingApprovalBotIds}
          lastPreviewByBot={lastPreviewByBot}
          searchQuery={searchQuery}
          searchInputRef={searchInputRef}
          daemonStatus={daemonStatus}
          daemonConnection={daemonConnection}
          daemonBusy={daemonBusy}
          onSearchChange={setSearchQuery}
          onSelectBot={handleRequestSelectBot}
          onOpenNewBot={() => {
            setModalError(null);
            setModalOpen(true);
          }}
          onOpenCommandPalette={() => setPaletteOpen(true)}
          onOpenProviderSettings={() => openSettings("providers")}
          onToggleDaemon={() => void handleToggleDaemon()}
        />
      )}

      {creatingRoom && (
        <NewRoomModal bots={bots} onClose={() => setCreatingRoom(false)}
          onCreated={(room) => {
            setCreatingRoom(false);
            setRooms((prev) => [...prev, room]);
            requestRoom(room);
          }} />
      )}

      <CenterWorkspace
        onOpenConnectors={() => openSettings("connectors")}
        onOpenWorkflow={(kind) => setOpenWorkflow(kind)}
        desktopPreviewOpen={desktopPreviewOpen}
        onOpenDesktopPreview={() => setDesktopPreviewOpen(true)}
        onCloseDesktopPreview={() => setDesktopPreviewOpen(false)}
        moodFor={moodFor}
        room={activeRoom}
        members={members}
        bot={activeBot}
        reviewRequest={reviewRequest}
        catchUpBanner={<CatchUpBanner bots={bots} runtime={routineStatus} onReview={reviewBot} />}
        openTabs={openTabs}
        theme={resolvedTheme}
        bubbleAccent={bubbleAccent}
        sendKeyMode={sendKeyMode}
        messages={activeMessages}
        citationValidationByMsgId={citationValidationByMsgId}
        streamingText={activeStreamingText}
        streamingReasoning={activeStreamingReasoning}
        streamingTools={activeStreamingTools}
        streamingActiveTool={activeStreamingTool}
        activePlan={activePlan}
        pendingApproval={activePendingApproval}
        submittingApprovalId={submittingApprovalId}
        queuedApprovals={activeQueuedApprovals}
        resolvingQueuedIds={resolvingQueuedIds}
        streamError={activeStreamError}
        sharedBrowserTab={sharedBrowserTab}
        onClearSharedBrowserTab={() => {
          setSharedBrowserTab(null);
          sharedBrowserTabRef.current = null;
          void clearSharedBrowserTab().catch(() => {});
        }}
        contextBudget={activeBudget}
        providers={providerSettings}
        effectiveRouting={activeBotRouting}
        daemonStatus={daemonStatus}
        providerHealth={activeProviderHealth}
        checkingHealth={activeCheckingHealth}
        inspectorOpen={inspectorOpen}
        busy={busy}
        loading={loading}
        runtimeWarning={runtimeWarning}
        streamAnnouncement={streamAnnouncement}
        onSelectBot={handleRequestSelectBot}
        onCloseTab={handleCloseTab}
        onRefresh={handleRequestRefresh}
        onToggleInspector={handleToggleInspector}
        onOpenNewBot={() => {
          setModalError(null);
          setModalOpen(true);
        }}
        onOpenProviderSettings={() => openSettings("providers")}
        onOpenInspectorTab={(tab) => {
          setInspectorTab(tab);
          setInspectorOpen(true);
          window.localStorage.setItem("wiskbot-inspector", "open");
        }}
        onOpenWorkspaceSettings={() => {
          setInspectorTab("details");
          setInspectorOpen(true);
          window.localStorage.setItem("wiskbot-inspector", "open");
          setInspectorFocusRequest((prev) => ({
            target: "workspace",
            nonce: (prev?.nonce ?? 0) + 1,
          }));
        }}
        onOpenPermissionsSettings={() => {
          setInspectorTab("details");
          setInspectorOpen(true);
          window.localStorage.setItem("wiskbot-inspector", "open");
          setInspectorFocusRequest((prev) => ({
            target: "permissions",
            nonce: (prev?.nonce ?? 0) + 1,
          }));
        }}
        onReact={handleReaction}
        onSendMessage={handleSendMessage}
        onStopGeneration={handleStopGeneration}
        onClearHistory={handleClearHistory}
        onSwitchModel={async (provider, modelId, reasoningEffort) => {
          handleDismissStreamError(thread);
          await handleSwitchModel(provider, modelId, reasoningEffort);
        }}
        onUseWorkspaceDefault={() => void handleUseWorkspaceDefault()}
        onRefreshProviderHealth={() =>
          activeProviderName
            ? refreshProviderHealth(
                activeProviderName,
                activeInteractiveRoute?.source === "bot_override"
                  ? activeInteractiveRoute.base_url
                  : null,
              )
            : Promise.resolve()
        }
        onResolveApproval={handleResolveApproval}
        onResolveQueuedApproval={handleResolveQueuedApproval}
        onDismissStreamError={() => {
          handleDismissStreamError(thread);
        }}
      />

      {inspectorOpen && !activeRoom && (
        <RightInspector
          daemonSyncing={daemonSyncing}
          workspaceDefaultModel={workspaceDefaultModel}
          effectiveRouting={activeBotRouting}
          mood={moodFor(thread)}
          bot={activeBot}
          reloadVersion={reloadVersion}
          configSyncVersion={configSyncVersion}
          memorySyncVersion={memorySyncVersion}
          activeTab={inspectorTab}
          inspectorFocusRequest={inspectorFocusRequest}
          onClearInspectorFocus={() => setInspectorFocusRequest(null)}
          reviewRequest={reviewRequest?.routines ? reviewRequest : null}
          busy={busy}
          rawConfigError={rawConfigError}
          providers={providerSettings}
          daemonStatus={daemonStatus}
          runningRoutines={runningRoutines}
          runtime={activeBot ? routineStatus[activeBot.id] : undefined}
          onRoutineControl={handleRoutineControl}
          onOpenConnectors={() => openSettings("connectors")}
          onOpenDesktopPreview={() => setDesktopPreviewOpen(true)}
          onClose={handleToggleInspector}
          onTabChange={setInspectorTab}
          onDirtyChange={setInspectorDirty}
          onSaveConfig={handleSaveConfig}
          onSaveRawConfig={handleSaveRawConfig}
          onSaveSkill={handleSaveSkill}
          onSaveMemory={handleSaveMemory}
          onDeleteBot={handleDeleteBot}
          onTriggerRoutine={handleTriggerRoutine}
        />
      )}

      <NewBotModal
        open={modalOpen}
        busy={busy}
        error={modalError}
        workspaceDefaultModel={workspaceDefaultModel}
        daemonStatus={daemonStatus}
        providers={providerSettings}
        onClose={() => setModalOpen(false)}
        onCreate={handleCreateBot}
      />

      <SettingsModal
        open={settingsOpen}
        initialSection={settingsSection}
        themePreference={themePref}
        resolvedTheme={resolvedTheme}
        bubbleAccent={bubbleAccent}
        sendKeyMode={sendKeyMode}
        chatDensity={chatDensity}
        inspectorOpen={inspectorOpen}
        workspaceInfo={workspaceInfo}
        bots={bots}
        providers={providerSettings}
        workspaceDefaultModel={workspaceDefaultModel}
        onSaveWorkspaceDefault={handleSaveWorkspaceDefault}
        healthByProvider={healthByProvider}
        daemonStatus={daemonStatus}
        daemonConnection={daemonConnection}
        daemonBusy={daemonBusy}
        daemonSyncing={daemonSyncing}
        syncConflicts={syncConflicts}
        resolvingConflictKey={resolvingConflictKey}
        busy={busy}
        onClose={() => setSettingsOpen(false)}
        onChangeTheme={setThemePref}
        onChangeBubbleAccent={handleChangeBubbleAccent}
        onChangeSendKeyMode={handleChangeSendKeyMode}
        onChangeChatDensity={handleChangeChatDensity}
        onToggleInspector={handleToggleInspector}
        onSaveProvider={handleSaveProvider}
        onUpsertCustomProvider={handleUpsertCustomProvider}
        onDeleteCustomProvider={handleDeleteCustomProvider}
        onDeleteKey={handleDeleteProviderKey}
        onTestProvider={refreshProviderHealth}
        onToggleDaemon={() => void handleToggleDaemon()}
        onSaveDaemonConnection={handleSaveDaemonConnection}
        onTestDaemonConnection={handleTestDaemonConnection}
        onSyncDaemon={() => void handleSyncRemoteDaemon(null, false)}
        onResolveSyncConflict={handleResolveSyncConflict}
        onRefreshWorkspace={handleRequestRefresh}
        onSelectBot={handleRequestSelectBot}
        onOpenOnboarding={() => setOnboardingOpen(true)}
      />

      {onboardingState && (
        <OnboardingModal
          open={onboardingOpen}
          initialState={onboardingState}
          providers={providerSettings}
          onSaveProgress={handleSaveOnboardingProgress}
          onSkip={handleSkipOnboarding}
          onComplete={handleCompleteOnboarding}
          onProvidersChanged={async () => {
            await refreshWorkspace();
          }}
        />
      )}

      <WorkflowLauncherModal
        kind={openWorkflow}
        bots={bots}
        activeBot={activeBot}
        workspaceDefaultModel={workspaceDefaultModel}
        daemonStatus={daemonStatus}
        healthByProvider={healthByProvider}
        onClose={() => setOpenWorkflow(null)}
        onSelectBot={handleRequestSelectBot}
        onOpenProviders={() => openSettings("providers")}
        onOpenConnectors={() => openSettings("connectors")}
        onOpenRoutinesTab={() => {
          setInspectorTab("details");
          setInspectorOpen(true);
          window.localStorage.setItem("wiskbot-inspector", "open");
          setInspectorFocusRequest((prev) => ({
            target: "routines",
            nonce: (prev?.nonce ?? 0) + 1,
          }));
        }}
        onStartPromptOnBot={handleStartWorkflowPrompt}
        onOpenInboxDrafts={() => setSidebarOpen(true)}
      />

      <CommandPalette
        open={paletteOpen}
        bots={bots}
        selectedBotId={selectedBotId}
        theme={resolvedTheme}
        onOpenChange={setPaletteOpen}
        onSelectBot={handleRequestSelectBot}
        onOpenSettings={(sec) => openSettings(sec)}
        onNewBot={() => {
          setModalError(null);
          setModalOpen(true);
        }}
        onToggleInspector={handleToggleInspector}
        onToggleTheme={() => setThemePref(resolvedTheme === "light" ? "dark" : "light")}
      />

      <Dialog
        open={pendingNav !== null}
        onOpenChange={(next) => {
          if (!next) setPendingNav(null);
        }}
      >
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>Unsaved changes</DialogTitle>
            <DialogDescription>
              You have unsaved edits in the inspector. Discard them?
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setPendingNav(null)}>
              Stay
            </Button>
            <Button type="button" variant="destructive" onClick={confirmDiscardAndProceed}>
              Discard changes
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ToastViewport toasts={toasts} onDismiss={dismissToast} />
    </div>
    </TooltipProvider>
  );
}
