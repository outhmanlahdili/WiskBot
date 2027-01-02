import { useCallback, useEffect, useState } from "react";
import {
  checkProviderHealth,
  detectAcpAgents,
  formatBackendError,
  saveAcpAgentConfig,
} from "../api/bots";
import type { AcpAgentStatus, ProviderHealth, WorkspaceDefaultModel } from "../types/bot";
import { ProviderLogo } from "./ProviderLogo";
import { RefreshCw } from "./icons";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

interface AcpAgentsSectionProps {
  busy: boolean;
  workspaceDefaultModel?: WorkspaceDefaultModel | null;
  onUseAsDefault?: (next: WorkspaceDefaultModel) => Promise<boolean | void>;
}

export function AcpAgentsSection({
  busy,
  workspaceDefaultModel,
  onUseAsDefault,
}: AcpAgentsSectionProps) {
  const [agents, setAgents] = useState<AcpAgentStatus[]>([]);
  const [loading, setLoading] = useState(false);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [healthById, setHealthById] = useState<Record<string, ProviderHealth>>({});
  const [errorById, setErrorById] = useState<Record<string, string>>({});
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [cmdDraft, setCmdDraft] = useState<Record<string, string>>({});
  const [argsDraft, setArgsDraft] = useState<Record<string, string>>({});
  const [savingId, setSavingId] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const list = await detectAcpAgents();
      setAgents(list);
    } catch {
      // Non-fatal outside desktop shell.
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function handleTest(agent: AcpAgentStatus) {
    setTestingId(agent.provider);
    setErrorById((prev) => ({ ...prev, [agent.provider]: "" }));
    try {
      const res = await checkProviderHealth(agent.provider, null);
      setHealthById((prev) => ({ ...prev, [agent.provider]: res }));
      if (!res.available) {
        setErrorById((prev) => ({
          ...prev,
          [agent.provider]: res.recovery_hint
            ? `${res.status_message} ${res.recovery_hint}`
            : res.status_message,
        }));
      }
    } catch (err) {
      setErrorById((prev) => ({ ...prev, [agent.provider]: formatBackendError(err) }));
    } finally {
      setTestingId(null);
    }
  }

  async function handleSaveOverride(agent: AcpAgentStatus, clear = false) {
    setSavingId(agent.provider);
    setErrorById((prev) => ({ ...prev, [agent.provider]: "" }));
    try {
      const rawCmd = clear ? null : (cmdDraft[agent.provider] ?? agent.command).trim() || null;
      const rawArgs = clear
        ? null
        : (argsDraft[agent.provider] ?? agent.args.join(" "))
            .split(/\s+/)
            .map((s) => s.trim())
            .filter(Boolean);
      const updated = await saveAcpAgentConfig(agent.provider, rawCmd, rawArgs);
      setAgents((prev) => prev.map((a) => (a.provider === updated.provider ? updated : a)));
      setExpandedId(null);
    } catch (err) {
      setErrorById((prev) => ({ ...prev, [agent.provider]: formatBackendError(err) }));
    } finally {
      setSavingId(null);
    }
  }

  if (agents.length === 0 && !loading) return null;

  return (
    <div className="settings-group">
      <div className="settings-group__head flex-wrap">
        <h4 className="settings-group__heading">CLI Subscriptions (ACP)</h4>
        <div className="flex flex-wrap items-center gap-2 min-w-0">
          <span className="settings-group__meta">
            Uses your existing CLI login · WiskBot gates permissions
          </span>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            disabled={loading || busy}
            onClick={() => void refresh()}
          >
            <RefreshCw size={12} aria-hidden="true" />
            {loading ? "Checking…" : "Refresh"}
          </Button>
        </div>
      </div>

      <div className="settings-card provider-acc-list">
        {agents.map((agent) => {
          const health = healthById[agent.provider];
          const isTesting = testingId === agent.provider;
          const isExpanded = expandedId === agent.provider;
          const isDefault = workspaceDefaultModel?.provider === agent.provider;
          const err = errorById[agent.provider];
          const statusLabel = health
            ? health.available
              ? "Ready"
              : "Unavailable"
            : agent.installed
              ? "Installed"
              : "Not found";
          const readyOrInstalled = health ? health.available : agent.installed;

          return (
            <div key={agent.provider} className="provider-acc-item">
              <div className="flex items-center justify-between gap-3 py-2.5 px-3.5">
                <div className="flex items-center gap-2.5 min-w-0 flex-1">
                  <ProviderLogo provider={agent.provider} size={18} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="text-[13px] font-medium truncate">{agent.name}</span>
                      {isDefault && (
                        <span
                          className="shrink-0 text-[11px] font-medium px-1.5 py-0.5 rounded"
                          style={{
                            background: "var(--brand-emerald-soft)",
                            color: "var(--brand-emerald-ink)",
                          }}
                        >
                          Default
                        </span>
                      )}
                    </div>
                    <div
                      className="text-[11.5px] truncate"
                      style={{ color: "var(--text-muted)" }}
                      title={agent.resolved_command || `${agent.command} ${agent.args.join(" ")}`.trim()}
                    >
                      {agent.resolved_command || `${agent.command} ${agent.args.join(" ")}`.trim()}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  <span
                    className="inline-flex items-center gap-1.5 text-[11.5px] whitespace-nowrap"
                    style={{
                      color: readyOrInstalled ? "var(--brand-emerald-ink)" : "var(--text-muted)",
                    }}
                  >
                    <span
                      className="size-1.5 rounded-full"
                      style={{
                        background: readyOrInstalled ? "var(--brand-emerald)" : "var(--text-muted)",
                        opacity: readyOrInstalled ? 1 : 0.45,
                      }}
                    />
                    {statusLabel}
                  </span>
                  <Button
                    type="button"
                    variant="secondary"
                    size="xs"
                    disabled={busy || isTesting}
                    onClick={() => void handleTest(agent)}
                  >
                    {isTesting ? "Testing…" : "Test"}
                  </Button>
                  {onUseAsDefault && health?.available && !isDefault && (
                    <Button
                      type="button"
                      size="xs"
                      disabled={busy}
                      onClick={() =>
                        void onUseAsDefault({
                          provider: agent.provider,
                          model_id: health.models[0] || "default",
                          base_url: null,
                        })
                      }
                    >
                      Use default
                    </Button>
                  )}
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      if (isExpanded) {
                        setExpandedId(null);
                      } else {
                        setExpandedId(agent.provider);
                        setCmdDraft((prev) => ({ ...prev, [agent.provider]: agent.command }));
                        setArgsDraft((prev) => ({
                          ...prev,
                          [agent.provider]: agent.args.join(" "),
                        }));
                      }
                    }}
                  >
                    {isExpanded ? "Close" : "Configure"}
                  </Button>
                </div>
              </div>

              {err && (
                <p
                  className="px-3 pb-2 text-[11.5px] leading-relaxed"
                  style={{ color: "var(--danger-text)" }}
                >
                  {err}
                </p>
              )}

              {health?.available && (
                <p
                  className="px-3 pb-2 text-[11.5px]"
                  style={{ color: "var(--brand-emerald-ink)" }}
                >
                  {health.status_message}
                </p>
              )}

              {isExpanded && (
                <div
                  className="px-3 pb-3 pt-2 space-y-2"
                  style={{ borderTop: "1px solid var(--border-subtle)" }}
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <Input
                      value={cmdDraft[agent.provider] ?? agent.command}
                      onChange={(e) =>
                        setCmdDraft((prev) => ({ ...prev, [agent.provider]: e.target.value }))
                      }
                      placeholder="Command path or name"
                      aria-label={`${agent.name} command`}
                      className="flex-1 min-w-[180px]"
                    />
                    <Input
                      value={argsDraft[agent.provider] ?? agent.args.join(" ")}
                      onChange={(e) =>
                        setArgsDraft((prev) => ({ ...prev, [agent.provider]: e.target.value }))
                      }
                      placeholder="Arguments (optional)"
                      aria-label={`${agent.name} arguments`}
                      className="flex-1 min-w-[140px]"
                    />
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px]" style={{ color: "var(--text-muted)" }}>
                      {agent.login_hint}
                    </span>
                    <div className="flex items-center gap-1.5 shrink-0">
                      {agent.using_override && (
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          disabled={savingId === agent.provider}
                          onClick={() => void handleSaveOverride(agent, true)}
                        >
                          Reset
                        </Button>
                      )}
                      <Button
                        type="button"
                        size="xs"
                        disabled={savingId === agent.provider}
                        onClick={() => void handleSaveOverride(agent, false)}
                      >
                        {savingId === agent.provider ? "Saving…" : "Save"}
                      </Button>
                    </div>
                  </div>
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
