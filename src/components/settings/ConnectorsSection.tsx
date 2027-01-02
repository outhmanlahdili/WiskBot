import { useCallback, useEffect, useRef, useState, type ChangeEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Button } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  clearTavilyKey,
  formatBackendError,
  getTavilyKeyStatus,
  isTauriRuntime,
  openExternalUrl,
  saveTavilyKey,
} from "@/api/bots";
import type { TavilyKeyStatus } from "@/types/bot";
import { ConnectorLogo, type ConnectorId } from "../ConnectorLogo";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  KeyRound,
  Trash2,
  X,
} from "../icons";

type GitHubAccess = "off" | "read_only" | "writes_ask_first";

interface GitHubWatchStatus {
  bot: string;
  access: GitHubAccess;
  repo: string;
  cursor: number;
  since: string;
  notice: string;
  has_token: boolean;
  draft: { number: number; title: string; body: string; sending: boolean } | null;
}

interface NotionPageItem {
  id: string;
  title: string | null;
}

interface NotionStatus {
  pages: string[];
  page_items: NotionPageItem[];
  workspace: string | null;
  connected: boolean;
  read_only: boolean;
}

interface GoogleStatus {
  connected: boolean;
  read_only: boolean;
  email: string | null;
  needs_reconnect: boolean;
  can_send?: boolean;
}

interface GitHubOAuthAppStatus {
  configured: boolean;
  from_env: boolean;
  client_id_preview: string | null;
  account_login: string | null;
  has_account_token: boolean;
}

interface DeviceFlowStart {
  device_code: string;
  user_code: string;
  verification_uri: string;
  expires_in: number;
  interval: number;
}

interface GitHubRepoItem {
  full_name: string;
  description: string | null;
  private: boolean;
}

interface GoogleOAuthAppStatus {
  configured: boolean;
  client_id_preview: string | null;
}

interface ConnectorsSettings {
  allow_cloud_models: boolean;
}

type FeedbackTone = "ok" | "warn" | "error" | "info";
interface FeedbackState {
  tone: FeedbackTone;
  text: string;
}

interface ConnectorsSectionProps {
  active: boolean;
  bots: { id: string; name: string }[];
  onOpenMcp: () => void;
}

function shortId(id: string): string {
  return id.length > 10 ? `${id.slice(0, 6)}…${id.slice(-4)}` : id;
}

function accessLabel(access: GitHubAccess): string {
  if (access === "writes_ask_first") return "Writes ask first";
  if (access === "read_only") return "Read only";
  return "Off";
}

function FeedbackBanner({ feedback }: { feedback: FeedbackState | null }) {
  if (!feedback) return null;
  return (
    <div className="connector-feedback" data-tone={feedback.tone} role="status">
      {feedback.tone === "ok" && <Check size={13} strokeWidth={1.75} aria-hidden="true" />}
      {(feedback.tone === "warn" || feedback.tone === "error") && (
        <AlertTriangle size={13} strokeWidth={1.6} aria-hidden="true" />
      )}
      <span>{feedback.text}</span>
    </div>
  );
}

export function ConnectorsSection({ active, bots, onOpenMcp }: ConnectorsSectionProps) {
  const [github, setGithub] = useState<GitHubWatchStatus | null>(null);
  const [githubWatches, setGithubWatches] = useState<GitHubWatchStatus[]>([]);
  const [notion, setNotion] = useState<NotionStatus | null>(null);
  const [calendar, setCalendar] = useState<GoogleStatus | null>(null);
  const [gmail, setGmail] = useState<GoogleStatus | null>(null);
  const [oauthApp, setOauthApp] = useState<GoogleOAuthAppStatus | null>(null);
  const [settings, setSettings] = useState<ConnectorsSettings>({ allow_cloud_models: false });
  const [tavilyStatus, setTavilyStatus] = useState<TavilyKeyStatus | null>(null);
  const [tavilyDraft, setTavilyDraft] = useState("");
  const [loaded, setLoaded] = useState(false);

  const [expanded, setExpanded] = useState<ConnectorId | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [feedbackById, setFeedbackById] = useState<
    Partial<Record<ConnectorId | "global" | "tavily", FeedbackState>>
  >({});

  // GitHub form state
  const [ghRepo, setGhRepo] = useState("");
  const [ghBot, setGhBot] = useState("");
  const [ghSelectedWatchBot, setGhSelectedWatchBot] = useState("");
  const [ghToken, setGhToken] = useState("");
  const [ghOAuth, setGhOAuth] = useState<GitHubOAuthAppStatus | null>(null);
  const [ghClientId, setGhClientId] = useState("");
  const [ghDevice, setGhDevice] = useState<DeviceFlowStart | null>(null);
  const [ghCodeCopied, setGhCodeCopied] = useState(false);
  const [ghShowPat, setGhShowPat] = useState(false);
  const [ghShowOAuthEdit, setGhShowOAuthEdit] = useState(false);
  const [ghRepos, setGhRepos] = useState<GitHubRepoItem[] | null>(null);

  // Notion form state
  const [notionToken, setNotionToken] = useState("");
  const [notionNewPage, setNotionNewPage] = useState("");
  const [notionPagesDraft, setNotionPagesDraft] = useState<NotionPageItem[]>([]);
  const [notionFoundPages, setNotionFoundPages] = useState<NotionPageItem[] | null>(null);

  // Google shared OAuth form state
  const [editingOAuthApp, setEditingOAuthApp] = useState(false);
  const [googleShowManual, setGoogleShowManual] = useState(false);
  const [googleClientId, setGoogleClientId] = useState("");
  const [googleClientSecret, setGoogleClientSecret] = useState("");
  const [waitingService, setWaitingService] = useState<"calendar" | "gmail" | null>(null);
  const jsonInputRef = useRef<HTMLInputElement | null>(null);

  const setFeedback = useCallback(
    (key: ConnectorId | "global" | "tavily", next: FeedbackState | null) => {
      setFeedbackById((prev) => {
        if (!next) {
          const copy = { ...prev };
          delete copy[key];
          return copy;
        }
        return { ...prev, [key]: next };
      });
    },
    [],
  );

  const refreshAll = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [ghRes, ghAllRes, ghOAuthRes, ntRes, calRes, gmRes, appRes, setRes, tavRes] =
        await Promise.all([
          invoke<GitHubWatchStatus | null>("github_status", { bot: null }).catch(() => null),
          invoke<GitHubWatchStatus[]>("github_status_all").catch(() => []),
          invoke<GitHubOAuthAppStatus>("github_oauth_app_status").catch(() => null),
          invoke<NotionStatus>("notion_status", { bot: null }).catch(() => null),
          invoke<GoogleStatus>("google_status", { service: "calendar", bot: null }).catch(() => null),
          invoke<GoogleStatus>("google_status", { service: "gmail", bot: null }).catch(() => null),
          invoke<GoogleOAuthAppStatus>("google_oauth_app_status").catch(() => null),
          invoke<ConnectorsSettings>("connectors_settings_get").catch(() => ({
            allow_cloud_models: false,
          })),
          getTavilyKeyStatus().catch(() => null),
        ]);
      const watches = ghAllRes.length > 0 ? ghAllRes : ghRes ? [ghRes] : [];
      setGithubWatches(watches);
      setGithub(ghRes ?? watches[0] ?? null);
      if (ghOAuthRes) setGhOAuth(ghOAuthRes);
      if (ntRes) {
        setNotion(ntRes);
        setNotionPagesDraft((prev) =>
          prev.length === 0
            ? (ntRes.page_items ?? ntRes.pages.map((id) => ({ id, title: null })))
            : prev,
        );
      }
      if (calRes) setCalendar(calRes);
      if (gmRes) setGmail(gmRes);
      if (appRes) setOauthApp(appRes);
      setSettings(setRes);
      if (tavRes) setTavilyStatus(tavRes);
      setLoaded(true);
    } catch (error) {
      setFeedback("global", { tone: "error", text: formatBackendError(error) });
    }
  }, [setFeedback]);

  useEffect(() => {
    if (!active || !isTauriRuntime()) return;
    void refreshAll();
    const offGh = listen("github-changed", () => void refreshAll());
    const onRefresh = () => void refreshAll();
    window.addEventListener("github-refresh", onRefresh);
    window.addEventListener("notion-changed", onRefresh);
    window.addEventListener("google-connector-changed", onRefresh);
    return () => {
      void offGh.then((u) => u());
      window.removeEventListener("github-refresh", onRefresh);
      window.removeEventListener("notion-changed", onRefresh);
      window.removeEventListener("google-connector-changed", onRefresh);
    };
  }, [active, refreshAll]);

  if (!isTauriRuntime()) {
    return (
      <div className="settings-card">
        <div className="settings-row">
          <span className="settings-row__hint">
            Connectors require the WiskBot desktop app.
          </span>
        </div>
      </div>
    );
  }

  function broadcast(eventName: string) {
    window.dispatchEvent(new Event(eventName));
  }

  async function toggleCloudModels(next: boolean) {
    setBusyKey("cloud");
    setFeedback("global", null);
    try {
      const saved = await invoke<ConnectorsSettings>("connectors_settings_set", {
        allowCloudModels: next,
      });
      setSettings(saved);
      broadcast("connectors-settings-changed");
    } catch (error) {
      setFeedback("global", { tone: "error", text: formatBackendError(error) });
    } finally {
      setBusyKey(null);
    }
  }

  async function runAction(
    key: string,
    target: ConnectorId | "global" | "tavily",
    fn: () => Promise<FeedbackState | void>,
    eventToBroadcast?: string,
  ) {
    setBusyKey(key);
    setFeedback(target, null);
    try {
      const out = await fn();
      if (out) setFeedback(target, out);
    } catch (error) {
      setFeedback(target, { tone: "error", text: formatBackendError(error) });
    } finally {
      setBusyKey(null);
      if (eventToBroadcast) broadcast(eventToBroadcast);
      void refreshAll();
    }
  }

  async function handleImportGoogleJson(e: ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    const target: ConnectorId = expanded === "gmail" ? "gmail" : "calendar";
    await runAction("google-app", target, async () => {
      const rawJson = await file.text();
      const saved = await invoke<GoogleOAuthAppStatus>("google_oauth_app_import_json", {
        rawJson,
      });
      setOauthApp(saved);
      setEditingOAuthApp(false);
      return { tone: "ok", text: "Google OAuth app imported. Click Sign in with Google." };
    });
  }

  const botLabel = (id: string) => bots.find((b) => b.id === id)?.name ?? id;
  const ghBotName = github ? botLabel(github.bot) : "";
  const ghConnected = githubWatches.length > 0 || Boolean(github);
  const ntConnected = Boolean(notion?.connected);
  const calConnected = Boolean(calendar?.connected);
  const gmConnected = Boolean(gmail?.connected);

  const items: Array<{
    id: ConnectorId;
    name: string;
    connected: boolean;
    subtitle: string;
    statusText: string;
    statusKind: "ok" | "warn" | "muted";
  }> = [
    {
      id: "github",
      name: "GitHub",
      connected: ghConnected,
      subtitle:
        githubWatches.length > 1
          ? `${githubWatches.length} bot watchers (${githubWatches.map((w) => botLabel(w.bot)).join(", ")})`
          : github
            ? `${github.repo}${ghBotName ? ` · ${ghBotName}` : ""}`
            : "Watch public issues and draft replies",
      statusText:
        githubWatches.length > 1
          ? `${githubWatches.length} watchers`
          : github
            ? !github.has_token && !ghOAuth?.has_account_token
              ? "No token"
              : accessLabel(github.access)
            : "Set up",
      statusKind:
        githubWatches.some((w) => (w.has_token || ghOAuth?.has_account_token) && w.access !== "off")
          ? "ok"
          : "muted",
    },
    {
      id: "notion",
      name: "Notion",
      connected: ntConnected,
      subtitle: ntConnected
        ? `${notion?.workspace ? `${notion.workspace} · ` : ""}${notion?.pages.length ?? 0} ${
            (notion?.pages.length ?? 0) === 1 ? "page" : "pages"
          }`
        : "Read and summarize selected pages",
      statusText: ntConnected ? "Connected" : "Set up",
      statusKind: ntConnected ? "ok" : "muted",
    },
    {
      id: "calendar",
      name: "Google Calendar",
      connected: calConnected,
      subtitle: calConnected
        ? calendar?.email || "Primary calendar"
        : "Read upcoming events from your calendar",
      statusText: calConnected
        ? calendar?.needs_reconnect
          ? "Reconnect"
          : "Connected"
        : "Set up",
      statusKind: calConnected ? (calendar?.needs_reconnect ? "warn" : "ok") : "muted",
    },
    {
      id: "gmail",
      name: "Gmail",
      connected: gmConnected,
      subtitle: gmConnected
        ? gmail?.email || (gmail?.can_send ? "Read & send (asks first)" : "Inbox read-only")
        : "Read emails and send replies with approval",
      statusText: gmConnected
        ? gmail?.needs_reconnect
          ? "Reconnect"
          : gmail?.can_send
            ? "Writes ask"
            : "Read only"
        : "Set up",
      statusKind: gmConnected ? (gmail?.needs_reconnect ? "warn" : "ok") : "muted",
    },
  ];

  const connectedItems = items.filter((i) => i.connected);
  const availableItems = items.filter((i) => !i.connected);

  function renderGoogleOAuthBlock(service: "calendar" | "gmail") {
    const isBusy = busyKey !== null;
    const showForm = !oauthApp?.configured || editingOAuthApp;
    return (
      <div className="connector-oauth-box">
        <div className="connector-oauth-box__head">
          <div className="min-w-0 flex-1">
            <span className="connector-oauth-box__title">Google account</span>
            <p className="field__hint">
              {oauthApp?.configured && !editingOAuthApp
                ? `OAuth ready · shared with Calendar & Gmail (${oauthApp.client_id_preview ?? "Configured"})`
                : "One-time setup: import your Google Desktop OAuth JSON (reused for Calendar & Gmail)"}
            </p>
          </div>
          {oauthApp?.configured && !editingOAuthApp && (
            <div className="flex items-center gap-1.5 shrink-0">
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={isBusy}
                onClick={() => {
                  setEditingOAuthApp(true);
                  setGoogleShowManual(false);
                }}
              >
                Change
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={isBusy}
                onClick={() =>
                  void runAction("google-app", service, async () => {
                    await invoke("google_oauth_app_clear");
                    setOauthApp({ configured: false, client_id_preview: null });
                    setEditingOAuthApp(false);
                    return { tone: "info", text: "Saved Google OAuth app cleared" };
                  })
                }
              >
                Clear
              </Button>
            </div>
          )}
        </div>

        {showForm && (
          <div className="connector-oauth-box__form">
            <input
              ref={jsonInputRef}
              type="file"
              accept=".json,application/json"
              className="hidden"
              onChange={(e) => void handleImportGoogleJson(e)}
            />
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={isBusy}
                onClick={() => jsonInputRef.current?.click()}
              >
                Import OAuth JSON
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => void openExternalUrl("https://console.cloud.google.com/apis/credentials")}
              >
                Open Google Cloud Console
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => setGoogleShowManual((v) => !v)}
              >
                {googleShowManual ? "Hide manual fields" : "Enter manually"}
              </Button>
              {editingOAuthApp && oauthApp?.configured && (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={isBusy}
                  onClick={() => {
                    setEditingOAuthApp(false);
                    setGoogleShowManual(false);
                    setGoogleClientId("");
                    setGoogleClientSecret("");
                  }}
                >
                  Cancel
                </Button>
              )}
            </div>
            {googleShowManual && (
              <div className="connector-field-stack">
                <Input
                  aria-label="Google Desktop OAuth client ID"
                  placeholder="Client ID (e.g. 123456.apps.googleusercontent.com)"
                  autoComplete="off"
                  value={googleClientId}
                  onChange={(e) => setGoogleClientId(e.target.value)}
                />
                <Input
                  aria-label="Google Desktop OAuth client secret"
                  type="password"
                  placeholder="Client secret"
                  autoComplete="off"
                  value={googleClientSecret}
                  onChange={(e) => setGoogleClientSecret(e.target.value)}
                />
              </div>
            )}
          </div>
        )}
      </div>
    );
  }

  function startGitHubDeviceFlow() {
    setGhCodeCopied(false);
    void runAction(
      "gh-device",
      "github",
      async () => {
        const started = await invoke<DeviceFlowStart>("github_device_start", {
          clientId: ghClientId.trim() || null,
        });
        setGhDevice(started);
        setGhClientId("");
        setGhShowOAuthEdit(false);
        void navigator.clipboard?.writeText(started.user_code).then(() => setGhCodeCopied(true)).catch(() => {});
        try {
          const login = await invoke<string>("github_device_poll", {
            deviceCode: started.device_code,
            interval: started.interval,
          });
          setGhDevice(null);
          return { tone: "ok", text: `Signed in to GitHub as @${login}` };
        } finally {
          setGhDevice(null);
        }
      },
      "github-refresh",
    );
  }

  function renderGitHubAuthSection() {
    const isBusy = busyKey !== null;
    if (ghDevice) {
      return (
        <div className="connector-device-card" role="status">
          <div className="connector-device-card__top">
            <ConnectorLogo service="github" size={16} />
            Device sign-in
          </div>
          <div>
            <span className="connector-oauth-box__title">Sign in to GitHub</span>
            <p className="field__hint">Enter this code in your browser to connect your account.</p>
          </div>
          <div className="connector-device-well">
            <code className="connector-device-code">{ghDevice.user_code}</code>
            <button
              type="button"
              className="approval-card__copy-btn"
              aria-label={ghCodeCopied ? "Copied" : "Copy code"}
              title={ghCodeCopied ? "Copied" : "Copy code"}
              onClick={() => {
                void navigator.clipboard?.writeText(ghDevice.user_code);
                setGhCodeCopied(true);
              }}
            >
              {ghCodeCopied ? <Check size={15} aria-hidden="true" /> : <Copy size={15} aria-hidden="true" />}
            </button>
          </div>
          <div className="approval-card__footer-actions">
            <Button
              type="button"
              size="sm"
              variant="secondary"
              onClick={() => {
                void invoke("github_device_cancel");
                setGhDevice(null);
              }}
            >
              Cancel
            </Button>
            <Button
              type="button"
              size="sm"
              variant="primary"
              onClick={() => void openExternalUrl(ghDevice.verification_uri)}
            >
              Open GitHub
            </Button>
          </div>
        </div>
      );
    }

    if (ghOAuth?.has_account_token) {
      return (
        <div className="connector-auth-summary">
          <span className="field__hint">
            Signed in as <strong>@{ghOAuth.account_login || "GitHub"}</strong> — no token paste needed
          </span>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={isBusy}
            onClick={() =>
              void runAction(
                "gh-signout",
                "github",
                async () => {
                  await invoke("github_sign_out");
                  setGhRepos(null);
                  return { tone: "info", text: "Signed out of GitHub" };
                },
                "github-refresh",
              )
            }
          >
            Sign out
          </Button>
        </div>
      );
    }

    const showClientIdInput = !ghOAuth?.configured || ghShowOAuthEdit;
    return (
      <div className="connector-oauth-box">
        {showClientIdInput ? (
          <div className="connector-oauth-box__form">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="connector-oauth-box__title">1-click GitHub sign-in</span>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => void openExternalUrl("https://github.com/settings/applications/new")}
              >
                Create OAuth App
              </Button>
            </div>
            <p className="field__hint">
              Enable Device Flow on your GitHub OAuth App (no client secret needed), then enter its Client ID once
            </p>
            <div className="connector-field-row">
              <Input
                aria-label="GitHub OAuth App Client ID"
                placeholder="Client ID (e.g. Ov23li…)"
                autoComplete="off"
                value={ghClientId}
                onChange={(e) => setGhClientId(e.target.value)}
              />
              <Button
                type="button"
                size="sm"
                variant="primary"
                disabled={isBusy || !ghClientId.trim()}
                loading={busyKey === "gh-device"}
                onClick={startGitHubDeviceFlow}
              >
                Sign in with GitHub
              </Button>
            </div>
          </div>
        ) : (
          <div className="connector-auth-summary">
            <Button
              type="button"
              size="sm"
              variant="primary"
              disabled={isBusy}
              loading={busyKey === "gh-device"}
              onClick={startGitHubDeviceFlow}
            >
              Sign in with GitHub
            </Button>
            <div className="flex items-center gap-1.5">
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => setGhShowOAuthEdit(true)}
              >
                Change OAuth App
              </Button>
              {!ghOAuth?.from_env && (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={isBusy}
                  onClick={() =>
                    void runAction(
                      "gh-oauth-clear",
                      "github",
                      async () => {
                        await invoke("github_oauth_app_clear");
                        setGhShowOAuthEdit(false);
                        return { tone: "info", text: "Saved GitHub OAuth App cleared" };
                      },
                      "github-refresh",
                    )
                  }
                >
                  Clear OAuth App
                </Button>
              )}
            </div>
          </div>
        )}
      </div>
    );
  }

  function renderDrawer(id: ConnectorId) {
    const isBusy = busyKey !== null;
    const fb = feedbackById[id] ?? null;

    if (id === "github") {
      const watchedBotIds = new Set(githubWatches.map((w) => w.bot));
      const availableBotsForWatch = bots.filter((b) => !watchedBotIds.has(b.id));
      const activeWatch =
        githubWatches.find((w) => w.bot === ghSelectedWatchBot) ?? githubWatches[0] ?? github;
      return (
        <div className="provider-acc-body connector-drawer">
          {githubWatches.length > 0 && (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="connector-oauth-box__title">Per-bot watchers</span>
                <span className="field__hint">Public comments always require approval in chat</span>
              </div>
              <ul className="divide-y divide-[var(--border-subtle)] border-t border-b border-[var(--border-subtle)]">
                {githubWatches.map((watch) => (
                  <li
                    key={`${watch.bot}:${watch.repo}`}
                    className="flex items-center justify-between gap-2 py-2.5 text-[12.5px]"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <strong className="truncate">{botLabel(watch.bot)}</strong>
                        <span style={{ color: "var(--text-secondary)" }}>· {watch.repo}</span>
                        <span
                          className="rounded-full px-1.5 py-0.5 text-[10.5px]"
                          style={{
                            background: "var(--bg-surface-hover)",
                            color: "var(--text-secondary)",
                          }}
                        >
                          {accessLabel(watch.access)}
                        </span>
                      </div>
                      {watch.draft && (
                        <span className="block text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                          Resolve pending reply draft in chat before disconnecting
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        disabled={isBusy}
                        loading={busyKey === `gh-test-${watch.bot}`}
                        onClick={() =>
                          void runAction(`gh-test-${watch.bot}`, "github", async () => {
                            const msg = await invoke<string>("github_test", { bot: watch.bot });
                            return { tone: "ok", text: `${botLabel(watch.bot)}: ${msg}` };
                          })
                        }
                      >
                        Test
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        disabled={isBusy || Boolean(watch.draft)}
                        onClick={() =>
                          void runAction(
                            `gh-disconnect-${watch.bot}`,
                            "github",
                            async () => {
                              await invoke("github_watch", {
                                bot: watch.bot,
                                repo: watch.repo,
                                previous: watch,
                              });
                              return { tone: "info", text: `Disconnected ${watch.repo} from ${botLabel(watch.bot)}` };
                            },
                            "github-refresh",
                          )
                        }
                      >
                        Disconnect
                      </Button>
                    </div>
                  </li>
                ))}
              </ul>
            </div>
          )}

          {activeWatch ? (
            <>
              {renderGitHubAuthSection()}
              <div className="connector-drawer__actions">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={isBusy}
                  loading={busyKey === "gh-test"}
                  onClick={() =>
                    void runAction("gh-test", "github", async () => {
                      const msg = await invoke<string>("github_test", { bot: activeWatch.bot });
                      return { tone: "ok", text: msg };
                    })
                  }
                >
                  Test connection
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={() => setGhShowPat((v) => !v)}
                >
                  {ghShowPat ? "Hide token option" : "Advanced: personal token"}
                </Button>
              </div>
              {ghShowPat && (
                <div className="space-y-2">
                  {githubWatches.length > 1 && (
                    <Select
                      value={activeWatch.bot}
                      onValueChange={(val) => {
                        setGhSelectedWatchBot(val);
                        setGhToken("");
                      }}
                    >
                      <SelectTrigger aria-label="Repository for personal token" className="connector-select-trigger">
                        <SelectValue placeholder="Choose watched repository" />
                      </SelectTrigger>
                      <SelectContent>
                        {githubWatches.map((w) => (
                          <SelectItem key={w.bot} value={w.bot}>
                            {botLabel(w.bot)} · {w.repo}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  )}
                  <div className="connector-field-row">
                    <Input
                      type="password"
                      autoComplete="off"
                      aria-label={`GitHub token for ${activeWatch.repo}`}
                      placeholder={
                        activeWatch.has_token
                          ? `Replace token for ${activeWatch.repo} (Issues read & write)`
                          : `Fine-grained token for ${activeWatch.repo} (Issues read & write)`
                      }
                      value={ghToken}
                      onChange={(e) => setGhToken(e.target.value)}
                    />
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      disabled={isBusy || !ghToken.trim()}
                      loading={busyKey === "gh-token"}
                      onClick={() =>
                        void runAction(
                          "gh-token",
                          "github",
                          async () => {
                            await invoke("github_token", { repo: activeWatch.repo, token: ghToken });
                            setGhToken("");
                            return { tone: "ok", text: `GitHub token saved for ${activeWatch.repo}` };
                          },
                          "github-refresh",
                        )
                      }
                    >
                      Save token
                    </Button>
                    {activeWatch.has_token && (
                      <Button
                        type="button"
                        size="sm"
                        variant="ghost"
                        disabled={isBusy}
                        onClick={() =>
                          void runAction(
                            "gh-forget",
                            "github",
                            async () => {
                              await invoke("github_token", { repo: activeWatch.repo, token: "" });
                              setGhToken("");
                              return { tone: "info", text: `GitHub token removed for ${activeWatch.repo}` };
                            },
                            "github-refresh",
                          )
                        }
                      >
                        Forget
                      </Button>
                    )}
                  </div>
                </div>
              )}
              {availableBotsForWatch.length > 0 && (
                <div className="pt-2 space-y-2 border-t" style={{ borderColor: "var(--border-subtle)" }}>
                  <span className="connector-oauth-box__title">Add watcher for another bot</span>
                  <div className="connector-field-grid">
                    <Input
                      aria-label="Public GitHub repository"
                      placeholder="owner/repo"
                      value={ghRepo}
                      onChange={(e) => setGhRepo(e.target.value)}
                    />
                    <Select value={ghBot} onValueChange={setGhBot}>
                      <SelectTrigger aria-label="Local bot" className="connector-select-trigger">
                        <SelectValue placeholder="Choose a local bot" />
                      </SelectTrigger>
                      <SelectContent>
                        {availableBotsForWatch.map((item) => (
                          <SelectItem key={item.id} value={item.id}>
                            {item.name}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                  <div className="connector-drawer__actions">
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      disabled={isBusy || !ghRepo.trim() || !ghBot}
                      loading={busyKey === "gh-connect"}
                      onClick={() =>
                        void runAction(
                          "gh-connect",
                          "github",
                          async () => {
                            await invoke("github_watch", {
                              bot: ghBot,
                              repo: ghRepo.trim(),
                              previous: null,
                            });
                            setGhRepo("");
                            setGhBot("");
                            return {
                              tone: "ok",
                              text: "Repository connected — choose access in the bot's Details",
                            };
                          },
                          "github-refresh",
                        )
                      }
                    >
                      Connect repository
                    </Button>
                  </div>
                </div>
              )}
            </>
          ) : (
            <>
              {renderGitHubAuthSection()}
              <div className="connector-field-grid">
                <Input
                  aria-label="Public GitHub repository"
                  placeholder="owner/repo"
                  value={ghRepo}
                  onChange={(e) => setGhRepo(e.target.value)}
                />
                <Select value={ghBot} onValueChange={setGhBot}>
                  <SelectTrigger aria-label="Local bot" className="connector-select-trigger">
                    <SelectValue placeholder="Choose a local bot" />
                  </SelectTrigger>
                  <SelectContent>
                    {bots.map((item) => (
                      <SelectItem key={item.id} value={item.id}>
                        {item.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              {ghOAuth?.has_account_token && (
                <div className="connector-picker-wrap">
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={isBusy}
                    onClick={() =>
                      void runAction("gh-repos", "github", async () => {
                        const list = await invoke<GitHubRepoItem[]>("github_list_repos");
                        setGhRepos(list);
                        if (list.length === 0) {
                          return { tone: "info", text: "No public repositories found" };
                        }
                      })
                    }
                  >
                    {busyKey === "gh-repos" ? "Loading repositories…" : "Browse your repositories"}
                  </Button>
                  {ghRepos && ghRepos.length > 0 && (
                    <div className="connector-picker-list">
                      {ghRepos.slice(0, 12).map((r) => (
                        <button
                          key={r.full_name}
                          type="button"
                          className={`connector-picker-item${ghRepo === r.full_name ? " is-selected" : ""}`}
                          onClick={() => setGhRepo(r.full_name)}
                        >
                          <span className="connector-picker-item__name">{r.full_name}</span>
                          {ghRepo === r.full_name && <Check size={12} strokeWidth={1.75} aria-hidden="true" />}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}
              <div className="connector-drawer__actions">
                <Button
                  type="button"
                  size="sm"
                  variant="primary"
                  disabled={isBusy || !ghRepo.trim() || !ghBot}
                  loading={busyKey === "gh-connect"}
                  onClick={() =>
                    void runAction(
                      "gh-connect",
                      "github",
                      async () => {
                        await invoke("github_watch", {
                          bot: ghBot,
                          repo: ghRepo.trim(),
                          previous: null,
                        });
                        setGhRepo("");
                        setGhRepos(null);
                        return {
                          tone: "ok",
                          text: "Repository connected — choose access in the bot's Details",
                        };
                      },
                      "github-refresh",
                    )
                  }
                >
                  Connect repository
                </Button>
              </div>
            </>
          )}
          <FeedbackBanner feedback={fb} />
        </div>
      );
    }

    if (id === "notion") {
      const saveNotion = (pagesToSave: string[]) =>
        void runAction(
          "notion-save",
          "notion",
          async () => {
            await invoke("notion_save", { pages: pagesToSave, secret: notionToken });
            setNotionToken("");
            setNotionNewPage("");
            return { tone: "ok", text: "Notion settings saved." };
          },
          "notion-changed",
        );

      return (
        <div className="provider-acc-body connector-drawer">
          <div className="flex flex-wrap items-center gap-2">
            <span className="field__hint">Create a Read-only integration and share pages with it</span>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => void openExternalUrl("https://www.notion.so/profile/integrations")}
            >
              Open Notion Integrations
            </Button>
          </div>
          <Input
            aria-label="Notion token"
            type="password"
            autoComplete="off"
            placeholder={ntConnected ? "Replace saved Notion token" : "Internal integration token (secret_…)"}
            value={notionToken}
            onChange={(e) => setNotionToken(e.target.value)}
          />

          <div className="connector-pages-block">
            <div className="flex items-center justify-between gap-2">
              <span className="connector-oauth-box__title">Allowed pages</span>
              {ntConnected && (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={isBusy}
                  onClick={() =>
                    void runAction("notion-browse", "notion", async () => {
                      const found = await invoke<NotionPageItem[]>("notion_search_shared_pages", {
                        query: null,
                      });
                      setNotionFoundPages(found);
                      if (found.length === 0) {
                        return { tone: "info", text: "No shared pages found — share a page with your integration first" };
                      }
                    })
                  }
                >
                  {busyKey === "notion-browse" ? "Loading pages…" : "Browse shared pages"}
                </Button>
              )}
            </div>
            {notionFoundPages && notionFoundPages.length > 0 && (
              <div className="connector-picker-list">
                {notionFoundPages.map((p) => {
                  const activePage = notionPagesDraft.some((d) => d.id === p.id);
                  return (
                    <button
                      key={p.id}
                      type="button"
                      className={`connector-picker-item${activePage ? " is-selected" : ""}`}
                      onClick={() =>
                        setNotionPagesDraft((prev) =>
                          prev.some((item) => item.id === p.id)
                            ? prev.filter((item) => item.id !== p.id)
                            : [...prev, p],
                        )
                      }
                    >
                      <span className="connector-picker-item__name">{p.title || shortId(p.id)}</span>
                      {activePage && <Check size={12} strokeWidth={1.75} aria-hidden="true" />}
                    </button>
                  );
                })}
              </div>
            )}
            {notionPagesDraft.length > 0 && (
              <ul className="connector-pages-list">
                {notionPagesDraft.map((p) => (
                  <li key={p.id} className="connector-page-chip">
                    <span className="connector-page-chip__name" title={p.id}>
                      {p.title || shortId(p.id)}
                    </span>
                    <button
                      type="button"
                      className="connector-page-chip__remove"
                      aria-label={`Remove ${p.title || p.id}`}
                      onClick={() =>
                        setNotionPagesDraft((prev) => prev.filter((item) => item.id !== p.id))
                      }
                    >
                      <X size={12} strokeWidth={1.75} aria-hidden="true" />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="connector-field-row">
              <Input
                aria-label="Add Notion page URL or ID"
                placeholder="Paste Notion page URL or ID"
                value={notionNewPage}
                onChange={(e) => setNotionNewPage(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && notionNewPage.trim()) {
                    e.preventDefault();
                    const next = notionNewPage.trim();
                    setNotionPagesDraft((prev) =>
                      prev.some((p) => p.id === next) ? prev : [...prev, { id: next, title: null }],
                    );
                    setNotionNewPage("");
                  }
                }}
              />
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={!notionNewPage.trim()}
                onClick={() => {
                  const next = notionNewPage.trim();
                  setNotionPagesDraft((prev) =>
                    prev.some((p) => p.id === next) ? prev : [...prev, { id: next, title: null }],
                  );
                  setNotionNewPage("");
                }}
              >
                Add
              </Button>
            </div>
          </div>

          <div className="connector-drawer__actions">
            <Button
              type="button"
              size="sm"
              variant="primary"
              disabled={isBusy || (!ntConnected && !notionToken.trim())}
              loading={busyKey === "notion-save"}
              onClick={() => {
                const pending = notionNewPage.trim();
                const all = [
                  ...notionPagesDraft.map((p) => p.id),
                  ...(pending ? [pending] : []),
                ];
                saveNotion(all);
              }}
            >
              Save
            </Button>
            {ntConnected && (
              <>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={isBusy}
                  loading={busyKey === "notion-test"}
                  onClick={() =>
                    void runAction("notion-test", "notion", async () => {
                      const msg = await invoke<string>("notion_test", { page: null });
                      return { tone: "ok", text: msg };
                    })
                  }
                >
                  Test connection
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={isBusy}
                  icon={<Trash2 size={13} aria-hidden="true" />}
                  onClick={() =>
                    void runAction(
                      "notion-forget",
                      "notion",
                      async () => {
                        await invoke("notion_forget_token");
                        setNotionToken("");
                        return { tone: "info", text: "Notion disconnected." };
                      },
                      "notion-changed",
                    )
                  }
                >
                  Disconnect
                </Button>
              </>
            )}
          </div>
          <FeedbackBanner feedback={fb} />
        </div>
      );
    }

    const svc = id;
    const status = svc === "calendar" ? calendar : gmail;
    const isConnected = Boolean(status?.connected);
    const isWaiting = waitingService === svc;
    const canSignIn = Boolean(oauthApp?.configured || (googleClientId.trim() && googleClientSecret.trim()));

    return (
      <div className="provider-acc-body connector-drawer">
        {isConnected && status?.needs_reconnect && (
          <p className="field__hint" role="alert" style={{ color: "var(--warning-text)" }}>
            Your Google session expired or was revoked. Click <strong>Reconnect Google</strong> below to restore access.
          </p>
        )}
        {isConnected && !status?.needs_reconnect && (
          <p className="field__hint">
            {status?.email ? (
              <>
                Signed in as <strong>{status.email}</strong>.{" "}
              </>
            ) : (
              <>Connected.{" "}</>
            )}
            {svc === "gmail" && !status?.can_send
              ? "Currently read-only — click Reconnect Google below to enable sending emails (always asks first)."
              : svc === "gmail"
                ? "Read access is active and sending always asks for your approval first."
                : "Enable Read only per bot in Right Inspector → Details."}
          </p>
        )}
        {renderGoogleOAuthBlock(svc)}

        <div className="connector-drawer__actions">
          {isWaiting ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="secondary"
                onClick={() => {
                  void invoke("google_cancel_connect", { service: svc });
                  setWaitingService(null);
                }}
              >
                Cancel sign-in
              </Button>
              <span className="field__hint">Finish signing in in your browser…</span>
            </>
          ) : (
            <>
              <Button
                type="button"
                size="sm"
                variant={
                  status?.needs_reconnect || !isConnected || (svc === "gmail" && !status?.can_send)
                    ? "primary"
                    : "secondary"
                }
                disabled={isBusy || !canSignIn}
                loading={busyKey === `google-connect-${svc}`}
                onClick={() => {
                  setWaitingService(svc);
                  void runAction(
                    `google-connect-${svc}`,
                    svc,
                    async () => {
                      try {
                        const email = await invoke<string | null>("google_connect", {
                          service: svc,
                          clientId: googleClientId.trim() || null,
                          clientSecret: googleClientSecret.trim() || null,
                        });
                        setGoogleClientId("");
                        setGoogleClientSecret("");
                        setEditingOAuthApp(false);
                        return {
                          tone: "ok",
                          text: email
                            ? `Connected as ${email}`
                            : "Connected — enable Read only in your bot's Details",
                        };
                      } finally {
                        setWaitingService(null);
                      }
                    },
                    "google-connector-changed",
                  );
                }}
              >
                {isConnected ? "Reconnect Google" : "Sign in with Google"}
              </Button>
              {(!oauthApp?.configured || editingOAuthApp) &&
                Boolean(googleClientId.trim() && googleClientSecret.trim()) && (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={isBusy}
                    onClick={() =>
                      void runAction("google-app", svc, async () => {
                        const saved = await invoke<GoogleOAuthAppStatus>("google_oauth_app_save", {
                          clientId: googleClientId.trim(),
                          clientSecret: googleClientSecret.trim(),
                        });
                        setOauthApp(saved);
                        setGoogleClientId("");
                        setGoogleClientSecret("");
                        setEditingOAuthApp(false);
                        return { tone: "ok", text: "Google OAuth app saved" };
                      })
                    }
                  >
                    Save only
                  </Button>
                )}
            </>
          )}

          {isConnected && !isWaiting && (
            <>
              <Button
                type="button"
                size="sm"
                variant="secondary"
                disabled={isBusy}
                loading={busyKey === `google-test-${svc}`}
                onClick={() =>
                  void runAction(
                    `google-test-${svc}`,
                    svc,
                    async () => {
                      const msg = await invoke<string>("google_test", { service: svc });
                      return { tone: "ok", text: msg };
                    },
                    "google-connector-changed",
                  )
                }
              >
                Test connection
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={isBusy}
                onClick={() =>
                  void runAction(
                    `google-disconnect-${svc}`,
                    svc,
                    async () => {
                      await invoke("google_disconnect", { service: svc });
                      return { tone: "info", text: "Disconnected on this device." };
                    },
                    "google-connector-changed",
                  )
                }
              >
                Disconnect
              </Button>
            </>
          )}
        </div>
        <FeedbackBanner feedback={fb} />
      </div>
    );
  }

  function renderGroup(title: string, list: typeof items) {
    if (list.length === 0) return null;
    return (
      <div className="settings-group">
        <h4 className="settings-group__heading">{title}</h4>
        <div className="settings-card provider-acc-list connector-list">
          {list.map((item) => {
            const isOpen = expanded === item.id;
            return (
              <div
                key={item.id}
                className={`provider-acc-item ${isOpen ? "provider-acc-item--open" : ""}`}
              >
                <button
                  type="button"
                  className="provider-acc-trigger"
                  aria-expanded={isOpen}
                  disabled={!loaded}
                  onClick={() => {
                    setExpanded(isOpen ? null : item.id);
                    setGhToken("");
                    setNotionToken("");
                    setNotionNewPage("");
                    if (!isOpen && item.id === "notion" && notion) {
                      setNotionPagesDraft(
                        notion.page_items ?? notion.pages.map((id) => ({ id, title: null })),
                      );
                    }
                  }}
                >
                  <span className="provider-acc-trigger__left">
                    <span className="provider-logo-tile connector-logo-tile" aria-hidden="true">
                      <ConnectorLogo service={item.id} size={16} />
                    </span>
                    <span className="provider-acc-trigger__text">
                      <span className="provider-acc-trigger__name">{item.name}</span>
                      <span className="provider-acc-trigger__sub">{item.subtitle}</span>
                    </span>
                  </span>
                  <span className="provider-acc-trigger__right">
                    <span className={`provider-state provider-state--${item.statusKind}`}>
                      <span>{item.statusText}</span>
                    </span>
                    {isOpen ? (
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
                {isOpen && renderDrawer(item.id)}
              </div>
            );
          })}
        </div>
      </div>
    );
  }

  return (
    <>
      <FeedbackBanner feedback={feedbackById.global ?? null} />
      {renderGroup("Connected", connectedItems)}
      {renderGroup("Available", availableItems)}

      <div className="settings-group">
        <div className="settings-group__head">
          <h4 className="settings-group__heading">Web search</h4>
          <span className="settings-group__meta">Tavily API · Optional</span>
        </div>
        <div className="settings-card">
          <div className="settings-row settings-row--stack">
            <div className="flex items-center justify-between gap-2">
              <div className="settings-row__info">
                <span className="settings-row__label">Tavily API key</span>
                <span className="settings-row__hint">
                  Optional higher-reliability search for bots with network access (falls back to DuckDuckGo when unset)
                </span>
              </div>
              <span
                className={`provider-state ${
                  tavilyStatus?.configured ? "provider-state--ok" : "provider-state--muted"
                }`}
              >
                {tavilyStatus?.configured && <KeyRound size={12} strokeWidth={1.6} aria-hidden="true" />}
                <span>
                  {tavilyStatus?.source === "keyring"
                    ? "Saved in keyring"
                    : tavilyStatus?.source === "env"
                      ? "Env key"
                      : "Not set"}
                </span>
              </span>
            </div>
            <div className="connector-field-row">
              <Input
                type="password"
                autoComplete="off"
                aria-label="Tavily API key"
                placeholder={
                  tavilyStatus?.configured
                    ? "Saved · paste a new key to replace"
                    : "Paste Tavily API key (tvly-…)"
                }
                value={tavilyDraft}
                onChange={(e) => setTavilyDraft(e.target.value)}
              />
              <Button
                type="button"
                size="sm"
                variant="primary"
                disabled={busyKey !== null || !tavilyDraft.trim()}
                loading={busyKey === "tavily-save"}
                onClick={() =>
                  void runAction("tavily-save", "tavily", async () => {
                    const next = await saveTavilyKey(tavilyDraft.trim());
                    setTavilyStatus(next);
                    setTavilyDraft("");
                    return { tone: "ok", text: "Tavily API key saved in OS Keyring." };
                  })
                }
              >
                Save key
              </Button>
              {tavilyStatus?.source === "keyring" && (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={busyKey !== null}
                  loading={busyKey === "tavily-clear"}
                  onClick={() =>
                    void runAction("tavily-clear", "tavily", async () => {
                      const next = await clearTavilyKey();
                      setTavilyStatus(next);
                      setTavilyDraft("");
                      return { tone: "info", text: "Tavily API key removed from OS Keyring." };
                    })
                  }
                >
                  Clear
                </Button>
              )}
            </div>
            <FeedbackBanner feedback={feedbackById.tavily ?? null} />
          </div>
        </div>
      </div>

      <div className="settings-group">
        <h4 className="settings-group__heading">Privacy &amp; Advanced</h4>
        <div className="settings-card">
          <div className="settings-row">
            <div className="settings-row__info">
              <span className="settings-row__label" id="connectors-cloud-toggle-label">
                Allow cloud models
              </span>
              <span className="settings-row__hint">
                Keep Notion, Calendar, and Gmail on local models unless turned on
              </span>
            </div>
            <Switch
              aria-labelledby="connectors-cloud-toggle-label"
              checked={settings.allow_cloud_models}
              disabled={busyKey === "cloud"}
              onCheckedChange={(checked) => void toggleCloudModels(checked)}
            />
          </div>
          <button type="button" className="settings-row settings-row--button" onClick={onOpenMcp}>
            <div className="settings-row__info">
              <span className="settings-row__label">Custom MCP servers</span>
              <span className="settings-row__hint">
                Connect local stdio tools like Slack, Figma, or Postgres
              </span>
            </div>
            <ChevronRight size={16} strokeWidth={1.5} aria-hidden="true" className="provider-acc-trigger__chev" />
          </button>
        </div>
      </div>
    </>
  );
}
