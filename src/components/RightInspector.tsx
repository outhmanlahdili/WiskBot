import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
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
  validateScheduleExpression,
  verifyDirectoryPath,
} from "../api/bots";
import { AVATAR_OPTIONS } from "../assets/avatars";
import type {
  BotDetails,
  DaemonStatusResponse,
  DirectoryCheckResult,
  ExecutionTarget,
  InspectorTab,
  PermissionMode,
  RoutineConfig,
  ScheduleValidationResult,
  UpdateBotConfigRequest,
} from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { EntityChip } from "@/components/atoms/EntityChip";
import { Badge } from "@/components/ui/badge-clean";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Separator } from "@/components/ui/separator";
import { Textarea } from "@/components/ui/textarea";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

const PRESET_PROVIDERS = [
  { value: "ollama", label: "Ollama (Local)" },
  { value: "lmstudio", label: "LM Studio (Local)" },
  { value: "google_ai_studio", label: "Google AI Studio" },
  { value: "groq", label: "Groq" },
  { value: "openrouter", label: "OpenRouter" },
];

const SCHEDULE_PRESETS = [
  { label: "15m", expr: "@every 15m" },
  { label: "1h", expr: "@every 1h" },
  { label: "Daily 09:00", expr: "0 9 * * *" },
  { label: "Weekdays 09:00", expr: "0 9 * * 1-5" },
];

type PrimarySection = "details" | "routines" | "files";
type FileSubTab = "skill" | "memory" | "config";
type EditGroup = "identity" | "model" | "workspace" | "danger" | null;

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
  bot: BotDetails | null;
  reloadVersion: number;
  configSyncVersion: number;
  memorySyncVersion: number;
  activeTab: InspectorTab;
  busy: boolean;
  rawConfigError: string | null;
  daemonStatus: DaemonStatusResponse | null;
  runningRoutines: Record<string, boolean>;
  onClose: () => void;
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
  bot,
  reloadVersion,
  configSyncVersion,
  memorySyncVersion,
  activeTab,
  busy,
  rawConfigError,
  daemonStatus,
  runningRoutines,
  onClose,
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
  const [expandedGroup, setExpandedGroup] = useState<EditGroup>("workspace");

  const [name, setName] = useState("");
  const [role, setRole] = useState("");
  const [description, setDescription] = useState("");
  const [avatarId, setAvatarId] = useState("wisk");
  const [executionTarget, setExecutionTarget] = useState<ExecutionTarget>("local");
  const [provider, setProvider] = useState("ollama");
  const [modelId, setModelId] = useState("llama3.2");
  const [baseUrl, setBaseUrl] = useState("http://localhost:11434");
  const [contextWindow, setContextWindow] = useState("8192");
  const [allowedRoot, setAllowedRoot] = useState("");
  const [readFiles, setReadFiles] = useState(true);
  const [updateMemoryMode, setUpdateMemoryMode] = useState<PermissionMode>("ask");
  const [dirCheck, setDirCheck] = useState<DirectoryCheckResult | null>(null);
  const [checkingDir, setCheckingDir] = useState(false);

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
  const avatarBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // Track external jumps to `skill` / `memory` / `config` tabs.
  useEffect(() => {
    if (activeTab === "skill" || activeTab === "memory" || activeTab === "config") {
      setLastFileTab(activeTab);
      setRoutinesActive(false);
    }
  }, [activeTab]);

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
    setProvider(cfg?.model.provider ?? "ollama");
    setModelId(cfg?.model.model_id ?? "llama3.2");
    setBaseUrl(cfg?.model.base_url ?? "");
    setContextWindow(String(cfg?.model.context_window ?? 8192));
    setAllowedRoot(cfg?.permissions.allowed_root ?? "");
    setReadFiles(cfg?.permissions.read_files ?? true);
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
      provider !== cfg.model.provider ||
      modelId !== cfg.model.model_id ||
      baseUrl !== (cfg.model.base_url ?? "") ||
      contextWindow !== String(cfg.model.context_window ?? 8192) ||
      allowedRoot !== (cfg.permissions.allowed_root ?? "") ||
      readFiles !== cfg.permissions.read_files ||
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
    provider,
    modelId,
    baseUrl,
    contextWindow,
    allowedRoot,
    readFiles,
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
    onDirtyChange(anyDirty);
  }, [anyDirty, onDirtyChange]);

  const isCustomProvider = useMemo(
    () => provider.trim().length > 0 && !PRESET_PROVIDERS.some((p) => p.value === provider),
    [provider],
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
        provider: provider.trim() || "ollama",
        model_id: modelId.trim() || "llama3.2",
        base_url: baseUrl.trim() ? baseUrl.trim() : null,
        context_window: clampedCtx,
      },
      permissions: {
        ...bot.config.permissions,
        allowed_root: allowedRoot.trim() ? allowedRoot.trim() : null,
        read_files: readFiles,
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

  function handleAvatarKeyDown(e: React.KeyboardEvent<HTMLButtonElement>, index: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (index + 1) % AVATAR_OPTIONS.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (index - 1 + AVATAR_OPTIONS.length) % AVATAR_OPTIONS.length;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      setAvatarId(AVATAR_OPTIONS[nextIdx].id);
      avatarBtnRefs.current[nextIdx]?.focus();
    }
  }

  function toggleGroup(group: Exclude<EditGroup, null>) {
    setExpandedGroup((prev) => (prev === group ? null : group));
  }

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
                onClick={onClose}
                aria-label="Close inspector"
              >
                <X aria-hidden="true" />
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
  const workspaceSummary = allowedRoot.trim() ? folderBasename(allowedRoot) : "None";
  const permissionSummary = readFiles ? "Auto-read · Ask writes" : "Ask all";

  return (
    <aside className="inspector" aria-label="Bot inspector">
      <header className="inspector__profile">
        <div className="inspector__profile-actions">
          {anyDirty && (
            <Badge tone="warning" dot title="Unsaved changes">
              Unsaved
            </Badge>
          )}
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                onClick={onClose}
                aria-label="Close inspector"
              >
                <X size={16} strokeWidth={1.5} aria-hidden="true" />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Close inspector (Ctrl+\)</TooltipContent>
          </Tooltip>
        </div>

        <BotAvatar avatarId={avatarId} name={displayName} size="lg" decorative />
        <h2 className="inspector__profile-name">{displayName}</h2>
        <p className="inspector__profile-role">{role || "Local assistant"}</p>
        <EntityChip name={`bots/${bot.id}/`} monogram="/" color="var(--brand-forest)" />
      </header>

      <div className="inspector__tabs-bar">
        <SegmentedControl<PrimarySection>
          aria-label="Inspector sections"
          kind="tabs"
          variant="underline"
          size="sm"
          fullWidth
          value={primarySection}
          onChange={selectPrimary}
          options={[
            {
              value: "details",
              label: detailsDirty ? "Details ·" : "Details",
              controls: "inspector-panel-details",
            },
            {
              value: "routines",
              label: builderDirty ? "Routines ·" : "Routines",
              count: enabledRoutinesCount > 0 ? enabledRoutinesCount : undefined,
              controls: "inspector-panel-routines",
            },
            {
              value: "files",
              label: filesDirty ? "Files ·" : "Files",
              controls: "inspector-panel-files",
            },
          ]}
        />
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
              <Button
                type="button"
                variant="outline" size="sm"
                onClick={() => {
                  setLastFileTab("config");
                  onTabChange("config");
                }}
              >
                Open config.json
              </Button>
            </div>
          ) : (
            <>
              <div className="inspector-summary-group" aria-label="Bot summary">
                <button
                  type="button"
                  className="inspector-summary-row"
                  aria-expanded={expandedGroup === "identity"}
                  onClick={() => toggleGroup("identity")}
                >
                  <span className="inspector-summary-row__label">Name &amp; role</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val">{role || "Assistant"}</span>
                    {expandedGroup === "identity" ? (
                      <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                    ) : (
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    )}
                  </span>
                </button>

                <button
                  type="button"
                  className="inspector-summary-row"
                  aria-expanded={expandedGroup === "model"}
                  onClick={() => toggleGroup("model")}
                >
                  <span className="inspector-summary-row__label">Model</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val inspector-summary-row__val--mono">
                      {modelId}
                    </span>
                    {expandedGroup === "model" ? (
                      <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                    ) : (
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    )}
                  </span>
                </button>

                <button
                  type="button"
                  className="inspector-summary-row"
                  aria-expanded={expandedGroup === "workspace"}
                  onClick={() => toggleGroup("workspace")}
                >
                  <span className="inspector-summary-row__label">Workspace folder</span>
                  <span className="inspector-summary-row__right">
                    <span
                      className={`inspector-summary-row__val ${
                        allowedRoot.trim() ? "" : "inspector-summary-row__val--muted"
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

                <button
                  type="button"
                  className="inspector-summary-row"
                  aria-expanded={expandedGroup === "workspace"}
                  onClick={() => toggleGroup("workspace")}
                >
                  <span className="inspector-summary-row__label">Permissions</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val">{permissionSummary}</span>
                    {expandedGroup === "workspace" ? (
                      <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                    ) : (
                      <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
                    )}
                  </span>
                </button>
              </div>

              <div className="inspector-summary-group" aria-label="Bot brain files and schedules">
                <button
                  type="button"
                  className="inspector-summary-row"
                  onClick={() => {
                    setLastFileTab("skill");
                    onTabChange("skill");
                  }}
                >
                  <span className="inspector-summary-row__label">Instructions (SKILL.md)</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val inspector-summary-row__val--muted">
                      {skillSummary}
                    </span>
                    <ChevronRight size={13} aria-hidden="true" />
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
                  <span className="inspector-summary-row__label">What it remembers</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val inspector-summary-row__val--muted">
                      {memorySummary}
                    </span>
                    <ChevronRight size={13} aria-hidden="true" />
                  </span>
                </button>

                <button
                  type="button"
                  className="inspector-summary-row"
                  onClick={() => selectPrimary("routines")}
                >
                  <span className="inspector-summary-row__label">Routines &amp; 24/7</span>
                  <span className="inspector-summary-row__right">
                    <span className="inspector-summary-row__val inspector-summary-row__val--muted">
                      {executionTarget === "remote"
                        ? enabledRoutinesCount > 0
                          ? `24/7 · ${enabledRoutinesCount} active`
                          : "24/7 Daemon"
                        : routines.length > 0
                          ? `Local · ${routines.length} saved`
                          : "Local"}
                    </span>
                    <ChevronRight size={13} aria-hidden="true" />
                  </span>
                </button>
              </div>

              {/* Active inline editor — opened from the summary rows above (no duplicate accordion clutter) */}
              {expandedGroup === "workspace" && (
                <div className="inspector-section">
                  <button
                    type="button"
                    className="inspector-section__toggle"
                    aria-expanded="true"
                    onClick={() => toggleGroup("workspace")}
                  >
                    <span>Workspace &amp; Tool Safety</span>
                    <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                  </button>
                  <div className="inspector-section__body">
                    <div className="field">
                      <label className="field__label" htmlFor="bot-workspace-input">
                        Allowed Workspace Folder
                      </label>
                      <div className="key-input-row">
                        <Input
                          id="bot-workspace-input"
                          value={allowedRoot}
                          onChange={(e) => {
                            verifyReqRef.current += 1;
                            setAllowedRoot(e.target.value);
                            setDirCheck(null);
                          }}
                          placeholder="e.g. C:\Users\you\Projects\my-app"
                        />
                        <Button
                          type="button"
                          variant="outline" size="sm"
                          disabled={checkingDir || !allowedRoot.trim()}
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
                          <FolderOpen size={12} aria-hidden="true" />
                          <span>{checkingDir ? "..." : "Verify"}</span>
                        </Button>
                      </div>
                      {dirCheck ? (
                        <span
                          className={`field__hint ${
                            dirCheck.valid ? "field__hint--ok" : "field__hint--error"
                          }`}
                        >
                          {dirCheck.valid
                            ? detailsDirty
                              ? "Valid folder — click Save Changes to apply."
                              : "Valid folder ready for scoped tools."
                            : dirCheck.message}
                        </span>
                      ) : (
                        <span className="field__hint">
                          File and shell tools stay confined to this folder. Leave blank to disable.
                        </span>
                      )}
                    </div>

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
                          value={updateMemoryMode}
                          onValueChange={(v) => setUpdateMemoryMode(v as PermissionMode)}
                        >
                          <SelectTrigger id="bot-memory-policy" className="w-full">
                            <SelectValue />
                          </SelectTrigger>
                          <SelectContent>
                            <SelectItem value="ask">Ask first</SelectItem>
                            <SelectItem value="allow">Auto-allow</SelectItem>
                            <SelectItem value="deny">Deny</SelectItem>
                          </SelectContent>
                        </Select>
                      </div>
                    </div>

                    <div className="safety-strip">
                      <ShieldCheck size={14} aria-hidden="true" />
                      <span>
                        <strong>Write files</strong> and <strong>Shell commands</strong> always
                        require explicit approval.
                      </span>
                    </div>
                  </div>
                </div>
              )}

              {expandedGroup === "model" && (
                <div className="inspector-section">
                  <button
                    type="button"
                    className="inspector-section__toggle"
                    aria-expanded="true"
                    onClick={() => toggleGroup("model")}
                  >
                    <span>Model Routing</span>
                    <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                  </button>
                  <div className="inspector-section__body">
                    <div className="field-row">
                      <div className="field">
                        <label className="field__label" htmlFor="bot-provider-select">
                          Provider
                        </label>
                        <Select value={provider} onValueChange={setProvider}>
                          <SelectTrigger id="bot-provider-select" className="w-full">
                            <SelectValue />
                          </SelectTrigger>
                          <SelectContent>
                            {PRESET_PROVIDERS.map((opt) => (
                              <SelectItem key={opt.value} value={opt.value}>
                                {opt.label}
                              </SelectItem>
                            ))}
                            {isCustomProvider && (
                              <SelectItem value={provider}>{provider} (Custom)</SelectItem>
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
                          onChange={(e) => setModelId(e.target.value)}
                          placeholder="llama3.2"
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
                          onChange={(e) => setBaseUrl(e.target.value)}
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
                  </div>
                </div>
              )}

              {expandedGroup === "identity" && (
                <div className="inspector-section">
                  <button
                    type="button"
                    className="inspector-section__toggle"
                    aria-expanded="true"
                    onClick={() => toggleGroup("identity")}
                  >
                    <span>Identity &amp; Avatar</span>
                    <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
                  </button>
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
                      <span className="field__label">Avatar</span>
                      <div className="avatar-picker" role="radiogroup" aria-label="Select bot avatar">
                        {AVATAR_OPTIONS.map((opt, idx) => {
                          const selected = avatarId === opt.id;
                          return (
                            <button
                              key={opt.id}
                              ref={(el) => {
                                avatarBtnRefs.current[idx] = el;
                              }}
                              type="button"
                              role="radio"
                              aria-checked={selected}
                              aria-label={opt.label}
                              tabIndex={
                                selected ||
                                (!AVATAR_OPTIONS.some((a) => a.id === avatarId) && idx === 0)
                                  ? 0
                                  : -1
                              }
                              title={opt.label}
                              className={`avatar-option ${
                                selected ? "avatar-option--selected" : ""
                              }`}
                              onClick={() => setAvatarId(opt.id)}
                              onKeyDown={(e) => handleAvatarKeyDown(e, idx)}
                            >
                              <BotAvatar avatarId={opt.id} name={opt.label} size="sm" decorative />
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  </div>
                </div>
              )}

              {detailsDirty && (
                <div className="inspector__footer-bar inspector__footer-bar--sticky">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={() => syncDetailsFromBot(bot)}
                  >
                    <RotateCcw size={13} aria-hidden="true" />
                    <span>Reset</span>
                  </Button>

                  <Button
                    type="submit"
                    disabled={busy || !name.trim()}
                  >
                    <Save size={13} aria-hidden="true" />
                    <span>{busy ? "Saving..." : "Save Changes"}</span>
                  </Button>
                </div>
              )}
            </>
          )}

          <Separator className="my-1" />

          <div className="inspector-section inspector-section--danger">
            <button
              type="button"
              className="inspector-section__toggle inspector-section__toggle--danger"
              aria-expanded={expandedGroup === "danger"}
              onClick={() => toggleGroup("danger")}
            >
              <span>Delete Bot</span>
              {expandedGroup === "danger" ? (
                <ChevronDown size={14} aria-hidden="true" />
              ) : (
                <ChevronRight size={14} aria-hidden="true" />
              )}
            </button>
            {expandedGroup === "danger" && (
              <div className="inspector-section__body">
                <p className="danger-zone__desc">
                  Permanently removes <code>bots/{bot.id}/</code> including{" "}
                  <code>config.json</code>, <code>SKILL.md</code>, and <code>MEMORY.md</code>.
                </p>
                {!confirmDelete ? (
                  <Button
                    type="button"
                    variant="outline" size="sm" className="border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
                    disabled={busy}
                    onClick={() => setConfirmDelete(true)}
                  >
                    <Trash2 size={13} aria-hidden="true" />
                    <span>Delete Bot Folder</span>
                  </Button>
                ) : (
                  <div className="danger-zone__actions">
                    <Button
                      type="button"
                      variant="outline" size="sm" className="border-destructive/40 text-destructive hover:bg-destructive/10 hover:text-destructive"
                      disabled={busy}
                      onClick={() => void onDeleteBot(bot.id)}
                    >
                      <Trash2 size={13} aria-hidden="true" />
                      <span>{busy ? "Deleting..." : `Confirm Delete "${displayName}"`}</span>
                    </Button>
                    <Button
                      type="button"
                      variant="outline" size="sm"
                      disabled={busy}
                      onClick={() => setConfirmDelete(false)}
                    >
                      Cancel
                    </Button>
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
                    <span
                      className={`status-dot ${daemonStatus?.online ? "" : "status-dot--muted"}`}
                      aria-hidden="true"
                    />
                    <span>{daemonStatus?.online ? "Daemon Online" : "Daemon Offline"}</span>
                  </span>
                </div>
                <div className="segmented" role="group" aria-labelledby="inspector-target-label">
                  <button
                    type="button"
                    aria-pressed={executionTarget === "local"}
                    className={`segmented__btn ${
                      executionTarget === "local" ? "segmented__btn--active" : ""
                    }`}
                    onClick={() => setExecutionTarget("local")}
                  >
                    <Laptop size={13} aria-hidden="true" />
                    <span>Local</span>
                  </button>
                  <button
                    type="button"
                    aria-pressed={executionTarget === "remote"}
                    className={`segmented__btn ${
                      executionTarget === "remote" ? "segmented__btn--active" : ""
                    }`}
                    onClick={() => setExecutionTarget("remote")}
                  >
                    <Server size={13} aria-hidden="true" />
                    <span>24/7 Daemon</span>
                  </button>
                </div>
              </div>

              {routines.length > 0 && executionTarget === "local" && (
                <div className="local-schedule-notice" role="status">
                  <span>Switch to 24/7 Daemon mode so schedules run automatically.</span>
                  <Button
                    type="button"
                    variant="outline" size="sm"
                    onClick={() => setExecutionTarget("remote")}
                  >
                    Switch to 24/7
                  </Button>
                </div>
              )}

              <div className="schedule-toggles">
                <label className="checkbox-row">
                  <Switch
                    checked={scheduleEnabled}
                    onCheckedChange={setScheduleEnabled}
                  />
                  <span>Enable scheduled runs</span>
                </label>
                <label className={`checkbox-row ${!scheduleEnabled ? "checkbox-row--muted" : ""}`}>
                  <Switch
                    checked={catchUpMissed}
                    disabled={!scheduleEnabled}
                    onCheckedChange={setCatchUpMissed}
                  />
                  <span>Catch up missed runs on wake</span>
                </label>
              </div>

              <div className="routine-list">
                {routines.length === 0 ? (
                  <p className="routine-empty-copy">
                    Routines are recurring tasks this bot runs on a schedule. Gated write or shell
                    actions pause safely for your approval.
                  </p>
                ) : (
                  routines.map((routine) => {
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
                    const isRunning = Boolean(runningRoutines[routineKey]);
                    const botHasActiveRun = Object.entries(runningRoutines).some(
                      ([k, active]) => active && k.startsWith(`${bot.id}:`),
                    );
                    const metaText = `Last: ${formatShortTimestamp(
                      liveRoutine?.last_run_at ?? routine.last_run_at,
                    )}${
                      liveRoutine?.next_run_at
                        ? ` · Next: ${formatShortTimestamp(liveRoutine.next_run_at)}`
                        : ""
                    }`;

                    return (
                      <div key={routine.id} className="routine-item">
                        <div className="routine-item__top">
                          <label className="routine-item__title" title={routine.name}>
                            <Switch
                              checked={routine.enabled}
                              onCheckedChange={(checked) => {
                                setRoutines((prev) =>
                                  prev.map((r) =>
                                    r.id === routine.id ? { ...r, enabled: checked } : r,
                                  ),
                                );
                              }}
                            />
                            <span className="routine-item__name">{routine.name}</span>
                          </label>
                          <div className="routine-item__badges">
                            {!isSavedUnchanged && <span className="badge badge--warn">Unsaved</span>}
                            <code className="routine-item__cron">{routine.cron}</code>
                          </div>
                        </div>

                        <p className="routine-item__prompt">{routine.prompt}</p>

                        <div className="routine-item__footer">
                          <span className="routine-item__meta" title={metaText}>
                            <Clock size={11} aria-hidden="true" className="routine-item__clock" />
                            <span className="routine-item__meta-text">{metaText}</span>
                          </span>

                          <div className="routine-item__actions">
                            {daemonStatus?.online && isSavedUnchanged && (
                              <Button
                                type="button"
                                variant="outline" size="sm"
                                disabled={busy || detailsDirty || botHasActiveRun}
                                aria-busy={isRunning}
                                title={
                                  detailsDirty
                                    ? "Save pending changes before triggering"
                                    : botHasActiveRun
                                      ? "Another routine is running on this bot"
                                      : "Run now via wiskbot-daemon"
                                }
                                onClick={() => void onTriggerRoutine(bot.id, routine.id)}
                              >
                                <Play size={11} aria-hidden="true" />
                                <span>{isRunning ? "Running..." : "Run"}</span>
                              </Button>
                            )}
                            <button
                              type="button"
                              className="btn btn--ghost-icon"
                              aria-label={`Remove schedule ${routine.name}`}
                              title="Remove schedule"
                              onClick={() =>
                                setRoutines((prev) => prev.filter((r) => r.id !== routine.id))
                              }
                            >
                              <Trash2 size={12} aria-hidden="true" />
                            </button>
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}

                {!addingRoutine ? (
                  <Button
                    type="button"
                    variant="outline" size="sm"
                    onClick={() => setAddingRoutine(true)}
                  >
                    <Plus size={12} aria-hidden="true" />
                    <span>New Routine</span>
                  </Button>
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
                      <Button
                        type="button"
                        variant="outline" size="sm"
                        onClick={() => {
                          scheduleCheckSeqRef.current += 1;
                          setAddingRoutine(false);
                          setScheduleCheck(null);
                          setValidatingSchedule(false);
                        }}
                      >
                        Cancel
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        disabled={
                          validatingSchedule ||
                          !newRoutineName.trim() ||
                          !newRoutineCron.trim() ||
                          !newRoutinePrompt.trim() ||
                          Boolean(scheduleCheck && !scheduleCheck.valid)
                        }
                        onClick={handleAddRoutine}
                      >
                        Add to Draft
                      </Button>
                    </div>
                  </div>
                )}
              </div>

              {detailsDirty && (
                <div className="inspector__footer-bar inspector__footer-bar--sticky">
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onClick={() => syncDetailsFromBot(bot)}
                  >
                    <RotateCcw size={13} aria-hidden="true" />
                    <span>Reset</span>
                  </Button>
                  <Button
                    type="submit"
                    disabled={busy || !name.trim()}
                  >
                    <Save size={13} aria-hidden="true" />
                    <span>{busy ? "Saving..." : "Save Schedules"}</span>
                  </Button>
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
          <div className="inspector__subtabs-bar">
            <SegmentedControl<FileSubTab>
              aria-label="Bot disk files"
              kind="tabs"
              variant="underline"
              size="sm"
              value={activeFileTab}
              onChange={(next) => {
                setLastFileTab(next);
                onTabChange(next);
              }}
              options={FILE_SUBTABS.map((fileTab) => {
                const dirty =
                  fileTab.id === "skill"
                    ? skillDirty
                    : fileTab.id === "memory"
                      ? memoryDirty
                      : rawConfigDirty;
                return {
                  value: fileTab.id,
                  label: dirty ? `${fileTab.label} ·` : fileTab.label,
                };
              })}
            />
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
                <Button
                  type="button"
                  variant="outline"
                  disabled={!skillDirty || busy}
                  onClick={() => setSkillDraft(normalizeEol(bot.skill_md))}
                >
                  <RotateCcw size={13} aria-hidden="true" />
                  <span>Revert</span>
                </Button>
                <Button
                  type="button"
                  disabled={(!skillDirty && bot.has_skill_md) || busy}
                  onClick={() => void onSaveSkill(bot.id, skillDraft)}
                >
                  <Save size={13} aria-hidden="true" />
                  <span>{busy ? "Saving..." : "Save SKILL.md"}</span>
                </Button>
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
                <Button
                  type="button"
                  variant="outline"
                  disabled={!memoryDirty || busy}
                  onClick={() => setMemoryDraft(normalizeEol(bot.memory_md))}
                >
                  <RotateCcw size={13} aria-hidden="true" />
                  <span>Revert</span>
                </Button>
                <Button
                  type="button"
                  disabled={(!memoryDirty && bot.has_memory_md) || busy}
                  onClick={() => void onSaveMemory(bot.id, memoryDraft)}
                >
                  <Save size={13} aria-hidden="true" />
                  <span>{busy ? "Saving..." : "Save MEMORY.md"}</span>
                </Button>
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
                <Button
                  type="button"
                  variant="outline"
                  disabled={!rawConfigDirty || busy}
                  onClick={() => setRawConfigDraft(normalizeEol(bot.raw_config))}
                >
                  <RotateCcw size={13} aria-hidden="true" />
                  <span>Revert</span>
                </Button>
                <Button
                  type="button"
                  disabled={!rawConfigDirty || busy}
                  onClick={() => void onSaveRawConfig(bot.id, rawConfigDraft)}
                >
                  <Save size={13} aria-hidden="true" />
                  <span>{busy ? "Validating..." : "Validate & Save JSON"}</span>
                </Button>
              </div>
            </div>
          )}
        </div>
      )}
    </aside>
  );
}
