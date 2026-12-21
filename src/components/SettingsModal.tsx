import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FolderOpen,
  KeyRound,
  Keyboard,
  Laptop,
  Moon,
  Plug,
  Power,
  RefreshCw,
  Search,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  X,
} from "@/components/icons";
import type {
  BotSummary,
  DaemonStatusResponse,
  ProviderHealth,
  ProviderSettingsSummary,
  WorkspaceInfo,
} from "../types/bot";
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
    keywords: "ollama lm studio openrouter groq gemini google ai studio api key keyring url models",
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

const PROVIDER_META: Record<
  string,
  { label: string; envHint: string; placeholderUrl: string; tier: "local" | "cloud" }
> = {
  ollama: {
    label: "Ollama",
    envHint: "Runs locally · No API key",
    placeholderUrl: "http://localhost:11434",
    tier: "local",
  },
  lmstudio: {
    label: "LM Studio",
    envHint: "Runs locally · No API key",
    placeholderUrl: "http://localhost:1234/v1",
    tier: "local",
  },
  openrouter: {
    label: "OpenRouter",
    envHint: "Free & BYOK · Env: OPENROUTER_API_KEY",
    placeholderUrl: "https://openrouter.ai/api/v1",
    tier: "cloud",
  },
  google_ai_studio: {
    label: "Google AI Studio (Gemini)",
    envHint: "Free tier & BYOK · Env: GEMINI_API_KEY",
    placeholderUrl: "https://generativelanguage.googleapis.com/v1beta",
    tier: "cloud",
  },
  groq: {
    label: "Groq",
    envHint: "Free tier & BYOK · Env: GROQ_API_KEY",
    placeholderUrl: "https://api.groq.com/openai/v1",
    tier: "cloud",
  },
};

const SHORTCUT_GROUPS: Array<{
  heading: string;
  items: Array<{ action: string; keys: string[] }>;
}> = [
  {
    heading: "Workspace",
    items: [
      { action: "Quick switcher (bots, settings, actions)", keys: ["Ctrl", "K"] },
      { action: "Focus search (bots or settings)", keys: ["Ctrl", "F"] },
      { action: "Open or close Settings", keys: ["Ctrl", ","] },
      { action: "Toggle right inspector", keys: ["Ctrl", "\\"] },
      { action: "Create a new bot", keys: ["Ctrl", "N"] },
    ],
  },
  {
    heading: "Chat & editor",
    items: [
      { action: "Save active inspector file or config", keys: ["Ctrl", "S"] },
      { action: "Send message", keys: ["Enter"] },
      { action: "Insert newline in composer", keys: ["Shift", "Enter"] },
      { action: "Close active modal", keys: ["Esc"] },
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
  const [expandedEndpoints, setExpandedEndpoints] = useState<Record<string, boolean>>({});
  const [confirmRemoveProvider, setConfirmRemoveProvider] = useState<string | null>(null);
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
      setExpandedEndpoints({});
      setConfirmRemoveProvider(null);
      setCopiedKey(null);
      return;
    }

    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      setKeyDrafts({});
      setConfirmRemoveProvider(null);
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
  const configuredKeysCount = providers.filter(
    (p) => p.requires_api_key && p.has_api_key,
  ).length;
  const localProviders = providers.filter((p) => !p.requires_api_key);
  const cloudProviders = providers.filter((p) => p.requires_api_key);

  const daemonCliCommand = workspaceInfo
    ? `wiskbot-daemon --data-dir "${workspaceInfo.data_dir}" --port ${daemonStatus?.port ?? 17890}`
    : `wiskbot-daemon --port ${daemonStatus?.port ?? 17890}`;

  function renderProviderRow(item: ProviderSettingsSummary) {
    const meta = PROVIDER_META[item.provider] ?? {
      label: item.provider,
      envHint: "",
      placeholderUrl: item.base_url,
      tier: item.requires_api_key ? "cloud" : "local",
    };
    const health = healthByProvider[item.provider];
    const isTesting = testingProvider === item.provider;
    const hasPendingKey = (keyDrafts[item.provider]?.trim().length ?? 0) > 0;
    const confirmingRemove = confirmRemoveProvider === item.provider;
    const currentUrl = urlDrafts[item.provider] ?? item.base_url;
    const hasCustomEndpoint =
      currentUrl.trim().length > 0 && currentUrl.trim() !== meta.placeholderUrl;
    const showEndpointField =
      !item.requires_api_key || Boolean(expandedEndpoints[item.provider]) || hasCustomEndpoint;

    const statusText = health
      ? health.available
        ? "Online"
        : health.auth_error
          ? "Auth error"
          : "Offline"
      : item.requires_api_key
        ? item.key_source === "keyring"
          ? "In OS Keyring"
          : item.key_source === "env"
            ? "From env"
            : "Not set"
        : "Not checked";

    const statusTone = health
      ? health.available
        ? "ok"
        : "error"
      : item.has_api_key
        ? "ok"
        : "muted";

    return (
      <form
        key={item.provider}
        className="provider-row"
        onSubmit={(e) => {
          e.preventDefault();
          void handleSaveRow(item.provider);
        }}
      >
        <div className="provider-row__top">
          <div className="provider-row__heading">
            {meta.tier === "local" ? (
              <Laptop size={15} strokeWidth={1.5} className="provider-row__icon" aria-hidden="true" />
            ) : (
              <KeyRound size={15} strokeWidth={1.5} className="provider-row__icon" aria-hidden="true" />
            )}
            <div className="provider-row__title-group">
              <strong className="provider-row__title">{meta.label}</strong>
              <span className="provider-row__sub">
                {meta.envHint || meta.placeholderUrl}
              </span>
            </div>
          </div>
          <Badge
            tone={statusTone === "ok" ? "success" : statusTone === "error" ? "danger" : "neutral"}
            dot
          >
            {statusText}
          </Badge>
        </div>

        <div className="provider-row__fields">
          {item.requires_api_key && (
            <div className="field">
              <label className="field__label" htmlFor={`settings-key-${item.provider}`}>
                API Key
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
                      ? "Saved in Windows Keyring — paste to replace"
                      : "Paste API key..."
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

          {showEndpointField && (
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
                placeholder={meta.placeholderUrl}
              />
            </div>
          )}
        </div>

        <div className="provider-row__footer">
          <div className="provider-row__footer-meta">
            {health ? (
              <p className="provider-row__status">
                {health.status_message}
                {health.models.length > 0 && (
                  <>
                    {" — "}
                    <code>{health.models.slice(0, 3).join(", ")}</code>
                    {health.models.length > 3 && ` +${health.models.length - 3} more`}
                  </>
                )}
              </p>
            ) : item.requires_api_key ? (
              <button
                type="button"
                className="provider-endpoint-toggle"
                aria-expanded={showEndpointField}
                onClick={() =>
                  setExpandedEndpoints((prev) => ({
                    ...prev,
                    [item.provider]: !showEndpointField,
                  }))
                }
              >
                {showEndpointField ? (
                  <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
                ) : (
                  <ChevronRight size={13} strokeWidth={1.5} aria-hidden="true" />
                )}
                <span>Custom endpoint</span>
              </button>
            ) : (
              <span className="field__hint">Default {meta.placeholderUrl}</span>
            )}

            {health && item.requires_api_key && (
              <button
                type="button"
                className="provider-endpoint-toggle"
                aria-expanded={showEndpointField}
                onClick={() =>
                  setExpandedEndpoints((prev) => ({
                    ...prev,
                    [item.provider]: !showEndpointField,
                  }))
                }
              >
                {showEndpointField ? (
                  <ChevronDown size={13} strokeWidth={1.5} aria-hidden="true" />
                ) : (
                  <ChevronRight size={13} strokeWidth={1.5} aria-hidden="true" />
                )}
                <span>Endpoint</span>
              </button>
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
                  Run models locally for free, or bring your own API keys stored strictly in
                  Windows Credential Manager.
                </p>
              </header>

              {providers.length === 0 ? (
                <div className="settings-empty-card">
                  <p className="settings-empty-card__text">
                    Provider settings require the Tauri desktop app (<code>npm run tauri dev</code>).
                  </p>
                </div>
              ) : (
                <>
                  {localProviders.length > 0 && (
                    <div className="settings-group">
                      <div className="settings-group__head">
                        <h4 className="settings-group__heading">Local runners</h4>
                        <span className="settings-group__meta">No key required</span>
                      </div>
                      <div className="provider-list">
                        {localProviders.map(renderProviderRow)}
                      </div>
                    </div>
                  )}

                  {cloudProviders.length > 0 && (
                    <div className="settings-group">
                      <div className="settings-group__head">
                        <h4 className="settings-group__heading">Cloud &amp; free-tier BYOK</h4>
                        <span className="settings-group__meta">Stored in OS Keyring</span>
                      </div>
                      <div className="provider-list">
                        {cloudProviders.map(renderProviderRow)}
                      </div>
                    </div>
                  )}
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
                  Manage the local headless <code>wiskbot-daemon</code> worker and inspect
                  scheduled bots.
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
                  Every bot lives as plain files on disk you own, inspect, and back up freely.
                </p>
              </header>

              <div className="settings-group">
                <h4 className="settings-group__heading">Protection status</h4>
                <div className="settings-group--card">
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">OS Keyring credentials</span>
                      <span className="settings-row__hint">
                        API keys stay in Windows Credential Manager, never in JSON or localStorage.
                      </span>
                    </div>
                    <Badge tone="success" dot>
                      Active
                    </Badge>
                  </div>
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">Write &amp; shell approval gate</span>
                      <span className="settings-row__hint">
                        File edits, commands, and sensitive reads always ask before running.
                      </span>
                    </div>
                    <Badge tone="success" dot>
                      Enforced
                    </Badge>
                  </div>
                  <div className="settings-row">
                    <div className="settings-row__info">
                      <span className="settings-row__label">24/7 localhost API</span>
                      <span className="settings-row__hint">
                        Bound strictly to 127.0.0.1 with constant-time Bearer token auth.
                      </span>
                    </div>
                    <Badge tone={daemonOnline ? "success" : "neutral"} dot live={daemonOnline}>
                      {daemonOnline ? "Working" : "Offline"}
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
                <h3 className="settings-pane__title">Keyboard shortcuts</h3>
                <p className="settings-pane__desc">
                  Move between bots, panels, and settings without reaching for the mouse.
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
