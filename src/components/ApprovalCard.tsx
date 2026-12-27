import { useEffect, useRef, useState } from "react";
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
  X,
} from "@/components/icons";
import { Button } from "@/components/ui/button-clean";
import type { ApprovalDecision, ToolApprovalRequest } from "../types/bot";

interface ApprovalCardProps {
  request: ToolApprovalRequest;
  submitting: boolean;
  sourceLabel?: string;
  onDecide: (
    requestId: string,
    botId: string,
    decision: ApprovalDecision,
  ) => Promise<void>;
}

function toolMeta(tool: string): { label: string; icon: typeof Terminal } {
  switch (tool) {
    case "write_file":
      return { label: "Write file", icon: FileEdit };
    case "edit_file":
      return { label: "Edit file", icon: FileEdit };
    case "run_command":
      return { label: "Run command", icon: Terminal };
    case "read_file":
      return { label: "Read file", icon: FileText };
    case "list_dir":
      return { label: "List folder", icon: FolderOpen };
    case "find_files":
      return { label: "Find files", icon: Search };
    case "search_files":
      return { label: "Search files", icon: Search };
    case "web_search":
      return { label: "Web search", icon: Search };
    case "web_fetch":
      return { label: "Fetch webpage", icon: FileText };
    case "web_browse":
      return { label: "Browse webpage", icon: Search };
    case "update_memory":
      return { label: "Update MEMORY.md", icon: Brain };
    case "github_comment_issue":
      return { label: "Post GitHub comment", icon: FileEdit };
    case "gmail_send_message":
      return { label: "Send email", icon: FileEdit };
    default:
      if (tool.startsWith("mcp:")) {
        const rest = tool.slice(4);
        const slash = rest.indexOf("/");
        const mcpName = slash >= 0 ? rest.slice(slash + 1) : rest;
        return { label: `Run MCP tool · ${mcpName}`, icon: Terminal };
      }
      return { label: tool, icon: ShieldAlert };
  }
}

/** Splits structured header metadata from body so target/mode is never repeated in the preview. */
function parseApprovalPreview(
  tool: string,
  rawPreview: string,
): { subtitle: string | null; body: string } {
  const trimmed = rawPreview.trim();
  if (!trimmed) return { subtitle: null, body: "" };

  const sep = trimmed.indexOf("\n\n");
  if (tool === "update_memory") {
    const header = (sep >= 0 ? trimmed.slice(0, sep) : trimmed).trim();
    const isReplace = /mode:\s*replace/i.test(header);
    const modeText = /mode:\s*(append|replace)/i.test(header)
      ? isReplace
        ? "Replace MEMORY.md"
        : "Append to MEMORY.md"
      : null;
    if (sep >= 0) {
      return { subtitle: modeText, body: trimmed.slice(sep + 2).trim() };
    }
    return { subtitle: null, body: trimmed };
  }

  if (tool === "write_file" || tool === "edit_file") {
    if (sep >= 0) {
      const header = trimmed.slice(0, sep).trim();
      const match = header.match(/^Path:\s*(.+)$/i);
      return { subtitle: match?.[1]?.trim() || header, body: trimmed.slice(sep + 2) };
    }
    const pathMatch = trimmed.match(/^Path:\s*(.+)$/i);
    if (pathMatch) {
      return { subtitle: null, body: pathMatch[1].trim() };
    }
  }

  if (tool === "read_file") {
    const match = trimmed.match(/^Path(?:\s*\([^)]*\))?:\s*(.+)$/i);
    if (match) return { subtitle: null, body: match[1].trim() };
  }

  if (tool === "list_dir") {
    const match = trimmed.match(/^Directory:\s*(.+)$/i);
    if (match) return { subtitle: null, body: match[1].trim() };
  }

  if (tool === "run_command") {
    const match = trimmed.match(/^Command:\s*([\s\S]+)$/i);
    if (match) return { subtitle: null, body: match[1].trim() };
  }

  if (tool === "web_browse" || tool === "web_fetch") {
    const match = trimmed.match(/^URL:\s*(.+)$/i);
    if (match) return { subtitle: null, body: match[1].trim() };
  }

  if (tool === "github_comment_issue" && sep >= 0) {
    const header = trimmed.slice(0, sep).trim();
    const match = header.match(/^Issue:\s*(.+)$/i);
    return {
      subtitle: match?.[1]?.trim() ? `Issue ${match[1].trim()}` : header,
      body: trimmed.slice(sep + 2).trim(),
    };
  }

  if (tool === "gmail_send_message" && sep >= 0) {
    const header = trimmed.slice(0, sep).trim();
    const toMatch = header.match(/^To:\s*(.+)$/im);
    const subjectMatch = header.match(/^Subject:\s*(.+)$/im);
    const parts = [
      toMatch?.[1]?.trim() ? `To ${toMatch[1].trim()}` : null,
      subjectMatch?.[1]?.trim() || null,
    ].filter(Boolean);
    return {
      subtitle: parts.length > 0 ? parts.join(" · ") : header,
      body: trimmed.slice(sep + 2).trim(),
    };
  }

  if (tool.startsWith("mcp:") && sep >= 0) {
    const header = trimmed.slice(0, sep).trim();
    const serverMatch = header.match(/^Server:\s*(.+)$/im);
    return {
      subtitle: serverMatch?.[1]?.trim() ? `Server: ${serverMatch[1].trim()}` : null,
      body: trimmed.slice(sep + 2).trim(),
    };
  }

  return { subtitle: null, body: trimmed };
}

export function ApprovalCard({
  request,
  submitting,
  sourceLabel,
  onDecide,
}: ApprovalCardProps) {
  const [copied, setCopied] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) window.clearTimeout(copyTimerRef.current);
    };
  }, []);

  const { label, icon: Icon } = toolMeta(request.tool);
  const { subtitle, body } = parseApprovalPreview(request.tool, request.arguments_preview);
  const isHigh = request.risk_level === "high";
  const isMedium = request.risk_level === "medium";
  const isCommand = request.tool === "run_command";
  const riskLabel = isHigh ? "High impact" : isMedium ? "Medium impact" : "Read only";
  const riskTone = isHigh ? "high" : isMedium ? "medium" : "low";
  const contextText = [sourceLabel, subtitle].filter(Boolean).join(" · ");
  const sessionLabel =
    request.tool === "list_dir" ? "Allow listing (session)" : "Allow reads (session)";
  const copyValue = body || request.arguments_preview;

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

  return (
    <section
      role="region"
      aria-label={`${label} approval request`}
      className="approval-card"
      data-risk={riskTone}
    >
      <div className="approval-card__head">
        <span className="approval-card__identity">
          <Icon size={15} strokeWidth={1.5} className="approval-card__icon" aria-hidden="true" />
          <span className="approval-card__title">{label}</span>
          <span className={`approval-card__risk approval-card__risk--${riskTone}`}>
            <span className="approval-card__risk-dot" aria-hidden="true" />
            <span>{riskLabel}</span>
          </span>
        </span>
        <button
          type="button"
          className="approval-card__copy-btn"
          onClick={handleCopy}
          aria-label={copied ? "Copied" : "Copy action preview"}
          title={copied ? "Copied" : "Copy"}
        >
          {copied ? (
            <Check size={14} strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <Copy size={14} strokeWidth={1.5} aria-hidden="true" />
          )}
        </button>
      </div>

      {contextText && <p className="approval-card__context">{contextText}</p>}

      {body && (
        <div className="approval-card__preview-wrap">
          <pre className="approval-card__preview">
            <code>
              {isCommand && <span className="approval-card__prompt">$ </span>}
              {body}
            </code>
          </pre>
        </div>
      )}

      <div className="approval-card__footer">
        {request.allow_session_option && (
          <Button
            type="button"
            size="md"
            variant="ghost"
            disabled={submitting}
            className="mr-auto"
            onClick={() => void onDecide(request.request_id, request.bot_id, "allow_session")}
          >
            {sessionLabel}
          </Button>
        )}

        {!request.allow_session_option && request.allow_task_edits_option && (
          <Button
            type="button"
            size="md"
            variant="ghost"
            disabled={submitting}
            className="mr-auto"
            onClick={() => void onDecide(request.request_id, request.bot_id, "allow_task_edits")}
          >
            Allow edits (this task)
          </Button>
        )}

        <Button
          type="button"
          size="md"
          variant="secondary"
          disabled={submitting}
          icon={<X size={14} strokeWidth={1.5} />}
          onClick={() => void onDecide(request.request_id, request.bot_id, "deny")}
        >
          Deny
        </Button>

        <Button
          type="button"
          size="md"
          variant="primary"
          loading={submitting}
          icon={<Check size={14} strokeWidth={1.5} />}
          onClick={() => void onDecide(request.request_id, request.bot_id, "approve_once")}
        >
          {submitting ? "Running" : "Approve once"}
        </Button>
      </div>
    </section>
  );
}
