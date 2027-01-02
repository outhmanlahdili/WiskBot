import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  KeyRound,
  PencilEdit,
  Plus,
  RefreshCw,
  SolidPlug,
  SolidServer,
  Trash2,
  X,
} from "@/components/icons";
import {
  deleteMcpServer,
  formatBackendError,
  getBrowserStatus,
  isTauriRuntime,
  listMcpServers,
  setMcpServerEnabled,
  testMcpServer,
  upsertMcpServer,
} from "@/api/bots";
import type {
  LocalBrowserInfo,
  McpServerSummary,
  McpServerTestResult,
  McpTransport,
} from "@/types/bot";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { ExtensionBridgeCard } from "./ExtensionBridgeCard";

const MCP_BEARER_TOKEN_KEY = "MCP_BEARER_TOKEN";

interface ServerDraft {
  id: string | null;
  name: string;
  transport: McpTransport;
  command: string;
  argsText: string;
  url: string;
  bearerToken: string;
  headersText: string;
  envText: string;
  keyringSecretKeys: string[];
  legacyPlaintextKeys: string[];
  legacyPlaintextEnv: Record<string, string>;
  enabled: boolean;
  autoApproveReadOnly: boolean;
}

const EMPTY_DRAFT: ServerDraft = {
  id: null,
  name: "",
  transport: "stdio",
  command: "",
  argsText: "",
  url: "",
  bearerToken: "",
  headersText: "",
  envText: "",
  keyringSecretKeys: [],
  legacyPlaintextKeys: [],
  legacyPlaintextEnv: {},
  enabled: true,
  autoApproveReadOnly: false,
};

const REMOTE_PRESETS: Array<{ label: string; draft: ServerDraft }> = [
  {
    label: "GitHub (Remote)",
    draft: {
      ...EMPTY_DRAFT,
      id: "github-remote",
      name: "GitHub",
      transport: "http",
      url: "https://api.githubcopilot.com/mcp/",
    },
  },
  {
    label: "Linear (Remote)",
    draft: {
      ...EMPTY_DRAFT,
      id: "linear-remote",
      name: "Linear",
      transport: "http",
      url: "https://mcp.linear.app/mcp",
    },
  },
  {
    label: "Context7 Docs",
    draft: {
      ...EMPTY_DRAFT,
      id: "context7",
      name: "Context7 Docs",
      transport: "http",
      url: "https://mcp.context7.com/mcp",
    },
  },
  {
    label: "Custom Remote HTTP",
    draft: { ...EMPTY_DRAFT, transport: "http" },
  },
];

const LOCAL_PRESETS: Array<{ label: string; draft: ServerDraft }> = [
  {
    label: "Playwright Browser",
    draft: {
      ...EMPTY_DRAFT,
      id: "playwright",
      name: "Playwright Browser",
      command: "npx",
      argsText: "-y\n@playwright/mcp@latest",
    },
  },
  {
    label: "Filesystem",
    draft: {
      ...EMPTY_DRAFT,
      id: "filesystem",
      name: "Filesystem",
      command: "npx",
      argsText: "-y\n@modelcontextprotocol/server-filesystem\n.",
    },
  },
  {
    label: "Fetch (Web)",
    draft: {
      ...EMPTY_DRAFT,
      id: "fetch",
      name: "Fetch",
      command: "uvx",
      argsText: "mcp-server-fetch",
    },
  },
  {
    label: "PostgreSQL",
    draft: {
      ...EMPTY_DRAFT,
      id: "postgres",
      name: "PostgreSQL",
      command: "npx",
      argsText: "-y\n@modelcontextprotocol/server-postgres",
    },
  },
  {
    label: "GitHub (Local)",
    draft: {
      ...EMPTY_DRAFT,
      id: "github-local",
      name: "GitHub Local",
      command: "npx",
      argsText: "-y\n@modelcontextprotocol/server-github",
    },
  },
  {
    label: "Custom Local Stdio",
    draft: { ...EMPTY_DRAFT, transport: "stdio" },
  },
];

function parseHeaders(raw: string): { headers: Record<string, string>; error: string | null } {
  const headers: Record<string, string> = {};
  for (const line of parseLines(raw)) {
    const colon = line.indexOf(":");
    if (colon <= 0) {
      return { headers: {}, error: `Invalid header line '${line}'. Use Header-Name: Value.` };
    }
    const key = line.slice(0, colon).trim();
    const val = line.slice(colon + 1).trim();
    if (key.toLowerCase() === "authorization") {
      return {
        headers: {},
        error: "Use the Bearer Token field instead of plaintext Authorization headers.",
      };
    }
    headers[key] = val;
  }
  return { headers, error: null };
}

function formatHeaders(headers?: Record<string, string>): string {
  if (!headers) return "";
  return Object.entries(headers)
    .map(([k, v]) => `${k}: ${v}`)
    .join("\n");
}

function parseLines(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

function parseEnv(raw: string): { env: Record<string, string>; error: string | null } {
  const env: Record<string, string> = {};
  for (const line of parseLines(raw)) {
    const eq = line.indexOf("=");
    if (eq <= 0) {
      return { env: {}, error: `Invalid env line '${line}'. Use KEY=VALUE.` };
    }
    const key = line.slice(0, eq).trim();
    const val = line.slice(eq + 1);
    env[key] = val;
  }
  return { env, error: null };
}

function formatPlainEnv(
  env: Record<string, string>,
  keyringKeys: string[],
  legacyPlaintextKeys: string[],
): string {
  const excluded = new Set([...keyringKeys, ...legacyPlaintextKeys]);
  return Object.entries(env)
    .filter(([k]) => !excluded.has(k))
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");
}

interface McpServersSectionProps {
  active: boolean;
}

export function McpServersSection({ active }: McpServersSectionProps) {
  const [browserInfo, setBrowserInfo] = useState<LocalBrowserInfo | null>(null);
  const [servers, setServers] = useState<McpServerSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState<ServerDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, McpServerTestResult>>({});

  const refresh = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setLoading(true);
    setError(null);
    try {
      const [browser, list] = await Promise.all([
        getBrowserStatus(),
        listMcpServers(),
      ]);
      setBrowserInfo(browser);
      setServers(list);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (active) {
      void refresh();
    }
  }, [active, refresh]);

  const handleSave = async () => {
    if (!draft) return;
    if (!draft.name.trim()) {
      setError("Server name is required.");
      return;
    }
    if (draft.transport === "http") {
      if (!draft.url.trim()) {
        setError("Server URL is required for remote HTTP MCP.");
        return;
      }
      const { headers, error: headerError } = parseHeaders(draft.headersText);
      if (headerError) {
        setError(headerError);
        return;
      }
      setSaving(true);
      setError(null);
      try {
        const mergedEnv: Record<string, string> = {};
        const envSecretKeys = [...draft.keyringSecretKeys, ...draft.legacyPlaintextKeys];
        if (draft.bearerToken.trim()) {
          mergedEnv[MCP_BEARER_TOKEN_KEY] = draft.bearerToken.trim();
          if (!envSecretKeys.includes(MCP_BEARER_TOKEN_KEY)) {
            envSecretKeys.push(MCP_BEARER_TOKEN_KEY);
          }
        }
        await upsertMcpServer({
          id: draft.id,
          name: draft.name.trim(),
          transport: "http",
          command: "",
          args: [],
          url: draft.url.trim(),
          headers,
          env: mergedEnv,
          env_secret_keys: Array.from(new Set(envSecretKeys)),
          enabled: draft.enabled,
          auto_approve_read_only: draft.autoApproveReadOnly,
        });
        setDraft(null);
        await refresh();
      } catch (err) {
        setError(formatBackendError(err));
      } finally {
        setSaving(false);
      }
      return;
    }
    if (!draft.command.trim()) {
      setError("Name and command are required.");
      return;
    }
    const { env, error: envError } = parseEnv(draft.envText);
    if (envError) {
      setError(envError);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const mergedEnv: Record<string, string> = {};
      for (const legacyKey of draft.legacyPlaintextKeys) {
        if (legacyKey in draft.legacyPlaintextEnv) {
          mergedEnv[legacyKey] = draft.legacyPlaintextEnv[legacyKey];
        }
      }
      for (const [k, v] of Object.entries(env)) {
        mergedEnv[k] = v;
      }
      const envSecretKeys = Array.from(
        new Set([...draft.keyringSecretKeys, ...draft.legacyPlaintextKeys]),
      );
      await upsertMcpServer({
        id: draft.id,
        name: draft.name.trim(),
        transport: "stdio",
        command: draft.command.trim(),
        args: parseLines(draft.argsText),
        url: null,
        headers: {},
        env: mergedEnv,
        env_secret_keys: envSecretKeys,
        enabled: draft.enabled,
        auto_approve_read_only: draft.autoApproveReadOnly,
      });
      setDraft(null);
      await refresh();
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async (serverId: string) => {
    setTestingId(serverId);
    setError(null);
    try {
      const result = await testMcpServer(serverId);
      setTestResults((prev) => ({ ...prev, [serverId]: result }));
      if (result.ok) {
        setExpandedId(serverId);
      }
      await refresh();
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setTestingId(null);
    }
  };

  const handleToggle = async (serverId: string, enabled: boolean) => {
    setError(null);
    try {
      await setMcpServerEnabled(serverId, enabled);
      await refresh();
    } catch (err) {
      setError(formatBackendError(err));
    }
  };

  const handleDelete = async (serverId: string) => {
    setError(null);
    try {
      await deleteMcpServer(serverId);
      setTestResults((prev) => {
        const next = { ...prev };
        delete next[serverId];
        return next;
      });
      await refresh();
    } catch (err) {
      setError(formatBackendError(err));
    }
  };

  if (!isTauriRuntime()) {
    return (
      <div className="settings-card">
        <div className="settings-row">
          <p className="settings-notice__text">
            MCP servers and the built-in browser require the Tauri desktop app (npm run tauri dev).
          </p>
        </div>
      </div>
    );
  }

  return (
    <>
      <div className="settings-group">
        <div className="settings-group__head">
          <h4 className="settings-group__heading">Built-in browser</h4>
          <span className="settings-group__meta">Local</span>
        </div>
        <div className="settings-card">
          <div className="settings-row">
            <div className="settings-row__main">
              <span className="settings-row__leading" aria-hidden="true">
                <SolidServer size={17} />
              </span>
              <div className="settings-row__info">
                <span className="settings-row__label">
                  {browserInfo?.available
                    ? `${browserInfo.name ?? "Browser"} ready`
                    : "No Chromium browser detected"}
                </span>
                <span className="settings-row__hint">
                  Renders JavaScript sites with web_browse in an isolated temporary profile
                </span>
              </div>
            </div>
            <span
              className={`settings-status-pill ${
                browserInfo?.available ? "is-ok" : "is-muted"
              }`}
            >
              {browserInfo?.available ? "Ready" : "Unavailable"}
            </span>
          </div>
        </div>
      </div>

      <ExtensionBridgeCard />

      <div className="settings-group">
        <div className="settings-group__head">
          <h4 className="settings-group__heading">Quick add · Remote HTTP</h4>
          <span className="settings-group__meta">Streamable HTTP / SSE</span>
        </div>
        <div className="flex flex-wrap gap-2">
          {REMOTE_PRESETS.map((preset) => (
            <ActionButton
              key={preset.label}
              type="button"
              variant="secondary"
              size="sm"
              icon={<Plus size={13} aria-hidden="true" />}
              onClick={() => {
                setError(null);
                setDraft({ ...preset.draft });
              }}
            >
              {preset.label}
            </ActionButton>
          ))}
        </div>
      </div>

      <div className="settings-group">
        <div className="settings-group__head">
          <h4 className="settings-group__heading">Quick add · Local Stdio</h4>
          <span className="settings-group__meta">Runs on this PC</span>
        </div>
        <div className="flex flex-wrap gap-2">
          {LOCAL_PRESETS.map((preset) => (
            <ActionButton
              key={preset.label}
              type="button"
              variant="secondary"
              size="sm"
              icon={<Plus size={13} aria-hidden="true" />}
              onClick={() => {
                setError(null);
                setDraft({ ...preset.draft });
              }}
            >
              {preset.label}
            </ActionButton>
          ))}
        </div>
      </div>

      {error && (
        <div
          className="rounded-lg px-3 py-2 text-[13px]"
          style={{
            background: "var(--danger-bg)",
            color: "var(--danger-text)",
          }}
          role="alert"
        >
          {error}
        </div>
      )}

      {draft && (
        <div className="settings-group">
          <div className="settings-group__head">
            <h4 className="settings-group__heading">
              {draft.id ? "Edit MCP server" : "Add MCP server"}
            </h4>
          </div>
          <div className="settings-card p-4 space-y-3">
            <div className="flex items-center gap-2">
              <ActionButton
                type="button"
                variant={draft.transport === "stdio" ? "primary" : "secondary"}
                size="sm"
                onClick={() => setDraft({ ...draft, transport: "stdio" })}
              >
                Local Stdio
              </ActionButton>
              <ActionButton
                type="button"
                variant={draft.transport === "http" ? "primary" : "secondary"}
                size="sm"
                onClick={() => setDraft({ ...draft, transport: "http" })}
              >
                Remote HTTP
              </ActionButton>
            </div>

            {draft.transport === "http" ? (
              <>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="space-y-1">
                    <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                      Name
                    </span>
                    <Input
                      value={draft.name}
                      onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                      placeholder="Linear"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                      Server URL (HTTPS)
                    </span>
                    <Input
                      value={draft.url}
                      onChange={(e) => setDraft({ ...draft, url: e.target.value })}
                      placeholder="https://mcp.linear.app/mcp"
                    />
                  </label>
                </div>
                <label className="block space-y-1">
                  <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                    Bearer token (saved in OS keyring)
                  </span>
                  <Input
                    type="password"
                    autoComplete="off"
                    value={draft.bearerToken}
                    onChange={(e) => setDraft({ ...draft, bearerToken: e.target.value })}
                    placeholder={
                      draft.keyringSecretKeys.includes(MCP_BEARER_TOKEN_KEY)
                        ? "Saved in keyring — enter new token to replace"
                        : "Optional API token"
                    }
                  />
                </label>
                <label className="block space-y-1">
                  <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                    Custom headers (optional, Header: Value per line)
                  </span>
                  <textarea
                    value={draft.headersText}
                    onChange={(e) => setDraft({ ...draft, headersText: e.target.value })}
                    rows={2}
                    placeholder="X-Workspace-Id: my-workspace"
                    className="w-full rounded-md px-3 py-2 text-[13px] outline-none"
                    style={{
                      background: "var(--bg-canvas)",
                      color: "var(--text-primary)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  />
                </label>
              </>
            ) : (
              <>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label className="space-y-1">
                    <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                      Name
                    </span>
                    <Input
                      value={draft.name}
                      onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                      placeholder="Playwright Browser"
                    />
                  </label>
                  <label className="space-y-1">
                    <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                      Command
                    </span>
                    <Input
                      value={draft.command}
                      onChange={(e) => setDraft({ ...draft, command: e.target.value })}
                      placeholder="npx"
                    />
                  </label>
                </div>
                <label className="block space-y-1">
                  <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                    Arguments (one per line)
                  </span>
                  <textarea
                    value={draft.argsText}
                    onChange={(e) => setDraft({ ...draft, argsText: e.target.value })}
                    rows={3}
                    placeholder={"-y\n@playwright/mcp@latest"}
                    className="w-full rounded-md px-3 py-2 text-[13px] outline-none"
                    style={{
                      background: "var(--bg-canvas)",
                      color: "var(--text-primary)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  />
                </label>
              </>
            )}

            {draft.keyringSecretKeys.length > 0 && (
              <div className="space-y-1.5">
                <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                  Saved secret env keys (OS Keyring · masked)
                </span>
                <div className="flex flex-wrap gap-1.5">
                  {draft.keyringSecretKeys.map((secretKey) => (
                    <span
                      key={secretKey}
                      className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[11.5px]"
                      style={{
                        background: "var(--brand-emerald-soft)",
                        color: "var(--brand-emerald-ink)",
                      }}
                    >
                      <KeyRound size={11} strokeWidth={1.6} aria-hidden="true" />
                      <span>{secretKey}=••••••••</span>
                      <button
                        type="button"
                        className="appearance-none border-0 bg-transparent p-0 text-current inline-flex size-4 shrink-0 items-center justify-center rounded-full cursor-pointer opacity-70 transition-opacity hover:opacity-100"
                        aria-label={`Remove keyring secret ${secretKey}`}
                        title="Remove saved secret on save"
                        onClick={() =>
                          setDraft({
                            ...draft,
                            keyringSecretKeys: draft.keyringSecretKeys.filter((k) => k !== secretKey),
                          })
                        }
                      >
                        <X size={10} aria-hidden="true" />
                      </button>
                    </span>
                  ))}
                </div>
                <p className="text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                  Existing secrets stay masked in Windows Credential Manager. Enter KEY=NEW_VALUE below to replace one, or remove a chip above to delete it.
                </p>
              </div>
            )}

            {draft.legacyPlaintextKeys.length > 0 && (
              <div className="space-y-1.5">
                <span className="text-[12px] font-medium" style={{ color: "var(--warning-text)" }}>
                  Legacy fallback secret env keys (kept in config until keyring is available)
                </span>
                <div className="flex flex-wrap gap-1.5">
                  {draft.legacyPlaintextKeys.map((legacyKey) => (
                    <span
                      key={legacyKey}
                      className="inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[11.5px]"
                      style={{
                        background: "var(--warning-bg)",
                        color: "var(--warning-text)",
                      }}
                    >
                      <AlertTriangle size={11} strokeWidth={1.6} aria-hidden="true" />
                      <span>{legacyKey}=••••••••</span>
                      <button
                        type="button"
                        className="appearance-none border-0 bg-transparent p-0 text-current inline-flex size-4 shrink-0 items-center justify-center rounded-full cursor-pointer opacity-70 transition-opacity hover:opacity-100"
                        aria-label={`Remove legacy secret ${legacyKey}`}
                        title="Remove fallback secret on save"
                        onClick={() => {
                          const nextLegacyEnv = { ...draft.legacyPlaintextEnv };
                          delete nextLegacyEnv[legacyKey];
                          setDraft({
                            ...draft,
                            legacyPlaintextKeys: draft.legacyPlaintextKeys.filter((k) => k !== legacyKey),
                            legacyPlaintextEnv: nextLegacyEnv,
                          });
                        }}
                      >
                        <X size={10} aria-hidden="true" />
                      </button>
                    </span>
                  ))}
                </div>
                <p className="text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                  Preserved automatically when you save other changes (and retried for OS Keyring migration). Remove a chip above to delete it, or set KEY=NEW_VALUE below to replace it.
                </p>
              </div>
            )}

            {draft.transport === "stdio" && (
              <label className="block space-y-1">
                <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                  Environment variables (optional, KEY=VALUE per line)
                </span>
                <textarea
                  value={draft.envText}
                  onChange={(e) => setDraft({ ...draft, envText: e.target.value })}
                  rows={2}
                  placeholder="PLAYWRIGHT_HEADLESS=1"
                  className="w-full rounded-md px-3 py-2 text-[13px] outline-none"
                  style={{
                    background: "var(--bg-canvas)",
                    color: "var(--text-primary)",
                    border: "1px solid var(--border-subtle)",
                  }}
                />
                <span className="block text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                  Keys matching *TOKEN*, *KEY*, *SECRET*, *PASSWORD*, or *AUTH* are saved automatically in OS Keyring rather than mcp_servers.json.
                </span>
              </label>
            )}
            <div className="flex items-center justify-between pt-1">
              <div>
                <div className="text-[13px] font-medium" style={{ color: "var(--text-primary)" }}>
                  Auto-approve read-only tools
                </div>
                <div className="text-[12px]" style={{ color: "var(--text-secondary)" }}>
                  Only applies when a server explicitly marks a tool as read-only
                </div>
              </div>
              <Switch
                checked={draft.autoApproveReadOnly}
                onCheckedChange={(checked) =>
                  setDraft({ ...draft, autoApproveReadOnly: checked })
                }
              />
            </div>
            <div className="flex items-center justify-end gap-2 pt-2">
              <ActionButton
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => setDraft(null)}
                disabled={saving}
              >
                Cancel
              </ActionButton>
              <ActionButton
                type="button"
                size="sm"
                onClick={() => void handleSave()}
                disabled={saving}
              >
                {saving ? "Saving…" : "Save server"}
              </ActionButton>
            </div>
          </div>
        </div>
      )}

      <div className="settings-group">
        <div className="settings-group__head">
          <h4 className="settings-group__heading">Connected servers</h4>
          <span className="settings-group__meta">
            {loading ? "Loading…" : `${servers.length} configured`}
          </span>
        </div>

        {servers.length === 0 ? (
          <div className="settings-card">
            <div className="settings-row">
              <p className="settings-notice__text">
                No MCP servers configured yet. Add one above to extend WiskBot with external tools.
              </p>
            </div>
          </div>
        ) : (
          <div className="settings-card">
            {servers.map((entry) => {
              const { config, discovered_tools: tools } = entry;
              const keyringKeys = entry.keyring_secret_keys ?? config.env_secret_keys ?? [];
              const legacyPlaintextKeys = entry.legacy_plaintext_secret_keys ?? [];
              const isExpanded = expandedId === config.id;
              const testRes = testResults[config.id];
              const isHttp = config.transport === "http";
              const cmdPreview = isHttp
                ? config.url || ""
                : [config.command, ...config.args].join(" ");
              return (
                <div key={config.id} className="border-b last:border-b-0" style={{ borderColor: "var(--border-subtle)" }}>
                  <div className="settings-row">
                    <div className="settings-row__main">
                      <span className="settings-row__leading" aria-hidden="true">
                        <SolidPlug size={17} />
                      </span>
                      <div className="settings-row__info">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="settings-row__label truncate">{config.name}</span>
                          <span
                            className="inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                            style={{
                              background: "var(--bg-surface-hover)",
                              color: "var(--text-secondary)",
                            }}
                          >
                            {isHttp ? "HTTP" : "Local"}
                          </span>
                          {keyringKeys.length > 0 && (
                            <span
                              className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                              style={{
                                background: "var(--brand-emerald-soft)",
                                color: "var(--brand-emerald-ink)",
                              }}
                              title={`Stored securely in OS Keyring: ${keyringKeys.join(", ")}`}
                            >
                              <KeyRound size={10} strokeWidth={1.6} aria-hidden="true" />
                              {keyringKeys.length} in keyring
                            </span>
                          )}
                          {tools.length > 0 && (
                            <button
                              type="button"
                              onClick={() =>
                                setExpandedId(isExpanded ? null : config.id)
                              }
                              className="appearance-none border-0 inline-flex items-center gap-0.5 rounded-full px-2 py-0.5 text-[11px] font-medium cursor-pointer"
                              style={{
                                background: "var(--bg-surface-hover)",
                                color: "var(--text-secondary)",
                              }}
                            >
                              {isExpanded ? (
                                <ChevronDown size={11} strokeWidth={1.5} />
                              ) : (
                                <ChevronRight size={11} strokeWidth={1.5} />
                              )}
                              {tools.length} tool{tools.length === 1 ? "" : "s"}
                            </button>
                          )}
                        </div>
                        <span className="settings-row__hint truncate">{cmdPreview}</span>
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <ActionButton
                        type="button"
                        variant="secondary"
                        size="sm"
                        icon={<RefreshCw size={13} aria-hidden="true" />}
                        loading={testingId === config.id}
                        onClick={() => void handleTest(config.id)}
                        disabled={testingId === config.id}
                      >
                        {testingId === config.id ? "Testing…" : "Test"}
                      </ActionButton>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Edit ${config.name}`}
                        onClick={() => {
                          setError(null);
                          const legacyEnv: Record<string, string> = {};
                          for (const k of legacyPlaintextKeys) {
                            if (k in config.env) {
                              legacyEnv[k] = config.env[k];
                            }
                          }
                          setDraft({
                            id: config.id,
                            name: config.name,
                            transport: config.transport ?? "stdio",
                            command: config.command,
                            argsText: config.args.join("\n"),
                            url: config.url ?? "",
                            bearerToken: "",
                            headersText: formatHeaders(config.headers),
                            envText: formatPlainEnv(config.env, keyringKeys, legacyPlaintextKeys),
                            keyringSecretKeys: [...keyringKeys],
                            legacyPlaintextKeys: [...legacyPlaintextKeys],
                            legacyPlaintextEnv: legacyEnv,
                            enabled: config.enabled,
                            autoApproveReadOnly: config.auto_approve_read_only,
                          });
                        }}
                      >
                        <PencilEdit size={14} aria-hidden="true" />
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Delete ${config.name}`}
                        onClick={() => void handleDelete(config.id)}
                      >
                        <Trash2 size={14} aria-hidden="true" />
                      </Button>
                      <Switch
                        checked={config.enabled}
                        onCheckedChange={(checked) =>
                          void handleToggle(config.id, checked)
                        }
                        aria-label={`Enable ${config.name}`}
                      />
                    </div>
                  </div>

                  {legacyPlaintextKeys.length > 0 && (
                    <div
                      className="mx-4 mb-2.5 flex items-start gap-2 rounded-md px-3 py-2 text-[12px]"
                      style={{
                        background: "var(--warning-bg)",
                        color: "var(--warning-text)",
                      }}
                      role="status"
                    >
                      <AlertTriangle size={14} strokeWidth={1.6} className="mt-0.5 shrink-0" aria-hidden="true" />
                      <span>
                        Keyring fallback active: {legacyPlaintextKeys.join(", ")}{" "}
                        {legacyPlaintextKeys.length === 1 ? "remains" : "remain"} in legacy config env until Windows Credential Manager is available and re-saved.
                      </span>
                    </div>
                  )}

                  {testRes && (
                    <div
                      className="px-4 pb-2.5 text-[12px]"
                      style={{
                        color: testRes.ok
                          ? "var(--text-secondary)"
                          : "var(--danger-text)",
                      }}
                    >
                      {testRes.message}
                    </div>
                  )}

                  {isExpanded && tools.length > 0 && (
                    <div
                      className="px-4 pb-3 pt-1 space-y-1.5"
                      style={{ borderTop: "1px solid var(--border-subtle)" }}
                    >
                      {tools.map((t) => (
                        <div
                          key={t.qualified_name}
                          className="flex items-start justify-between gap-3 text-[12px]"
                        >
                          <div className="min-w-0">
                            <span
                              className="font-medium"
                              style={{ color: "var(--text-primary)" }}
                            >
                              {t.name}
                            </span>
                            {t.description && (
                              <span
                                className="ml-2"
                                style={{ color: "var(--text-secondary)" }}
                              >
                                {t.description}
                              </span>
                            )}
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            {t.annotations?.destructive_hint && (
                              <span
                                className="rounded-full px-1.5 py-0.5 text-[10px]"
                                style={{
                                  background: "var(--warning-bg)",
                                  color: "var(--warning-text)",
                                }}
                              >
                                destructive
                              </span>
                            )}
                            {t.read_only_hint && (
                              <span
                                className="rounded-full px-1.5 py-0.5 text-[10px]"
                                style={{
                                  background: "var(--bg-surface-hover)",
                                  color: "var(--text-secondary)",
                                }}
                              >
                                read-only
                              </span>
                            )}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}

        <p className="mt-2 px-1 text-[12px]" style={{ color: "var(--text-muted)" }}>
          Every MCP tool asks for your approval in chat before running (unless you explicitly enable read-only auto-approval for that server).
        </p>
      </div>
    </>
  );
}
