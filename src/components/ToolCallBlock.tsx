import {
  Brain,
  ChevronRight,
  FileEdit,
  FileText,
  FolderOpen,
  ShieldAlert,
  Terminal,
} from "lucide-react";
import type { ToolCallRecord } from "../types/bot";

interface ToolCallBlockProps {
  record: ToolCallRecord;
}

function toolIcon(tool: string) {
  switch (tool) {
    case "write_file":
      return FileEdit;
    case "run_command":
      return Terminal;
    case "read_file":
      return FileText;
    case "list_dir":
      return FolderOpen;
    case "update_memory":
      return Brain;
    default:
      return ShieldAlert;
  }
}

function decisionBadge(record: ToolCallRecord): { label: string; className: string } {
  if (record.decision === "denied") {
    return { label: "Denied", className: "badge--error" };
  }
  if (record.decision === "blocked") {
    return { label: "Blocked", className: "badge--warn" };
  }
  if (record.decision === "queued") {
    return { label: "Queued", className: "badge--warn" };
  }
  if (!record.ok) {
    return { label: "Error", className: "badge--error" };
  }
  switch (record.decision) {
    case "approved_once":
      return { label: "Approved", className: "badge--local" };
    case "allowed_session":
      return { label: "Session Allowed", className: "badge--local" };
    default:
      return { label: "Auto", className: "badge--local" };
  }
}

function singleLineSnippet(preview: string): string {
  const firstLine = preview.split(/\r?\n/)[0]?.trim() ?? "";
  return firstLine.length > 64 ? `${firstLine.slice(0, 61)}...` : firstLine;
}

export function ToolCallBlock({ record }: ToolCallBlockProps) {
  const Icon = toolIcon(record.tool);
  const badge = decisionBadge(record);
  const snippet = singleLineSnippet(record.arguments_preview);
  const shouldAutoExpand =
    !record.ok ||
    record.decision === "denied" ||
    record.decision === "blocked" ||
    record.decision === "queued";

  return (
    <details className="tool-block" open={shouldAutoExpand}>
      <summary className="tool-block__summary">
        <ChevronRight size={13} className="tool-block__chevron" aria-hidden="true" />
        <Icon size={13} aria-hidden="true" />
        <span className="tool-block__name">{record.tool}</span>
        {snippet && <span className="tool-block__snippet">{snippet}</span>}
        <span className={`badge ${badge.className}`}>{badge.label}</span>
      </summary>

      <div className="tool-block__body">
        <div className="tool-block__section">
          <span className="tool-block__label">Input</span>
          <pre className="tool-block__code">
            <code>{record.arguments_preview}</code>
          </pre>
        </div>

        <div className="tool-block__section">
          <span className="tool-block__label">
            {record.ok ? "Result" : "Outcome"}
          </span>
          <pre className="tool-block__code">
            <code>{record.output || "(no output)"}</code>
          </pre>
        </div>
      </div>
    </details>
  );
}
