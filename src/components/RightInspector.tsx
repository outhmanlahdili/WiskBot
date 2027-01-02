import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "../styles/routines.css";
import {
  AlertTriangle,
  Bot,
  Brain,
  FileText,
  SlidersHorizontal,
  ChevronDown,
  ChevronRight,
  Clock,
  FolderOpen,
  Laptop,
  Play,
  Plus,
  RotateCcw,
  Save,
  Server,
  ShieldCheck,
  Trash2,
  X,
} from "@/components/icons";
import {
  formatBackendError,
  isTauriRuntime,
  resolveBotRouting,
  validateScheduleExpression,
  verifyDirectoryPath,
} from "../api/bots";
import type {
  BotDetails,
  BotEffectiveRouting,
  DaemonStatusResponse,
  DirectoryCheckResult,
  ExecutionTarget,
  InspectorTab,
  PermissionMode,
  ProviderSettingsSummary,
  ReasoningEffort,
  RoutineConfig,
  BotRoutineStatus,
  ScheduleValidationResult,
  UpdateBotConfigRequest,
  WorkspaceDefaultModel,
} from "../types/bot";
import {
  defaultModelFor,
  formatEffectiveRoute,
  providerOptions,
} from "../utils/providers";
import { BotAvatar, type BotMood } from "./BotAvatar";
import { ProviderLogo } from "./ProviderLogo";
import { AvatarPicker } from "./bot-avatar/AvatarPicker";
import { Button } from "@/components/ui/button";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { GitHubWorkflow } from "./GitHubWorkflow";
import { DailyCheckIn } from "./DailyCheckIn";
import { GmailWatcher } from "./GmailWatcher";
import { FolderWatcher } from "./FolderWatcher";
import { BotConnectorsList } from "./BotConnectorsList";
import { BotComputer } from "./BotComputer";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch-clean";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

const SCHEDULE_PRESETS = [
  { label: "15m", expr: "@every 15m" },
  { label: "1h", expr: "@every 1h" },
  { label: "Daily 09:00", expr: "0 9 * * *" },
  { label: "Weekdays 09:00", expr: "0 9 * * 1-5" },
];

type PrimarySection = "details" | "routines" | "files";
type FileSubTab = "skill" | "memory" | "config";
type EditGroup = "identity" | "model" | "workspace" | "permissions" | "danger" | null;

const FILE_SUBTABS: Array<{ id: FileSubTab; label: string }> = [
  { id: "skill", label: "SKILL.md" },
  { id: "memory", label: "MEMORY.md" },
  { id: "config", label: "config.json" },
];

function normalizeEol(value: string): string {
  return value.replace(/\r\n/g, "\n");
}

function formatShortTimestamp(iso: string | null | undefined): string {
  if (!iso) return "Never";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function folderBasename(pathStr: string): string {
  const trimmed = pathStr.trim().replace(/[\\/]+$/, "");
  if (!trimmed) return "None";
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

function routinesEqual(a: RoutineConfig[], b: RoutineConfig[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (
      x.id !== y.id ||
      x.name !== y.name ||
      x.prompt !== y.prompt ||
      x.cron !== y.cron ||
      x.enabled !== y.enabled
    ) {
      return false;
    }
  }
  return true;
}

interface RightInspectorProps {
  mood: BotMood;
  bot: BotDetails | null;
  reloadVersion: number;
  configSyncVersion: number;
  memorySyncVersion: number;
  activeTab: InspectorTab;
  inspectorFocusRequest?: { target: "workspace" | "permissions" | "routines"; nonce: number } | null;
  onClearInspectorFocus?: () => void;
  reviewRequest: { botId: string } | null;
  busy: boolean;
  rawConfigError: string | null;
  providers?: ProviderSettingsSummary[];
  workspaceDefaultModel?: WorkspaceDefaultModel | null;
  effectiveRouting?: BotEffectiveRouting | null;
  daemonStatus: DaemonStatusResponse | null;
  daemonSyncing: boolean;
  runningRoutines: Record<string, boolean>;
  runtime?: BotRoutineStatus;
  onRoutineControl: (botId: string, routineId?: string) => Promise<void>;
  onClose: () => void;
  onOpenConnectors: () => void;
  onOpenDesktopPreview?: () => void;
  onTabChange: (tab: InspectorTab) => void;
  onDirtyChange: (dirty: boolean) => void;
  onSaveConfig: (botId: string, update: UpdateBotConfigRequest) => Promise<boolean>;
  onSaveRawConfig: (botId: string, rawJson: string) => Promise<boolean>;
  onSaveSkill: (botId: string, content: string) => Promise<boolean>;
  onSaveMemory: (botId: string, content: string) => Promise<boolean>;
  onDeleteBot: (botId: string) => Promise<void>;
  onTriggerRoutine: (botId: string, routineId: string) => Promise<void>;
}

export function RightInspector({
  mood,
  bot,
  reloadVersion,
  configSyncVersion,
  memorySyncVersion,
  activeTab,
  inspectorFocusRequest = null,
  onClearInspectorFocus,
  reviewRequest,
  busy,
  rawConfigError,
  providers,
  workspaceDefaultModel = null,
  effectiveRouting = null,
  daemonStatus,
  daemonSyncing,
  runningRoutines,
  runtime,
  onRoutineControl,
  onClose,
  onOpenConnectors,
  onOpenDesktopPreview,
  onTabChange,
  onDirtyChange,
  onSaveConfig,
  onSaveRawConfig,
  onSaveSkill,
  onSaveMemory,
  onDeleteBot,
  onTriggerRoutine,
}: RightInspectorProps) {
  const [routinesActive, setRoutinesActive] = useState(false);
  const [lastFileTab, setLastFileTab] = useState<FileSubTab>("skill");
  const [expandedGroup, setExpandedGroup] = useState<EditGroup>(null);

  const [name, setName] = useState("");
  const [role, setRole] = useState("");
  const [description, setDescription] = useState("");
  const [avatarId, setAvatarId] = useState("wisk");
  const [executionTarget, setExecutionTarget] = useState<ExecutionTarget>("local");
  const [inheritWorkspaceDefault, setInheritWorkspaceDefault] = useState(false);
  const [provider, setProvider] = useState("");
  const [modelId, setModelId] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [contextWindow, setContextWindow] = useState("8192");
  const [reasoningEffort, setReasoningEffort] = useState<ReasoningEffort>("low");
  const [allowedRoot, setAllowedRoot] = useState("");
  const [sandbox, setSandbox] = useState(false);
  const [sandboxDesktop, setSandboxDesktop] = useState(false);
  const [sandboxAllowedDomains, setSandboxAllowedDomains] = useState("");
  const [readFiles, setReadFiles] = useState(true);
  const [writeFilesMode, setWriteFilesMode] = useState<PermissionMode>("ask");
  const [shellExecMode, setShellExecMode] = useState<PermissionMode>("ask");
  const [networkEnabled, setNetworkEnabled] = useState(true);
  const [persistBrowserSession, setPersistBrowserSession] = useState(false);
  const [clearingBrowserSession, setClearingBrowserSession] = useState(false);
  const [browserSessionNotice, setBrowserSessionNotice] = useState<string | null>(null);
  const [updateMemoryMode, setUpdateMemoryMode] = useState<PermissionMode>("ask");
  const [dirCheck, setDirCheck] = useState<DirectoryCheckResult | null>(null);
  const [checkingDir, setCheckingDir] = useState(false);
  const [draftRouting, setDraftRouting] = useState<BotEffectiveRouting | null>(null);

  const [scheduleEnabled, setScheduleEnabled] = useState(false);
  const [catchUpMissed, setCatchUpMissed] = useState(true);
  const [routines, setRoutines] = useState<RoutineConfig[]>([]);
  const [addingRoutine, setAddingRoutine] = useState(false);
  const [newRoutineName, setNewRoutineName] = useState("");
  const [newRoutineCron, setNewRoutineCron] = useState("@every 1h");
  const [newRoutinePrompt, setNewRoutinePrompt] = useState("");
  const [scheduleCheck, setScheduleCheck] = useState<ScheduleValidationResult | null>(null);
  const [validatingSchedule, setValidatingSchedule] = useState(false);

  const [skillDraft, setSkillDraft] = useState("");
  const [memoryDraft, setMemoryDraft] = useState("");
  const [rawConfigDraft, setRawConfigDraft] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);

  const syncedFullKeyRef = useRef<string | null>(null);
  const syncedConfigVersionRef = useRef<number>(configSyncVersion);
  const prevDiskMemoryRef = useRef<string>("");
  const verifyReqRef = useRef<number>(0);
  const scheduleCheckSeqRef = useRef<number>(0);
  const lastReviewRef = useRef<typeof reviewRequest>(null);

  // Track external jumps to `skill` / `memory` / `config` tabs.
  useEffect(() => {
    if (activeTab === "skill" || activeTab === "memory" || activeTab === "config") {
      setLastFileTab(activeTab);
      setRoutinesActive(false);
    }
  }, [activeTab]);

  useEffect(() => {
    if (!inspectorFocusRequest) return;
    if (inspectorFocusRequest.target === "routines") {
      onTabChange("details");
      setRoutinesActive(true);
      onClearInspectorFocus?.();
      return;
    }
    setRoutinesActive(false);
    onTabChange("details");
    const isSandboxed = sandbox;
    if (inspectorFocusRequest.target === "permissions") {
      setExpandedGroup("permissions");
    } else if (!isSandboxed) {
      setExpandedGroup("workspace");
    }
    let raf2 = 0;
    const raf1 = window.requestAnimationFrame(() => {
      raf2 = window.requestAnimationFrame(() => {
        const elId =
          inspectorFocusRequest.target === "permissions"
            ? "bot-shell-policy"
            : isSandboxed
              ? "bot-sandbox-toggle"
              : "bot-workspace-input";
        const target =
          (document.getElementById(elId) as HTMLElement | null) ??
          (document.getElementById("bot-read-policy") as HTMLElement | null);
        if (target) {
          target.scrollIntoView({ behavior: "smooth", block: "center" });
          target.focus();
        }
        onClearInspectorFocus?.();
      });
    });
    return () => {
      window.cancelAnimationFrame(raf1);
      if (raf2) window.cancelAnimationFrame(raf2);
    };
  }, [inspectorFocusRequest, onTabChange, sandbox, onClearInspectorFocus]);

  useEffect(() => {
    if (!reviewRequest || reviewRequest.botId !== bot?.id || lastReviewRef.current === reviewRequest) return;
    lastReviewRef.current = reviewRequest;
    onTabChange("details");
    setRoutinesActive(true);
  }, [bot?.id, onTabChange, reviewRequest]);

  const primarySection: PrimarySection =
    activeTab === "details" ? (routinesActive ? "routines" : "details") : "files";
  const activeFileTab: FileSubTab =
    activeTab === "skill" || activeTab === "memory" || activeTab === "config"
      ? activeTab
      : lastFileTab;

  const syncDetailsFromBot = (target: BotDetails) => {
    const cfg = target.config;
    setName(cfg?.name ?? target.id);
    setRole(cfg?.role ?? "Assistant");
    setDescription(cfg?.description ?? "");
    setAvatarId(cfg?.avatar_id ?? "wisk");
    setExecutionTarget(cfg?.execution_target ?? "local");
    setInheritWorkspaceDefault(Boolean(cfg?.model.inherit_workspace_default));
    setProvider(cfg?.model.provider ?? "");
    setModelId(cfg?.model.model_id ?? "");
    setBaseUrl(cfg?.model.base_url ?? "");
    setContextWindow(String(cfg?.model.context_window ?? 8192));
    setReasoningEffort(cfg?.model.reasoning_effort ?? "low");
    setAllowedRoot(cfg?.permissions.allowed_root ?? "");
    setSandbox(Boolean(cfg?.permissions.sandbox));
    setSandboxDesktop(Boolean(cfg?.permissions.sandbox_desktop));
    setSandboxAllowedDomains((cfg?.permissions.sandbox_allowed_domains ?? []).join(", "));
    setReadFiles(cfg?.permissions.read_files ?? true);
    setWriteFilesMode(cfg?.permissions.write_files === "deny" ? "deny" : "ask");
    setShellExecMode(cfg?.permissions.shell_exec === "deny" ? "deny" : "ask");
    setNetworkEnabled(cfg?.permissions.network ?? true);
    setPersistBrowserSession(Boolean(cfg?.permissions.persist_browser_session));
    setBrowserSessionNotice(null);
    setUpdateMemoryMode(cfg?.permissions.update_memory ?? "ask");
    setScheduleEnabled(cfg?.schedule.enabled ?? false);
    setCatchUpMissed(cfg?.schedule.catch_up_missed ?? true);
    setRoutines(cfg?.schedule.routines ?? []);
    scheduleCheckSeqRef.current += 1;
    setAddingRoutine(false);
    setNewRoutineName("");
    setNewRoutineCron("@every 1h");
    setNewRoutinePrompt("");
    setScheduleCheck(null);
    setValidatingSchedule(false);
    setDirCheck(null);
    setRawConfigDraft(normalizeEol(target.raw_config));
  };

  useEffect(() => {
    setConfirmDelete(false);
    if (!bot) {
      syncedFullKeyRef.current = null;
      return;
    }

    const nextKey = `${bot.id}::${reloadVersion}`;
    if (syncedFullKeyRef.current !== nextKey) {
      syncedFullKeyRef.current = nextKey;
      syncedConfigVersionRef.current = configSyncVersion;
      prevDiskMemoryRef.current = normalizeEol(bot.memory_md);
      verifyReqRef.current += 1;
      syncDetailsFromBot(bot);
      setSkillDraft(normalizeEol(bot.skill_md));
      setMemoryDraft(normalizeEol(bot.memory_md));
    }
  }, [bot, reloadVersion, configSyncVersion]);

  useEffect(() => {
    if (!bot) return;
    if (syncedConfigVersionRef.current !== configSyncVersion) {
      syncedConfigVersionRef.current = configSyncVersion;
      syncDetailsFromBot(bot);
    }
  }, [bot, configSyncVersion]);

  useEffect(() => {
    if (!bot || memorySyncVersion === 0) return;
    const nextDisk = normalizeEol(bot.memory_md);
    if (prevDiskMemoryRef.current !== nextDisk) {
      const wasClean = normalizeEol(memoryDraft) === prevDiskMemoryRef.current;
      prevDiskMemoryRef.current = nextDisk;
      if (wasClean) {
        setMemoryDraft(nextDisk);
      }
    }
  }, [bot, memorySyncVersion, memoryDraft]);

  useEffect(() => {
    const seq = ++scheduleCheckSeqRef.current;
    if (!addingRoutine || !isTauriRuntime()) {
      setScheduleCheck(null);
      setValidatingSchedule(false);
      return;
    }
    const expr = newRoutineCron.trim();
    if (!expr) {
      setScheduleCheck(null);
      setValidatingSchedule(false);
      return;
    }
    setScheduleCheck(null);
    setValidatingSchedule(true);
    const timer = window.setTimeout(() => {
      void validateScheduleExpression(expr)
        .then((res) => {
          if (scheduleCheckSeqRef.current === seq) {
            setScheduleCheck(res);
            setValidatingSchedule(false);
          }
        })
        .catch(() => {
          if (scheduleCheckSeqRef.current === seq) {
            setValidatingSchedule(false);
          }
        });
    }, 180);
    return () => {
      scheduleCheckSeqRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [addingRoutine, newRoutineCron]);

  const detailsDirty = useMemo(() => {
    if (!bot?.config) return false;
    const cfg = bot.config;
    return (
      name !== cfg.name ||
      role !== cfg.role ||
      description !== cfg.description ||
      avatarId !== cfg.avatar_id ||
      executionTarget !== cfg.execution_target ||
      inheritWorkspaceDefault !== Boolean(cfg.model.inherit_workspace_default) ||
      provider !== cfg.model.provider ||
      modelId !== cfg.model.model_id ||
      baseUrl !== (cfg.model.base_url ?? "") ||
      contextWindow !== String(cfg.model.context_window ?? 8192) ||
      reasoningEffort !== (cfg.model.reasoning_effort ?? "low") ||
      allowedRoot !== (cfg.permissions.allowed_root ?? "") ||
      sandbox !== Boolean(cfg.permissions.sandbox) ||
      sandboxDesktop !== Boolean(cfg.permissions.sandbox_desktop) ||
      sandboxAllowedDomains.trim() !==
        (cfg.permissions.sandbox_allowed_domains ?? []).join(", ").trim() ||
      readFiles !== cfg.permissions.read_files ||
      writeFilesMode !== (cfg.permissions.write_files === "deny" ? "deny" : "ask") ||
      shellExecMode !== (cfg.permissions.shell_exec === "deny" ? "deny" : "ask") ||
      networkEnabled !== (cfg.permissions.network ?? true) ||
      persistBrowserSession !== Boolean(cfg.permissions.persist_browser_session) ||
      updateMemoryMode !== (cfg.permissions.update_memory ?? "ask") ||
      scheduleEnabled !== cfg.schedule.enabled ||
      catchUpMissed !== cfg.schedule.catch_up_missed ||
      !routinesEqual(routines, cfg.schedule.routines)
    );
  }, [
    bot,
    name,
    role,
    description,
    avatarId,
    executionTarget,
    inheritWorkspaceDefault,
    provider,
    modelId,
    baseUrl,
    contextWindow,
    reasoningEffort,
    allowedRoot,
    sandbox,
    sandboxDesktop,
    sandboxAllowedDomains,
    readFiles,
    writeFilesMode,
    shellExecMode,
    networkEnabled,
    persistBrowserSession,
    updateMemoryMode,
    scheduleEnabled,
    catchUpMissed,
    routines,
  ]);

  const builderDirty =
    addingRoutine && (newRoutineName.trim().length > 0 || newRoutinePrompt.trim().length > 0);
  const skillDirty = bot ? normalizeEol(skillDraft) !== normalizeEol(bot.skill_md) : false;
  const memoryDirty = bot ? normalizeEol(memoryDraft) !== normalizeEol(bot.memory_md) : false;
  const rawConfigDirty = bot
    ? normalizeEol(rawConfigDraft) !== normalizeEol(bot.raw_config)
    : false;
  const filesDirty = skillDirty || memoryDirty || rawConfigDirty;

  const anyDirty = detailsDirty || builderDirty || filesDirty;

  useEffect(() => {
    if (!isTauriRuntime() || !bot?.config) {
      setDraftRouting(null);
      return;
    }
    let cancelled = false;
    void resolveBotRouting({
      botId: bot.id,
      draftModel: {
        ...bot.config.model,
        inherit_workspace_default: inheritWorkspaceDefault,
        provider: inheritWorkspaceDefault ? "" : provider,
        model_id: inheritWorkspaceDefault ? "" : modelId,
        base_url: inheritWorkspaceDefault ? null : baseUrl.trim() || null,
      },
      executionTarget,
      daemonOnline: daemonStatus?.online ?? false,
      daemonDefaultModel: daemonStatus?.default_model ?? null,
      daemonDefaultRoute: daemonStatus?.default_route ?? null,
    })
      .then((res) => {
        if (!cancelled) setDraftRouting(res);
      })
      .catch(() => {
        if (!cancelled) setDraftRouting(null);
      });
    return () => {
      cancelled = true;
    };
  }, [
    bot?.id,
    bot?.config,
    inheritWorkspaceDefault,
    provider,
    modelId,
    baseUrl,
    executionTarget,
    workspaceDefaultModel,
    providers,
    daemonStatus?.online,
    daemonStatus?.default_model,
    daemonStatus?.default_route,
  ]);

  const currentRouting = draftRouting ?? effectiveRouting;
  const interactiveDisplay = formatEffectiveRoute(
    currentRouting?.interactive,
    providers,
    "interactive",
  );
  const daemonDisplay =
    executionTarget === "remote" && currentRouting?.daemon_scheduled
      ? formatEffectiveRoute(currentRouting.daemon_scheduled, providers, "daemon")
      : null;

  useEffect(() => {
    onDirtyChange(anyDirty);
  }, [anyDirty, onDirtyChange]);

  const allProviders = useMemo(() => providerOptions(providers), [providers]);

  const isCustomProvider = useMemo(
    () => provider.trim().length > 0 && !allProviders.some((p) => p.value === provider),
    [provider, allProviders],
  );

  const daemonBotInfo = useMemo(
    () =>
      bot && daemonStatus
        ? daemonStatus.active_bots.find((b) => b.id === bot.id) ?? null
        : null,
    [bot, daemonStatus],
  );

  function selectPrimary(next: PrimarySection) {
    if (next === "details") {
      setRoutinesActive(false);
      onTabChange("details");
    } else if (next === "routines") {
      setRoutinesActive(true);
      onTabChange("details");
    } else {
      setRoutinesActive(false);
      onTabChange(lastFileTab);
    }
  }

  function handleAddRoutine() {
    const cleanName = newRoutineName.trim();
    const cleanCron = newRoutineCron.trim();
    const cleanPrompt = newRoutinePrompt.trim();
    if (!cleanName || !cleanCron || !cleanPrompt) return;
    if (scheduleCheck && !scheduleCheck.valid) return;

    const baseSlug =
      cleanName
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "")
        .slice(0, 32) || "routine";
    let candidateId = baseSlug;
    let suffix = 2;
    while (routines.some((r) => r.id === candidateId)) {
      candidateId = `${baseSlug}-${suffix++}`;
    }

    setRoutines((prev) => [
      ...prev,
      {
        id: candidateId,
        name: cleanName,
        prompt: cleanPrompt,
        cron: cleanCron,
        enabled: true,
        last_run_at: null,
      },
    ]);
    setScheduleEnabled(true);
    setAddingRoutine(false);
    setNewRoutineName("");
    setNewRoutineCron("@every 1h");
    setNewRoutinePrompt("");
    setScheduleCheck(null);
  }

  async function saveDetailsNow() {
    if (!bot || !bot.config || busy || !detailsDirty || !name.trim()) return;

    const parsedCtx = Number.parseInt(contextWindow, 10);
    const clampedCtx = Number.isFinite(parsedCtx)
      ? Math.min(2_000_000, Math.max(1024, parsedCtx))
      : bot.config.model.context_window || 8192;

    await onSaveConfig(bot.id, {
      name: name.trim(),
      avatar_id: avatarId,
      description: description.trim(),
      role: role.trim() || "Assistant",
      execution_target: executionTarget,
      model: {
        ...bot.config.model,
        inherit_workspace_default: inheritWorkspaceDefault,
        provider: inheritWorkspaceDefault ? "" : provider.trim(),
        model_id: inheritWorkspaceDefault ? "" : modelId.trim(),
        base_url: inheritWorkspaceDefault ? null : baseUrl.trim() ? baseUrl.trim() : null,
        context_window: clampedCtx,
        reasoning_effort: reasoningEffort,
      },
      permissions: {
        ...bot.config.permissions,
        allowed_root: allowedRoot.trim() ? allowedRoot.trim() : null,
        sandbox,
        sandbox_desktop: sandbox && executionTarget === "local" ? sandboxDesktop : false,
        sandbox_allowed_domains: sandboxAllowedDomains
          .split(",")
          .map((d) => d.trim())
          .filter(Boolean),
        read_files: readFiles,
        write_files: writeFilesMode,
        shell_exec: shellExecMode,
        network: networkEnabled,
        persist_browser_session: persistBrowserSession,
        update_memory: updateMemoryMode,
      },
      schedule: {
        ...bot.config.schedule,
        enabled: scheduleEnabled,
        catch_up_missed: catchUpMissed,
        routines,
      },
    });
  }

  async function handleSaveDetails(e: React.FormEvent) {
    e.preventDefault();
    await saveDetailsNow();
  }

  function handleFormKeyDown(e: React.KeyboardEvent<HTMLFormElement>) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveDetailsNow();
    }
  }

  function handleEditorKeyDown(
    e: React.KeyboardEvent<HTMLTextAreaElement>,
    onSave: () => void,
  ) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      onSave();
    }
  }

  function toggleGroup(group: Exclude<EditGroup, null>) {
    setExpandedGroup((prev) => (prev === group ? null : group));
  }

  useEffect(() => {
    if (!expandedGroup || expandedGroup === "danger") return;
    const row = document.querySelector<HTMLElement>("#inspector-panel-details .inspector-summary-row--open");
    const panel = row?.nextElementSibling;
    const form = row?.closest("form");
    if (!row || !panel || !form) return;
    const bounds = form.getBoundingClientRect();
    if (row.getBoundingClientRect().top < bounds.top || panel.getBoundingClientRect().bottom > bounds.bottom) {
      row.scrollIntoView({ block: "start" });
    }
  }, [expandedGroup]);

  if (!bot) {
    return (
      <aside className="inspector" aria-label="Bot inspector">
        <header className="inspector__header">
          <div className="inspector__header-left">
            <div className="inspector__title-wrap">
              <h2 className="inspector__title">Inspector</h2>
              <p className="inspector__subtitle">Select a bot to inspect local files</p>
            </div>
          </div>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                onClick={onClose}
                aria-label="Close inspector"
              >
                <X size={14} aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Close inspector (Ctrl+\)</TooltipContent>
          </Tooltip>
        </header>
      </aside>
    );
  }

  const displayName = bot.config?.name || bot.id;
  const enabledRoutinesCount = routines.filter((r) => r.enabled).length;
  const memorySummary =
    bot.has_memory_md && bot.memory_md.trim().length > 0 ? "Saved" : "Nothing yet";
  const skillSummary =
    bot.has_skill_md && bot.skill_md.trim().length > 0 ? "Configured" : "None";
  const workspaceSummary = sandbox
    ? "Linux /work"
    : allowedRoot.trim()
      ? folderBasename(allowedRoot)
      : "Default outputs";
  const effectiveShellOn =
    shellExecMode !== "deny" && (sandbox || allowedRoot.trim().length > 0);
  const permissionSummary = [
    readFiles ? "Auto-read" : "Ask to read",
    effectiveShellOn ? "Shell on" : "Shell off",
    networkEnabled ? "Web on" : "Web off",
  ].join(" · ");

  return (
    <aside className="inspector" aria-label="Bot inspector">
      <header className="inspector__profile">
        <BotAvatar
          avatarId={avatarId}
          name={displayName}
          size="lg"
          mood={bot.status.kind === "invalid_config" ? "error" : mood}
          decorative
        />
        <div className="inspector__profile-text">
          <h2 className="inspector__profile-name" title={displayName}>{displayName}</h2>
          <button
            type="button"
            className="inspector__folder-link"
            onClick={() => selectPrimary("files")}
            title={"Open bot files · bots/" + bot.id + "/"}
          >
            <FolderOpen size={13} aria-hidden="true" />
            <span className="truncate">bots/{bot.id}/</span>
          </button>
        </div>
        <div className="inspector__profile-actions">
          {anyDirty && (
            <span className="inspector-unsaved" title="Unsaved changes">
              <AlertTriangle size={13} aria-hidden="true" />
              Unsaved
            </span>
          )}
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                onClick={onClose}
                aria-label="Close inspector"
              >
                <X size={14} aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Close inspector (Ctrl+\)</TooltipContent>
          </Tooltip>
        </div>
      </header>

      <div className="inspector__tabs-bar" role="tablist" aria-label="Inspector sections">
        <button
          type="button"
          id="inspector-primary-details"
          role="tab"
          aria-selected={primarySection === "details"}
          aria-controls="inspector-panel-details"
          className={`inspector-pill ${primarySection === "details" ? "inspector-pill--active" : ""}`}
          onClick={() => selectPrimary("details")}
        >
          <span>Details</span>
          {detailsDirty && <span role="img" aria-label="Unsaved changes">*</span>}
        </button>
        <button
          type="button"
          id="inspector-primary-routines"
          role="tab"
          aria-selected={primarySection === "routines"}
          aria-controls="inspector-panel-routines"
          className={`inspector-pill ${primarySection === "routines" ? "inspector-pill--active" : ""}`}
          onClick={() => selectPrimary("routines")}
        >
          <span>Routines</span>
          {enabledRoutinesCount > 0 && (
            <span className="inspector-pill__count">{enabledRoutinesCount}</span>
          )}
          {builderDirty && <span role="img" aria-label="Unsaved changes">*</span>}
        </button>
        <button
          type="button"
          id="inspector-primary-files"
          role="tab"
          aria-selected={primarySection === "files"}
          aria-controls="inspector-panel-files"
          className={`inspector-pill ${primarySection === "files" ? "inspector-pill--active" : ""}`}
          onClick={() => selectPrimary("files")}
        >
          <span>Files</span>
          {filesDirty && <span role="img" aria-label="Unsaved changes">*</span>}
        </button>
      </div>

      {primarySection === "details" && (
        <form
          id="inspector-panel-details"
          role="tabpanel"
          aria-labelledby="inspector-primary-details"
          className="inspector__body"
          onSubmit={handleSaveDetails}
          onKeyDown={handleFormKeyDown}
        >
          {!bot.config ? (
            <div className="banner banner--error" role="alert">
              <div className="banner__content">
                <AlertTriangle size={15} aria-hidden="true" className="banner__icon" />
                <div>
                  <p className="banner__title">Structured editor unavailable</p>
                  <p className="banner__text">
                    Fix the JSON syntax in <code>config.json</code> first. Your file was not
                    overwritten.
                  </p>
                </div>
              </div>
              <ActionButton
                type="button"
                variant="secondary"
                size="md"
                onClick={() => {
                  setLastFileTab("config");
                  onTabChange("config");
                }}
              >
                Open config.json
              </ActionButton>
            </div>
          ) : (
            <>
              <div className="inspector-block">
                <span className="inspector-block__title">Bot settings</span>
                <div className="inspector-summary-group" aria-label="Bot summary">
                  <button
                    type="button"
                    className={`inspector-summary-row ${expandedGroup === "identity" ? "inspector-summary-row--open" : ""}`}
                    aria-expanded={expandedGroup === "identity"}
                    onClick={() => toggleGroup("identity")}
                  >
                    <span className="inspector-summary-row__label">
                      <Bot size={14} aria-hidden="true" />
                      Name &amp; role
                    </span>
                    <span className="inspector-summary-row__right">
                      <span className="inspector-summary-row__val" title={role}>{role || "Assistant"}</span>
                      {expandedGroup === "identity" ? (
                        <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                      )}
                    </span>
                  </button>
                  {expandedGroup === "identity" && (
                    <div className="inspector-section__body">
                      <div className="field">
                        <label className="field__label" htmlFor="bot-name-input">
                          Name
                        </label>
                        <Input
                          id="bot-name-input"
                          value={name}
                          onChange={(e) => setName(e.target.value)}
                          required
                        />
                      </div>

                      <div className="field">
                        <label className="field__label" htmlFor="bot-role-input">
                          Role
                        </label>
                        <Input
                          id="bot-role-input"
                          value={role}
                          onChange={(e) => setRole(e.target.value)}
                          placeholder="e.g. Software Engineer & Debugger"
                        />
                      </div>

                      <div className="field">
                        <label className="field__label" htmlFor="bot-desc-input">
                          Description
                        </label>
                        <Textarea
                          id="bot-desc-input"
                          value={description}
                          onChange={(e) => setDescription(e.target.value)}
                          placeholder="Short summary of what this bot handles"
                        />
                      </div>

                      <div className="field">
                        <AvatarPicker value={avatarId} onChange={setAvatarId} compact showLabels />
                      </div>
                    </div>
                  )}

                  <button
                    type="button"
                    className={`inspector-summary-row ${expandedGroup === "model" ? "inspector-summary-row--open" : ""}`}
                    aria-expanded={expandedGroup === "model"}
                    onClick={() => toggleGroup("model")}
                  >
                    <span className="inspector-summary-row__label">
                      <SlidersHorizontal size={14} aria-hidden="true" />
                      Model
                    </span>
                    <span className="inspector-summary-row__right">
                      <span
                        className="inspector-summary-row__val inspector-summary-row__val--mono inline-flex items-center gap-1.5"
                        title={`${interactiveDisplay.label} (${interactiveDisplay.badge})`}
                      >
                        {interactiveDisplay.provider && (
                          <ProviderLogo provider={interactiveDisplay.provider} size={13} />
                        )}
                        <span className="truncate">
                          {interactiveDisplay.modelId || interactiveDisplay.badge}
                        </span>
                      </span>
                      {expandedGroup === "model" ? (
                        <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                      )}
                    </span>
                  </button>
                  {expandedGroup === "model" && (
                    <div className="inspector-section__body">
                      <div className="flex flex-col gap-1 pb-1">
                        <div className="flex items-center justify-between gap-2">
                          <span
                            className="text-[12px] text-[var(--text-muted)] truncate"
                            title={interactiveDisplay.label}
                          >
                            {daemonDisplay
                              ? `Interactive chat (this PC): ${interactiveDisplay.status === "resolved" ? interactiveDisplay.label : interactiveDisplay.badge}`
                              : inheritWorkspaceDefault
                                ? `Desktop default · ${interactiveDisplay.label}`
                                : `Custom override · ${interactiveDisplay.badge}`}
                          </span>
                          {!inheritWorkspaceDefault ? (
                            <button
                              type="button"
                              className="quiet-link shrink-0"
                              onClick={() => {
                                setInheritWorkspaceDefault(true);
                                setProvider("");
                                setModelId("");
                                setBaseUrl("");
                              }}
                            >
                              Use workspace default
                            </button>
                          ) : (
                            <button
                              type="button"
                              className="quiet-link shrink-0"
                              onClick={() => {
                                const seedProvider =
                                  interactiveDisplay.provider ||
                                  allProviders.find((p) => p.category === "cloud")?.value ||
                                  allProviders[0]?.value ||
                                  "";
                                const seedModel =
                                  interactiveDisplay.modelId ||
                                  defaultModelFor(providers, seedProvider);
                                setInheritWorkspaceDefault(false);
                                setProvider(seedProvider);
                                setModelId(seedModel);
                              }}
                            >
                              Override model
                            </button>
                          )}
                        </div>
                        {daemonDisplay && (
                          <span
                            className="text-[11px] text-[var(--text-muted)] truncate"
                            title={daemonDisplay.label}
                          >
                            {`24/7 Daemon scheduled: ${
                              daemonDisplay.status === "resolved"
                                ? `${daemonDisplay.label} (${daemonDisplay.badge})`
                                : daemonDisplay.label
                            }`}
                          </span>
                        )}
                      </div>

                      {!inheritWorkspaceDefault && (
                      <>
                      <div className="field-row">
                        <div className="field">
                          <label className="field__label" htmlFor="bot-provider-select">
                            Provider
                          </label>
                          <Select
                            value={provider}
                            onValueChange={(nextProvider) => {
                              const prevDefault = defaultModelFor(providers, provider);
                              setInheritWorkspaceDefault(false);
                              setProvider(nextProvider);
                              if (!modelId.trim() || modelId === prevDefault) {
                                setModelId(defaultModelFor(providers, nextProvider));
                              }
                            }}
                          >
                            <SelectTrigger id="bot-provider-select" className="w-full">
                              <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                              {allProviders.map((opt) => (
                                <SelectItem key={opt.value} value={opt.value}>
                                  <span className="provider-option-row">
                                    <ProviderLogo provider={opt.value} size={14} />
                                    <span className="truncate">{opt.label}</span>
                                  </span>
                                </SelectItem>
                              ))}
                              {isCustomProvider && (
                                <SelectItem value={provider}>
                                  <span className="provider-option-row">
                                    <ProviderLogo provider={provider} size={14} />
                                    <span className="truncate">{provider} (Custom)</span>
                                  </span>
                                </SelectItem>
                              )}
                            </SelectContent>
                          </Select>
                        </div>

                        <div className="field">
                          <label className="field__label" htmlFor="bot-model-input">
                            Model ID
                          </label>
                          <Input
                            id="bot-model-input"
                            value={modelId}
                            onChange={(e) => {
                              setInheritWorkspaceDefault(false);
                              setModelId(e.target.value);
                            }}
                            placeholder="model-id"
                          />
                        </div>
                      </div>

                      <div className="field-row">
                        <div className="field">
                          <label className="field__label" htmlFor="bot-baseurl-input">
                            Endpoint URL
                          </label>
                          <Input
                            id="bot-baseurl-input"
                            value={baseUrl}
                            onChange={(e) => {
                              setInheritWorkspaceDefault(false);
                              setBaseUrl(e.target.value);
                            }}
                            placeholder="Provider default"
                          />
                        </div>

                        <div className="field">
                          <label className="field__label" htmlFor="bot-ctx-input">
                            Context Window
                          </label>
                          <Input
                            id="bot-ctx-input"
                            type="number"
                            min={1024}
                            max={2000000}
                            step={1024}
                            value={contextWindow}
                            onChange={(e) => setContextWindow(e.target.value)}
                          />
                        </div>
                      </div>
                      </>
                      )}

                      {inheritWorkspaceDefault && (
                        <div className="field">
                          <label className="field__label" htmlFor="bot-ctx-input">
                            Context Window
                          </label>
                          <Input
                            id="bot-ctx-input"
                            type="number"
                            min={1024}
                            max={2000000}
                            step={1024}
                            value={contextWindow}
                            onChange={(e) => setContextWindow(e.target.value)}
                          />
                        </div>
                      )}

                      <div className="field">
                        <span className="field__label">Thinking</span>
                        <SegmentedControl<ReasoningEffort>
                          size="sm"
                          variant="tray"
                          fullWidth
                          aria-label="Thinking effort"
                          value={reasoningEffort}
                          onChange={(next) => setReasoningEffort(next)}
                          options={[
                            { value: "off", label: "Off" },
                            { value: "low", label: "Low" },
                            { value: "medium", label: "Med" },
                            { value: "high", label: "High" },
                          ]}
                        />
                      </div>
                    </div>
                  )}

                  <button
                    type="button"
                    className={`inspector-summary-row ${expandedGroup === "workspace" ? "inspector-summary-row--open" : ""}`}
                    aria-expanded={expandedGroup === "workspace"}
                    onClick={() => toggleGroup("workspace")}
                  >
                    <span className="inspector-summary-row__label">
                      <FolderOpen size={14} aria-hidden="true" />
                      Workspace
                    </span>
                    <span className="inspector-summary-row__right">
                      <span
                        title={sandbox ? "/work" : allowedRoot || workspaceSummary}
                        className={`inspector-summary-row__val ${
                          sandbox || allowedRoot.trim() ? "" : "inspector-summary-row__val--muted"
                        }`}
                      >
                        {workspaceSummary}
                      </span>
                      {expandedGroup === "workspace" ? (
                        <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                      )}
                    </span>
                  </button>
                  {expandedGroup === "workspace" && (
                    <div className="inspector-section__body">
                      <div className="field">
                        <label className="field__label" htmlFor="bot-workspace-input">
                          {sandbox ? "Host Workspace Folder (Optional)" : "Allowed Workspace Folder"}
                        </label>
                        <div className="key-input-row">
                          <Input
                            id="bot-workspace-input"
                            aria-invalid={Boolean(dirCheck && !dirCheck.valid)}
                            aria-describedby="bot-workspace-hint"
                            value={allowedRoot}
                            onChange={(e) => {
                              verifyReqRef.current += 1;
                              setAllowedRoot(e.target.value);
                              setDirCheck(null);
                            }}
                            placeholder="e.g. C:\Users\you\Projects\my-app"
                          />
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="lg"
                            disabled={!isTauriRuntime() || checkingDir}
                            icon={<FolderOpen size={14} strokeWidth={1.5} />}
                            onClick={async () => {
                              try {
                                const picked = await invoke<string | null>("pick_watch_folder");
                                if (!picked) return;
                                const reqId = ++verifyReqRef.current;
                                setAllowedRoot(picked);
                                setCheckingDir(true);
                                const res = await verifyDirectoryPath(picked);
                                if (verifyReqRef.current !== reqId) return;
                                setDirCheck(res);
                                if (res.valid && res.canonical_path) {
                                  setAllowedRoot(res.canonical_path);
                                }
                              } catch (err) {
                                setDirCheck({
                                  valid: false,
                                  canonical_path: null,
                                  message: formatBackendError(err),
                                });
                              } finally {
                                setCheckingDir(false);
                              }
                            }}
                          >
                            Browse
                          </ActionButton>
                        </div>
                        <div style={{ display: "flex", alignItems: "center", gap: 8, marginTop: 6, flexWrap: "wrap" }}>
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="sm"
                            loading={checkingDir}
                            disabled={!allowedRoot.trim()}
                            onClick={async () => {
                              if (!isTauriRuntime()) {
                                setDirCheck({
                                  valid: false,
                                  canonical_path: null,
                                  message: "Directory verification requires the Tauri desktop app.",
                                });
                                return;
                              }
                              const reqId = ++verifyReqRef.current;
                              const inputSnapshot = allowedRoot.trim();
                              setCheckingDir(true);
                              try {
                                const res = await verifyDirectoryPath(inputSnapshot);
                                if (verifyReqRef.current !== reqId) return;
                                setDirCheck(res);
                                if (res.valid && res.canonical_path) {
                                  setAllowedRoot(res.canonical_path);
                                }
                              } catch (err) {
                                if (verifyReqRef.current !== reqId) return;
                                setDirCheck({
                                  valid: false,
                                  canonical_path: null,
                                  message: formatBackendError(err),
                                });
                              } finally {
                                if (verifyReqRef.current === reqId) {
                                  setCheckingDir(false);
                                }
                              }
                            }}
                          >
                            {checkingDir ? "Checking" : "Verify"}
                          </ActionButton>
                          {allowedRoot.trim() && (
                            <ActionButton
                              type="button"
                              variant="ghost"
                              size="sm"
                              onClick={() => {
                                verifyReqRef.current += 1;
                                setAllowedRoot("");
                                setDirCheck(null);
                              }}
                            >
                              Use default
                            </ActionButton>
                          )}
                          {dirCheck?.valid && detailsDirty && (
                            <ActionButton
                              type="button"
                              variant="primary"
                              size="sm"
                              disabled={busy}
                              onClick={() => void saveDetailsNow()}
                            >
                              Apply
                            </ActionButton>
                          )}
                        </div>
                        {dirCheck ? (
                          <span
                            id="bot-workspace-hint"
                            className={`field__hint ${
                              dirCheck.valid ? "field__hint--ok" : "field__hint--error"
                            }`}
                          >
                            {dirCheck.valid
                              ? detailsDirty
                                ? "Valid folder — click Apply or Save changes."
                                : "Valid folder ready for scoped tools."
                              : dirCheck.message}
                          </span>
                        ) : (
                          <span id="bot-workspace-hint" className="field__hint">
                            {sandbox
                              ? "Not required while Linux computer is enabled. File tools and offline shell commands use /work inside the container."
                              : "Leave blank to use this bot's local outputs folder. Shell commands require a custom folder."}
                          </span>
                        )}
                      </div>
                    </div>
                  )}

                  <button
                    type="button"
                    className={`inspector-summary-row ${expandedGroup === "permissions" ? "inspector-summary-row--open" : ""}`}
                    aria-expanded={expandedGroup === "permissions"}
                    onClick={() => toggleGroup("permissions")}
                  >
                    <span className="inspector-summary-row__label">
                      <ShieldCheck size={14} aria-hidden="true" />
                      Permissions
                    </span>
                    <span className="inspector-summary-row__right">
                      <span className="inspector-summary-row__val inspector-summary-row__val--wrap">{permissionSummary}</span>
                      {expandedGroup === "permissions" ? (
                        <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                      ) : (
                        <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                      )}
                    </span>
                  </button>
                  {expandedGroup === "permissions" && (
                    <div className="inspector-section__body">
                      <div className="field-row">
                        <div className="field">
                          <label className="field__label" htmlFor="bot-read-policy">
                            Read files
                          </label>
                          <Select
                            value={readFiles ? "auto" : "ask"}
                            onValueChange={(v) => setReadFiles(v === "auto")}
                          >
                            <SelectTrigger id="bot-read-policy" className="w-full">
                              <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                              <SelectItem value="auto">Auto-allow in scope</SelectItem>
                              <SelectItem value="ask">Ask first</SelectItem>
                            </SelectContent>
                          </Select>
                        </div>

                        <div className="field">
                          <label className="field__label" htmlFor="bot-memory-policy">
                            MEMORY.md
                          </label>
                          <Select
                            value={updateMemoryMode === "allow" ? "ask" : updateMemoryMode}
                            onValueChange={(v) => setUpdateMemoryMode(v as PermissionMode)}
                          >
                            <SelectTrigger id="bot-memory-policy" className="w-full">
                              <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                              <SelectItem value="ask">Ask first</SelectItem>
                              <SelectItem value="deny">Deny</SelectItem>
                            </SelectContent>
                          </Select>
                        </div>
                      </div>

                      <div className="field-row">
                        <div className="field">
                          <label className="field__label" htmlFor="bot-write-policy">
                            File writes
                          </label>
                          <Select
                            value={writeFilesMode}
                            onValueChange={(v) => setWriteFilesMode(v as PermissionMode)}
                          >
                            <SelectTrigger id="bot-write-policy" className="w-full">
                              <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                              <SelectItem value="ask">Ask first</SelectItem>
                              <SelectItem value="deny">Deny</SelectItem>
                            </SelectContent>
                          </Select>
                        </div>

                        <div className="field">
                          <label className="field__label" htmlFor="bot-shell-policy">
                            Shell commands
                          </label>
                          <Select
                            value={effectiveShellOn ? "ask" : "deny"}
                            disabled={!sandbox && !allowedRoot.trim()}
                            onValueChange={(v) => setShellExecMode(v as PermissionMode)}
                          >
                            <SelectTrigger id="bot-shell-policy" className="w-full">
                              <SelectValue />
                            </SelectTrigger>
                            <SelectContent>
                              <SelectItem value="ask">Ask first</SelectItem>
                              <SelectItem value="deny">Deny</SelectItem>
                            </SelectContent>
                          </Select>
                          {!sandbox && !allowedRoot.trim() && (
                            <span className="field__hint">
                              Set a custom workspace folder to enable shell commands.
                            </span>
                          )}
                        </div>
                      </div>

                      <div className="field">
                        <label className="field__label" htmlFor="bot-web-policy">
                          Web search &amp; fetch
                        </label>
                        <Select
                          value={networkEnabled ? "allow" : "deny"}
                          onValueChange={(v) => setNetworkEnabled(v === "allow")}
                        >
                          <SelectTrigger id="bot-web-policy" className="w-full">
                            <SelectValue />
                          </SelectTrigger>
                          <SelectContent>
                            <SelectItem value="allow">Allow web search &amp; fetch</SelectItem>
                            <SelectItem value="deny">Offline only</SelectItem>
                          </SelectContent>
                        </Select>
                      </div>

                      <div className="field">
                        <Switch
                          id="bot-persist-browser"
                          placement="end"
                          size="sm"
                          label="Save browser session"
                          description="Off by default (ephemeral incognito). Enable to keep logins isolated for this bot across restarts."
                          checked={persistBrowserSession}
                          onChange={(e) => setPersistBrowserSession(e.target.checked)}
                        />
                        {isTauriRuntime() && (
                          <div className="flex items-center justify-between gap-2 pt-1.5 mt-1">
                            <ActionButton
                              type="button"
                              size="sm"
                              variant="secondary"
                              disabled={busy || clearingBrowserSession}
                              onClick={async () => {
                                if (!bot) return;
                                setClearingBrowserSession(true);
                                setBrowserSessionNotice(null);
                                try {
                                  await invoke("browser_control", {
                                    bot: bot.id,
                                    command: "clear_session",
                                  });
                                  setBrowserSessionNotice("Saved browser session cleared.");
                                } catch (err) {
                                  setBrowserSessionNotice(formatBackendError(err));
                                } finally {
                                  setClearingBrowserSession(false);
                                }
                              }}
                            >
                              {clearingBrowserSession ? "Clearing…" : "Clear saved session"}
                            </ActionButton>
                          </div>
                        )}
                        {browserSessionNotice && (
                          <p className="field__hint">{browserSessionNotice}</p>
                        )}
                      </div>

                      <div className="safety-strip">
                        <ShieldCheck size={14} aria-hidden="true" />
                        <span>
                          {(() => {
                            const gated: string[] = [];
                            if (writeFilesMode !== "deny") gated.push("file writes");
                            if (updateMemoryMode !== "deny") gated.push("memory edits");
                            if (effectiveShellOn) {
                              gated.push(sandbox ? "Linux shell commands" : "shell commands");
                            }
                            if (gated.length === 0) {
                              return "All file writes, memory edits, and shell commands are currently disabled.";
                            }
                            const list =
                              gated.length === 1
                                ? gated[0]
                                : gated.length === 2
                                  ? `${gated[0]} or ${gated[1]}`
                                  : `${gated.slice(0, -1).join(", ")}, or ${gated[gated.length - 1]}`;
                            return `Bots ask for your approval before running ${list}.`;
                          })()}
                        </span>
                      </div>
                    </div>
                  )}
                </div>
              </div>

              <div className="inspector-block">
                <BotComputer
                  botId={bot.id}
                  sandbox={sandbox}
                  savedSandbox={Boolean(bot.config.permissions.sandbox)}
                  sandboxDesktop={sandboxDesktop}
                  savedSandboxDesktop={Boolean(bot.config.permissions.sandbox_desktop)}
                  sandboxAllowedDomains={sandboxAllowedDomains}
                  savedSandboxAllowedDomains={(bot.config.permissions.sandbox_allowed_domains ?? []).join(", ")}
                  provider={provider}
                  modelId={modelId}
                  executionTarget={executionTarget}
                  savedExecutionTarget={bot.config.execution_target}
                  daemonOnline={daemonStatus?.online}
                  syncing={executionTarget === "remote" && daemonSyncing}
                  configSyncVersion={configSyncVersion}
                  disabled={busy}
                  onSandboxChange={setSandbox}
                  onSandboxDesktopChange={setSandboxDesktop}
                  onSandboxAllowedDomainsChange={setSandboxAllowedDomains}
                  onExecutionTargetChange={setExecutionTarget}
                  onOpenDesktopPreview={onOpenDesktopPreview}
                />
              </div>

              <div className="inspector-block">
                <div className="inspector-block__heading">
                  <span className="inspector-block__title">Connectors</span>
                  <button type="button" className="inspector-manage" aria-label="Manage connectors" onClick={onOpenConnectors}>
                    Manage <ChevronRight size={13} aria-hidden="true" />
                  </button>
                </div>
                <BotConnectorsList
                  key={bot.id}
                  botId={bot.id}
                  isLocalTransport={
                    currentRouting?.interactive.status === "resolved" &&
                    currentRouting.interactive.route?.transport === "local"
                  }
                  onOpenConnectors={onOpenConnectors}
                />
              </div>

              <div className="inspector-block">
                <span className="inspector-block__title">Local brain</span>
                <div className="inspector-summary-group" aria-label="Bot brain files and schedules">
                  <button
                    type="button"
                    className="inspector-summary-row"
                    onClick={() => {
                      setLastFileTab("skill");
                      onTabChange("skill");
                    }}
                  >
                    <span className="inspector-summary-row__label">
                      <FileText size={14} aria-hidden="true" />
                      Instructions
                    </span>
                    <span className="inspector-summary-row__right">
                      <span className="inspector-summary-row__val inspector-summary-row__val--muted">
                        {skillSummary}
                      </span>
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    </span>
                  </button>

                  <button
                    type="button"
                    className="inspector-summary-row"
                    onClick={() => {
                      setLastFileTab("memory");
                      onTabChange("memory");
                    }}
                  >
                    <span className="inspector-summary-row__label">
                      <Brain size={14} aria-hidden="true" />
                      Memory
                    </span>
                    <span className="inspector-summary-row__right">
                      <span className="inspector-summary-row__val inspector-summary-row__val--muted">
                        {memorySummary}
                      </span>
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    </span>
                  </button>

                  <button
                    type="button"
                    className="inspector-summary-row"
                    onClick={() => selectPrimary("routines")}
                  >
                    <span className="inspector-summary-row__label">
                      <Clock size={14} aria-hidden="true" />
                      Routines
                    </span>
                    <span className="inspector-summary-row__right">
                      <span
                        className={`inspector-summary-row__val ${
                          executionTarget === "remote"
                            ? "inspector-summary-row__val--accent"
                            : "inspector-summary-row__val--muted"
                        }`}
                      >
                        {executionTarget === "remote"
                          ? enabledRoutinesCount > 0
                            ? `24/7 · ${enabledRoutinesCount} active`
                            : "24/7 Daemon"
                          : routines.length > 0
                            ? `Local · ${routines.length} saved`
                            : "Local"}
                      </span>
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    </span>
                  </button>
                </div>
              </div>

              {detailsDirty && (
                <div className="inspector__footer-bar inspector__footer-bar--sticky">
                  <ActionButton
                    type="button"
                    variant="ghost"
                    size="lg"
                    disabled={busy}
                    icon={<RotateCcw size={14} strokeWidth={1.5} />}
                    onClick={() => syncDetailsFromBot(bot)}
                  >
                    Reset
                  </ActionButton>

                  <ActionButton
                    type="submit"
                    variant="primary"
                    size="lg"
                    loading={busy}
                    disabled={!name.trim()}
                    icon={<Save size={14} strokeWidth={1.5} />}
                  >
                    {busy ? "Saving" : "Save changes"}
                  </ActionButton>
                </div>
              )}
            </>
          )}

          <div className="inspector-danger-footer">
            <button
              type="button"
              className={`inspector-delete-btn ${expandedGroup === "danger" ? "inspector-delete-btn--open" : ""}`}
              aria-expanded={expandedGroup === "danger"}
              onClick={() => toggleGroup("danger")}
            >
              <Trash2 size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>Delete bot</span>
            </button>
            {expandedGroup === "danger" && (
              <div className="inspector-section__body">
                <p className="danger-zone__desc">
                  Permanently removes <code>bots/{bot.id}/</code> including{" "}
                  <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
                </p>
                {!confirmDelete ? (
                  <ActionButton
                    type="button"
                    variant="destructive"
                    size="md"
                    disabled={busy}
                    icon={<Trash2 size={14} strokeWidth={1.5} />}
                    onClick={() => setConfirmDelete(true)}
                  >
                    Delete bot folder
                  </ActionButton>
                ) : (
                  <div className="danger-zone__actions">
                    <ActionButton
                      type="button"
                      variant="destructive"
                      size="md"
                      loading={busy}
                      icon={<Trash2 size={14} strokeWidth={1.5} />}
                      onClick={() => void onDeleteBot(bot.id)}
                    >
                      {busy ? "Deleting" : `Delete "${displayName}"`}
                    </ActionButton>
                    <ActionButton
                      type="button"
                      variant="ghost"
                      size="md"
                      disabled={busy}
                      onClick={() => setConfirmDelete(false)}
                    >
                      Cancel
                    </ActionButton>
                  </div>
                )}
              </div>
            )}
          </div>
        </form>
      )}

      {primarySection === "routines" && (
        <form
          id="inspector-panel-routines"
          role="tabpanel"
          aria-labelledby="inspector-primary-routines"
          className="inspector__body"
          onSubmit={handleSaveDetails}
          onKeyDown={handleFormKeyDown}
        >
          <div className="routine-directory">
            {bot.config?.execution_target === "local" && executionTarget === "local" && (
              <>
                <GmailWatcher key={`gmail-${bot.id}`} bot={bot.id} onOpenConnectors={onOpenConnectors} />
                <FolderWatcher key={`folder-${bot.id}`} bot={bot.id} />
                <DailyCheckIn key={`check-in-${bot.id}`} bot={bot.id} />
              </>
            )}
            <GitHubWorkflow key={bot.id} bot={bot.id} view="routines" />
          </div>
          {!bot.config ? (
            <p className="field__hint">
              Repair <code>config.json</code> in the Files tab before managing routines.
            </p>
          ) : (
            <>
              <div className="field">
                <div className="section-heading-row">
                  <span className="field__label" id="inspector-target-label">
                    Execution Mode
                  </span>
                  <span className="routine-daemon-state">
                    <span>{executionTarget === "local" ? "Desktop" : daemonStatus?.online ? "Daemon Online" : "Daemon Offline"}</span>
                  </span>
                </div>
                <SegmentedControl<ExecutionTarget>
                  aria-labelledby="inspector-target-label"
                  variant="tray"
                  size="md"
                  fullWidth
                  value={executionTarget}
                  onChange={setExecutionTarget}
                  options={[
                    {
                      value: "local",
                      label: "Local",
                      icon: <Laptop size={14} strokeWidth={1.5} aria-hidden="true" />,
                    },
                    {
                      value: "remote",
                      label: "24/7 Daemon",
                      icon: <Server size={14} strokeWidth={1.5} aria-hidden="true" />,
                    },
                  ]}
                />
              </div>

              <div className="local-schedule-notice" role="status">
                {runtime?.error ? (
                  <span>{runtime.error}</span>
                ) : executionTarget === "local" && runtime?.needs_activation ? (
                  <>
                    <span>These saved schedules were inactive. Activate them to run automatically while WiskBot is open.</span>
                    <ActionButton type="button" variant="secondary" size="sm"
                      disabled={busy || detailsDirty}
                      onClick={() => void onRoutineControl(bot.id)}>
                      Activate
                    </ActionButton>
                  </>
                ) : (
                  <span>{executionTarget === "local"
                    ? "Schedules run while WiskBot Desktop is open."
                    : "Schedules run while the daemon is online, even when Desktop is closed."}</span>
                )}
              </div>

              <div className="schedule-toggles">
                <div className="schedule-toggle-row">
                  <Switch
                    placement="end"
                    size="sm"
                    label="Enable scheduled runs"
                    description="Run recurring tasks on a schedule"
                    checked={scheduleEnabled}
                    onChange={(e) => setScheduleEnabled(e.target.checked)}
                  />
                </div>
                <div className="schedule-toggle-row">
                  <Switch
                    placement="end"
                    size="sm"
                    label="Catch up missed runs"
                    description="Run the latest missed occurrence from the past 7 days"
                    checked={catchUpMissed}
                    disabled={!scheduleEnabled}
                    onChange={(e) => setCatchUpMissed(e.target.checked)}
                  />
                </div>
              </div>

              <div className="routine-list">
                {routines.length === 0 ? (
                  <p className="routine-empty-copy">
                    Routines are recurring tasks this bot runs on a schedule. Gated write or shell
                    actions pause safely for your approval.
                  </p>
                ) : (
                  routines.map((routine) => {
                    const progress = runtime?.routines[routine.id];
                    const liveRoutine = daemonBotInfo?.routines.find((r) => r.id === routine.id);
                    const diskRoutine = bot.config?.schedule.routines.find(
                      (r) => r.id === routine.id,
                    );
                    const isSavedUnchanged = Boolean(
                      diskRoutine &&
                        diskRoutine.name === routine.name &&
                        diskRoutine.cron === routine.cron &&
                        diskRoutine.prompt === routine.prompt &&
                        diskRoutine.enabled === routine.enabled,
                    );
                    const routineKey = `${bot.id}:${routine.id}`;
                    const isRunning = progress?.status === "running";
                    const submitting = Boolean(runningRoutines[routineKey]);
                    const available = executionTarget === "local" ? isTauriRuntime() : daemonStatus?.online;
                    const botHasActiveRun = Object.entries(runningRoutines).some(
                      ([k, active]) => active && k.startsWith(`${bot.id}:`),
                    ) || Object.values(runtime?.routines ?? {}).some((p) => p.status === "running");
                    const last = progress?.last_completed_at ?? liveRoutine?.last_run_at ?? routine.last_run_at;
                    const next = progress ? progress.retry_after ?? progress.next_run_at : liveRoutine?.next_run_at;
                    const metaText = `Last completed: ${formatShortTimestamp(last)}${next
                      ? ` · ${progress?.retry_after ? "Retry" : "Next"}: ${formatShortTimestamp(next)}` : ""}`;
                    const paused = progress?.status === "awaiting_approval";
                    const statusLabel = progress?.status === "idle" || !progress
                      ? scheduleEnabled && routine.enabled && !runtime?.needs_activation ? "Scheduled" : "Inactive"
                      : paused ? "Awaiting approval"
                      : progress.status.charAt(0).toUpperCase() + progress.status.slice(1);

                    return (
                      <div key={routine.id} className="routine-item">
                        <div className="routine-item__top">
                          <div className="routine-item__switch" title={routine.name}>
                            <Switch
                              size="sm"
                              label={routine.name}
                              checked={routine.enabled}
                              onChange={(e) => {
                                const checked = e.target.checked;
                                setRoutines((prev) =>
                                  prev.map((r) =>
                                    r.id === routine.id ? { ...r, enabled: checked } : r,
                                  ),
                                );
                              }}
                            />
                          </div>
                          <div className="routine-item__badges">
                            {!isSavedUnchanged && <span>Unsaved</span>}
                            <code className="routine-item__cron">{routine.cron}</code>
                          </div>
                        </div>

                        <p className="routine-item__prompt">{routine.prompt}</p>

                        <div className="routine-item__status" role="status">
                          {statusLabel}{progress?.last_error && ` · ${progress.last_error}`}
                        </div>
                        <div className="routine-item__footer">
                          <span className="routine-item__meta" title={metaText}>
                            <Clock size={11} aria-hidden="true" className="routine-item__clock" />
                            <span className="routine-item__meta-text">{metaText}</span>
                          </span>

                          <div className="routine-item__actions">
                            {isRunning ? (
                              <ActionButton type="button" variant="secondary" size="sm" disabled={!available}
                                onClick={() => void onRoutineControl(bot.id, routine.id)}>
                                Cancel
                              </ActionButton>
                            ) : available && isSavedUnchanged && !paused && (
                              <ActionButton
                                type="button"
                                variant="secondary"
                                size="sm"
                                loading={submitting}
                                disabled={busy || detailsDirty || botHasActiveRun || !!runtime?.error ||
                                  progress?.status === "queued" || !!progress?.retry_after}
                                icon={<Play size={12} strokeWidth={1.5} />}
                                title={detailsDirty ? "Save changes first" : "Run now without changing the schedule"}
                                onClick={() => void onTriggerRoutine(bot.id, routine.id)}
                              >
                                Run now
                              </ActionButton>
                            )}
                            <ActionButton
                              type="button"
                              variant="ghost"
                              size="sm"
                              icon={<Trash2 size={13} strokeWidth={1.5} />}
                              aria-label={`Remove schedule ${routine.name}`}
                              title="Remove schedule"
                              onClick={() =>
                                setRoutines((prev) => prev.filter((r) => r.id !== routine.id))
                              }
                            />
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}

                {!addingRoutine ? (
                  <ActionButton
                    type="button"
                    variant="secondary"
                    size="lg"
                    className="w-full"
                    icon={<Plus size={14} strokeWidth={1.5} />}
                    onClick={() => setAddingRoutine(true)}
                  >
                    New routine
                  </ActionButton>
                ) : (
                  <div
                    className="routine-builder"
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        e.preventDefault();
                        scheduleCheckSeqRef.current += 1;
                        setAddingRoutine(false);
                        setScheduleCheck(null);
                        setValidatingSchedule(false);
                      }
                    }}
                  >
                    <div className="field">
                      <label className="field__label" htmlFor="new-routine-name">
                        Name
                      </label>
                      <Input
                        id="new-routine-name"
                        value={newRoutineName}
                        onChange={(e) => setNewRoutineName(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            handleAddRoutine();
                          }
                        }}
                        placeholder="e.g. Morning Workspace Digest"
                      />
                    </div>

                    <div className="field">
                      <label className="field__label" htmlFor="new-routine-cron">
                        Schedule (UTC)
                      </label>
                      <div className="preset-chip-row" role="group" aria-label="Schedule presets">
                        {SCHEDULE_PRESETS.map((preset) => {
                          const active = newRoutineCron.trim() === preset.expr;
                          return (
                            <button
                              key={preset.expr}
                              type="button"
                              aria-pressed={active}
                              className={`preset-chip ${active ? "preset-chip--active" : ""}`}
                              onClick={() => setNewRoutineCron(preset.expr)}
                            >
                              {preset.label}
                            </button>
                          );
                        })}
                      </div>
                      <Input
                        id="new-routine-cron"
                        value={newRoutineCron}
                        aria-invalid={Boolean(scheduleCheck && !scheduleCheck.valid)}
                        aria-describedby="new-routine-cron-hint"
                        onChange={(e) => setNewRoutineCron(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            handleAddRoutine();
                          }
                        }}
                        placeholder="@every 30m or 0 9 * * *"
                      />
                      <span
                        id="new-routine-cron-hint"
                        role={scheduleCheck && !scheduleCheck.valid ? "alert" : "status"}
                        aria-live="polite"
                        className={`field__hint ${
                          scheduleCheck
                            ? scheduleCheck.valid
                              ? "field__hint--ok"
                              : "field__hint--error"
                            : ""
                        }`}
                      >
                        {validatingSchedule
                          ? "Validating schedule..."
                          : scheduleCheck
                            ? scheduleCheck.valid
                              ? `${scheduleCheck.description}${
                                  scheduleCheck.next_run_at
                                    ? ` · Next: ${formatShortTimestamp(scheduleCheck.next_run_at)}`
                                    : ""
                                }`
                              : scheduleCheck.error
                            : "Use @every 15m, @every 1h, @daily, or 5-field UTC cron."}
                      </span>
                    </div>

                    <div className="field">
                      <label className="field__label" htmlFor="new-routine-prompt">
                        Prompt
                      </label>
                      <Textarea
                        id="new-routine-prompt"
                        value={newRoutinePrompt}
                        onChange={(e) => setNewRoutinePrompt(e.target.value)}
                        placeholder="Summarize recent workspace changes and note action items."
                      />
                    </div>

                    <div className="routine-builder__actions">
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="md"
                        onClick={() => {
                          scheduleCheckSeqRef.current += 1;
                          setAddingRoutine(false);
                          setScheduleCheck(null);
                          setValidatingSchedule(false);
                        }}
                      >
                        Cancel
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="primary"
                        size="md"
                        loading={validatingSchedule}
                        disabled={
                          !newRoutineName.trim() ||
                          !newRoutineCron.trim() ||
                          !newRoutinePrompt.trim() ||
                          Boolean(scheduleCheck && !scheduleCheck.valid)
                        }
                        onClick={handleAddRoutine}
                      >
                        Add to draft
                      </ActionButton>
                    </div>
                  </div>
                )}
              </div>

              {detailsDirty && (
                <div className="inspector__footer-bar inspector__footer-bar--sticky">
                  <ActionButton
                    type="button"
                    variant="ghost"
                    size="lg"
                    disabled={busy}
                    icon={<RotateCcw size={14} strokeWidth={1.5} />}
                    onClick={() => syncDetailsFromBot(bot)}
                  >
                    Reset
                  </ActionButton>
                  <ActionButton
                    type="submit"
                    variant="primary"
                    size="lg"
                    loading={busy}
                    disabled={!name.trim()}
                    icon={<Save size={14} strokeWidth={1.5} />}
                  >
                    {busy ? "Saving" : "Save schedules"}
                  </ActionButton>
                </div>
              )}
            </>
          )}
        </form>
      )}

      {primarySection === "files" && (
        <div
          id="inspector-panel-files"
          role="tabpanel"
          aria-labelledby="inspector-primary-files"
          className="inspector__files-wrap"
        >
          <div className="inspector__subtabs-bar" role="tablist" aria-label="Bot disk files">
            {FILE_SUBTABS.map((fileTab) => {
              const active = activeFileTab === fileTab.id;
              const dirty =
                fileTab.id === "skill"
                  ? skillDirty
                  : fileTab.id === "memory"
                    ? memoryDirty
                    : rawConfigDirty;
              return (
                <button
                  key={fileTab.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  className={`inspector-pill inspector-pill--sm ${active ? "inspector-pill--active" : ""}`}
                  onClick={() => {
                    setLastFileTab(fileTab.id);
                    onTabChange(fileTab.id);
                  }}
                >
                  <span>{fileTab.label}</span>
                  {dirty && <span role="img" aria-label="Unsaved changes">*</span>}
                </button>
              );
            })}
          </div>

          {activeFileTab === "skill" && (
            <div className="inspector__editor-pane">
              {!bot.has_skill_md && (
                <div className="banner banner--warning" role="status">
                  <div className="banner__content">
                    <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                    <p className="banner__text">
                      <code>SKILL.md</code> is missing on disk. Saving will create it.
                    </p>
                  </div>
                </div>
              )}
              <div className="editor-meta">
                <span>Persona &amp; instructions</span>
                <span>{skillDraft.length} chars</span>
              </div>
              <textarea
                className="code-editor"
                aria-label="SKILL.md editor"
                value={skillDraft}
                onChange={(e) => setSkillDraft(e.target.value)}
                onKeyDown={(e) =>
                  handleEditorKeyDown(e, () => {
                    if ((skillDirty || !bot.has_skill_md) && !busy) {
                      void onSaveSkill(bot.id, skillDraft);
                    }
                  })
                }
                spellCheck={false}
              />
              <div className="inspector__footer-bar">
                <ActionButton
                  type="button"
                  variant="ghost"
                  size="lg"
                  disabled={!skillDirty || busy}
                  icon={<RotateCcw size={14} strokeWidth={1.5} />}
                  onClick={() => setSkillDraft(normalizeEol(bot.skill_md))}
                >
                  Revert
                </ActionButton>
                <ActionButton
                  type="button"
                  variant="primary"
                  size="lg"
                  loading={busy}
                  disabled={!skillDirty && bot.has_skill_md}
                  icon={<Save size={14} strokeWidth={1.5} />}
                  onClick={() => void onSaveSkill(bot.id, skillDraft)}
                >
                  {busy ? "Saving" : "Save SKILL.md"}
                </ActionButton>
              </div>
            </div>
          )}

          {activeFileTab === "memory" && (
            <div className="inspector__editor-pane">
              {!bot.has_memory_md && (
                <div className="banner banner--warning" role="status">
                  <div className="banner__content">
                    <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                    <p className="banner__text">
                      <code>MEMORY.md</code> is missing on disk. Saving will create it.
                    </p>
                  </div>
                </div>
              )}
              <div className="editor-meta">
                <span>Persistent local memory</span>
                <span>{memoryDraft.length} chars</span>
              </div>
              <textarea
                className="code-editor"
                aria-label="MEMORY.md editor"
                value={memoryDraft}
                onChange={(e) => setMemoryDraft(e.target.value)}
                onKeyDown={(e) =>
                  handleEditorKeyDown(e, () => {
                    if ((memoryDirty || !bot.has_memory_md) && !busy) {
                      void onSaveMemory(bot.id, memoryDraft);
                    }
                  })
                }
                spellCheck={false}
              />
              <div className="inspector__footer-bar">
                <ActionButton
                  type="button"
                  variant="ghost"
                  size="lg"
                  disabled={!memoryDirty || busy}
                  icon={<RotateCcw size={14} strokeWidth={1.5} />}
                  onClick={() => setMemoryDraft(normalizeEol(bot.memory_md))}
                >
                  Revert
                </ActionButton>
                <ActionButton
                  type="button"
                  variant="primary"
                  size="lg"
                  loading={busy}
                  disabled={!memoryDirty && bot.has_memory_md}
                  icon={<Save size={14} strokeWidth={1.5} />}
                  onClick={() => void onSaveMemory(bot.id, memoryDraft)}
                >
                  {busy ? "Saving" : "Save MEMORY.md"}
                </ActionButton>
              </div>
            </div>
          )}

          {activeFileTab === "config" && (
            <div className="inspector__editor-pane">
              {rawConfigError && (
                <div className="banner banner--error" role="alert">
                  <div className="banner__content">
                    <AlertTriangle size={14} aria-hidden="true" className="banner__icon" />
                    <p className="banner__text">{rawConfigError}</p>
                  </div>
                </div>
              )}
              <div className="editor-meta">
                <span>Raw bot configuration</span>
                <span>{rawConfigDraft.length} chars</span>
              </div>
              <textarea
                className="code-editor"
                aria-label="config.json raw editor"
                value={rawConfigDraft}
                onChange={(e) => setRawConfigDraft(e.target.value)}
                onKeyDown={(e) =>
                  handleEditorKeyDown(e, () => {
                    if (rawConfigDirty && !busy) void onSaveRawConfig(bot.id, rawConfigDraft);
                  })
                }
                spellCheck={false}
              />
              <div className="inspector__footer-bar">
                <ActionButton
                  type="button"
                  variant="ghost"
                  size="lg"
                  disabled={!rawConfigDirty || busy}
                  icon={<RotateCcw size={14} strokeWidth={1.5} />}
                  onClick={() => setRawConfigDraft(normalizeEol(bot.raw_config))}
                >
                  Revert
                </ActionButton>
                <ActionButton
                  type="button"
                  variant="primary"
                  size="lg"
                  loading={busy}
                  disabled={!rawConfigDirty}
                  icon={<Save size={14} strokeWidth={1.5} />}
                  onClick={() => void onSaveRawConfig(bot.id, rawConfigDraft)}
                >
                  {busy ? "Validating" : "Validate & save"}
                </ActionButton>
              </div>
            </div>
          )}
        </div>
      )}
    </aside>
  );
}
