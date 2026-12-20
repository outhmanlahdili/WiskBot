import {
  Brain,
  Check,
  FileEdit,
  FileText,
  FolderOpen,
  ShieldAlert,
  Terminal,
  X,
} from "@/components/icons";
import { Button } from "@/components/ui/button-clean";
import { CopyButton } from "@/components/ui/chatcn/copy-button";
import { ToolCall } from "@/components/ui/chatcn/tool-call";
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

function toolMeta(tool: string): { label: string; verb: string; icon: typeof Terminal } {
  switch (tool) {
    case "write_file":
      return {
        label: "Write file",
        verb: "Wants to write to a file in your workspace",
        icon: FileEdit,
      };
    case "run_command":
      return {
        label: "Run command",
        verb: "Wants to run a shell command in your workspace",
        icon: Terminal,
      };
    case "read_file":
      return {
        label: "Read file",
        verb: "Wants to read a file in your workspace",
        icon: FileText,
      };
    case "list_dir":
      return {
        label: "List folder",
        verb: "Wants to inspect files in a folder",
        icon: FolderOpen,
      };
    case "update_memory":
      return {
        label: "Update MEMORY.md",
        verb: "Wants to update its persistent memory file",
        icon: Brain,
      };
    default:
      return { label: tool, verb: "Wants to run a local action", icon: ShieldAlert };
  }
}

export function ApprovalCard({
  request,
  submitting,
  sourceLabel,
  onDecide,
}: ApprovalCardProps) {
  const { label, verb, icon: Icon } = toolMeta(request.tool);
  const isHigh = request.risk_level === "high";
  const isMedium = request.risk_level === "medium";
  const riskLabel = isHigh ? "High impact" : isMedium ? "Medium impact" : "Read only";
  const firstLine = request.arguments_preview.split(/\r?\n/)[0]?.trim() ?? "";
  const sessionLabel =
    request.tool === "list_dir" ? "Allow listing (session)" : "Allow reads (session)";

  return (
    <div
      role="region"
      aria-label={`${label} approval request`}
      className="w-full"
    >
      <ToolCall
        name={request.tool}
        title={label}
        detail={firstLine || undefined}
        icon={<Icon size={16} strokeWidth={1.5} aria-hidden="true" />}
        state="approval-requested"
        statusLabel={submitting ? "Running" : "Needs approval"}
        meta={
          <span
            className={
              isHigh
                ? "text-chatcn-red font-medium"
                : isMedium
                  ? "text-chatcn-amber font-medium"
                  : "text-chatcn-fg-subtle"
            }
          >
            {riskLabel}
          </span>
        }
        defaultOpen
        className={isHigh ? "ring-1 ring-chatcn-red-border" : undefined}
      >
        <div className="flex flex-col gap-3">
          <div className="flex items-center justify-between gap-2">
            <p className="chatcn-text-13 text-chatcn-fg-muted text-pretty">
              {sourceLabel ? `${sourceLabel} · ${verb}` : verb}
            </p>
            <CopyButton
              size="icon-xs"
              value={request.arguments_preview}
              label="Copy action preview"
            />
          </div>

          <pre className="rounded-chatcn-md bg-chatcn-inset chatcn-scroll chatcn-text-12 text-chatcn-fg-muted max-h-60 overflow-auto px-3 py-2.5 font-mono [overflow-wrap:anywhere] whitespace-pre-wrap">
            <code>{request.arguments_preview}</code>
          </pre>

          <div className="border-chatcn-border/70 flex flex-wrap items-center justify-end gap-2 border-t pt-3">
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

            <Button
              type="button"
              size="md"
              variant="destructive"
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
        </div>
      </ToolCall>
    </div>
  );
}
