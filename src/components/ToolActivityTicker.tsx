import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Brain, Check, ChevronRight } from "@/components/icons";
import type { ActiveToolActivity, ToolCallRecord } from "@/types/bot";
import {
  describeActiveTool,
  summarizeToolActivity,
  ToolCallBlock,
} from "./ToolCallBlock";

function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${s % 60}s`;
}

function transitionalPhase(
  tools: ToolCallRecord[],
  fallbackPhase: string,
  reasoningActive: boolean,
): string {
  if (reasoningActive) return "Thinking";
  if (tools.length === 0) return fallbackPhase || "Thinking";
  const last = tools[tools.length - 1].tool.toLowerCase();
  if (last === "web_search" || last === "web_browse" || last === "web_fetch") {
    return "Reviewing results";
  }
  if (last === "read_file" || last === "list_dir" || last === "find_files" || last === "search_files") {
    return "Reading context";
  }
  if (last === "update_memory") return "Updating memory";
  if (last === "run_command") return "Reviewing output";
  return fallbackPhase || "Thinking";
}

interface ToolActivityTickerProps {
  mode: "live" | "summary";
  tools: ToolCallRecord[];
  activeTool?: ActiveToolActivity | null;
  phase?: string;
  reasoning?: string;
  reasoningActive?: boolean;
  answerStarted?: boolean;
  paused?: boolean;
  botId?: string;
  sandbox?: boolean;
  onOpenMemory?: () => void;
  onOpenWorkspace?: () => void;
  onOpenPermissions?: () => void;
  onOpenConnectors?: () => void;
}

/**
 * Native WiskBot single-line activity ticker with blur-morph transitions.
 * Replaces stacked tool call lists during execution and collapses multi-step
 * completed activity into one expandable summary row above the reply bubble.
 */
export function ToolActivityTicker({
  mode,
  tools,
  activeTool = null,
  phase = "Thinking",
  reasoning = "",
  reasoningActive = false,
  answerStarted = false,
  paused = false,
  botId,
  sandbox = false,
  onOpenMemory,
  onOpenWorkspace,
  onOpenPermissions,
  onOpenConnectors,
}: ToolActivityTickerProps) {
  const [expanded, setExpanded] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [finalSeconds, setFinalSeconds] = useState<number | null>(null);
  const startedAtRef = useRef<number | null>(null);

  const hasReasoning = reasoning.trim().length > 0;
  const isWorking =
    mode === "live" && !paused && (!answerStarted || reasoningActive || Boolean(activeTool));

  useEffect(() => {
    if (mode !== "live") return;
    if (!isWorking) {
      if (startedAtRef.current !== null) {
        const took = Math.floor((Date.now() - startedAtRef.current) / 1000);
        if (took > 0) setFinalSeconds(took);
        startedAtRef.current = null;
      }
      return;
    }

    if (startedAtRef.current === null) {
      startedAtRef.current = Date.now();
      setElapsed(0);
      setFinalSeconds(null);
    }

    const id = window.setInterval(() => {
      if (startedAtRef.current !== null) {
        setElapsed(Math.floor((Date.now() - startedAtRef.current) / 1000));
      }
    }, 1000);

    return () => window.clearInterval(id);
  }, [mode, isWorking]);

  if (mode === "summary" && tools.length === 0 && !hasReasoning) return null;
  if (mode === "live" && !isWorking && tools.length === 0 && !hasReasoning) return null;

  const summary = summarizeToolActivity(tools);
  const hasHistory = tools.length > 0 || hasReasoning;
  const activeMeta = activeTool
    ? describeActiveTool(activeTool.tool, activeTool.arguments_preview)
    : null;
  const ActiveIcon = activeMeta?.icon ?? (isWorking || !tools.length ? Brain : summary.issueCount ? AlertTriangle : Check);

  let stepKey = "phase:thinking";
  let verb = phase || "Thinking";
  let target: string | undefined;
  let shimmer = isWorking;

  if (activeMeta && activeTool) {
    stepKey = `tool:${activeTool.tool}:${activeTool.startedAt}`;
    verb = activeMeta.verb;
    target = activeMeta.target;
    shimmer = true;
  } else if (isWorking) {
    if (reasoningActive) {
      stepKey = "phase:reasoning";
      verb = "Thinking";
    } else if (tools.length > 0) {
      const lastId = tools[tools.length - 1].id;
      stepKey = `after:${lastId}`;
      verb = transitionalPhase(tools, phase, false);
    } else {
      stepKey = `phase:${phase}`;
      verb = phase || "Thinking";
    }
    shimmer = true;
  } else {
    shimmer = false;
    if (tools.length > 0) {
      stepKey = `settled:${tools.length}`;
      verb = summary.label;
    } else {
      stepKey = "settled:reasoning";
      verb =
        finalSeconds !== null && finalSeconds > 0
          ? `Thought for ${formatDuration(finalSeconds)}`
          : "Reasoning";
    }
  }

  const showElapsed = isWorking && elapsed >= 3;
  const stepCountLabel =
    tools.length >= 2 ? `${tools.length} steps` : tools.length === 1 && !activeMeta ? "1 step" : null;
  const showStepCount =
    stepCountLabel !== null && (mode === "summary" || isWorking || tools.length >= 2);
  const issueLabel =
    summary.issueCount > 0 && !isWorking
      ? `${summary.issueCount} failed`
      : null;

  const morphContent = (
    <span key={stepKey} className="activity-ticker__morph">
      <span className="activity-ticker__icon" data-warning={!!issueLabel} aria-hidden="true">
        <ActiveIcon size={14} strokeWidth={1.5} />
      </span>
      <span
        className={`activity-ticker__verb${shimmer ? " thinking-status__label--shimmer" : ""}`}
      >
        {verb}
      </span>
      {target && <span className="activity-ticker__target" title={target}>{target}</span>}
    </span>
  );

  return (
    <div
      className="activity-ticker"
      data-mode={mode}
      data-active={isWorking ? "true" : "false"}
      data-open={expanded ? "true" : "false"}
    >
      {hasHistory ? (
        <button
          type="button"
          className="activity-ticker__trigger"
          aria-expanded={expanded}
          onClick={() => setExpanded((prev) => !prev)}
        >
          {morphContent}
          <span className="activity-ticker__meta">
            {showElapsed && <span>· {formatDuration(elapsed)}</span>}
            {showStepCount && <span>· {stepCountLabel}</span>}
            {issueLabel && <span>· {issueLabel}</span>}
          </span>
          <span className="activity-ticker__chevron" aria-hidden="true">
            <ChevronRight size={13} strokeWidth={1.5} />
          </span>
        </button>
      ) : (
        <div className="activity-ticker__row" role="status" aria-live="polite">
          {morphContent}
          {showElapsed && (
            <span className="activity-ticker__meta">
              <span>· {formatDuration(elapsed)}</span>
            </span>
          )}
        </div>
      )}

      {expanded && hasHistory && (
        <div className="activity-timeline" role="region" aria-label="Activity steps">
          {hasReasoning && (
            <div className="thinking-status__trace" role="region" aria-label="Reasoning trace">
              {reasoning}
            </div>
          )}
          {tools.map((tc) => (
            <ToolCallBlock
              key={tc.id}
              record={tc}
              botId={botId}
              sandbox={sandbox}
              onOpenMemory={onOpenMemory}
              onOpenWorkspace={onOpenWorkspace}
              onOpenPermissions={onOpenPermissions}
              onOpenConnectors={onOpenConnectors}
            />
          ))}
          {activeMeta && (
            <div className="activity-timeline__live" role="status" aria-live="polite">
              <span className="activity-ticker__icon" aria-hidden="true">
                <ActiveIcon size={14} strokeWidth={1.5} />
              </span>
              <span className="activity-ticker__verb thinking-status__label--shimmer">
                {activeMeta.verb}
              </span>
              {activeMeta.target && (
                <span className="activity-ticker__target">{activeMeta.target}</span>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
