import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ChevronRight,
  FileSpreadsheet,
  FileText,
  FolderOpen,
  Info,
  Laptop,
  Play,
  RefreshCw,
  RotateCcw,
  Save,
  Server,
  ShieldCheck,
  Square,
  Terminal,
  X,
} from "@/components/icons";
import {
  formatBackendError,
  isTauriRuntime,
  modelSupportsVision,
  sandboxControl,
  sandboxExportFile,
  sandboxListFiles,
  sandboxReadFile,
  type SandboxAction,
} from "../api/bots";
import { parseCsv } from "../lib/deliverables";
import type {
  ExecutionTarget,
  SandboxFileEntry,
  SandboxFileReadResponse,
} from "../types/bot";
import { MarkdownMessage } from "./MarkdownMessage";
import { Button as ActionButton } from "@/components/ui/button-clean";
import { Dialog, DialogClose, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Switch } from "@/components/ui/switch-clean";

type KnownSandboxStatus = "running" | "stopped" | "not created";
type LifecycleAction = Exclude<SandboxAction, "status" | "files">;

interface BotComputerProps {
  botId: string;
  sandbox: boolean;
  savedSandbox: boolean;
  sandboxDesktop: boolean;
  savedSandboxDesktop: boolean;
  sandboxAllowedDomains: string;
  savedSandboxAllowedDomains: string;
  provider: string;
  modelId: string;
  executionTarget: ExecutionTarget;
  savedExecutionTarget: ExecutionTarget;
  daemonOnline?: boolean;
  syncing: boolean;
  configSyncVersion: number;
  disabled?: boolean;
  onSandboxChange: (enabled: boolean) => void;
  onSandboxDesktopChange: (enabled: boolean) => void;
  onSandboxAllowedDomainsChange: (raw: string) => void;
  onExecutionTargetChange: (target: ExecutionTarget) => void;
  onOpenDesktopPreview?: () => void;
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
      return "Unavailable";
    default:
      return status.charAt(0).toUpperCase() + status.slice(1);
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function sanitizeHtmlPreview(content: string): string {
  const template = document.createElement("template");
  template.innerHTML = content;
  template.content
    .querySelectorAll(
      "meta,base,link,script,template,iframe,frame,object,embed,animate,set,foreignObject,noscript",
    )
    .forEach((node) => node.remove());
  for (const node of template.content.querySelectorAll("*")) {
    for (const attr of Array.from(node.attributes)) {
      if (/^on|^(action|formaction|ping|target|srcdoc|xlink:href|href|src)$/i.test(attr.localName)) {
        if (attr.localName.toLowerCase() === "src" && /^data:image\//i.test(attr.value)) {
          continue;
        }
        node.removeAttributeNode(attr);
      }
    }
  }
  return (
    `<!doctype html>` +
    `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'">` +
    `<meta name="referrer" content="no-referrer">` +
    template.innerHTML
  );
}

function previewKind(path: string, mimeHint: string): "html" | "md" | "csv" | "text" {
  const lower = path.toLowerCase();
  const mime = mimeHint.toLowerCase();
  if (lower.endsWith(".html") || lower.endsWith(".htm") || mime.includes("html")) return "html";
  if (lower.endsWith(".md") || lower.endsWith(".markdown") || mime.includes("markdown")) return "md";
  if (lower.endsWith(".csv") || mime.includes("csv")) return "csv";
  return "text";
}

function SandboxPreviewBody({ file }: { file: SandboxFileReadResponse }) {
  const kind = previewKind(file.path, file.mime_hint);
  const csvResult = useMemo(() => {
    if (kind !== "csv" || file.is_binary || !file.content) return null;
    try {
      return { parsed: parseCsv(file.content), error: null as string | null };
    } catch (err) {
      return { parsed: null, error: formatBackendError(err) };
    }
  }, [file.content, file.is_binary, kind]);

  if (file.is_binary) {
    return (
      <p className="text-[13px]" style={{ color: "var(--text-secondary)" }}>
        Binary file ({formatBytes(file.size)}). Use Export to PC to open it locally.
      </p>
    );
  }
  if (!file.content) {
    return (
      <p className="text-[13px]" style={{ color: "var(--text-secondary)" }}>
        This file is empty.
      </p>
    );
  }
  if (kind === "html") {
    return (
      <iframe
        title={`HTML preview: ${file.path}`}
        sandbox=""
        referrerPolicy="no-referrer"
        className="w-full min-h-[55vh] rounded-md border-0 bg-white"
        srcDoc={sanitizeHtmlPreview(file.content)}
      />
    );
  }
  if (kind === "md") {
    return <MarkdownMessage content={file.content} />;
  }
  if (kind === "csv" && csvResult?.parsed) {
    const { rows, truncated } = csvResult.parsed;
    return (
      <div className="space-y-2 overflow-x-auto">
        {truncated && (
          <p className="text-[12px]" style={{ color: "var(--text-muted)" }}>
            Showing the first 200 rows.
          </p>
        )}
        <table>
          <tbody>
            {rows.map((row, i) => (
              <tr key={i}>
                {row.map((val, j) =>
                  i === 0 ? (
                    <th key={j} scope="col">
                      {val}
                    </th>
                  ) : (
                    <td key={j}>{val}</td>
                  ),
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    );
  }
  return (
    <pre className="bot-computer__files-pre max-h-[60vh]">
      <code>{file.content}</code>
    </pre>
  );
}

export function BotComputer({
  botId,
  sandbox,
  savedSandbox,
  sandboxDesktop,
  savedSandboxDesktop,
  sandboxAllowedDomains,
  savedSandboxAllowedDomains,
  provider,
  modelId,
  executionTarget,
  savedExecutionTarget,
  daemonOnline,
  syncing,
  configSyncVersion,
  disabled = false,
  onSandboxChange,
  onSandboxDesktopChange,
  onSandboxAllowedDomainsChange,
  onExecutionTargetChange,
  onOpenDesktopPreview,
}: BotComputerProps) {
  const [status, setStatus] = useState<string | null>(null);
  const [loadingStatus, setLoadingStatus] = useState(false);
  const [actionBusy, setActionBusy] = useState<LifecycleAction | null>(null);
  const [filesOpen, setFilesOpen] = useState(false);
  const [filesLoading, setFilesLoading] = useState(false);
  const [currentDir, setCurrentDir] = useState("");
  const [entries, setEntries] = useState<SandboxFileEntry[]>([]);
  const [listingTruncated, setListingTruncated] = useState(false);
  const [previewFile, setPreviewFile] = useState<SandboxFileReadResponse | null>(null);
  const [previewLoadingPath, setPreviewLoadingPath] = useState<string | null>(null);
  const [exportingPath, setExportingPath] = useState<string | null>(null);
  const [fileFeedback, setFileFeedback] = useState<{ tone: "ok" | "error"; text: string } | null>(null);
  const [error, setError] = useState("");
  const reqIdRef = useRef(0);
  const filesReqRef = useRef(0);

  const inTauri = isTauriRuntime();
  const needsSave =
    sandbox !== savedSandbox ||
    (sandbox &&
      (executionTarget !== savedExecutionTarget ||
        sandboxDesktop !== savedSandboxDesktop ||
        sandboxAllowedDomains.trim() !== savedSandboxAllowedDomains.trim()));
  const activeSaved = savedSandbox && sandbox && executionTarget === savedExecutionTarget;
  const visionSupported = modelSupportsVision(provider, modelId);
  const remoteOffline = activeSaved && savedExecutionTarget === "remote" && daemonOnline === false;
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
      setStatus(null);
      setError(formatBackendError(err));
    } finally {
      if (reqIdRef.current === reqId) {
        setLoadingStatus(false);
      }
    }
  }, [activeSaved, botId, inTauri]);

  const loadDirectory = useCallback(
    async (relPath: string) => {
      if (!inTauri || !activeSaved) return;
      const reqId = ++filesReqRef.current;
      setFilesLoading(true);
      setFileFeedback(null);
      setError("");
      try {
        const res = await sandboxListFiles(botId, relPath || ".");
        if (filesReqRef.current !== reqId) return;
        const normalizedPath = res.path === "." ? "" : res.path.replace(/^\/+|\/+$/g, "");
        const sorted = [...res.entries].sort((a, b) => {
          if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
          return a.name.localeCompare(b.name);
        });
        setCurrentDir(normalizedPath);
        setEntries(sorted);
        setListingTruncated(Boolean(res.truncated));
        setFilesOpen(true);
      } catch (err) {
        if (filesReqRef.current !== reqId) return;
        setError(formatBackendError(err));
      } finally {
        if (filesReqRef.current === reqId) {
          setFilesLoading(false);
        }
      }
    },
    [activeSaved, botId, inTauri],
  );

  useEffect(() => {
    reqIdRef.current += 1;
    filesReqRef.current += 1;
    setStatus(null);
    setActionBusy(null);
    setFilesOpen(false);
    setFilesLoading(false);
    setCurrentDir("");
    setEntries([]);
    setListingTruncated(false);
    setPreviewFile(null);
    setPreviewLoadingPath(null);
    setExportingPath(null);
    setFileFeedback(null);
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
        setPreviewFile(null);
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

  async function handlePreview(entry: SandboxFileEntry) {
    if (!canControl || entry.is_dir || previewLoadingPath) return;
    setPreviewLoadingPath(entry.path);
    setFileFeedback(null);
    try {
      const res = await sandboxReadFile(botId, entry.path);
      setPreviewFile(res);
    } catch (err) {
      setFileFeedback({ tone: "error", text: formatBackendError(err) });
    } finally {
      setPreviewLoadingPath(null);
    }
  }

  async function handleExport(path: string) {
    if (!canControl || exportingPath) return;
    setExportingPath(path);
    setFileFeedback(null);
    try {
      const res = await sandboxExportFile(botId, path);
      if (res.exported) {
        setFileFeedback({
          tone: "ok",
          text: res.destination
            ? `Exported ${formatBytes(res.bytes)} to ${res.destination}`
            : `Exported ${formatBytes(res.bytes)}`,
        });
      }
    } catch (err) {
      setFileFeedback({ tone: "error", text: formatBackendError(err) });
    } finally {
      setExportingPath(null);
    }
  }

  function handleToggleFiles() {
    if (filesOpen) {
      setFilesOpen(false);
      return;
    }
    void loadDirectory(currentDir);
  }

  const breadcrumbs = currentDir ? currentDir.split("/").filter(Boolean) : [];

  const statusTone = needsSave
    ? "warn"
    : !savedSandbox
      ? "off"
      : remoteOffline || Boolean(error)
        ? "warn"
        : status === "running"
          ? "running"
          : "idle";

  const statusText = needsSave
    ? "Unsaved"
    : !savedSandbox
      ? "Off"
      : !inTauri
        ? "Desktop app required"
        : remoteOffline
          ? "Remote host offline"
          : syncing
            ? "Syncing…"
            : formatStatusLabel(status, loadingStatus);

  const isRunning = status === "running" && !remoteOffline;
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
              <span>{statusTone === "off" ? "Off · Private Docker workspace" : statusText}</span>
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
                  ? "This PC (Local Docker)"
                  : daemonOnline
                    ? "Remote daemon online"
                    : "Remote daemon offline"}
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
              This also sets where routines run.{" "}
              {executionTarget === "remote" &&
                "Sync the bot to the daemon before starting. Offline remote hosts never fall back to this PC."}
            </span>
          </div>

          {executionTarget === "local" && (
            <div className="field bot-computer__desktop-cfg">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <span className="field__label">Graphical desktop (Computer Use)</span>
                  <span className="field__hint block">
                    1280×800 XFCE + Chromium with live preview &amp; Take over.
                  </span>
                </div>
                <Switch
                  id="bot-sandbox-desktop-toggle"
                  size="sm"
                  aria-label="Enable graphical desktop computer use"
                  checked={sandboxDesktop}
                  disabled={disabled}
                  onChange={(e) => onSandboxDesktopChange(e.target.checked)}
                />
              </div>

              {sandboxDesktop && (
                <>
                  <div className="field mt-2">
                    <label className="field__label" htmlFor="bot-sandbox-domains">
                      Allowed HTTPS domains (optional)
                    </label>
                    <input
                      id="bot-sandbox-domains"
                      type="text"
                      className="input input--sm"
                      placeholder="All public HTTPS (or e.g. github.com, *.wikipedia.org)"
                      value={sandboxAllowedDomains}
                      disabled={disabled}
                      onChange={(e) => onSandboxAllowedDomainsChange(e.target.value)}
                    />
                    <span className="field__hint">
                      Comma-separated. Leave blank to allow any public HTTPS site (LAN &amp; localhost are always blocked).
                    </span>
                  </div>

                  {!visionSupported && (
                    <div className="bot-computer__notice" role="status">
                      <AlertTriangle size={13} strokeWidth={1.5} aria-hidden="true" />
                      <span>
                        Active model <strong>{modelId || "unknown"}</strong> may not support vision screenshots. Switch to Gemini, GPT-4o/5, Claude, or Qwen-VL/LLaVA.
                      </span>
                    </div>
                  )}

                  {activeSaved && savedSandboxDesktop && onOpenDesktopPreview && (
                    <div className="mt-1">
                      <ActionButton
                        type="button"
                        variant="secondary"
                        size="sm"
                        icon={<Laptop size={12} strokeWidth={1.5} />}
                        onClick={onOpenDesktopPreview}
                      >
                        Open live desktop
                      </ActionButton>
                    </div>
                  )}
                </>
              )}
            </div>
          )}

          {remoteOffline && (
            <div className="bot-computer__notice" role="alert">
              <AlertTriangle size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>
                Remote 24/7 daemon is unreachable. Sandbox commands and file browsing fail closed until the remote host reconnects.
              </span>
            </div>
          )}

          {activeSaved && (
            <div className="bot-computer__controls" role="group" aria-label="Container controls">
              <div className="bot-computer__actions">
                {!isRunning && (
                  <ActionButton
                    type="button"
                    variant="primary"
                    size="sm"
                    loading={actionBusy === "start"}
                    disabled={actionBusy === "start" ? false : controlsDisabled || remoteOffline}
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
                    disabled={actionBusy === "restart" ? false : controlsDisabled || remoteOffline}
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
                  loading={filesLoading}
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
                <nav
                  aria-label="/work breadcrumbs"
                  className="flex items-center gap-0.5 flex-wrap min-w-0 text-[12px]"
                >
                  <button
                    type="button"
                    className="bot-computer__files-path hover:underline"
                    disabled={filesLoading}
                    onClick={() => void loadDirectory("")}
                  >
                    /work
                  </button>
                  {breadcrumbs.map((segment, idx) => {
                    const targetPath = breadcrumbs.slice(0, idx + 1).join("/");
                    return (
                      <span key={targetPath} className="inline-flex items-center gap-0.5 min-w-0">
                        <ChevronRight size={11} strokeWidth={1.5} aria-hidden="true" />
                        <button
                          type="button"
                          className="bot-computer__files-path truncate hover:underline"
                          disabled={filesLoading}
                          onClick={() => void loadDirectory(targetPath)}
                        >
                          {segment}
                        </button>
                      </span>
                    );
                  })}
                </nav>
                <button
                  type="button"
                  className="bot-computer__icon-btn shrink-0"
                  disabled={controlsDisabled || filesLoading}
                  onClick={() => void loadDirectory(currentDir)}
                  aria-label="Refresh /work files"
                  title="Refresh /work files"
                >
                  <RefreshCw size={12} strokeWidth={1.5} aria-hidden="true" />
                </button>
              </div>

              {fileFeedback && (
                <p
                  role={fileFeedback.tone === "error" ? "alert" : "status"}
                  className="px-2 py-1 text-[11.5px] rounded-md break-words"
                  style={
                    fileFeedback.tone === "error"
                      ? { background: "var(--danger-bg)", color: "var(--danger-text)" }
                      : { background: "var(--brand-emerald-soft)", color: "var(--brand-emerald-ink)" }
                  }
                >
                  {fileFeedback.text}
                </p>
              )}

              {filesLoading && entries.length === 0 ? (
                <p className="bot-computer__files-empty">Listing /work…</p>
              ) : entries.length > 0 ? (
                <ul className="divide-y max-h-56 overflow-y-auto" style={{ borderColor: "var(--border-subtle)" }}>
                  {entries.map((entry) => {
                    const isCsv = entry.name.toLowerCase().endsWith(".csv");
                    const isLoadingThis = previewLoadingPath === entry.path;
                    const isExportingThis = exportingPath === entry.path;
                    return (
                      <li
                        key={entry.path}
                        className="flex items-center justify-between gap-2 py-1.5 px-1 text-[12px]"
                      >
                        <button
                          type="button"
                          className="appearance-none border-0 bg-transparent text-inherit cursor-pointer flex items-center gap-1.5 min-w-0 flex-1 text-left rounded px-1 py-0.5 hover:bg-[var(--bg-surface-hover)]"
                          disabled={filesLoading || isLoadingThis}
                          onClick={() =>
                            entry.is_dir
                              ? void loadDirectory(entry.path)
                              : void handlePreview(entry)
                          }
                          title={entry.is_dir ? `Open folder ${entry.path}` : `Preview ${entry.path}`}
                        >
                          {entry.is_dir ? (
                            <FolderOpen size={13} strokeWidth={1.5} className="shrink-0" aria-hidden="true" />
                          ) : isCsv ? (
                            <FileSpreadsheet size={13} strokeWidth={1.5} className="shrink-0" aria-hidden="true" />
                          ) : (
                            <FileText size={13} strokeWidth={1.5} className="shrink-0" aria-hidden="true" />
                          )}
                          <span className="truncate font-medium" style={{ color: "var(--text-primary)" }}>
                            {entry.name}
                          </span>
                          {!entry.is_dir && (
                            <span className="shrink-0 text-[11px]" style={{ color: "var(--text-muted)" }}>
                              {isLoadingThis ? "Loading…" : formatBytes(entry.size)}
                            </span>
                          )}
                        </button>
                        {!entry.is_dir && (
                          <button
                            type="button"
                            className="bot-computer__icon-btn shrink-0"
                            disabled={Boolean(exportingPath)}
                            aria-label={`Export ${entry.name} to PC`}
                            title="Export to PC"
                            onClick={() => void handleExport(entry.path)}
                          >
                            <Save size={12} strokeWidth={1.5} aria-hidden="true" />
                            {isExportingThis && <span className="sr-only">Exporting…</span>}
                          </button>
                        )}
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <p className="bot-computer__files-empty">No files in /work{currentDir ? `/${currentDir}` : ""} yet.</p>
              )}

              {listingTruncated && (
                <p className="text-[11px] px-1" style={{ color: "var(--text-muted)" }}>
                  Showing first entries in this folder.
                </p>
              )}
            </div>
          )}

          <div className="bot-computer__notes">
            <div className="safety-strip">
              <Info size={13} strokeWidth={1.5} aria-hidden="true" />
              <span>
                {savedExecutionTarget === "remote"
                  ? "Files in /work stay on the remote 24/7 daemon. Offline remote hosts fail closed."
                  : "Docker downloads Python Alpine on first start. Files in /work stay on this PC."}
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

      {previewFile && (
        <Dialog open onOpenChange={(open) => { if (!open) setPreviewFile(null); }}>
          <DialogContent showCloseButton={false} className="output-dialog" aria-describedby={undefined}>
            <header className="output-toolbar">
              <DialogTitle className="output-title" title={`/work/${previewFile.path}`}>
                {previewFile.path.toLowerCase().endsWith(".csv") ? (
                  <FileSpreadsheet size={18} aria-hidden="true" />
                ) : (
                  <FileText size={18} aria-hidden="true" />
                )}
                <span className="truncate">/work/{previewFile.path}</span>
              </DialogTitle>
              <div className="output-actions">
                <span className="text-[11.5px] px-2" style={{ color: "var(--text-muted)" }}>
                  {formatBytes(previewFile.size)}
                  {previewFile.truncated ? " · truncated preview" : ""}
                </span>
                <button
                  type="button"
                  className="output-save"
                  disabled={Boolean(exportingPath)}
                  onClick={() => void handleExport(previewFile.path)}
                >
                  <Save size={15} aria-hidden="true" />
                  <span>{exportingPath === previewFile.path ? "Exporting…" : "Export to PC"}</span>
                </button>
              </div>
              <DialogClose title="Close preview" aria-label="Close preview">
                <X size={16} aria-hidden="true" />
              </DialogClose>
            </header>
            {fileFeedback && (
              <div className="output-feedback">
                <span
                  role={fileFeedback.tone === "error" ? "alert" : "status"}
                  style={{
                    color: fileFeedback.tone === "error" ? "var(--danger-text)" : "var(--brand-emerald-ink)",
                  }}
                >
                  {fileFeedback.text}
                </span>
              </div>
            )}
            <div className="output-body">
              <SandboxPreviewBody file={previewFile} />
            </div>
          </DialogContent>
        </Dialog>
      )}
    </section>
  );
}
