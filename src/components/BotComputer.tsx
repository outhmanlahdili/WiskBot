import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  FolderOpen,
  Info,
  Laptop,
  Play,
  RefreshCw,
  RotateCcw,
  Server,
  ShieldCheck,
  Square,
  Terminal,
} from "@/components/icons";
import { formatBackendError, isTauriRuntime, sandboxControl, type SandboxAction } from "../api/bots";
import type { ExecutionTarget } from "../types/bot";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Switch } from "@/components/ui/switch-clean";

type KnownSandboxStatus = "running" | "stopped" | "not created";
type LifecycleAction = Exclude<SandboxAction, "status">;

interface BotComputerProps {
  botId: string;
  sandbox: boolean;
  savedSandbox: boolean;
  executionTarget: ExecutionTarget;
  savedExecutionTarget: ExecutionTarget;
  daemonOnline?: boolean;
  syncing: boolean;
  configSyncVersion: number;
  disabled?: boolean;
  onSandboxChange: (enabled: boolean) => void;
  onExecutionTargetChange: (target: ExecutionTarget) => void;
}

function normalizeStatus(raw: string): string {
  return raw.trim().toLowerCase();
}

function isKnownStatus(value: string): value is KnownSandboxStatus {
  return value === "running" || value === "stopped" || value === "not created";
}

function formatStatusLabel(status: string | null, loading: boolean): string {
  if (loading && !status) return "Checking…";
  switch (status) {
    case "running":
      return "Running";
    case "stopped":
      return "Stopped";
    case "not created":
      return "Not created";
    case null:
      return "Unknown";
    default:
      return status.charAt(0).toUpperCase() + status.slice(1);
  }
}

export function BotComputer({
  botId,
  sandbox,
  savedSandbox,
  executionTarget,
  savedExecutionTarget,
  daemonOnline,
  syncing,
  configSyncVersion,
  disabled = false,
  onSandboxChange,
  onExecutionTargetChange,
}: BotComputerProps) {
  const [status, setStatus] = useState<string | null>(null);
  const [loadingStatus, setLoadingStatus] = useState(false);
  const [actionBusy, setActionBusy] = useState<LifecycleAction | null>(null);
  const [filesOpen, setFilesOpen] = useState(false);
  const [filesOutput, setFilesOutput] = useState<string | null>(null);
  const [error, setError] = useState("");
  const reqIdRef = useRef(0);

  const inTauri = isTauriRuntime();
  const needsSave = sandbox !== savedSandbox || (sandbox && executionTarget !== savedExecutionTarget);
  const activeSaved = savedSandbox && sandbox && executionTarget === savedExecutionTarget;
  const canControl = inTauri && activeSaved && !disabled;

  const refreshStatus = useCallback(async () => {
    if (!inTauri || !activeSaved) return;
    const reqId = ++reqIdRef.current;
    setLoadingStatus(true);
    setError("");
    try {
      const res = await sandboxControl(botId, "status");
      if (reqIdRef.current !== reqId) return;
      setStatus(normalizeStatus(res));
    } catch (err) {
      if (reqIdRef.current !== reqId) return;
      setError(formatBackendError(err));
    } finally {
      if (reqIdRef.current === reqId) {
        setLoadingStatus(false);
      }
    }
  }, [activeSaved, botId, inTauri]);

  useEffect(() => {
    reqIdRef.current += 1;
    setStatus(null);
    setActionBusy(null);
    setFilesOpen(false);
    setFilesOutput(null);
    setError("");
    setLoadingStatus(false);
  }, [botId, savedSandbox, savedExecutionTarget]);

  useEffect(() => {
    if (!activeSaved || !inTauri || syncing || actionBusy) return;
    void refreshStatus();
  }, [activeSaved, inTauri, configSyncVersion, refreshStatus, syncing]);

  async function runAction(action: LifecycleAction) {
    if (!canControl || actionBusy !== null) return;
    const reqId = ++reqIdRef.current;
    setActionBusy(action);
    setError("");
    try {
      const res = await sandboxControl(botId, action);
      if (reqIdRef.current !== reqId) return;
      if (action === "files") {
        setFilesOutput(res);
        setFilesOpen(true);
      } else {
        const normalized = normalizeStatus(res);
        if (isKnownStatus(normalized)) {
          setStatus(normalized);
        } else {
          const checked = await sandboxControl(botId, "status");
          if (reqIdRef.current !== reqId) return;
          setStatus(normalizeStatus(checked));
        }
        if (action === "stop") {
          setFilesOpen(false);
        }
      }
    } catch (err) {
      if (reqIdRef.current !== reqId) return;
      setError(formatBackendError(err));
    } finally {
      if (reqIdRef.current === reqId) {
        setActionBusy(null);
      }
    }
  }

  function handleToggleFiles() {
    if (filesOpen) {
      setFilesOpen(false);
      return;
    }
    void runAction("files");
  }

  const statusTone = needsSave
    ? "warn"
    : !savedSandbox
      ? "off"
      : status === "running"
        ? "running"
        : "idle";

  const statusText = needsSave
    ? "Unsaved"
    : !savedSandbox
      ? "Off"
      : !inTauri
        ? "Desktop app required"
        : syncing ? "Syncing…" : formatStatusLabel(status, loadingStatus);

  const isRunning = status === "running";
  const isStopped = status === "stopped";
  const controlsDisabled = !canControl || actionBusy !== null || loadingStatus || syncing;

  const unsavedNotice = !savedSandbox && sandbox
    ? "Save changes below to enable this Linux computer before starting it."
    : savedSandbox && !sandbox
      ? "Saving restores host tools. Stop the container first if you want it to shut down."
      : `Save changes below to switch this computer to ${
          executionTarget === "remote" ? "the 24/7 daemon" : "this PC"
        }.`;

  return (
    <section
      id="bot-computer-card"
      className="bot-computer"
      aria-label="Linux computer"
    >
      <div className="bot-computer__head">
        <div className="bot-computer__title-group">
          <Terminal size={15} strokeWidth={1.5} className="bot-computer__icon" aria-hidden="true" />
          <div className="bot-computer__title-text">
            <span className="bot-computer__title">Linux computer</span>
            <span className="bot-computer__status" data-tone={statusTone} role="status">
              <span className="bot-computer__dot" aria-hidden="true" />
              <span>{statusText}</span>
            </span>
          </div>
        </div>
        <Switch
          id="bot-sandbox-toggle"
          size="sm"
          aria-label="Enable Linux computer"
          checked={sandbox}
          disabled={disabled}
          onChange={(e) => onSandboxChange(e.target.checked)}
        />
      </div>

      {!sandbox && !needsSave && (
        <p className="bot-computer__desc">
          Run Python and shell commands in a private Docker container with its own files.
        </p>
      )}

      {needsSave && (
        <div className="bot-computer__notice" role="status">
          <AlertTriangle size={13} strokeWidth={1.5} aria-hidden="true" />
          <span>{unsavedNotice}</span>
        </div>
      )}

      {sandbox && (
        <>
          <div className="field">
            <div className="section-heading-row">
              <span className="field__label" id="bot-computer-host-label">
                Host
              </span>
              <span className="bot-computer__host-state">
                {executionTarget === "local"
                  ? "This PC"
                  : daemonOnline
                    ? "Daemon online"
                    : "Daemon offline"}
              </span>
            </div>
            <SegmentedControl<ExecutionTarget>
              aria-labelledby="bot-computer-host-label"
              variant="tray"
              size="sm"
              fullWidth
              disabled={disabled}
              value={executionTarget}
              onChange={onExecutionTargetChange}
              options={[
                {
                  value: "local",
                  label: "This PC",
                  icon: <Laptop size={13} strokeWidth={1.5} aria-hidden="true" />,
                },
                {
                  value: "remote",
                  label: "24/7 Daemon",
                  icon: <Server size={13} strokeWidth={1.5} aria-hidden="true" />,
                },
              ]}
            />
            <span className="field__hint">
              This also sets where routines run. {executionTarget === "remote" && "Sync the bot to the daemon before starting."}
            </span>
          </div>

          {activeSaved && (
            <div className="bot-computer__controls" role="group" aria-label="Container controls">
              <div className="bot-computer__actions">
                {!isRunning && (
                  <ActionButton
                    type="button"
                    variant="primary"
                    size="sm"
                    loading={actionBusy === "start"}
                    disabled={actionBusy === "start" ? false : controlsDisabled}
                    icon={<Play size={12} strokeWidth={1.5} />}
                    onClick={() => void runAction("start")}
                  >
                    {actionBusy === "start" ? "Starting" : "Start"}
                  </ActionButton>
                )}

                {isRunning && (
                  <ActionButton
                    type="button"
                    variant="secondary"
                    size="sm"
                    loading={actionBusy === "stop"}
                    disabled={actionBusy === "stop" ? false : controlsDisabled}
                    icon={<Square size={11} strokeWidth={1.5} />}
                    onClick={() => void runAction("stop")}
                  >
                    {actionBusy === "stop" ? "Stopping" : "Stop"}
                  </ActionButton>
                )}

                {(isRunning || isStopped) && (
                  <ActionButton
                    type="button"
                    variant="secondary"
                    size="sm"
                    loading={actionBusy === "restart"}
                    disabled={actionBusy === "restart" ? false : controlsDisabled}
                    icon={<RotateCcw size={12} strokeWidth={1.5} />}
                    onClick={() => void runAction("restart")}
                  >
                    {actionBusy === "restart" ? "Restarting" : "Restart"}
                  </ActionButton>
                )}

                <ActionButton
                  type="button"
                  variant="secondary"
                  size="sm"
                  loading={actionBusy === "files"}
                  disabled={!isRunning || controlsDisabled}
                  icon={<FolderOpen size={12} strokeWidth={1.5} />}
                  aria-expanded={filesOpen}
                  onClick={handleToggleFiles}
                >
                  Files
                </ActionButton>
              </div>

              <button
                type="button"
                className="bot-computer__icon-btn"
                disabled={controlsDisabled}
                onClick={() => void refreshStatus()}
                aria-label="Refresh computer status"
                title="Refresh status"
              >
                <RefreshCw size={13} strokeWidth={1.5} aria-hidden="true" />
              </button>
            </div>
          )}

          {error && (
            <p role="alert" className="bot-computer__error">
              {error}
            </p>
          )}

          {activeSaved && filesOpen && (
            <div className="bot-computer__files" role="region" aria-label="Container /work files">
              <div className="bot-computer__files-head">
                <span className="bot-computer__files-path">/work</span>
                <button
                  type="button"
                  className="bot-computer__icon-btn"
                  disabled={controlsDisabled}
                  onClick={() => void runAction("files")}
                  aria-label="Refresh /work files"
                  title="Refresh /work files"
                >
                  <RefreshCw size={12} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </div>
              {actionBusy === "files" && filesOutput === null ? (
                <p className="bot-computer__files-empty">Listing /work…</p>
              ) : filesOutput && filesOutput.trim().length > 0 ? (
                <pre className="bot-computer__files-pre">
                  <code>{filesOutput}</code>
                </pre>
              ) : (
                <p className="bot-computer__files-empty">No files in /work yet.</p>
              )}
            </div>
          )}

          <div className="bot-computer__notes">
            <div className="safety-strip">
              <Info size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>
                Docker downloads Python Alpine on first start. Files in <code>/work</code> stay on this host.
              </span>
            </div>
            <div className="safety-strip">
              <ShieldCheck size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>
                Commands run offline. Writes and shell commands require approval.
              </span>
            </div>
          </div>
        </>
      )}
    </section>
  );
}
