import {
  Brain,
  Check,
  FileEdit,
  FileText,
  FolderOpen,
  ShieldAlert,
  Terminal,
  X,
} from "lucide-react";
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
      return { label: "Write File", icon: FileEdit };
    case "run_command":
      return { label: "Run Shell Command", icon: Terminal };
    case "read_file":
      return { label: "Read File", icon: FileText };
    case "list_dir":
      return { label: "List Directory", icon: FolderOpen };
    case "update_memory":
      return { label: "Update MEMORY.md", icon: Brain };
    default:
      return { label: tool, icon: ShieldAlert };
  }
}

export function ApprovalCard({
  request,
  submitting,
  sourceLabel,
  onDecide,
}: ApprovalCardProps) {
  const { label, icon: Icon } = toolMeta(request.tool);
  const isHigh = request.risk_level === "high";
  const riskClass = isHigh
    ? "badge--error"
    : request.risk_level === "medium"
      ? "badge--warn"
      : "badge--local";
  const riskLabel = isHigh
    ? "High Risk"
    : request.risk_level === "medium"
      ? "Medium Risk"
      : "Low Risk";

  const titleId = `approval-title-${request.request_id}`;
  const sourceId = sourceLabel ? `approval-source-${request.request_id}` : undefined;
  const previewId = `approval-preview-${request.request_id}`;
  const describedBy = sourceId ? `${sourceId} ${previewId}` : previewId;
  const sessionLabel =
    request.tool === "list_dir" ? "Allow Listing (Session)" : "Allow Reads (Session)";

  return (
    <section
      className={`approval-card ${isHigh ? "approval-card--high" : ""}`}
      role="region"
      aria-labelledby={titleId}
      aria-describedby={describedBy}
    >
      <header className="approval-card__header">
        <div className="approval-card__title-group">
          <Icon size={15} aria-hidden="true" />
          <div className="approval-card__heading-stack">
            <h3 id={titleId} className="approval-card__title">
              Approval required: {label}
            </h3>
            {sourceLabel && (
              <span id={sourceId} className="approval-card__source">
                {sourceLabel}
              </span>
            )}
          </div>
        </div>
        <span className={`badge ${riskClass}`}>{riskLabel}</span>
      </header>

      <pre id={previewId} className="approval-card__preview">
        <code>{request.arguments_preview}</code>
      </pre>

      <footer className="approval-card__actions">
        <button
          type="button"
          className="btn btn--primary btn--sm"
          disabled={submitting}
          aria-busy={submitting}
          onClick={() => void onDecide(request.request_id, request.bot_id, "approve_once")}
        >
          <Check size={13} aria-hidden="true" />
          <span>{submitting ? "Working..." : "Approve Once"}</span>
        </button>

        {request.allow_session_option && (
          <button
            type="button"
            className="btn btn--sm"
            disabled={submitting}
            onClick={() => void onDecide(request.request_id, request.bot_id, "allow_session")}
          >
            <span>{sessionLabel}</span>
          </button>
        )}

        <button
          type="button"
          className="btn btn--danger btn--sm"
          disabled={submitting}
          onClick={() => void onDecide(request.request_id, request.bot_id, "deny")}
        >
          <X size={13} aria-hidden="true" />
          <span>Deny</span>
        </button>
      </footer>
    </section>
  );
}
