import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { ConnectorLogo, type ConnectorId } from "./ConnectorLogo";
import { ChevronRight } from "./icons";

type GitHubAccess = "off" | "read_only" | "writes_ask_first";

interface GitHubWatchStatus {
  bot: string;
  access: GitHubAccess;
  repo: string;
  draft: { sending: boolean } | null;
}

interface NotionStatus {
  pages: string[];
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

interface ConnectorsSettings {
  allow_cloud_models: boolean;
}

interface BotConnectorsListProps {
  botId: string;
  modelProvider?: string;
  onOpenConnectors: () => void;
}

/**
 * Clean per-bot connector permission list for RightInspector -> Details.
 * Bots invoke enabled connectors naturally through chat AI tools instead of inline mini-forms.
 */
export function BotConnectorsList({ botId, modelProvider, onOpenConnectors }: BotConnectorsListProps) {
  const [github, setGithub] = useState<GitHubWatchStatus | null>(null);
  const [notion, setNotion] = useState<NotionStatus | null>(null);
  const [calendar, setCalendar] = useState<GoogleStatus | null>(null);
  const [gmail, setGmail] = useState<GoogleStatus | null>(null);
  const [allowCloudModels, setAllowCloudModels] = useState<boolean>(true);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState<ConnectorId | null>(null);
  const [error, setError] = useState("");

  const refresh = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [ghRes, ntRes, calRes, gmRes, settingsRes] = await Promise.all([
        invoke<GitHubWatchStatus | null>("github_status", { bot: botId }).catch(() => null),
        invoke<NotionStatus>("notion_status", { bot: botId }).catch(() => null),
        invoke<GoogleStatus>("google_status", { service: "calendar", bot: botId }).catch(() => null),
        invoke<GoogleStatus>("google_status", { service: "gmail", bot: botId }).catch(() => null),
        invoke<ConnectorsSettings>("connectors_settings_get").catch(() => null),
      ]);
      setGithub(ghRes);
      setNotion(ntRes);
      setCalendar(calRes);
      setGmail(gmRes);
      if (settingsRes) setAllowCloudModels(settingsRes.allow_cloud_models);
      setLoaded(true);
      setError("");
    } catch (e) {
      setLoaded(true);
      setError(formatBackendError(e));
    }
  }, [botId]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void refresh();
    const offGh = listen("github-changed", () => void refresh());
    const onRefresh = () => void refresh();
    window.addEventListener("github-refresh", onRefresh);
    window.addEventListener("notion-changed", onRefresh);
    window.addEventListener("google-connector-changed", onRefresh);
    window.addEventListener("connectors-settings-changed", onRefresh);
    return () => {
      void offGh.then((u) => u());
      window.removeEventListener("github-refresh", onRefresh);
      window.removeEventListener("notion-changed", onRefresh);
      window.removeEventListener("google-connector-changed", onRefresh);
      window.removeEventListener("connectors-settings-changed", onRefresh);
    };
  }, [refresh]);

  if (!isTauriRuntime()) return null;
  if (!loaded) {
    return (
      <div className="inspector-summary-group">
        <div className="inspector-connector-row">
          <span className="inspector-connector-row__hint">Loading connectors…</span>
        </div>
      </div>
    );
  }

  const assignedGh = github?.bot === botId ? github : null;
  const isLocalProvider = modelProvider === "ollama" || modelProvider === "lmstudio";
  const privatePausedByCloudPolicy =
    !allowCloudModels &&
    !isLocalProvider &&
    Boolean(
      (notion?.connected && notion.read_only) ||
        (calendar?.connected && calendar.read_only) ||
        (gmail?.connected && gmail.read_only),
    );

  async function updateGitHub(next: GitHubAccess) {
    if (!assignedGh) return;
    setBusy("github");
    setError("");
    try {
      await invoke("github_set_access", { previous: assignedGh, access: next });
      window.dispatchEvent(new Event("github-refresh"));
    } catch (e) {
      setError(formatBackendError(e));
    } finally {
      setBusy(null);
      void refresh();
    }
  }

  async function updateNotion(enabled: boolean) {
    setBusy("notion");
    setError("");
    try {
      await invoke("notion_set_access", { bot: botId, enabled });
      window.dispatchEvent(new Event("notion-changed"));
    } catch (e) {
      setError(formatBackendError(e));
    } finally {
      setBusy(null);
      void refresh();
    }
  }

  async function updateGoogle(service: "calendar" | "gmail", enabled: boolean) {
    setBusy(service);
    setError("");
    try {
      await invoke("google_set_access", { service, bot: botId, enabled });
      window.dispatchEvent(new Event("google-connector-changed"));
    } catch (e) {
      setError(formatBackendError(e));
    } finally {
      setBusy(null);
      void refresh();
    }
  }

  const rows: Array<{
    id: ConnectorId;
    name: string;
    hint: string;
    value: string;
    disabled: boolean;
    options: Array<{ value: string; label: string }>;
    onChange: (v: string) => void;
  }> = [
    {
      id: "github",
      name: "GitHub",
      hint: assignedGh ? assignedGh.repo : github ? "Assigned to another bot" : "Not connected",
      value: assignedGh?.access ?? "off",
      disabled: !assignedGh || busy !== null || Boolean(assignedGh.draft?.sending),
      options: [
        { value: "off", label: "Off" },
        { value: "read_only", label: "Read only" },
        { value: "writes_ask_first", label: "Writes ask" },
      ],
      onChange: (v) => void updateGitHub(v as GitHubAccess),
    },
    {
      id: "notion",
      name: "Notion",
      hint: notion?.connected
        ? `${notion.pages.length} ${notion.pages.length === 1 ? "page" : "pages"}`
        : "Not connected",
      value: notion?.read_only ? "read" : "off",
      disabled: busy !== null || !notion || (!notion.connected && !notion.read_only),
      options: [
        { value: "off", label: "Off" },
        { value: "read", label: "Read only" },
      ],
      onChange: (v) => void updateNotion(v === "read"),
    },
    {
      id: "calendar",
      name: "Calendar",
      hint: calendar?.connected
        ? calendar.needs_reconnect
          ? "Reconnect needed"
          : calendar.email || "Primary calendar"
        : "Not connected",
      value: calendar?.read_only ? "read" : "off",
      disabled: busy !== null || !calendar || (!calendar.connected && !calendar.read_only),
      options: [
        { value: "off", label: "Off" },
        { value: "read", label: "Read only" },
      ],
      onChange: (v) => void updateGoogle("calendar", v === "read"),
    },
    {
      id: "gmail",
      name: "Gmail",
      hint: gmail?.connected
        ? gmail.needs_reconnect
          ? "Reconnect needed"
          : gmail.email || "Connected"
        : "Not connected",
      value: gmail?.read_only ? "read" : "off",
      disabled: busy !== null || !gmail || (!gmail.connected && !gmail.read_only),
      options: [
        { value: "off", label: "Off" },
        { value: "read", label: gmail?.can_send ? "Writes ask" : "Read only" },
      ],
      onChange: (v) => void updateGoogle("gmail", v === "read"),
    },
  ];

  return (
    <div
      className="inspector-summary-group jx-face"
      style={{
        borderRadius: 20,
        background: "var(--faint)",
        boxShadow: "var(--hairline-inset)",
        overflow: "hidden",
      }}
    >
      {rows.map((row) => {
        const isNotReady =
          (row.id === "github" && !assignedGh) ||
          (row.id === "notion" && !notion?.connected && !notion?.read_only) ||
          (row.id === "calendar" && !calendar?.connected && !calendar?.read_only) ||
          (row.id === "gmail" && !gmail?.connected && !gmail?.read_only);
        const needsReconnect =
          (row.id === "calendar" && Boolean(calendar?.connected && calendar.needs_reconnect)) ||
          (row.id === "gmail" && Boolean(gmail?.connected && gmail.needs_reconnect));
        const actionText = needsReconnect
          ? "Reconnect"
          : row.id === "github" && github
            ? "Manage"
            : "Set up";

        return (
          <div key={row.id} className="inspector-connector-row jx-row">
            <div className="inspector-connector-row__lead">
              <span
                className="inspector-connector-row__logo jx-icon"
                style={{
                  borderRadius: 10,
                  background: "var(--paper)",
                  boxShadow: "var(--hairline-inset)",
                }}
                aria-hidden="true"
              >
                <ConnectorLogo service={row.id} size={17} />
              </span>
              <div className="inspector-connector-row__text">
                <span
                  className="inspector-connector-row__name"
                  style={{ fontWeight: 600, letterSpacing: "-0.02em" }}
                >
                  {row.name}
                </span>
                <span
                  className="inspector-connector-row__hint jx-mono jx-tabular"
                  style={{
                    fontFamily: "var(--font-mono)",
                    fontVariantNumeric: "tabular-nums",
                    ...(needsReconnect ? { color: "var(--warning-text)" } : undefined),
                  }}
                  title={row.hint}
                >
                  {row.hint}
                </span>
              </div>
            </div>
            {isNotReady || needsReconnect ? (
              <button
                type="button"
                className="inspector-connector-action jelly-pressable jx-end"
                aria-label={`${actionText} ${row.name}`}
                style={{
                  borderRadius: 999,
                  padding: "4px 10px",
                  background: "var(--paper)",
                  boxShadow: "var(--hairline-inset)",
                  fontWeight: 560,
                  letterSpacing: "-0.02em",
                  ...(needsReconnect ? { color: "var(--warning-text)" } : undefined),
                }}
                onClick={onOpenConnectors}
              >
                <span>{actionText}</span>
                <ChevronRight size={13} strokeWidth={1.6} aria-hidden="true" />
              </button>
            ) : (
              <Select value={row.value} disabled={row.disabled} onValueChange={row.onChange}>
                <SelectTrigger
                  aria-label={`${row.name} connector access`}
                  className="inspector-connector-trigger rounded-full jelly-pressable"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent align="end" className="rounded-[20px]">
                  {row.options.map((opt) => (
                    <SelectItem key={opt.value} value={opt.value}>
                      {opt.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </div>
        );
      })}
      {privatePausedByCloudPolicy && (
        <div
          className="inspector-connector-row jx-row"
          role="status"
          style={{ alignItems: "center", gap: 8 }}
        >
          <span
            className="inspector-connector-row__hint"
            style={{ color: "var(--warning-text)", whiteSpace: "normal", lineHeight: 1.4 }}
          >
            Private connectors are paused on cloud models.
          </span>
          <button
            type="button"
            className="inspector-connector-action jelly-pressable"
            style={{
              borderRadius: 999,
              padding: "4px 10px",
              background: "var(--action)",
              color: "var(--action-ink, #ffffff)",
              fontWeight: 600,
            }}
            onClick={onOpenConnectors}
          >
            <span>Allow</span>
            <ChevronRight size={13} strokeWidth={1.6} aria-hidden="true" />
          </button>
        </div>
      )}

      {error && (
        <p className="inspector-connector-error" role="status">
          {error}
        </p>
      )}
    </div>
  );
}
