import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { motion } from "motion/react";
import {
  Brain,
  Check,
  Copy,
  FileEdit,
  FileText,
  FolderOpen,
  Search,
  ShieldAlert,
  Terminal,
} from "@/components/icons";
import { Button } from "@/components/ui/button-clean";
import { ConnectorLogo, type ConnectorId } from "./ConnectorLogo";
import type { ApprovalDecision, ToolApprovalRequest } from "../types/bot";

interface ApprovalCardProps {
  request: ToolApprovalRequest;
  submitting: boolean;
  sourceLabel?: string;
  sandbox?: boolean;
  enableShortcuts?: boolean;
  onDecide: (
    requestId: string,
    botId: string,
    decision: ApprovalDecision,
  ) => Promise<void>;
}

interface ToolMeta {
  label: string;
  approveLabel: string;
  submittingLabel: string;
  icon: typeof Terminal;
  connector?: ConnectorId;
  contentKind: "prose" | "code" | "command" | "none";
  scopeNote: string;
}

interface PreviewField {
  label: string;
  value: string;
}

function toolMeta(tool: string, linuxSandbox = false): ToolMeta {
  switch (tool) {
    case "gmail_send_message":
      return {
        label: "Send email",
        approveLabel: "Approve & send",
        submittingLabel: "Sending…",
        icon: FileEdit,
        connector: "gmail",
        contentKind: "prose",
        scopeNote: "Once only · sends externally",
      };
    case "github_comment_issue":
      return {
        label: "Post GitHub comment",
        approveLabel: "Approve & post",
        submittingLabel: "Posting…",
        icon: FileEdit,
        connector: "github",
        contentKind: "prose",
        scopeNote: "Once only · public comment",
      };
    case "write_file":
      return {
        label: linuxSandbox ? "Write Linux file" : "Write file",
        approveLabel: "Approve write",
        submittingLabel: "Writing…",
        icon: FileEdit,
        contentKind: "code",
        scopeNote: linuxSandbox ? "Once only · Linux /work" : "Once only",
      };
    case "edit_file":
      return {
        label: linuxSandbox ? "Edit Linux file" : "Edit file",
        approveLabel: "Approve edit",
        submittingLabel: "Editing…",
        icon: FileEdit,
        contentKind: "code",
        scopeNote: linuxSandbox ? "Once only · Linux /work" : "Once only",
      };
    case "run_command":
      return {
        label: linuxSandbox ? "Run Linux command" : "Run command",
        approveLabel: "Approve & run",
        submittingLabel: "Running…",
        icon: Terminal,
        contentKind: "command",
        scopeNote: linuxSandbox ? "Once only · Linux computer (offline)" : "Once only · local shell",
      };
    case "read_file":
      return {
        label: linuxSandbox ? "Read Linux file" : "Read file",
        approveLabel: "Approve once",
        submittingLabel: "Reading…",
        icon: FileText,
        contentKind: "none",
        scopeNote: linuxSandbox ? "Read-only · Linux /work" : "Read-only access",
      };
    case "list_dir":
      return {
        label: linuxSandbox ? "List Linux folder" : "List folder",
        approveLabel: "Approve once",
        submittingLabel: "Listing…",
        icon: FolderOpen,
        contentKind: "none",
        scopeNote: linuxSandbox ? "Read-only · Linux /work" : "Read-only access",
      };
    case "find_files":
      return {
        label: linuxSandbox ? "Find Linux files" : "Find files",
        approveLabel: "Approve once",
        submittingLabel: "Searching…",
        icon: Search,
        contentKind: "none",
        scopeNote: linuxSandbox ? "Read-only · Linux /work" : "Read-only access",
      };
    case "search_files":
      return {
        label: linuxSandbox ? "Search Linux files" : "Search files",
        approveLabel: "Approve once",
        submittingLabel: "Searching…",
        icon: Search,
        contentKind: "none",
        scopeNote: linuxSandbox ? "Read-only · Linux /work" : "Read-only access",
      };
    case "web_search":
      return {
        label: "Web search",
        approveLabel: "Approve once",
        submittingLabel: "Searching…",
        icon: Search,
        contentKind: "none",
        scopeNote: "Public web query",
      };
    case "web_fetch":
      return {
        label: "Fetch webpage",
        approveLabel: "Approve once",
        submittingLabel: "Fetching…",
        icon: FileText,
        contentKind: "none",
        scopeNote: "Read-only fetch",
      };
    case "browser":
      return {
        label: "Private browser",
        approveLabel: "Approve once",
        submittingLabel: "Working…",
        icon: Search,
        contentKind: "code",
        scopeNote: "One action on this page",
      };
    case "web_browse":
      return {
        label: "Browse webpage",
        approveLabel: "Approve once",
        submittingLabel: "Loading…",
        icon: Search,
        contentKind: "none",
        scopeNote: "Read-only browser",
      };
    case "update_memory":
      return {
        label: "Update memory",
        approveLabel: "Approve & save",
        submittingLabel: "Saving…",
        icon: Brain,
        contentKind: "prose",
        scopeNote: "Once only · MEMORY.md",
      };
    default:
      if (tool.startsWith("mcp:")) {
        const rest = tool.slice(4);
        const slash = rest.indexOf("/");
        const mcpName = slash >= 0 ? rest.slice(slash + 1) : rest;
        return {
          label: `Run ${mcpName}`,
          approveLabel: "Approve & run",
          submittingLabel: "Running…",
          icon: Terminal,
          contentKind: "code",
          scopeNote: "Once only · MCP tool",
        };
      }
      return {
        label: tool,
        approveLabel: "Approve once",
        submittingLabel: "Running…",
        icon: ShieldAlert,
        contentKind: "code",
        scopeNote: "Once only",
      };
  }
}

/** Extracts aligned key-value header fields and body without duplicating metadata. */
function parseApprovalPreview(
  tool: string,
  rawPreview: string,
): {
  fields: PreviewField[];
  body: string;
  truncationNote?: string;
  diff?: { before: string; after: string };
} {
  const trimmed = rawPreview.replace(/\r\n/g, "\n").trim();
  if (!trimmed) return { fields: [], body: "" };

  const sep = trimmed.indexOf("\n\n");

  if (tool === "gmail_send_message") {
    const header = (sep >= 0 ? trimmed.slice(0, sep) : trimmed).trim();
    const to = header.match(/^To:\s*(.+)$/im)?.[1]?.trim();
    const subject = header.match(/^Subject:\s*(.+)$/im)?.[1]?.trim();
    const fields: PreviewField[] = [];
    if (to) fields.push({ label: "To", value: to });
    if (subject) fields.push({ label: "Subject", value: subject });
    return {
      fields,
      body: sep >= 0 ? trimmed.slice(sep + 2).trim() : "",
    };
  }

  if (tool === "github_comment_issue") {
    const header = (sep >= 0 ? trimmed.slice(0, sep) : trimmed).trim();
    const issue = header.match(/^Issue:\s*(.+)$/im)?.[1]?.trim();
    const fields: PreviewField[] = issue ? [{ label: "Issue", value: issue }] : [];
    return {
      fields,
      body: sep >= 0 ? trimmed.slice(sep + 2).trim() : "",
    };
  }

  if (tool === "update_memory") {
    const header = (sep >= 0 ? trimmed.slice(0, sep) : trimmed).trim();
    const isReplace = /mode:\s*replace/i.test(header);
    const hasMode = /mode:\s*(append|replace)/i.test(header);
    if (sep >= 0) {
      return {
        fields: hasMode
          ? [{ label: "Mode", value: isReplace ? "Replace MEMORY.md" : "Append to MEMORY.md" }]
          : [],
        body: trimmed.slice(sep + 2).trim(),
      };
    }
    return { fields: [], body: trimmed };
  }

  if (tool === "write_file" || tool === "edit_file") {
    if (sep >= 0) {
      const header = trimmed.slice(0, sep).trim();
      const pathVal = header.match(/^Path(?:\s*\([^)]*\))?:\s*(.+)$/im)?.[1]?.trim() || header;
      let body = trimmed.slice(sep + 2);
      let truncationNote: string | undefined;
      const truncMatch = body.match(/\n\n\[(Preview truncated:[^\]]+)\]\s*$/);
      if (truncMatch) {
        truncationNote = truncMatch[1];
        body = body.slice(0, truncMatch.index).trimEnd();
      }
      if (tool === "edit_file") {
        const diffMatch = body.match(/^--- before\n([\s\S]*?)\n\+\+\+ after\n([\s\S]*)$/);
        if (diffMatch) {
          return {
            fields: [{ label: "File", value: pathVal }],
            body,
            truncationNote,
            diff: { before: diffMatch[1], after: diffMatch[2] },
          };
        }
      }
      return {
        fields: [{ label: "File", value: pathVal }],
        body,
        truncationNote,
      };
    }
    const pathMatch = trimmed.match(/^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
    if (pathMatch) {
      return { fields: [{ label: "File", value: pathMatch[1].trim() }], body: "" };
    }
  }

  if (tool === "read_file") {
    const match = trimmed.match(/^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
    if (match) return { fields: [{ label: "File", value: match[1].trim() }], body: "" };
  }

  if (tool === "list_dir") {
    const match = trimmed.match(/^Directory(?:\s*\([^)]*\))?:\s*(.+)$/i);
    if (match) return { fields: [{ label: "Folder", value: match[1].trim() }], body: "" };
  }

  if (tool === "run_command") {
    const folderMatch = trimmed.match(/^Folder:\s*(.+)\n([\s\S]+)$/i);
    const rest = folderMatch ? folderMatch[2].trim() : trimmed;
    const fields: PreviewField[] = folderMatch ? [{ label: "Folder", value: folderMatch[1].trim() }] : [];
    const match = rest.match(/^(?:Linux\s+)?Command(?:\s*\([^)]*\))?:\s*([\s\S]+)$/i);
    if (match) return { fields, body: match[1].trim() };
  }

  if (tool === "browser" && sep >= 0) {
    const [url, action = ""] = trimmed.slice(0, sep).split("\n");
    const payload = trimmed.slice(sep + 2);
    const fields = [
      { label: "URL", value: url.slice(5) },
      { label: "Action", value: action.slice(8) },
    ];
    if (action === "Action: snapshot") {
      fields.push({ label: "Shares", value: "Visible text and controls with your model" });
    }
    if (payload === "{}") return { fields, body: "" };
    try {
      const data = JSON.parse(payload);
      const control = data.control;
      if (control && typeof control === "object") {
        const label = control.label || control.name || control.kind;
        fields.push({ label: "Target", value: `#${control.target} · ${label}` });
      }
      if (data.destination !== data.url || data.method) {
        fields.push({ label: "To", value: [data.method?.toUpperCase(), data.destination].filter(Boolean).join(" ") });
      }
      if (typeof data.value === "string") return { fields, body: JSON.stringify(data.value) };
      if (Array.isArray(data.fields)) {
        return { fields, body: data.fields.length ? JSON.stringify(data.fields, null, 2) : "" };
      }
    } catch {
      // Keep the original request visible if the preview format changes.
    }
    return { fields, body: payload };
  }
  if (tool === "web_browse" || tool === "web_fetch") {
    const match = trimmed.match(/^URL:\s*(.+)$/i);
    if (match) return { fields: [{ label: "URL", value: match[1].trim() }], body: "" };
  }

  if (tool === "web_search") {
    const match = trimmed.match(/^Query:\s*(.+)$/i);
    if (match) return { fields: [{ label: "Query", value: match[1].trim() }], body: "" };
  }

  if (tool.startsWith("mcp:") && sep >= 0) {
    const header = trimmed.slice(0, sep).trim();
    const server = header.match(/^Server:\s*(.+)$/im)?.[1]?.trim();
    return {
      fields: server ? [{ label: "Server", value: server }] : [],
      body: trimmed.slice(sep + 2).trim(),
    };
  }

  return { fields: [], body: trimmed };
}

function isMacPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /mac/i.test(navigator.platform || navigator.userAgent);
}

export function ApprovalCard({
  request,
  submitting,
  sourceLabel,
  sandbox = false,
  enableShortcuts = true,
  onDecide,
}: ApprovalCardProps) {
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
    };
  }, []);

  const linuxSandbox = request.sandbox ?? sandbox;
  const meta = toolMeta(request.tool, linuxSandbox);
  const Icon = meta.icon;
  const { fields, body, truncationNote, diff } = parseApprovalPreview(request.tool, request.arguments_preview);
  const isHigh = request.risk_level === "high";
  const isMedium = request.risk_level === "medium";
  const riskLabel = isHigh ? "High impact" : isMedium ? "Medium impact" : "Read only";
  const riskTone = isHigh ? "high" : isMedium ? "medium" : "low";
  const sessionLabel =
    request.tool === "list_dir" ? "Allow listing (session)" : "Allow reads (session)";
  const copyValue = body || request.arguments_preview;
  const modKey = isMacPlatform() ? "⌘" : "Ctrl";
  const effectiveContentKind =
    body && meta.contentKind === "none" ? "code" : meta.contentKind;

  function handleCopy() {
    if (!copyValue) return;
    navigator.clipboard
      ?.writeText(copyValue)
      .then(() => {
        setCopied(true);
        if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => setCopied(false), 1500);
      })
      .catch(() => {});
  }

  useEffect(() => {
    if (!enableShortcuts) return;
    function onWindowKeyDown(e: globalThis.KeyboardEvent) {
      if (submitting || e.defaultPrevented) return;
      if (document.querySelector('[role="dialog"][data-state="open"]')) return;
      const target = e.target as HTMLElement | null;
      const isNonEmptyInput =
        target &&
        (target.tagName === "TEXTAREA" || target.tagName === "INPUT") &&
        Boolean((target as HTMLInputElement | HTMLTextAreaElement).value.trim());
      if (e.key === "Escape") {
        if (isNonEmptyInput) return;
        e.preventDefault();
        void onDecide(request.request_id, request.bot_id, "deny");
      } else if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        if (isNonEmptyInput) return;
        e.preventDefault();
        void onDecide(request.request_id, request.bot_id, "approve_once");
      }
    }
    window.addEventListener("keydown", onWindowKeyDown);
    return () => window.removeEventListener("keydown", onWindowKeyDown);
  }, [enableShortcuts, submitting, onDecide, request.request_id, request.bot_id]);

  function handleKeyDown(e: KeyboardEvent<HTMLElement>) {
    if (submitting) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      void onDecide(request.request_id, request.bot_id, "deny");
    } else if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      void onDecide(request.request_id, request.bot_id, "approve_once");
    }
  }

  return (
    <motion.section
      initial={{ opacity: 0, y: 10, scale: 0.96 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ type: "spring", stiffness: 420, damping: 26, mass: 0.75 }}
      role="group"
      aria-label={`${meta.label} approval request`}
      aria-busy={submitting}
      className="approval-card jx-face"
      data-risk={riskTone}
      onKeyDown={handleKeyDown}
      style={{
        borderRadius: 20,
        background: "var(--paper)",
        boxShadow: "var(--shadow-stage-item), var(--hairline-inset)",
      }}
    >
      <header className="approval-card__head">
        <div className="approval-card__lead">
          <span
            className="approval-card__icon-tile jx-icon"
            style={{
              borderRadius: 12,
              background: isHigh ? "var(--action-soft, rgba(255, 70, 106, 0.14))" : "var(--faint)",
              color: isHigh ? "var(--action)" : "var(--ink)",
              boxShadow: "var(--hairline-inset)",
            }}
            aria-hidden="true"
          >
            {meta.connector ? (
              <ConnectorLogo service={meta.connector} size={17} />
            ) : (
              <Icon size={16} strokeWidth={1.6} className="approval-card__icon" />
            )}
          </span>
          <div className="approval-card__heading">
            <span className="approval-card__title" style={{ fontWeight: 600, letterSpacing: "-0.02em" }}>
              {meta.label}
            </span>
            {sourceLabel && (
              <span
                className="approval-card__subtitle jx-mono jx-tabular"
                style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}
                title={sourceLabel}
              >
                {sourceLabel}
              </span>
            )}
          </div>
        </div>

        <div className="approval-card__head-actions">
          <span
            className={`approval-card__risk approval-card__risk--${riskTone} jx-mono jx-tabular`}
            style={{
              fontFamily: "var(--font-mono)",
              fontVariantNumeric: "tabular-nums",
              borderRadius: 999,
              fontWeight: 600,
              ...(isHigh
                ? { background: "var(--action)", color: "var(--action-ink, #ffffff)" }
                : { background: "var(--control-gray)", color: isMedium ? "var(--warning-text)" : "var(--sub)" }),
            }}
          >
            {isHigh && <ShieldAlert size={13} aria-hidden="true" />}
            {riskLabel}
          </span>
          {copyValue && (
            <button
              type="button"
              className="approval-card__copy-btn jelly-pressable"
              onClick={handleCopy}
              aria-label={copied ? "Copied" : "Copy action preview"}
              title={copied ? "Copied" : "Copy preview"}
              style={{ borderRadius: 999, background: "var(--control-gray)" }}
            >
              {copied ? (
                <Check size={14} strokeWidth={1.7} aria-hidden="true" />
              ) : (
                <Copy size={14} strokeWidth={1.5} aria-hidden="true" />
              )}
            </button>
          )}
        </div>
      </header>

      {fields.length > 0 && (
        <dl className="approval-card__fields">
          {fields.map((field) => (
            <div key={field.label} className="approval-card__field">
              <dt className="approval-card__field-label">{field.label}</dt>
              <dd
                className="approval-card__field-value jx-mono"
                style={{ fontFamily: "var(--font-mono)" }}
                dir="auto"
              >
                {field.value}
              </dd>
            </div>
          ))}
        </dl>
      )}

      {body && effectiveContentKind === "prose" && (
        <div
          className="approval-card__prose"
          style={{ borderRadius: 14, background: "var(--faint)", boxShadow: "var(--hairline-inset)" }}
          dir="auto"
        >
          {body}
        </div>
      )}

      {diff ? (
        <div className="approval-card__diff">
          <div className="approval-card__diff-pane approval-card__diff-pane--before" style={{ borderRadius: 14 }}>
            <span className="approval-card__diff-label jx-mono">Before</span>
            <pre className="approval-card__code approval-card__code--scroll jx-mono" style={{ fontFamily: "var(--font-mono)" }}>
              <code>{diff.before}</code>
            </pre>
          </div>
          <div className="approval-card__diff-pane approval-card__diff-pane--after" style={{ borderRadius: 14 }}>
            <span className="approval-card__diff-label jx-mono">After</span>
            <pre className="approval-card__code approval-card__code--scroll jx-mono" style={{ fontFamily: "var(--font-mono)" }}>
              <code>{diff.after}</code>
            </pre>
          </div>
        </div>
      ) : (
        body &&
        effectiveContentKind !== "prose" && (
          <div
            className="approval-card__code-wrap"
            style={{ borderRadius: 14, background: "var(--faint)", boxShadow: "var(--hairline-inset)" }}
          >
            <pre
              className={`approval-card__code jx-mono${effectiveContentKind === "code" ? " approval-card__code--scroll" : ""}`}
              style={{ fontFamily: "var(--font-mono)" }}
            >
              <code>
                {effectiveContentKind === "command" && (
                  <span className="approval-card__prompt" style={{ color: "var(--action)" }}>$ </span>
                )}
                {body}
              </code>
            </pre>
          </div>
        )
      )}

      {truncationNote && (
        <p className="approval-card__truncation-note jx-mono">{truncationNote}</p>
      )}

      <footer className="approval-card__footer">
        <div className="approval-card__footer-left">
          {request.allow_session_option ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="jelly-pressable"
              disabled={submitting}
              onClick={() =>
                void onDecide(request.request_id, request.bot_id, "allow_session")
              }
            >
              {sessionLabel}
            </Button>
          ) : request.allow_task_edits_option ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className="jelly-pressable"
              disabled={submitting}
              title="Auto-allows non-sensitive code edits in this folder for the current turn only. Shell commands always ask."
              onClick={() =>
                void onDecide(request.request_id, request.bot_id, "allow_task_edits")
              }
            >
              Allow edits (this task)
            </Button>
          ) : (
            <span className="approval-card__scope-note jx-mono" style={{ fontFamily: "var(--font-mono)" }}>
              {meta.scopeNote}
            </span>
          )}
        </div>

        <div className="approval-card__footer-actions">
          <Button
            type="button"
            size="md"
            variant="secondary"
            className="jelly-pressable"
            disabled={submitting}
            aria-keyshortcuts="Escape"
            style={{
              borderRadius: 999,
              background: "var(--control-gray)",
              color: "var(--ink)",
              fontWeight: 600,
              boxShadow: "var(--hairline-inset)",
            }}
            onClick={() => void onDecide(request.request_id, request.bot_id, "deny")}
          >
            <span>Reject</span>
            <kbd
              className="approval-card__kbd jx-mono jx-tabular"
              style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}
              aria-hidden="true"
            >
              Esc
            </kbd>
          </Button>

          <Button
            type="button"
            size="md"
            variant="primary"
            className="jelly-pressable"
            loading={submitting}
            aria-keyshortcuts="Control+Enter Meta+Enter"
            style={{
              borderRadius: 999,
              background: "var(--action)",
              color: "var(--action-ink, #ffffff)",
              fontWeight: 600,
            }}
            onClick={() =>
              void onDecide(request.request_id, request.bot_id, "approve_once")
            }
          >
            <span>{submitting ? meta.submittingLabel : meta.approveLabel}</span>
            {!submitting && (
              <kbd
                className="approval-card__kbd jx-mono jx-tabular"
                style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}
                aria-hidden="true"
              >
                {modKey}&thinsp;↵
              </kbd>
            )}
          </Button>
        </div>
      </footer>
    </motion.section>
  );
}
