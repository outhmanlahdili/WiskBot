import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FolderOpen,
  Keyboard,
  Moon,
  PencilEdit,
  Plug,
  Plus,
  Power,
  RefreshCw,
  Search,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  Trash2,
  X,
} from "@/components/icons";
import type {
  BotSummary,
  DaemonStatusResponse,
  ProviderHealth,
  ProviderSettingsSummary,
  UpsertCustomProviderRequest,
  WorkspaceInfo,
} from "../types/bot";
import { ProviderLogo } from "./ProviderLogo";
import { CustomProviderForm } from "./settings/CustomProviderForm";
import { Badge } from "@/components/ui/badge-clean";
import { Button as ActionButton } from "@/components/ui/button-clean";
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
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

export type SettingsSection =
  | "general"
  | "providers"
  | "daemon"
  | "workspace"
  | "shortcuts";

export type ChatDensity = "comfortable" | "compact";

interface SettingsModalProps {
  open: boolean;
  initialSection: SettingsSection;
  theme: "light" | "dark";
  chatDensity: ChatDensity;
  workspaceInfo: WorkspaceInfo | null;
  bots: BotSummary[];
  providers: ProviderSettingsSummary[];
  healthByProvider: Record<string, ProviderHealth | undefined>;
  daemonStatus: DaemonStatusResponse | null;
  daemonBusy: boolean;
  busy: boolean;
  onClose: () => void;
  onChangeTheme: (theme: "light" | "dark") => void;
  onChangeChatDensity: (density: ChatDensity) => void;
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
  onRefreshWorkspace: () => void;
  onSelectBot: (botId: string) => void;
}

export const NAV_ITEMS: Array<{
  id: SettingsSection;
  label: string;
  keywords: string;
  icon: typeof SlidersHorizontal;
}> = [
  {
    id: "general",
    label: "General",
    keywords: "theme dark light appearance density compact comfortable snapshot",
    icon: SlidersHorizontal,
  },
  {
    id: "providers",
    label: "Providers & Keys",
    keywords:
      "ollama lm studio openrouter groq gemini google ai studio openai anthropic deepseek mistral xai together custom api key keyring url models",
    icon: Plug,
  },
  {
    id: "daemon",
    label: "24/7 Daemon",
    keywords: "daemon background worker schedule routine vps headless port uptime approvals",
    icon: Server,
  },
  {
    id: "workspace",
    label: "Workspace & Safety",
    keywords: "folder disk path bots config skill memory permissions safety keyring audit",
    icon: ShieldCheck,
  },
  {
    id: "shortcuts",
    label: "Shortcuts",
    keywords: "keyboard hotkeys ctrl keys enter escape search",
    icon: Keyboard,
  },
];

const BUILTIN_ENV_HINT: Record<string, string> = {
  openrouter: "Free & BYOK · OPENROUTER_API_KEY",
  groq: "Free tier & BYOK · GROQ_API_KEY",
  google_ai_studio: "Free tier & BYOK · GEMINI_API_KEY",
  openai: "BYOK · OPENAI_API_KEY",
  anthropic: "BYOK · ANTHROPIC_API_KEY",
  deepseek: "BYOK · DEEPSEEK_API_KEY",
  mistral: "BYOK · MISTRAL_API_KEY",
  xai: "BYOK · XAI_API_KEY",
  together: "BYOK · TOGETHER_API_KEY",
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

function formatClock(iso: string | null): string {
  if (!iso) return "—";
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) return iso;
  return dt.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function SettingsModal({
  open,
  initialSection,
  theme,
  chatDensity,
  workspaceInfo,
  bots,
  providers,
  healthByProvider,
  daemonStatus,
  daemonBusy,
  busy,
  onClose,
  onChangeTheme,
  onChangeChatDensity,
  onSaveProvider,
  onUpsertCustomProvider,
  onDeleteCustomProvider,
  onDeleteKey,
  onTestProvider,
  onToggleDaemon,
  onRefreshWorkspace,
  onSelectBot,
}: SettingsModalProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [navSearch, setNavSearch] = useState("");
  const [urlDrafts, setUrlDrafts] = useState<Record<string, string>>({});
  const [keyDrafts, setKeyDrafts] = useState<Record<string, string>>({});
  const [expandedProvider, setExpandedProvider] = useState<string | null>(null);
  const [confirmRemoveProvider, setConfirmRemoveProvider] = useState<string | null>(null);
  const [confirmDeleteCustom, setConfirmDeleteCustom] = useState<string | null>(null);
  const [customFormMode, setCustomFormMode] = useState<null | "new" | ProviderSettingsSummary>(null);
  const [testingProvider, setTestingProvider] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const closeBtnRef = useRef<HTMLButtonElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const navRefs = useRef<Record<SettingsSection, HTMLButtonElement | null>>({
    general: null,
    providers: null,
    daemon: null,
    workspace: null,
    shortcuts: null,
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
      setConfirmRemoveProvider(null);
      setConfirmDeleteCustom(null);
      setCustomFormMode(null);
    }
  }, [open, initialSection, providers]);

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

  const daemonOnline = Boolean(daemonStatus?.online);
  const remoteBotsCount = bots.filter((b) => b.execution_target === "remote").length;
  const configuredKeysCount = providers.filter((p) => p.has_api_key).length;
  const localProviders = providers.filter((p) => p.category === "local");
  const cloudProviders = providers.filter((p) => p.category === "cloud");
  const customProviders = providers.filter((p) => p.category === "custom");

  const daemonCliCommand = workspaceInfo
    ? `wiskbot-daemon --data-dir "${workspaceInfo.data_dir}" --port ${daemonStatus?.port ?? 17890}`
    : `wiskbot-daemon --port ${daemonStatus?.port ?? 17890}`;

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

    // Local runners that are stopped stay neutral (not an error); real auth errors stay red.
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
          ? "Keyring"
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
      : item.has_api_key
        ? "ok"
        : "muted";

    const subSummary =
      health?.available && health.models.length > 0
        ? health.models.slice(0, 2).join(", ") +
          (health.models.length > 2 ? ` +${health.models.length - 2}` : "")
        : item.is_custom
          ? `${item.api_format === "anthropic" ? "Anthropic API" : "OpenAI API"} · ${item.base_url}`
          : item.category === "cloud"
            ? (BUILTIN_ENV_HINT[item.provider] ?? defaultUrl)
            : currentUrl || defaultUrl;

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
            <ProviderLogo provider={item.provider} size={15} tile />
            <span className="provider-acc-trigger__text">
              <span className="provider-acc-trigger__name">{label}</span>
              <span className="provider-acc-trigger__sub">{subSummary}</span>
            </span>
          </span>

          <span className="provider-acc-trigger__right">
            <span className={`provider-state provider-state--${statusKind}`}>
              <span className="provider-state__dot" aria-hidden="true" />
              <span>{statusText}</span>
            </span>
            {isExpanded ? (
              <ChevronDown size={14} strokeWidth={1.5} className="provider-acc-trigger__chev" aria-hidden="true" />
            ) : (
              <ChevronRight size={14} strokeWidth={1.5} className="provider-acc-trigger__chev" aria-hidden="true" />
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
                  {item.api_format === "anthropic" ? "Anthropic-compatible" : "OpenAI-compatible"} ·{" "}
                  {item.base_url}
                </span>
                <div className="provider-row__actions">
                  {!confirmingDelete ? (
                    <>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={busy}
                        icon={<PencilEdit size={13} strokeWidth={1.5} />}
                        onClick={() => setCustomFormMode(item)}
                      >
                        Edit
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="destructive"
                        size="sm"
                        disabled={busy}
                        icon={<Trash2 size={13} strokeWidth={1.5} />}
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
                        size="sm"
                        loading={busy}
                        onClick={() => void handleDeleteCustom(item.provider)}
                      >
                        Confirm
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="sm"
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
                        ? "Saved in Windows Keyring · paste to replace"
                        : "Paste API key"
                    }
                  />
                  {item.key_source === "keyring" && !confirmingRemove && (
                    <ActionButton
                      type="button"
                      variant="destructive"
                      size="md"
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
                        size="md"
                        loading={busy}
                        onClick={() => void handleClearKey(item.provider)}
                      >
                        Confirm
                      </ActionButton>
                      <ActionButton
                        type="button"
                        variant="ghost"
                        size="md"
                        disabled={busy}
                        onClick={() => setConfirmRemoveProvider(null)}
                      >
                        Cancel
                      </ActionButton>
                    </div>
                  )}
                </div>
              </div>
            )}

            {showLocalEndpointField && (
              <div className="field">
                <label className="field__label" htmlFor={`settings-url-${item.provider}`}>
                  Endpoint URL
                </label>
                <Input
                  id={`settings-url-${item.provider}`}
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
              <div className="provider-model-chips" aria-label="Available models">
                {health.models.slice(0, 6).map((modelName) => (
                  <span key={modelName} className="provider-model-chip" title={modelName}>
                    {modelName}
                  </span>
                ))}
                {health.models.length > 6 && (
                  <span className="provider-model-chip provider-model-chip--more">
                    +{health.models.length - 6} more
                  </span>
                )}
              </div>
            )}

            {health && !health.available && (
              <p className="provider-acc-message">{health.status_message}</p>
            )}

            <div className="provider-row__footer">
              <div className="provider-row__footer-meta">
                {showLocalEndpointField ? (
                  <span className="field__hint">Default {defaultUrl}</span>
                ) : item.category === "cloud" ? (
                  <span className="field__hint">{defaultUrl}</span>
                ) : (
                  <span className="field__hint">
                    Default model: {item.default_model}
                  </span>
                )}
              </div>

              <div className="provider-row__actions">
                <ActionButton
                  type="button"
                  variant="secondary"
                  size="md"
                  loading={isTesting}
                  disabled={busy}
                  icon={<RefreshCw size={13} strokeWidth={1.5} />}
                  onClick={() => void handleTestRow(item.provider)}
                >
                  {isTesting ? "Checking" : hasPendingKey ? "Save & test" : "Test"}
                </ActionButton>
                <ActionButton
                  type="submit"
                  variant="primary"
                  size="md"
                  loading={busy}
                  icon={<Check size={13} strokeWidth={1.5} />}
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
          Appearance, providers, daemon, workspace safety and keyboard shortcuts.
        </DialogDescription>
      <div className="settings-modal">
        <aside className="settings-modal__nav" aria-label="Settings sections">
          <div className="settings-modal__nav-header">
            <h2 id="settings-modal-title" className="settings-modal__title">
              Settings
            </h2>
          </div>

          <div className="settings-search-box">
            <Search
              size={14}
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
                <X size={12} strokeWidth={1.5} aria-hidden="true" />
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
              <p className="settings-nav-empty">No matching settings.</p>
            ) : (
              filteredNavItems.map((item, idx) => {
                const Icon = item.icon;
                const active = section === item.id;
                return (
                  <button
                    key={item.id}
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
                    <Icon size={16} strokeWidth={1.5} aria-hidden="true" className="settings-nav-item__icon" />
                    <span className="settings-nav-item__label">{item.label}</span>
                    {item.id === "daemon" && (
                      <span
                        className={`status-dot ${daemonOnline ? "" : "status-dot--muted"}`}
                        aria-hidden="true"
                      />
                    )}
                    {item.id === "providers" && configuredKeysCount > 0 && (
                      <span className="settings-nav-item__count">{configuredKeysCount}</span>
                    )}
                  </button>
                );
              })
            )}
          </div>

          <div className="settings-modal__nav-footer">
            <span>WiskBot v0.1.0</span>
            <span>Local-first</span>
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
                icon={<X size={15} strokeWidth={1.5} />}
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
                <p className="settings-pane__desc">
                  Appearance and reading density for your desktop workspace
                </p>
              </header>

              <div className="settings-group settings-group--card">
                <div className="settings-row">
                  <div className="settings-row__info">
                    <span className="settings-row__label" id="settings-theme-label">
                      Theme
                    </span>
                    <span className="settings-row__hint">
                      Switch between light paper and dark graphite surfaces
                    </span>
                  </div>
                  <SegmentedControl<"light" | "dark">
                    aria-labelledby="settings-theme-label"
                    variant="tray"
                    size="sm"
                    value={theme}
                    onChange={onChangeTheme}
                    options={[
                      { value: "light", label: "Light", icon: <Sun size={14} strokeWidth={1.5} /> },
                      { value: "dark", label: "Dark", icon: <Moon size={14} strokeWidth={1.5} /> },
                    ]}
                  />
                </div>

                <div className="settings-row">
                  <div className="settings-row__info">
                    <span className="settings-row__label" id="settings-density-label">
                      Chat density
                    </span>
                    <span className="settings-row__hint">
                      Vertical spacing between messages in the thread
                    </span>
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

              <div className="settings-group">
                <h4 className="settings-group__heading">Workspace snapshot</h4>
                <div className="settings-snapshot-bar">
                  <div className="settings-snapshot-cell">
                    <span className="settings-snapshot-cell__label">Local bots</span>
                    <span className="settings-snapshot-cell__value">{bots.length}</span>
                  </div>
                  <div className="settings-snapshot-cell">
                    <span className="settings-snapshot-cell__label">24/7 active</span>
                    <span className="settings-snapshot-cell__value">{remoteBotsCount}</span>
                  </div>
                  <div className="settings-snapshot-cell">
                    <span className="settings-snapshot-cell__label">Saved keys</span>
                    <span className="settings-snapshot-cell__value">{configuredKeysCount}</span>
                  </div>
                  <div className="settings-snapshot-cell">
                    <span className="settings-snapshot-cell__label">Daemon</span>
                    <span className="settings-snapshot-cell__value">
                      <span
                        className={`status-dot ${daemonOnline ? "" : "status-dot--muted"}`}
                        aria-hidden="true"
                      />
                      <span>{daemonOnline ? "Online" : "Offline"}</span>
                    </span>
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
                  Local model runners or free-tier BYOK keys stored in Windows Credential Manager
                </p>
              </header>

              {providers.length === 0 ? (
                <div className="settings-empty-card">
                  <p className="settings-empty-card__text">
                    Provider settings require the Tauri desktop app (<code>npm run tauri dev</code>)
                  </p>
                </div>
              ) : (
                <>
                  {localProviders.length > 0 && (
                    <div className="settings-group">
                      <div className="settings-group__head">
                        <h4 className="settings-group__heading">Local runners</h4>
                        <span className="settings-group__meta">No key needed</span>
                      </div>
                      <div className="settings-group--card">
                        {localProviders.map(renderProviderRow)}
                      </div>
                    </div>
                  )}

                  {cloudProviders.length > 0 && (
                    <div className="settings-group">
                      <div className="settings-group__head">
                        <h4 className="settings-group__heading">Cloud &amp; BYOK</h4>
                        <span className="settings-group__meta">OS Keyring</span>
                      </div>
                      <div className="settings-group--card">
                        {cloudProviders.map(renderProviderRow)}
                      </div>
                    </div>
                  )}

                  <div className="settings-group">
                    <div className="settings-group__head">
                      <h4 className="settings-group__heading">Custom providers</h4>
                      {customFormMode === null && (
                        <ActionButton
                          type="button"
                          variant="secondary"
                          size="sm"
                          disabled={busy}
                          icon={<Plus size={13} strokeWidth={1.5} />}
                          onClick={() => setCustomFormMode("new")}
                        >
                          Add provider
                        </ActionButton>
                      )}
                    </div>

                    {customFormMode !== null && (
                      <div className="settings-group--card">
                        <CustomProviderForm
                          initial={customFormMode === "new" ? null : customFormMode}
                          busy={busy}
                          onSubmit={handleSaveCustomProvider}
                          onCancel={() => setCustomFormMode(null)}
                        />
                      </div>
                    )}

                    {customProviders.length > 0 ? (
                      <div className="settings-group--card">
                        {customProviders.map(renderProviderRow)}
                      </div>
                    ) : (
                      customFormMode === null && (
                        <p className="settings-group__empty-hint">
                          Add any OpenAI- or Anthropic-compatible gateway, local server, or proxy.
                        </p>
                      )
                    )}
                  </div>
                </>
              )}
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
                  Background worker for scheduled routines and queued approvals
                </p>
              </header>

              <div className="settings-group settings-group--card">
                <div className="settings-row">
                  <div className="settings-row__info">
                    <span className="settings-row__label">
                      <span
                        className={`status-dot ${daemonOnline ? "" : "status-dot--muted"}`}
                        aria-hidden="true"
                      />
                      {daemonOnline ? "Daemon Online" : "Daemon Offline"}
                    </span>
                    <span className="settings-row__hint">
                      {daemonOnline && daemonStatus
                        ? `127.0.0.1:${daemonStatus.port} · Uptime ${formatUptime(daemonStatus.uptime_secs)} · Last tick ${formatClock(daemonStatus.last_tick_at)}`
                        : "Start locally to run scheduled routines for bots in 24/7 Daemon mode."}
                    </span>
                  </div>
                  <ActionButton
                    type="button"
                    variant={daemonOnline ? "destructive" : "primary"}
                    size="md"
                    loading={daemonBusy}
                    icon={<Power size={14} strokeWidth={1.5} />}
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

                {daemonStatus && (
                  <div className="settings-snapshot-bar settings-snapshot-bar--inset">
                    <div className="settings-snapshot-cell">
                      <span className="settings-snapshot-cell__label">Endpoint</span>
                      <span className="settings-snapshot-cell__value settings-snapshot-cell__value--mono">
                        127.0.0.1:{daemonStatus.port}
                      </span>
                    </div>
                    <div className="settings-snapshot-cell">
                      <span className="settings-snapshot-cell__label">Active 24/7</span>
                      <span className="settings-snapshot-cell__value">
                        {daemonStatus.active_bots.length}
                      </span>
                    </div>
                    <div className="settings-snapshot-cell">
                      <span className="settings-snapshot-cell__label">Queued</span>
                      <span className="settings-snapshot-cell__value">
                        {daemonStatus.total_pending_approvals}
                      </span>
                    </div>
                    <div className="settings-snapshot-cell">
                      <span className="settings-snapshot-cell__label">Auth</span>
                      <span className="settings-snapshot-cell__value">Bearer</span>
                    </div>
                  </div>
                )}
              </div>

              <div className="settings-group">
                <h4 className="settings-group__heading">Active 24/7 bots</h4>
                {daemonStatus && daemonStatus.active_bots.length > 0 ? (
                  <div className="settings-group--card">
                    {daemonStatus.active_bots.map((bot) => (
                      <div key={bot.id} className="settings-row">
                        <div className="settings-row__info">
                          <span className="settings-row__label">{bot.name}</span>
                          <span className="settings-row__hint">
                            {bot.routines.filter((r) => r.enabled).length} active routine(s)
                            {bot.catch_up_missed ? " · Wake catch-up on" : ""}
                            {bot.pending_approvals > 0
                              ? ` · ${bot.pending_approvals} awaiting approval`
                              : ""}
                          </span>
                        </div>
                        <ActionButton
                          type="button"
                          variant="secondary"
                          size="md"
                          onClick={() => {
                            onSelectBot(bot.id);
                            onClose();
                          }}
                        >
                          Open bot
                        </ActionButton>
                      </div>
                    ))}
                  </div>
                ) : (
                  <p className="settings-empty-note">
                    No active 24/7 bots yet. Open any bot&apos;s inspector →{" "}
                    <strong>Routines</strong> and switch execution to <strong>24/7 Daemon</strong>.
                  </p>
                )}
              </div>

              <div className="settings-group">
                <h4 className="settings-group__heading">Headless / VPS command</h4>
                <div className="settings-copy-box">
                  <code className="settings-copy-box__code">{daemonCliCommand}</code>
                  <ActionButton
                    type="button"
                    variant="secondary"
                    size="md"
                    icon={
                      copiedKey === "daemon-cmd" ? (
                        <Check size={13} strokeWidth={1.5} />
                      ) : (
                        <Copy size={13} strokeWidth={1.5} />
                      )
                    }
                    onClick={() => void copyText("daemon-cmd", daemonCliCommand)}
                  >
                    {copiedKey === "daemon-cmd" ? "Copied" : "Copy"}
                  </ActionButton>
                </div>
                <p className="field__hint">
                  Write and shell actions triggered headlessly pause in{" "}
                  <code>pending_approvals.json</code> until you approve or deny them here.
                </p>
              </div>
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
                  Every bot lives as plain Markdown and JSON files on your disk
                </p>
              </header>

              <div className="settings-group">
                <h4 className="settings-group__heading">Protection</h4>
                <div className="settings-group--card">
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">OS Keyring credentials</span>
                      <span className="settings-row__hint">
                        Keys stay in Windows Credential Manager, never in JSON
                      </span>
                    </div>
                    <span className="provider-state provider-state--ok">
                      <Check size={14} strokeWidth={1.75} aria-hidden="true" />
                      <span>Active</span>
                    </span>
                  </div>
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">Write &amp; shell approval gate</span>
                      <span className="settings-row__hint">
                        File edits and shell commands always ask first
                      </span>
                    </div>
                    <span className="provider-state provider-state--ok">
                      <Check size={14} strokeWidth={1.75} aria-hidden="true" />
                      <span>Enforced</span>
                    </span>
                  </div>
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">24/7 localhost API</span>
                      <span className="settings-row__hint">
                        Bound to 127.0.0.1 with Bearer token auth
                      </span>
                    </div>
                    <Badge tone={daemonOnline ? "success" : "neutral"} dot live={daemonOnline}>
                      {daemonOnline ? "Online" : "Offline"}
                    </Badge>
                  </div>
                </div>
              </div>

              <div className="settings-group">
                <h4 className="settings-group__heading">Local directories</h4>
                <div className="settings-group--card">
                  <div className="settings-row settings-row--stack">
                    <div className="settings-row__info">
                      <span className="settings-row__label">Bots directory</span>
                      <span className="settings-row__hint">
                        Holds each bot&apos;s <code>config.json</code>, <code>SKILL.md</code>,{" "}
                        <code>MEMORY.md</code>, <code>history.jsonl</code>, and{" "}
                        <code>audit.jsonl</code>.
                      </span>
                    </div>
                    <div className="settings-copy-box">
                      <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" className="settings-copy-box__icon" />
                      <code className="settings-copy-box__code">
                        {workspaceInfo?.bots_dir ?? "Not available in browser preview"}
                      </code>
                      {workspaceInfo && (
                        <ActionButton
                          type="button"
                          variant="secondary"
                          size="md"
                          icon={
                            copiedKey === "bots-dir" ? (
                              <Check size={13} strokeWidth={1.5} />
                            ) : (
                              <Copy size={13} strokeWidth={1.5} />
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
                      <span className="settings-row__label">App data directory</span>
                      <span className="settings-row__hint">
                        Stores workspace state, <code>pending_approvals.json</code>, and daemon
                        runtime info.
                      </span>
                    </div>
                    <div className="settings-copy-box">
                      <FolderOpen size={14} strokeWidth={1.5} aria-hidden="true" className="settings-copy-box__icon" />
                      <code className="settings-copy-box__code">
                        {workspaceInfo?.data_dir ?? "Not available in browser preview"}
                      </code>
                      {workspaceInfo && (
                        <ActionButton
                          type="button"
                          variant="secondary"
                          size="md"
                          icon={
                            copiedKey === "data-dir" ? (
                              <Check size={13} strokeWidth={1.5} />
                            ) : (
                              <Copy size={13} strokeWidth={1.5} />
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
                      <span className="settings-row__label">Rescan local bot folders</span>
                      <span className="settings-row__hint">
                        Reload files after editing Markdown or JSON externally.
                      </span>
                    </div>
                    <ActionButton
                      type="button"
                      variant="secondary"
                      size="md"
                      loading={busy}
                      icon={<RefreshCw size={13} strokeWidth={1.5} />}
                      onClick={() => {
                        onRefreshWorkspace();
                        onClose();
                      }}
                    >
                      Rescan now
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
                  Navigate bots, panels, and settings from the keyboard
                </p>
              </header>

              {SHORTCUT_GROUPS.map((group) => (
                <div key={group.heading} className="settings-group">
                  <h4 className="settings-group__heading">{group.heading}</h4>
                  <div className="shortcut-list">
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
            </div>
          </ScrollArea>
        </div>
      </div>
      </DialogContent>
    </Dialog>
  );
}
