import { useEffect, useMemo, useRef, useState } from "react";
import { DesktopSettingsGroup } from "./DesktopSettingsGroup";
import { AcpAgentsSection } from "./AcpAgentsSection";
import { TelegramBridgeSection } from "./TelegramBridgeSection";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FolderOpen,
  PencilEdit,
  Plus,
  Power,
  RefreshCw,
  Search,
  SolidBot,
  SolidDensity,
  SolidInfo,
  SolidKey,
  SolidKeyboard,
  SolidMessage,
  SolidMoon,
  SolidPalette,
  SolidPanelRight,
  SolidPlug,
  SolidSend,
  SolidServer,
  SolidSettings,
  SolidShield,
  SolidSun,
  Trash2,
  X,
} from "@/components/icons";
import type {
  BotSummary,
  DaemonConnectionMode,
  DaemonConnectionSummary,
  DaemonHealthResponse,
  DaemonStatusResponse,
  ProviderHealth,
  ProviderSettingsSummary,
  SyncConflict,
  SyncConflictResolution,
  UpsertCustomProviderRequest,
  WorkspaceDefaultModel,
  WorkspaceInfo,
} from "../types/bot";
import { defaultModelFor, providerLabel } from "../utils/providers";
import { ProviderLogo } from "./ProviderLogo";
import { CustomProviderForm } from "./settings/CustomProviderForm";
import { McpServersSection } from "./settings/McpServersSection";
import { ConnectorsSection } from "./settings/ConnectorsSection";
import { Button as ActionButton } from "@/components/ui/button-clean";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Kbd } from "@/components/ui/kbd-clean";
import { ScrollArea } from "@/components/ui/scroll-area";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Switch } from "@/components/ui/switch";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

export type SettingsSection =
  | "general"
  | "appearance"
  | "providers"
  | "connectors"
  | "mcp"
  | "daemon"
  | "workspace"
  | "shortcuts"
  | "about";

export type ThemePreference = "light" | "dark" | "system";
export type BubbleAccentMode = "bot" | "neutral";
export type SendKeyMode = "enter" | "shift_enter";
export type ChatDensity = "comfortable" | "compact";

export type SettingsNavGroup = "workspace" | "bots" | "app";

const NAV_GROUP_LABELS: Record<SettingsNavGroup, string> = {
  workspace: "Workspace",
  bots: "Your bots",
  app: "This app",
};

interface SettingsModalProps {
  open: boolean;
  initialSection: SettingsSection;
  themePreference: ThemePreference;
  resolvedTheme: "light" | "dark";
  bubbleAccent: BubbleAccentMode;
  sendKeyMode: SendKeyMode;
  chatDensity: ChatDensity;
  inspectorOpen: boolean;
  workspaceInfo: WorkspaceInfo | null;
  bots: BotSummary[];
  providers: ProviderSettingsSummary[];
  workspaceDefaultModel?: WorkspaceDefaultModel | null;
  onSaveWorkspaceDefault?: (next: WorkspaceDefaultModel | null) => Promise<boolean>;
  healthByProvider: Record<string, ProviderHealth | undefined>;
  daemonStatus: DaemonStatusResponse | null;
  daemonConnection: DaemonConnectionSummary | null;
  daemonBusy: boolean;
  daemonSyncing: boolean;
  syncConflicts?: SyncConflict[];
  resolvingConflictKey?: string | null;
  busy: boolean;
  onClose: () => void;
  onChangeTheme: (theme: ThemePreference) => void;
  onChangeBubbleAccent: (mode: BubbleAccentMode) => void;
  onChangeSendKeyMode: (mode: SendKeyMode) => void;
  onChangeChatDensity: (density: ChatDensity) => void;
  onToggleInspector: () => void;
  onSaveProvider: (
    provider: string,
    baseUrl: string | null,
    apiKey: string | null,
  ) => Promise<boolean>;
  onUpsertCustomProvider: (
    request: UpsertCustomProviderRequest,
    apiKey: string | null,
  ) => Promise<boolean>;
  onDeleteCustomProvider: (provider: string) => Promise<boolean>;
  onDeleteKey: (provider: string) => Promise<boolean>;
  onTestProvider: (provider: string, baseUrl?: string | null) => Promise<void>;
  onToggleDaemon: () => void;
  onSaveDaemonConnection: (params: {
    mode: DaemonConnectionMode;
    remoteUrl: string | null;
    remoteToken: string | null;
    clearRemoteToken?: boolean;
  }) => Promise<boolean>;
  onTestDaemonConnection: (
    remoteUrl: string,
    remoteToken: string | null,
  ) => Promise<DaemonHealthResponse>;
  onSyncDaemon: () => void;
  onResolveSyncConflict?: (
    botId: string,
    file: string,
    resolution: SyncConflictResolution,
  ) => Promise<void>;
  onRefreshWorkspace: () => void;
  onSelectBot: (botId: string) => void;
  onOpenOnboarding?: () => void;
}

export const NAV_ITEMS: Array<{
  id: SettingsSection;
  label: string;
  keywords: string;
  group: SettingsNavGroup;
  icon: typeof SolidSettings;
}> = [
  {
    id: "general",
    label: "General",
    keywords:
      "workspace bots summary api keys daemon enter shift send inspector panel overview typing",
    group: "workspace",
    icon: SolidSettings,
  },
  {
    id: "appearance",
    label: "Appearance",
    keywords:
      "theme dark light system bubble color neutral accent density compact comfortable screen",
    group: "workspace",
    icon: SolidPalette,
  },
  {
    id: "shortcuts",
    label: "Shortcuts",
    keywords: "keyboard hotkeys ctrl keys enter shift escape search",
    group: "workspace",
    icon: SolidKeyboard,
  },
  {
    id: "providers",
    label: "Providers & Keys",
    keywords:
      "ollama lm studio openrouter groq gemini google ai studio openai anthropic deepseek mistral xai together custom api key credential url models",
    group: "bots",
    icon: SolidKey,
  },
  {
    id: "connectors",
    label: "Connectors",
    keywords: "integration github notion google calendar gmail email oauth repo issue page token account connect",
    group: "bots",
    icon: SolidPlug,
  },
  {
    id: "mcp",
    label: "MCP & Browser",
    keywords:
      "mcp model context protocol playwright browser edge chrome stdio tools servers web_browse",
    group: "bots",
    icon: SolidServer,
  },
  {
    id: "daemon",
    label: "24/7 Daemon",
    keywords: "daemon background worker schedule routine vps port uptime approvals",
    group: "bots",
    icon: SolidServer,
  },
  {
    id: "workspace",
    label: "Workspace & Safety",
    keywords: "folder disk path bots config skill memory permissions safety credential audit",
    group: "bots",
    icon: SolidShield,
  },
  {
    id: "about",
    label: "About",
    keywords: "version architecture ownership platform wiskbot local-first",
    group: "app",
    icon: SolidInfo,
  },
];

const BUILTIN_ENV_VAR: Record<string, string> = {
  openrouter: "OPENROUTER_API_KEY",
  groq: "GROQ_API_KEY",
  google_ai_studio: "GEMINI_API_KEY",
  openai: "OPENAI_API_KEY",
  anthropic: "ANTHROPIC_API_KEY",
  deepseek: "DEEPSEEK_API_KEY",
  mistral: "MISTRAL_API_KEY",
  xai: "XAI_API_KEY",
  together: "TOGETHER_API_KEY",
};

const SHORTCUT_GROUPS: Array<{
  heading: string;
  items: Array<{ action: string; keys: string[] }>;
}> = [
  {
    heading: "Workspace",
    items: [
      { action: "Quick switcher", keys: ["Ctrl", "K"] },
      { action: "Focus search", keys: ["Ctrl", "F"] },
      { action: "Settings", keys: ["Ctrl", ","] },
      { action: "Toggle inspector", keys: ["Ctrl", "\\"] },
      { action: "New bot", keys: ["Ctrl", "N"] },
    ],
  },
  {
    heading: "Chat & editor",
    items: [
      { action: "Save active file", keys: ["Ctrl", "S"] },
      { action: "Send message", keys: ["Enter"] },
      { action: "New line", keys: ["Shift", "Enter"] },
      { action: "Close dialog", keys: ["Esc"] },
    ],
  },
];

function formatUptime(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}h ${remMins}m` : `${hrs}h`;
}

function formatHost(url: string): string {
  const trimmed = url.trim();
  if (!trimmed) return "";
  try {
    return new URL(trimmed).host || trimmed;
  } catch {
    return trimmed;
  }
}

export function SettingsModal({
  open,
  initialSection,
  themePreference,
  resolvedTheme,
  bubbleAccent,
  sendKeyMode,
  chatDensity,
  inspectorOpen,
  workspaceInfo,
  bots,
  providers,
  workspaceDefaultModel = null,
  onSaveWorkspaceDefault,
  healthByProvider,
  daemonStatus,
  daemonConnection,
  daemonBusy,
  daemonSyncing,
  syncConflicts = [],
  resolvingConflictKey = null,
  busy,
  onClose,
  onChangeTheme,
  onChangeBubbleAccent,
  onChangeSendKeyMode,
  onChangeChatDensity,
  onToggleInspector,
  onSaveProvider,
  onUpsertCustomProvider,
  onDeleteCustomProvider,
  onDeleteKey,
  onTestProvider,
  onToggleDaemon,
  onSaveDaemonConnection,
  onTestDaemonConnection,
  onSyncDaemon,
  onResolveSyncConflict,
  onRefreshWorkspace,
  onSelectBot,
  onOpenOnboarding,
}: SettingsModalProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [navSearch, setNavSearch] = useState("");
  const [urlDrafts, setUrlDrafts] = useState<Record<string, string>>({});
  const [keyDrafts, setKeyDrafts] = useState<Record<string, string>>({});
  const [daemonModeDraft, setDaemonModeDraft] = useState<DaemonConnectionMode>("local");
  const [remoteUrlDraft, setRemoteUrlDraft] = useState("");
  const [remoteTokenDraft, setRemoteTokenDraft] = useState("");
  const [remoteTestState, setRemoteTestState] = useState<{
    tone: "ok" | "error";
    message: string;
  } | null>(null);
  const [testingRemote, setTestingRemote] = useState(false);
  const [expandedProvider, setExpandedProvider] = useState<string | null>(null);
  const [confirmRemoveProvider, setConfirmRemoveProvider] = useState<string | null>(null);
  const [confirmDeleteCustom, setConfirmDeleteCustom] = useState<string | null>(null);
  const [customFormMode, setCustomFormMode] = useState<null | "new" | ProviderSettingsSummary>(null);
  const [testingProvider, setTestingProvider] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [defaultProviderDraft, setDefaultProviderDraft] = useState("");
  const [defaultModelDraft, setDefaultModelDraft] = useState("");
  const [savingDefault, setSavingDefault] = useState(false);

  const closeBtnRef = useRef<HTMLButtonElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const navRefs = useRef<Record<SettingsSection, HTMLButtonElement | null>>({
    general: null,
    appearance: null,
    providers: null,
    mcp: null,
    connectors: null,
    daemon: null,
    workspace: null,
    shortcuts: null,
    about: null,
  });
  const wasOpenRef = useRef(false);
  const copyTimerRef = useRef<number | null>(null);

  const filteredNavItems = useMemo(() => {
    const q = navSearch.trim().toLowerCase();
    if (!q) return NAV_ITEMS;
    return NAV_ITEMS.filter(
      (item) =>
        item.label.toLowerCase().includes(q) || item.keywords.toLowerCase().includes(q),
    );
  }, [navSearch]);

  useEffect(() => {
    if (
      filteredNavItems.length > 0 &&
      !filteredNavItems.some((item) => item.id === section)
    ) {
      setSection(filteredNavItems[0].id);
    }
  }, [filteredNavItems, section]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      setSection(initialSection);
      setNavSearch("");
      const urls: Record<string, string> = {};
      for (const item of providers) {
        urls[item.provider] = item.base_url;
      }
      setUrlDrafts(urls);
      setKeyDrafts({});
      setDaemonModeDraft(daemonConnection?.mode ?? "local");
      setRemoteUrlDraft(daemonConnection?.remote_url ?? "");
      setRemoteTokenDraft("");
      setRemoteTestState(null);
      setExpandedProvider(null);
      setConfirmRemoveProvider(null);
      setConfirmDeleteCustom(null);
      setCustomFormMode(null);
      setCopiedKey(null);
      return;
    }

    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      setKeyDrafts({});
      setRemoteTokenDraft("");
      setRemoteTestState(null);
      setConfirmRemoveProvider(null);
      setConfirmDeleteCustom(null);
      setCustomFormMode(null);
    }
  }, [open, initialSection, providers, daemonConnection?.mode, daemonConnection?.remote_url]);

  useEffect(() => {
    return () => {
      setKeyDrafts({});
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  // Radix Dialog owns Escape, focus trap and focus restore; keep Settings-specific shortcuts.
  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key === "," && !busy) {
        e.preventDefault();
        onClose();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, busy, onClose]);

  async function copyText(id: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(id);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => setCopiedKey(null), 1600);
    } catch {
      // Clipboard unavailable.
    }
  }

  function handleNavKeyDown(e: React.KeyboardEvent, idx: number) {
    if (filteredNavItems.length === 0) return;
    let nextIdx: number | null = null;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") {
      nextIdx = (idx + 1) % filteredNavItems.length;
    } else if (e.key === "ArrowUp" || e.key === "ArrowLeft") {
      nextIdx = (idx - 1 + filteredNavItems.length) % filteredNavItems.length;
    } else if (e.key === "Home") {
      nextIdx = 0;
    } else if (e.key === "End") {
      nextIdx = filteredNavItems.length - 1;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      const target = filteredNavItems[nextIdx].id;
      setSection(target);
      navRefs.current[target]?.focus();
    }
  }

  async function handleSaveRow(provider: string): Promise<boolean> {
    const baseUrl = urlDrafts[provider] ?? "";
    const trimmedKey = (keyDrafts[provider] ?? "").trim();
    const ok = await onSaveProvider(
      provider,
      baseUrl,
      trimmedKey.length > 0 ? trimmedKey : null,
    );
    if (ok) {
      setKeyDrafts((prev) => {
        const next = { ...prev };
        delete next[provider];
        return next;
      });
    }
    return ok;
  }

  async function handleClearKey(provider: string) {
    const ok = await onDeleteKey(provider);
    if (ok) {
      setConfirmRemoveProvider(null);
      setKeyDrafts((prev) => {
        const next = { ...prev };
        delete next[provider];
        return next;
      });
    }
  }

  async function handleTestRow(provider: string) {
    setTestingProvider(provider);
    try {
      const pendingKey = keyDrafts[provider]?.trim() ?? "";
      if (pendingKey.length > 0) {
        await handleSaveRow(provider);
      } else {
        await onTestProvider(provider, urlDrafts[provider] ?? null);
      }
    } finally {
      setTestingProvider(null);
    }
  }

  const shortcutGroups = useMemo(
    () =>
      SHORTCUT_GROUPS.map((group) => ({
        ...group,
        items: group.items.map((item) => {
          if (item.action === "Send message") {
            return {
              ...item,
              keys: sendKeyMode === "shift_enter" ? ["Shift", "Enter"] : ["Enter"],
            };
          }
          if (item.action === "New line") {
            return {
              ...item,
              keys: sendKeyMode === "shift_enter" ? ["Enter"] : ["Shift", "Enter"],
            };
          }
          return item;
        }),
      })),
    [sendKeyMode],
  );

  const daemonOnline = Boolean(daemonStatus?.online);
  const remoteBotsCount = bots.filter((b) => b.execution_target === "remote").length;
  const configuredKeysCount = providers.filter((p) => p.has_api_key).length;
  const localProviders = providers.filter((p) => p.category === "local");
  const cloudProviders = providers.filter(
    (p) => p.category === "cloud" && p.api_format !== "acp",
  );
  const customProviders = providers.filter((p) => p.category === "custom");
  const cloudDefaultCandidates = providers.filter(
    (p) =>
      p.category === "cloud" ||
      (p.category === "custom" &&
        p.base_url.trim().length > 0 &&
        !/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/i.test(p.base_url.trim())),
  );

  useEffect(() => {
    if (!open) return;
    if (workspaceDefaultModel?.provider) {
      setDefaultProviderDraft(workspaceDefaultModel.provider);
      setDefaultModelDraft(workspaceDefaultModel.model_id);
      return;
    }
    const fallbackProv =
      cloudDefaultCandidates.find((p) => p.has_api_key)?.provider ??
      cloudDefaultCandidates[0]?.provider ??
      "";
    setDefaultProviderDraft(fallbackProv);
    setDefaultModelDraft(fallbackProv ? defaultModelFor(providers, fallbackProv) : "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, workspaceDefaultModel?.provider, workspaceDefaultModel?.model_id, providers.length]);

  const selectedDefaultCandidate = cloudDefaultCandidates.find(
    (p) => p.provider === defaultProviderDraft,
  );
  const defaultModelSuggestions = useMemo(() => {
    const healthModels = healthByProvider[defaultProviderDraft]?.models ?? [];
    const presetModels = selectedDefaultCandidate?.models ?? [];
    return Array.from(new Set([...healthModels, ...presetModels].filter((m) => m.trim().length > 0)));
  }, [defaultProviderDraft, healthByProvider, selectedDefaultCandidate]);

  const defaultDirty =
    defaultProviderDraft !== (workspaceDefaultModel?.provider ?? "") ||
    defaultModelDraft.trim() !== (workspaceDefaultModel?.model_id ?? "");

  async function handleSaveDefaultClick() {
    if (!onSaveWorkspaceDefault || !defaultProviderDraft || !defaultModelDraft.trim()) return;
    setSavingDefault(true);
    try {
      await onSaveWorkspaceDefault({
        provider: defaultProviderDraft,
        model_id: defaultModelDraft.trim(),
        base_url: null,
      });
    } finally {
      setSavingDefault(false);
    }
  }

  async function handleClearDefaultClick() {
    if (!onSaveWorkspaceDefault) return;
    setSavingDefault(true);
    try {
      await onSaveWorkspaceDefault(null);
    } finally {
      setSavingDefault(false);
    }
  }

  const isCloudConfigured = (p: ProviderSettingsSummary) =>
    p.has_api_key || Boolean(healthByProvider[p.provider]?.available);
  const configuredCloudProviders = cloudProviders.filter(isCloudConfigured);
  const availableCloudProviders = cloudProviders.filter((p) => !isCloudConfigured(p));
  const splitCloudGroups =
    configuredCloudProviders.length > 0 && availableCloudProviders.length > 0;

  const daemonCliCommand = workspaceInfo
    ? `wiskbot-daemon --data-dir "${workspaceInfo.data_dir}" --bind 0.0.0.0 --port ${daemonStatus?.port ?? 47831}`
    : `wiskbot-daemon --bind 0.0.0.0 --port ${daemonStatus?.port ?? 47831}`;

  const isRemoteModeActive = daemonConnection?.mode === "remote";
  const showRemoteHostPanel = daemonModeDraft === "remote";

  async function handleTestRemoteDaemon() {
    setTestingRemote(true);
    setRemoteTestState(null);
    try {
      const health = await onTestDaemonConnection(
        remoteUrlDraft,
        remoteTokenDraft.trim() || null,
      );
      setRemoteTestState({
        tone: "ok",
        message: `Connected · v${health.version} · Up ${formatUptime(health.uptime_secs)}`,
      });
    } catch (err) {
      const msg =
        err && typeof err === "object" && "message" in err
          ? String((err as { message: unknown }).message)
          : String(err);
      setRemoteTestState({ tone: "error", message: msg });
    } finally {
      setTestingRemote(false);
    }
  }

  async function handleSaveRemoteDaemon(clearToken = false) {
    const ok = await onSaveDaemonConnection({
      mode: "remote",
      remoteUrl: remoteUrlDraft.trim() || null,
      remoteToken: clearToken ? null : remoteTokenDraft.trim() || null,
      clearRemoteToken: clearToken,
    });
    if (ok) {
      setRemoteTokenDraft("");
      setRemoteTestState(null);
    }
  }

  async function handleSaveCustomProvider(
    request: UpsertCustomProviderRequest,
    apiKey: string | null,
  ): Promise<boolean> {
    const ok = await onUpsertCustomProvider(request, apiKey);
    if (ok) {
      setCustomFormMode(null);
    }
    return ok;
  }

  async function handleDeleteCustom(provider: string) {
    const ok = await onDeleteCustomProvider(provider);
    if (ok) {
      setConfirmDeleteCustom(null);
      if (expandedProvider === provider) setExpandedProvider(null);
      if (customFormMode && customFormMode !== "new" && customFormMode.provider === provider) {
        setCustomFormMode(null);
      }
    }
  }

  function renderProviderRow(item: ProviderSettingsSummary) {
    const label = item.name || item.provider;
    const defaultUrl = item.default_base_url || item.base_url;
    const health = healthByProvider[item.provider];
    const isTesting = testingProvider === item.provider;
    const isExpanded = expandedProvider === item.provider;
    const hasPendingKey = (keyDrafts[item.provider]?.trim().length ?? 0) > 0;
    const confirmingRemove = confirmRemoveProvider === item.provider;
    const confirmingDelete = confirmDeleteCustom === item.provider;
    const currentUrl = urlDrafts[item.provider] ?? item.base_url;
    const showKeyField = item.requires_api_key || item.has_api_key;
    const showLocalEndpointField = item.category === "local";
    const envVar = BUILTIN_ENV_VAR[item.provider];

    const statusText = health
      ? health.available
        ? health.models.length > 0
          ? `${health.models.length} model${health.models.length === 1 ? "" : "s"}`
          : "Online"
        : health.auth_error
          ? "Auth error"
          : item.requires_api_key
            ? "Offline"
            : "Not running"
      : item.requires_api_key
        ? item.key_source === "keyring"
          ? "Saved"
          : item.key_source === "env"
            ? "Env key"
            : "Not set"
        : item.is_custom
          ? "Custom"
          : "Not checked";

    const statusKind: "ok" | "error" | "muted" = health
      ? health.available
        ? "ok"
        : health.auth_error || item.requires_api_key
          ? "error"
          : "muted"
      : item.has_api_key && item.key_source === "keyring"
        ? "ok"
        : "muted";

    const showStatusDot =
      statusKind === "error" || (statusKind === "ok" && Boolean(health?.available));

    const subSummary =
      health?.available && health.models.length > 0
        ? health.models.slice(0, 2).join(", ") +
          (health.models.length > 2 ? ` +${health.models.length - 2}` : "")
        : item.is_custom
          ? `${item.api_format === "anthropic" ? "Anthropic" : "OpenAI"} · ${formatHost(item.base_url)}`
          : item.category === "local"
            ? formatHost(currentUrl || defaultUrl)
            : "";

    return (
      <div
        key={item.provider}
        className={`provider-acc-item ${isExpanded ? "provider-acc-item--open" : ""}`}
      >
        <button
          type="button"
          className="provider-acc-trigger"
          aria-expanded={isExpanded}
          onClick={() => setExpandedProvider(isExpanded ? null : item.provider)}
        >
          <span className="provider-acc-trigger__left">
            <ProviderLogo provider={item.provider} size={14} tile />
            <span className="provider-acc-trigger__text">
              <span className="provider-acc-trigger__name">{label}</span>
              {subSummary && <span className="provider-acc-trigger__sub">{subSummary}</span>}
            </span>
          </span>

          <span className="provider-acc-trigger__right">
            <span className={`provider-state provider-state--${statusKind}`}>
              {showStatusDot && <span className="provider-state__dot" aria-hidden="true" />}
              <span>{statusText}</span>
            </span>
            {isExpanded ? (
              <ChevronDown
                size={16}
                strokeWidth={1.5}
                className="provider-acc-trigger__chev"
                aria-hidden="true"
              />
            ) : (
              <ChevronRight
                size={16}
                strokeWidth={1.5}
                className="provider-acc-trigger__chev"
                aria-hidden="true"
              />
            )}
          </span>
        </button>

        {isExpanded && (
          <form
            className="provider-acc-body"
            onSubmit={(e) => {
              e.preventDefault();
              void handleSaveRow(item.provider);
            }}
          >
            {item.is_custom && (
              <div className="provider-custom-meta">
                <span>
                  {item.api_format === "anthropic" ? "Anthropic API" : "OpenAI API"} ·{" "}
                  {item.base_url}
                </span>
                <div className="provider-row__actions">
                  {!confirmingDelete ? (
                    <>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="lg"
                        disabled={busy}
                        icon={<PencilEdit size={16} strokeWidth={1.5} />}
                        onClick={() => setCustomFormMode(item)}
                      >
                        Edit
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="destructive"
                        size="lg"
                        disabled={busy}
                        icon={<Trash2 size={16} strokeWidth={1.5} />}
                        onClick={() => setConfirmDeleteCustom(item.provider)}
                      >
                        Delete
                      </ActionButton>
                    </>
                  ) : (
                    <div className="inline-confirm">
                      <ActionButton
                        type="button"
                        variant="destructive"
                        size="lg"
                        loading={busy}
                        onClick={() => void handleDeleteCustom(item.provider)}
                      >
                        Confirm
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="lg"
                        disabled={busy}
                        onClick={() => setConfirmDeleteCustom(null)}
                      >
                        Cancel
                      </ActionButton>
                    </div>
                  )}
                </div>
              </div>
            )}

            {showKeyField && (
              <div className="field">
                <label className="field__label" htmlFor={`settings-key-${item.provider}`}>
                  API key
                </label>
                <div className="key-input-row">
                  <Input
                    id={`settings-key-${item.provider}`}
                    className="settings-input"
                    type="password"
                    autoComplete="off"
                    value={keyDrafts[item.provider] ?? ""}
                    onChange={(e) =>
                      setKeyDrafts((prev) => ({
                        ...prev,
                        [item.provider]: e.target.value,
                      }))
                    }
                    placeholder={
                      item.has_api_key
                        ? "Saved · paste to replace"
                        : "Paste API key"
                    }
                  />
                  {item.key_source === "keyring" && !confirmingRemove && (
                    <ActionButton
                      type="button"
                      variant="destructive"
                      size="lg"
                      disabled={busy}
                      onClick={() => setConfirmRemoveProvider(item.provider)}
                    >
                      Remove
                    </ActionButton>
                  )}
                  {item.key_source === "keyring" && confirmingRemove && (
                    <div className="inline-confirm">
                      <ActionButton
                        type="button"
                        variant="destructive"
                        size="lg"
                        loading={busy}
                        onClick={() => void handleClearKey(item.provider)}
                      >
                        Confirm
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="lg"
                        disabled={busy}
                        onClick={() => setConfirmRemoveProvider(null)}
                      >
                        Cancel
                      </ActionButton>
                    </div>
                  )}
                </div>
                {envVar && <span className="field__hint">Also reads {envVar}</span>}
              </div>
            )}

            {showLocalEndpointField && (
              <div className="field">
                <label className="field__label" htmlFor={`settings-url-${item.provider}`}>
                  Endpoint URL
                </label>
                <Input
                  id={`settings-url-${item.provider}`}
                  className="settings-input"
                  value={currentUrl}
                  onChange={(e) =>
                    setUrlDrafts((prev) => ({
                      ...prev,
                      [item.provider]: e.target.value,
                    }))
                  }
                  placeholder={defaultUrl}
                />
              </div>
            )}

            {health?.available && health.models.length > 0 && (
              <p className="provider-models-text" aria-label="Available models">
                {health.models.slice(0, 6).join(", ")}
                {health.models.length > 6 && (
                  <span className="provider-models-text__more">
                    {" "}
                    +{health.models.length - 6} more
                  </span>
                )}
              </p>
            )}

            {health && !health.available && (
              <div
                className="provider-acc-notice"
                role={health.auth_error ? "alert" : "status"}
                data-tone={health.auth_error ? "error" : "warn"}
              >
                <AlertTriangle size={14} strokeWidth={1.5} aria-hidden="true" />
                <span>{health.status_message}</span>
              </div>
            )}

            <div className="provider-row__footer">
              <div className="provider-row__footer-meta">
                {showLocalEndpointField ? (
                  <span className="field__hint">Default {defaultUrl}</span>
                ) : item.category === "cloud" ? (
                  <span className="field__hint">{defaultUrl}</span>
                ) : (
                  <span className="field__hint">Default model {item.default_model}</span>
                )}
              </div>

              <div className="provider-row__actions">
                <ActionButton
                  type="button"
                  variant="secondary"
                  size="lg"
                  loading={isTesting}
                  disabled={busy}
                  icon={<RefreshCw size={16} strokeWidth={1.5} />}
                  onClick={() => void handleTestRow(item.provider)}
                >
                  {isTesting ? "Checking" : hasPendingKey ? "Save & test" : "Test"}
                </ActionButton>
                <ActionButton
                  type="submit"
                  variant="primary"
                  size="lg"
                  loading={busy}
                  icon={<Check size={16} strokeWidth={1.5} />}
                >
                  Save
                </ActionButton>
              </div>
            </div>
          </form>
        )}
      </div>
    );
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
    >
      <DialogContent
        showCloseButton={false}
        className="w-[min(840px,calc(100vw-2rem))] max-w-none gap-0 border-0 bg-transparent p-0 shadow-none sm:max-w-none"
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          (navRefs.current[section] ?? closeBtnRef.current)?.focus();
        }}
      >
        <DialogTitle className="sr-only">Settings</DialogTitle>
        <DialogDescription className="sr-only">
          Appearance, providers, daemon, workspace safety, and keyboard shortcuts
        </DialogDescription>
        <div className="settings-modal">
          <aside className="settings-modal__nav" aria-label="Settings sections">
            <div className="settings-search-box">
              <Search
                size={15}
                strokeWidth={1.5}
                className="settings-search-box__icon"
                aria-hidden="true"
              />
              <input
                ref={searchRef}
                type="search"
                className="settings-search-box__input"
                placeholder="Search"
                aria-label="Search settings"
                value={navSearch}
                onChange={(e) => setNavSearch(e.target.value)}
              />
              {navSearch ? (
                <button
                  type="button"
                  className="settings-search-box__clear"
                  onClick={() => setNavSearch("")}
                  aria-label="Clear search"
                >
                  <X size={14} strokeWidth={1.5} aria-hidden="true" />
                </button>
              ) : (
                <span className="pointer-events-none shrink-0">
                  <Kbd keys={["mod", "F"]} size="sm" />
                </span>
              )}
            </div>

            <div
              className="settings-modal__nav-list"
              role="tablist"
              aria-orientation="vertical"
            >
              {filteredNavItems.length === 0 ? (
                <p className="settings-nav-empty">No matching settings</p>
              ) : (
                filteredNavItems.map((item, idx) => {
                  const Icon = item.icon;
                  const active = section === item.id;
                  const prev = idx > 0 ? filteredNavItems[idx - 1] : null;
                  const showGroupLabel = !prev || prev.group !== item.group;
                  return (
                    <div key={item.id} className="settings-nav-entry">
                      {showGroupLabel && (
                        <div className="settings-nav-group-label" aria-hidden="true">
                          {NAV_GROUP_LABELS[item.group]}
                        </div>
                      )}
                      <button
                        ref={(el) => {
                          navRefs.current[item.id] = el;
                        }}
                        type="button"
                        role="tab"
                        id={`settings-tab-${item.id}`}
                        aria-selected={active}
                        aria-controls={`settings-panel-${item.id}`}
                        tabIndex={active ? 0 : -1}
                        className={`settings-nav-item ${active ? "settings-nav-item--active" : ""}`}
                        onClick={() => setSection(item.id)}
                        onKeyDown={(e) => handleNavKeyDown(e, idx)}
                      >
                        <Icon
                          size={16}
                          strokeWidth={1.5}
                          aria-hidden="true"
                          className="settings-nav-item__icon"
                        />
                        <span className="settings-nav-item__label">{item.label}</span>
                      </button>
                    </div>
                  );
                })
              )}
            </div>
          </aside>

          <div className="settings-modal__main overflow-hidden p-0">
            <Tooltip>
              <TooltipTrigger asChild>
                <ActionButton
                  ref={closeBtnRef}
                  type="button"
                  variant="ghost"
                  size="lg"
                  className="settings-modal__close z-10"
                  disabled={busy}
                  onClick={onClose}
                  icon={<X size={16} strokeWidth={1.5} />}
                  aria-label="Close Settings"
                />
              </TooltipTrigger>
              <TooltipContent>Close (Esc)</TooltipContent>
            </Tooltip>

            <ScrollArea className="min-h-0 flex-1">
              <div className="settings-modal__scroll-inner">
                {section === "general" && (
                  <section
                    id="settings-panel-general"
                    role="tabpanel"
                    aria-labelledby="settings-tab-general"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">General</h3>
                    </header>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Typing and sending</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidSend size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label" id="settings-send-key-label">
                                Send message with
                              </span>
                              <span className="settings-row__hint">
                                {sendKeyMode === "shift_enter"
                                  ? "Enter adds a new line, Shift+Enter sends"
                                  : "Enter sends, Shift+Enter adds a new line"}
                              </span>
                            </div>
                          </div>
                          <SegmentedControl<SendKeyMode>
                            aria-labelledby="settings-send-key-label"
                            variant="tray"
                            size="sm"
                            value={sendKeyMode}
                            onChange={onChangeSendKeyMode}
                            options={[
                              { value: "enter", label: "Enter" },
                              { value: "shift_enter", label: "Shift+Enter" },
                            ]}
                          />
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidPanelRight size={17} />
                            </span>
                            <div className="settings-row__info">
                              <label
                                className="settings-row__label"
                                htmlFor="settings-inspector-switch"
                              >
                                Bot inspector panel
                              </label>
                              <span className="settings-row__hint">
                                Show bot details, routines, and files on the right
                              </span>
                            </div>
                          </div>
                          <Switch
                            id="settings-inspector-switch"
                            checked={inspectorOpen}
                            onCheckedChange={() => onToggleInspector()}
                          />
                        </div>
                      </div>
                    </div>

                    <DesktopSettingsGroup />
                    {onOpenOnboarding && (
                      <div className="settings-group">
                        <h4 className="settings-group__heading">Setup guide</h4>
                        <div className="settings-card">
                          <div className="settings-row">
                            <div className="settings-row__main">
                              <span className="settings-row__leading" aria-hidden="true">
                                <SolidSettings size={17} />
                              </span>
                              <div className="settings-row__info">
                                <span className="settings-row__label">First-run setup guide</span>
                                <span className="settings-row__hint">
                                  Re-detect local models, connect a provider, or pick a starter workflow
                                </span>
                              </div>
                            </div>
                            <ActionButton
                              type="button"
                              variant="secondary"
                              size="lg"
                              onClick={() => {
                                onClose();
                                onOpenOnboarding();
                              }}
                            >
                              Open setup
                            </ActionButton>
                          </div>
                        </div>
                      </div>
                    )}
                    <div className="settings-group">
                      <h4 className="settings-group__heading">Workspace</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidBot size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Bots</span>
                              <span className="settings-row__hint settings-tabular">
                                {bots.length} local {bots.length === 1 ? "bot" : "bots"} ·{" "}
                                {remoteBotsCount} always-on
                              </span>
                            </div>
                          </div>
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="lg"
                            loading={busy}
                            icon={<RefreshCw size={15} strokeWidth={1.5} />}
                            onClick={() => {
                              onRefreshWorkspace();
                              onClose();
                            }}
                          >
                            Rescan
                          </ActionButton>
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidKey size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Saved API keys</span>
                              <span className="settings-row__hint settings-tabular">
                                {configuredKeysCount} saved in Windows Credential Manager
                              </span>
                            </div>
                          </div>
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="lg"
                            onClick={() => setSection("providers")}
                          >
                            Manage
                          </ActionButton>
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidServer size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Background daemon</span>
                              <span className="settings-row__hint settings-tabular">
                                {isRemoteModeActive
                                  ? daemonOnline
                                    ? `Remote · ${formatHost(daemonConnection?.remote_url ?? "") || "connected"}`
                                    : `Remote offline · ${formatHost(daemonConnection?.remote_url ?? "") || "unreachable"}`
                                  : daemonOnline && daemonStatus
                                    ? `Running on 127.0.0.1:${daemonStatus.port}`
                                    : "Stopped"}
                              </span>
                            </div>
                          </div>
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="lg"
                            onClick={() => setSection("daemon")}
                          >
                            Manage
                          </ActionButton>
                        </div>
                      </div>
                    </div>
                  </section>
                )}

                {section === "appearance" && (
                  <section
                    id="settings-panel-appearance"
                    role="tabpanel"
                    aria-labelledby="settings-tab-appearance"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">Appearance</h3>
                    </header>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">How it looks</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              {resolvedTheme === "dark" ? (
                                <SolidMoon size={17} />
                              ) : (
                                <SolidSun size={17} />
                              )}
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label" id="settings-theme-label">
                                Theme
                              </span>
                              <span className="settings-row__hint">
                                Match Windows or pick Light or Dark
                              </span>
                            </div>
                          </div>
                          <SegmentedControl<ThemePreference>
                            aria-labelledby="settings-theme-label"
                            variant="tray"
                            size="sm"
                            value={themePreference}
                            onChange={onChangeTheme}
                            options={[
                              { value: "light", label: "Light" },
                              { value: "dark", label: "Dark" },
                              { value: "system", label: "System" },
                            ]}
                          />
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidMessage size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label" id="settings-bubble-label">
                                Your message bubbles
                              </span>
                              <span className="settings-row__hint">
                                Tint with each bot's color or stay neutral
                              </span>
                            </div>
                          </div>
                          <SegmentedControl<BubbleAccentMode>
                            aria-labelledby="settings-bubble-label"
                            variant="tray"
                            size="sm"
                            value={bubbleAccent}
                            onChange={onChangeBubbleAccent}
                            options={[
                              { value: "bot", label: "Bot color" },
                              { value: "neutral", label: "Neutral" },
                            ]}
                          />
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidDensity size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label" id="settings-density-label">
                                Chat density
                              </span>
                              <span className="settings-row__hint">
                                Adjust spacing between messages
                              </span>
                            </div>
                          </div>
                          <SegmentedControl<ChatDensity>
                            aria-labelledby="settings-density-label"
                            variant="tray"
                            size="sm"
                            value={chatDensity}
                            onChange={onChangeChatDensity}
                            options={[
                              { value: "comfortable", label: "Comfortable" },
                              { value: "compact", label: "Compact" },
                            ]}
                          />
                        </div>
                      </div>
                    </div>
                  </section>
                )}

                {section === "providers" && (
                  <section
                    id="settings-panel-providers"
                    role="tabpanel"
                    aria-labelledby="settings-tab-providers"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">Providers &amp; Keys</h3>
                      <p className="settings-pane__desc">
                        Run local models or store API keys in Windows Credential Manager
                      </p>
                    </header>

                    {providers.length === 0 ? (
                      <div className="settings-card">
                        <div className="settings-row">
                          <p className="settings-notice__text">
                            Provider settings require the Tauri desktop app (npm run tauri dev)
                          </p>
                        </div>
                      </div>
                    ) : (
                      <>
                        {onSaveWorkspaceDefault && cloudDefaultCandidates.length > 0 && (
                          <div className="settings-group">
                            <div className="settings-group__head">
                              <h4 className="settings-group__heading">Workspace default (Cloud)</h4>
                              <span className="settings-group__meta">
                                {workspaceDefaultModel
                                  ? `${providerLabel(providers, workspaceDefaultModel.provider)} · ${workspaceDefaultModel.model_id}`
                                  : "Not configured"}
                              </span>
                            </div>
                            <div className="settings-card">
                              <div className="settings-row">
                                <div className="settings-row__info">
                                  <p className="settings-row__hint m-0">
                                    New and inheriting desktop bots use this cloud model. Ollama and
                                    LM Studio stay explicit per-bot choices.
                                  </p>
                                </div>
                              </div>
                              <div className="settings-row flex-wrap gap-2">
                                <div className="min-w-[180px] flex-1">
                                  <Select
                                    value={defaultProviderDraft}
                                    onValueChange={(next) => {
                                      setDefaultProviderDraft(next);
                                      setDefaultModelDraft(defaultModelFor(providers, next));
                                    }}
                                  >
                                    <SelectTrigger aria-label="Workspace default cloud provider" className="w-full">
                                      <SelectValue placeholder="Choose cloud provider" />
                                    </SelectTrigger>
                                    <SelectContent>
                                      {cloudDefaultCandidates.map((opt) => (
                                        <SelectItem key={opt.provider} value={opt.provider}>
                                          <span className="provider-option-row">
                                            <ProviderLogo provider={opt.provider} size={14} />
                                            <span className="truncate">{opt.name || opt.provider}</span>
                                          </span>
                                        </SelectItem>
                                      ))}
                                    </SelectContent>
                                  </Select>
                                </div>
                                <div className="min-w-[200px] flex-[1.4]">
                                  <Input
                                    aria-label="Workspace default model ID"
                                    list="workspace-default-model-list"
                                    value={defaultModelDraft}
                                    onChange={(e) => setDefaultModelDraft(e.target.value)}
                                    placeholder="model-id"
                                  />
                                  <datalist id="workspace-default-model-list">
                                    {defaultModelSuggestions.map((m) => (
                                      <option key={m} value={m} />
                                    ))}
                                  </datalist>
                                </div>
                                <div className="flex items-center gap-2">
                                  <ActionButton
                                    type="button"
                                    variant="primary"
                                    size="md"
                                    disabled={
                                      busy ||
                                      savingDefault ||
                                      !defaultProviderDraft ||
                                      !defaultModelDraft.trim() ||
                                      !defaultDirty
                                    }
                                    onClick={() => void handleSaveDefaultClick()}
                                  >
                                    Save default
                                  </ActionButton>
                                  {workspaceDefaultModel && (
                                    <ActionButton
                                      type="button"
                                      variant="secondary"
                                      size="md"
                                      disabled={busy || savingDefault}
                                      onClick={() => void handleClearDefaultClick()}
                                    >
                                      Clear
                                    </ActionButton>
                                  )}
                                </div>
                              </div>
                            </div>
                          </div>
                        )}

                        <AcpAgentsSection
                          busy={busy}
                          workspaceDefaultModel={workspaceDefaultModel}
                          onUseAsDefault={onSaveWorkspaceDefault}
                        />

                        {cloudProviders.length > 0 && (
                          <div className="settings-group">
                            <div className="settings-group__head">
                              <h4 className="settings-group__heading">Cloud</h4>
                              <span className="settings-group__meta">
                                Saved in Windows Credential Manager
                              </span>
                            </div>
                            {splitCloudGroups ? (
                              <div className="provider-cloud-split">
                                <div className="provider-subhead">Configured</div>
                                <div className="settings-card provider-acc-list">
                                  {configuredCloudProviders.map(renderProviderRow)}
                                </div>
                                <div className="provider-subhead provider-subhead--spaced">
                                  Available
                                </div>
                                <div className="settings-card provider-acc-list">
                                  {availableCloudProviders.map(renderProviderRow)}
                                </div>
                              </div>
                            ) : (
                              <div className="settings-card provider-acc-list">
                                {[...configuredCloudProviders, ...availableCloudProviders].map(
                                  renderProviderRow,
                                )}
                              </div>
                            )}
                          </div>
                        )}

                        {localProviders.length > 0 && (
                          <div className="settings-group">
                            <div className="settings-group__head">
                              <h4 className="settings-group__heading">Local</h4>
                              <span className="settings-group__meta">Runs on this PC</span>
                            </div>
                            <div className="settings-card provider-acc-list">
                              {localProviders.map(renderProviderRow)}
                            </div>
                          </div>
                        )}

                        <div className="settings-group">
                          <div className="settings-group__head">
                            <h4 className="settings-group__heading">Custom</h4>
                            {customFormMode === null && (
                              <ActionButton
                                type="button"
                                variant="secondary"
                                size="lg"
                                disabled={busy}
                                icon={<Plus size={16} strokeWidth={1.5} />}
                                onClick={() => setCustomFormMode("new")}
                              >
                                Add provider
                              </ActionButton>
                            )}
                          </div>

                          {customFormMode !== null && (
                            <CustomProviderForm
                              initial={customFormMode === "new" ? null : customFormMode}
                              busy={busy}
                              onSubmit={handleSaveCustomProvider}
                              onCancel={() => setCustomFormMode(null)}
                            />
                          )}

                          {customProviders.length > 0 ? (
                            <div className="settings-card provider-acc-list">
                              {customProviders.map(renderProviderRow)}
                            </div>
                          ) : (
                            customFormMode === null && (
                              <p className="settings-empty-note">
                                Add any OpenAI- or Anthropic-compatible gateway, local server, or
                                proxy
                              </p>
                            )
                          )}
                        </div>
                      </>
                    )}
                  </section>
                )}

                {section === "connectors" && open && (
                  <section
                    id="settings-panel-connectors"
                    role="tabpanel"
                    aria-labelledby="settings-tab-connectors"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">Connectors</h3>
                      <p className="settings-pane__desc">
                        Connect accounts once and choose which bots can use them
                      </p>
                    </header>
                    <ConnectorsSection
                      active={open && section === "connectors"}
                      bots={bots.filter((b) => b.execution_target === "local")}
                      onOpenMcp={() => setSection("mcp")}
                    />
                  </section>
                )}

                {section === "mcp" && (
                  <section
                    id="settings-panel-mcp"
                    role="tabpanel"
                    aria-labelledby="settings-tab-mcp"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">MCP &amp; Browser</h3>
                      <p className="settings-pane__desc">
                        Connect local MCP servers and render JavaScript pages with your installed browser
                      </p>
                    </header>
                    <McpServersSection active={open && section === "mcp"} />
                  </section>
                )}

                {section === "daemon" && (
                  <section
                    id="settings-panel-daemon"
                    role="tabpanel"
                    aria-labelledby="settings-tab-daemon"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">24/7 Daemon</h3>
                      <p className="settings-pane__desc">
                        Local schedules run while WiskBot is open. The daemon handles 24/7 bots.
                      </p>
                    </header>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Background worker</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <div className="settings-row__info">
                            <span className="settings-row__label" id="settings-daemon-host-label">
                              Host
                            </span>
                            <span className="settings-row__hint">
                              Run 24/7 bots on this PC or connect to an always-on host
                            </span>
                          </div>
                          <SegmentedControl<DaemonConnectionMode>
                            aria-labelledby="settings-daemon-host-label"
                            variant="tray"
                            size="sm"
                            value={daemonModeDraft}
                            onChange={(next) => {
                              setDaemonModeDraft(next);
                              setRemoteTestState(null);
                              if (next === "local" && isRemoteModeActive) {
                                void onSaveDaemonConnection({
                                  mode: "local",
                                  remoteUrl: remoteUrlDraft.trim() || daemonConnection?.remote_url || null,
                                  remoteToken: null,
                                });
                              }
                            }}
                            options={[
                              { value: "local", label: "This PC" },
                              { value: "remote", label: "Remote host" },
                            ]}
                          />
                        </div>

                        {!showRemoteHostPanel ? (
                          <div className="settings-row">
                            <div className="settings-row__info">
                              <span className="settings-row__label">
                                <span
                                  className={`settings-status-dot ${daemonOnline ? "settings-status-dot--ok" : "settings-status-dot--muted"}`}
                                  aria-hidden="true"
                                />
                                <span>{daemonOnline ? "Running" : "Stopped"}</span>
                              </span>
                              <span className="settings-daemon-banner__meta">
                                {daemonOnline && daemonStatus
                                  ? `127.0.0.1:${daemonStatus.port} · Up ${formatUptime(daemonStatus.uptime_secs)} · ${daemonStatus.active_bots.length} ${daemonStatus.active_bots.length === 1 ? "bot" : "bots"} · ${daemonStatus.total_pending_approvals} queued`
                                  : "Start to run routines for bots set to 24/7 Daemon"}
                              </span>
                            </div>
                            <ActionButton
                              type="button"
                              variant={daemonOnline ? "destructive" : "primary"}
                              size="lg"
                              loading={daemonBusy}
                              icon={<Power size={16} strokeWidth={1.5} />}
                              onClick={onToggleDaemon}
                            >
                              {daemonBusy
                                ? daemonOnline
                                  ? "Stopping"
                                  : "Starting"
                                : daemonOnline
                                  ? "Stop daemon"
                                  : "Start daemon"}
                            </ActionButton>
                          </div>
                        ) : (
                          <>
                            <div className="settings-row">
                              <div className="settings-row__info">
                                <span className="settings-row__label">
                                  <span
                                    className={`settings-status-dot ${isRemoteModeActive && daemonOnline ? "settings-status-dot--ok" : "settings-status-dot--muted"}`}
                                    aria-hidden="true"
                                  />
                                  <span>
                                    {isRemoteModeActive && daemonOnline
                                      ? "Connected"
                                      : isRemoteModeActive
                                        ? "Offline"
                                        : "Not active"}
                                  </span>
                                </span>
                                <span className="settings-daemon-banner__meta">
                                  {daemonConnection?.last_synced_at
                                    ? `Last synced ${new Date(daemonConnection.last_synced_at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`
                                    : "Save URL and token below to sync remote bots"}
                                </span>
                              </div>
                              {isRemoteModeActive && (
                                <ActionButton
                                  type="button"
                                  variant="secondary"
                                  size="lg"
                                  loading={daemonSyncing}
                                  disabled={daemonBusy}
                                  icon={<RefreshCw size={15} strokeWidth={1.5} />}
                                  onClick={onSyncDaemon}
                                >
                                  {daemonSyncing ? "Syncing" : "Sync now"}
                                </ActionButton>
                              )}
                            </div>

                            <form
                              className="settings-row settings-row--stack"
                              onSubmit={(e) => {
                                e.preventDefault();
                                void handleSaveRemoteDaemon(false);
                              }}
                            >
                              <div className="field">
                                <label className="field__label" htmlFor="settings-remote-daemon-url">
                                  Remote URL
                                </label>
                                <Input
                                  id="settings-remote-daemon-url"
                                  className="settings-input"
                                  value={remoteUrlDraft}
                                  onChange={(e) => setRemoteUrlDraft(e.target.value)}
                                  placeholder="https://daemon.example.com or http://100.x.y.z:47831"
                                />
                                <span className="field__hint">
                                  Use HTTPS for public hosts, or HTTP for Tailscale / local LAN
                                </span>
                              </div>

                              <div className="field">
                                <label className="field__label" htmlFor="settings-remote-daemon-token">
                                  Bearer token
                                </label>
                                <div className="key-input-row">
                                  <Input
                                    id="settings-remote-daemon-token"
                                    className="settings-input"
                                    type="password"
                                    autoComplete="off"
                                    value={remoteTokenDraft}
                                    onChange={(e) => setRemoteTokenDraft(e.target.value)}
                                    placeholder={
                                      daemonConnection?.has_remote_token
                                        ? "Saved in OS keyring · paste to replace"
                                        : "Paste remote daemon_token (32+ chars)"
                                    }
                                  />
                                  {daemonConnection?.has_remote_token && (
                                    <ActionButton
                                      type="button"
                                      variant="destructive"
                                      size="lg"
                                      disabled={daemonBusy}
                                      onClick={() => void handleSaveRemoteDaemon(true)}
                                    >
                                      Remove
                                    </ActionButton>
                                  )}
                                </div>
                              </div>

                              {remoteTestState && (
                                <div
                                  className="provider-acc-notice"
                                  role={remoteTestState.tone === "error" ? "alert" : "status"}
                                  data-tone={remoteTestState.tone === "error" ? "error" : "ok"}
                                >
                                  {remoteTestState.tone === "ok" ? (
                                    <Check size={14} strokeWidth={1.5} aria-hidden="true" />
                                  ) : (
                                    <AlertTriangle size={14} strokeWidth={1.5} aria-hidden="true" />
                                  )}
                                  <span>{remoteTestState.message}</span>
                                </div>
                              )}

                              {!remoteTestState && daemonConnection?.last_sync_error && isRemoteModeActive && (
                                <div className="provider-acc-notice" role="status" data-tone="warn">
                                  <AlertTriangle size={14} strokeWidth={1.5} aria-hidden="true" />
                                  <span>{daemonConnection.last_sync_error}</span>
                                </div>
                              )}

                              <div className="provider-row__footer">
                                <span className="field__hint">
                                  Stored in Windows Credential Manager
                                </span>
                                <div className="provider-row__actions">
                                  <ActionButton
                                    type="button"
                                    variant="secondary"
                                    size="lg"
                                    loading={testingRemote}
                                    disabled={daemonBusy || !remoteUrlDraft.trim()}
                                    icon={<RefreshCw size={15} strokeWidth={1.5} />}
                                    onClick={() => void handleTestRemoteDaemon()}
                                  >
                                    {testingRemote ? "Testing" : "Test"}
                                  </ActionButton>
                                  <ActionButton
                                    type="submit"
                                    variant="primary"
                                    size="lg"
                                    loading={daemonBusy}
                                    disabled={!remoteUrlDraft.trim()}
                                    icon={<Check size={15} strokeWidth={1.5} />}
                                  >
                                    Save
                                  </ActionButton>
                                </div>
                              </div>
                            </form>
                          </>
                        )}
                      </div>
                    </div>

                    {isRemoteModeActive && syncConflicts.length > 0 && onResolveSyncConflict && (
                      <div className="settings-group">
                        <div className="settings-group__head">
                          <h4 className="settings-group__heading">Sync conflicts</h4>
                          <span className="settings-group__meta">
                            {syncConflicts.length} {syncConflicts.length === 1 ? "file" : "files"} need resolution
                          </span>
                        </div>
                        <div className="settings-card">
                          {syncConflicts.map((conflict) => {
                            const key = `${conflict.bot_id}:${conflict.file}`;
                            const isResolving = resolvingConflictKey === key;
                            const botLabel =
                              bots.find((b) => b.id === conflict.bot_id)?.name ?? conflict.bot_id;
                            return (
                              <div key={key} className="settings-row">
                                <div className="settings-row__info min-w-0">
                                  <span className="settings-row__label">
                                    {botLabel} · <code>{conflict.file}</code>
                                  </span>
                                  <span className="settings-row__hint break-words">
                                    {conflict.message || "Modified both locally and on the remote daemon."}
                                  </span>
                                </div>
                                <div className="flex items-center gap-1.5 shrink-0">
                                  <ActionButton
                                    type="button"
                                    variant="secondary"
                                    size="sm"
                                    loading={isResolving}
                                    disabled={daemonSyncing || (Boolean(resolvingConflictKey) && !isResolving)}
                                    onClick={() =>
                                      void onResolveSyncConflict(conflict.bot_id, conflict.file, "local")
                                    }
                                  >
                                    Keep Local
                                  </ActionButton>
                                  <ActionButton
                                    type="button"
                                    variant="primary"
                                    size="sm"
                                    loading={isResolving}
                                    disabled={daemonSyncing || (Boolean(resolvingConflictKey) && !isResolving)}
                                    onClick={() =>
                                      void onResolveSyncConflict(conflict.bot_id, conflict.file, "remote")
                                    }
                                  >
                                    Take Remote
                                  </ActionButton>
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    )}

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Active 24/7 bots</h4>
                      <div className="settings-card">
                        {daemonStatus && daemonStatus.active_bots.length > 0 ? (
                          daemonStatus.active_bots.map((bot) => {
                            const activeRoutines = bot.routines.filter((r) => r.enabled).length;
                            return (
                              <div key={bot.id} className="settings-row">
                                <div className="settings-row__info">
                                  <span className="settings-row__label">{bot.name}</span>
                                  <span className="settings-row__hint settings-tabular">
                                    {activeRoutines} {activeRoutines === 1 ? "routine" : "routines"}
                                    {bot.catch_up_missed ? " · Wake catch-up on" : ""}
                                    {bot.pending_approvals > 0
                                      ? ` · ${bot.pending_approvals} pending`
                                      : ""}
                                  </span>
                                </div>
                                <ActionButton
                                  type="button"
                                  variant="secondary"
                                  size="lg"
                                  onClick={() => {
                                    onSelectBot(bot.id);
                                    onClose();
                                  }}
                                >
                                  Open
                                </ActionButton>
                              </div>
                            );
                          })
                        ) : (
                          <div className="settings-row">
                            <span className="settings-row__hint">
                              No bots use the daemon yet. Switch a bot in its Routines tab to
                              24/7 Daemon.
                            </span>
                          </div>
                        )}
                      </div>
                    </div>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Run on another machine</h4>
                      <div className="settings-card">
                        <div className="settings-row settings-row--stack">
                          <div className="settings-copy-box">
                            <code className="settings-copy-box__code" title={daemonCliCommand}>
                              {daemonCliCommand}
                            </code>
                            <ActionButton
                              type="button"
                              variant="secondary"
                              size="lg"
                              icon={
                                copiedKey === "daemon-cmd" ? (
                                  <Check size={16} strokeWidth={1.5} />
                                ) : (
                                  <Copy size={16} strokeWidth={1.5} />
                                )
                              }
                              onClick={() => void copyText("daemon-cmd", daemonCliCommand)}
                            >
                              {copiedKey === "daemon-cmd" ? "Copied" : "Copy"}
                            </ActionButton>
                          </div>
                          <p className="field__hint">
                            Bind to your Tailscale IP or put behind an HTTPS reverse proxy. Remote
                            shutdown stays disabled unless --allow-remote-shutdown is passed.
                          </p>
                        </div>
                      </div>
                    </div>

                    <TelegramBridgeSection busy={busy} />
                  </section>
                )}

                {section === "workspace" && (
                  <section
                    id="settings-panel-workspace"
                    role="tabpanel"
                    aria-labelledby="settings-tab-workspace"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">Workspace &amp; Safety</h3>
                      <p className="settings-pane__desc">
                        Every bot is stored as plain files on your disk
                      </p>
                    </header>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Protection</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidKey size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Credentials</span>
                              <span className="settings-row__hint">
                                API keys stay in Windows Credential Manager, never in JSON
                              </span>
                            </div>
                          </div>
                          <span className="provider-state provider-state--ok">
                            <Check size={15} strokeWidth={1.5} aria-hidden="true" />
                            <span>Active</span>
                          </span>
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidShield size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Action approvals</span>
                              <span className="settings-row__hint">
                                File edits and shell commands always ask first
                              </span>
                            </div>
                          </div>
                          <span className="provider-state provider-state--ok">
                            <Check size={15} strokeWidth={1.5} aria-hidden="true" />
                            <span>Enforced</span>
                          </span>
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__main">
                            <span className="settings-row__leading" aria-hidden="true">
                              <SolidServer size={17} />
                            </span>
                            <div className="settings-row__info">
                              <span className="settings-row__label">Localhost API</span>
                              <span className="settings-row__hint">
                                Bound to 127.0.0.1 with bearer token auth
                              </span>
                            </div>
                          </div>
                          <span
                            className={`provider-state ${daemonOnline ? "provider-state--ok" : "provider-state--muted"}`}
                          >
                            {daemonOnline && (
                              <Check size={15} strokeWidth={1.5} aria-hidden="true" />
                            )}
                            <span>{daemonOnline ? "Online" : "Offline"}</span>
                          </span>
                        </div>
                      </div>
                    </div>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">Storage</h4>
                      <div className="settings-card">
                        <div className="settings-row settings-row--stack">
                          <div className="settings-row__info">
                            <span className="settings-row__label">Bots folder</span>
                            <span className="settings-row__hint">
                              Bot settings, instructions, memory, chat history, and audit logs
                            </span>
                          </div>
                          <div className="settings-copy-box">
                            <FolderOpen
                              size={16}
                              strokeWidth={1.5}
                              aria-hidden="true"
                              className="settings-copy-box__icon"
                            />
                            <code
                              className="settings-copy-box__code"
                              title={workspaceInfo?.bots_dir ?? undefined}
                            >
                              {workspaceInfo?.bots_dir ?? "Not available in browser preview"}
                            </code>
                            {workspaceInfo && (
                              <ActionButton
                                type="button"
                                variant="secondary"
                                size="lg"
                                icon={
                                  copiedKey === "bots-dir" ? (
                                    <Check size={16} strokeWidth={1.5} />
                                  ) : (
                                    <Copy size={16} strokeWidth={1.5} />
                                  )
                                }
                                onClick={() => void copyText("bots-dir", workspaceInfo.bots_dir)}
                              >
                                {copiedKey === "bots-dir" ? "Copied" : "Copy"}
                              </ActionButton>
                            )}
                          </div>
                        </div>

                        <div className="settings-row settings-row--stack">
                          <div className="settings-row__info">
                            <span className="settings-row__label">App data folder</span>
                            <span className="settings-row__hint">
                              Workspace state, queued approvals, and daemon runtime
                            </span>
                          </div>
                          <div className="settings-copy-box">
                            <FolderOpen
                              size={16}
                              strokeWidth={1.5}
                              aria-hidden="true"
                              className="settings-copy-box__icon"
                            />
                            <code
                              className="settings-copy-box__code"
                              title={workspaceInfo?.data_dir ?? undefined}
                            >
                              {workspaceInfo?.data_dir ?? "Not available in browser preview"}
                            </code>
                            {workspaceInfo && (
                              <ActionButton
                                type="button"
                                variant="secondary"
                                size="lg"
                                icon={
                                  copiedKey === "data-dir" ? (
                                    <Check size={16} strokeWidth={1.5} />
                                  ) : (
                                    <Copy size={16} strokeWidth={1.5} />
                                  )
                                }
                                onClick={() => void copyText("data-dir", workspaceInfo.data_dir)}
                              >
                                {copiedKey === "data-dir" ? "Copied" : "Copy"}
                              </ActionButton>
                            )}
                          </div>
                        </div>

                        <div className="settings-row">
                          <div className="settings-row__info">
                            <span className="settings-row__label">Rescan folders</span>
                            <span className="settings-row__hint">
                              Reload bots edited outside WiskBot
                            </span>
                          </div>
                          <ActionButton
                            type="button"
                            variant="secondary"
                            size="lg"
                            loading={busy}
                            icon={<RefreshCw size={16} strokeWidth={1.5} />}
                            onClick={() => {
                              onRefreshWorkspace();
                              onClose();
                            }}
                          >
                            Rescan
                          </ActionButton>
                        </div>
                      </div>
                    </div>
                  </section>
                )}

                {section === "shortcuts" && (
                  <section
                    id="settings-panel-shortcuts"
                    role="tabpanel"
                    aria-labelledby="settings-tab-shortcuts"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">Shortcuts</h3>
                      <p className="settings-pane__desc">
                        Move between bots, panels, and settings with the keyboard
                      </p>
                    </header>

                    {shortcutGroups.map((group) => (
                      <div key={group.heading} className="settings-group">
                        <h4 className="settings-group__heading">{group.heading}</h4>
                        <div className="settings-card">
                          {group.items.map((item) => (
                            <div key={item.action} className="shortcut-row">
                              <span className="shortcut-row__label">{item.action}</span>
                              <span className="shortcut-row__keys">
                                <Kbd
                                  keys={item.keys.map((k) => (k === "Ctrl" ? "mod" : k))}
                                  size="md"
                                />
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    ))}
                  </section>
                )}

                {section === "about" && (
                  <section
                    id="settings-panel-about"
                    role="tabpanel"
                    aria-labelledby="settings-tab-about"
                    className="settings-pane"
                  >
                    <header className="settings-pane__header">
                      <h3 className="settings-pane__title">About</h3>
                      <p className="settings-pane__desc">
                        Open, local-first multi-agent workspace
                      </p>
                    </header>

                    <div className="settings-group">
                      <h4 className="settings-group__heading">WiskBot</h4>
                      <div className="settings-card">
                        <div className="settings-row">
                          <span className="settings-row__label">Version</span>
                          <span className="settings-row__value">v0.1.0</span>
                        </div>
                        <div className="settings-row">
                          <span className="settings-row__label">Architecture</span>
                          <span className="settings-row__value">Local-first · Folder-as-a-Bot</span>
                        </div>
                        <div className="settings-row">
                          <span className="settings-row__label">Data ownership</span>
                          <span className="settings-row__value">Plain Markdown &amp; JSON on disk</span>
                        </div>
                        <div className="settings-row">
                          <span className="settings-row__label">Platform</span>
                          <span className="settings-row__value">Windows · Rust + Tauri v2</span>
                        </div>
                      </div>
                    </div>
                  </section>
                )}
              </div>
            </ScrollArea>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
