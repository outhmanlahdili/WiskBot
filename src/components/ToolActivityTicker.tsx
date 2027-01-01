import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, Brain, Check, ChevronRight } from "@/components/icons";
import type { ActiveToolActivity, ToolCallRecord } from "@/types/bot";
import {
  describeActiveTool,
  summarizeToolActivity,
  ToolCallBlock,
} from "./ToolCallBlock";

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;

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
 * Native WiskBot collapsible Agent Activity card (Made of Jelly jxFace/jxFold anatomy).
 * Replaces stacked tool call lists during execution and collapses multi-step
 * completed activity into one tactile summary card above the reply bubble.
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
    <span key={stepKey} className="activity-ticker__morph min-w-0">
      <span
        className="activity-ticker__icon jx-icon relative shrink-0"
        data-warning={!!issueLabel}
        style={{
          width: 28,
          height: 28,
          borderRadius: 10,
          display: "inline-flex",
          alignItems: "center",
          justifyContent: "center",
          background: issueLabel
            ? "var(--action-soft, rgba(255, 70, 106, 0.14))"
            : "var(--paper)",
          color: issueLabel ? "var(--action)" : "var(--ink)",
          boxShadow: "var(--hairline-inset)",
        }}
        aria-hidden="true"
      >
        <ActiveIcon size={14} strokeWidth={1.6} />
        {isWorking && (
          <span
            style={{
              position: "absolute",
              top: -2,
              right: -2,
              width: 7,
              height: 7,
              borderRadius: "50%",
              background: "var(--action)",
              boxShadow: "0 0 0 2px var(--faint)",
            }}
          />
        )}
      </span>
      <span
        className={`activity-ticker__verb${shimmer ? " thinking-status__label--shimmer" : ""}`}
        style={{ fontWeight: 560, letterSpacing: "-0.02em" }}
      >
        {verb}
      </span>
      {target && (
        <span
          className="activity-ticker__target jx-mono jx-tabular"
          title={target}
          style={{
            fontFamily: "var(--font-mono)",
            fontVariantNumeric: "tabular-nums",
            fontSize: 11.5,
          }}
        >
          {target}
        </span>
      )}
    </span>
  );

  const metaPills = (
    <span
      className="activity-ticker__meta jx-end jx-num jx-tabular"
      style={{
        display: "inline-flex",
        alignItems: "center",
        gap: 6,
        marginLeft: "auto",
        flexShrink: 0,
      }}
    >
      {showElapsed && (
        <span
          className="jx-mono jx-tabular"
          style={{
            fontFamily: "var(--font-mono)",
            fontVariantNumeric: "tabular-nums",
            fontSize: 11,
            fontWeight: 500,
            padding: "2px 8px",
            borderRadius: 999,
            background: "var(--control-gray)",
            color: "var(--sub)",
          }}
        >
          {formatDuration(elapsed)}
        </span>
      )}
      {showStepCount && (
        <span
          className="jx-mono jx-tabular"
          style={{
            fontFamily: "var(--font-mono)",
            fontVariantNumeric: "tabular-nums",
            fontSize: 11,
            fontWeight: 500,
            padding: "2px 8px",
            borderRadius: 999,
            background: "var(--control-gray)",
            color: "var(--sub)",
          }}
        >
          {stepCountLabel}
        </span>
      )}
      {issueLabel && (
        <span
          className="jx-mono jx-tabular"
          style={{
            fontFamily: "var(--font-mono)",
            fontVariantNumeric: "tabular-nums",
            fontSize: 11,
            fontWeight: 600,
            padding: "2px 8px",
            borderRadius: 999,
            background: "var(--action-soft, rgba(255, 70, 106, 0.14))",
            color: "var(--action)",
          }}
        >
          {issueLabel}
        </span>
      )}
    </span>
  );

  return (
    <div
      className="activity-ticker jx-face"
      data-mode={mode}
      data-active={isWorking ? "true" : "false"}
      data-open={expanded ? "true" : "false"}
      style={{
        borderRadius: 18,
        background: "var(--faint)",
        boxShadow: expanded
          ? "var(--shadow-stage-item), var(--hairline-inset)"
          : "var(--hairline-inset)",
        overflow: "hidden",
      }}
    >
      {hasHistory ? (
        <button
          type="button"
          className="activity-ticker__trigger jx-row jelly-pressable"
          aria-expanded={expanded}
          onClick={() => setExpanded((prev) => !prev)}
          style={{
            width: "100%",
            display: "flex",
            alignItems: "center",
            gap: 10,
            padding: "8px 12px 8px 8px",
            minHeight: 44,
          }}
        >
          {morphContent}
          {metaPills}
          <motion.span
            className="activity-ticker__chevron shrink-0"
            animate={{ rotate: expanded ? 90 : 0 }}
            transition={CHEVRON_SPRING}
            aria-hidden="true"
            style={{ display: "inline-flex", alignItems: "center", color: "var(--sub)" }}
          >
            <ChevronRight size={14} strokeWidth={1.6} />
          </motion.span>
        </button>
      ) : (
        <div
          className="activity-ticker__row jx-row"
          role="status"
          aria-live="polite"
          style={{
            display: "flex",
            alignItems: "center",
            gap: 10,
            padding: "8px 12px 8px 8px",
            minHeight: 44,
          }}
        >
          {morphContent}
          {showElapsed && metaPills}
        </div>
      )}

      <AnimatePresence initial={false}>
        {expanded && hasHistory && (
          <motion.div
            key="activity-fold"
            className="activity-timeline"
            role="region"
            aria-label="Activity steps"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
            <div
              style={{
                display: "flex",
                flexDirection: "column",
                gap: 6,
                padding: "2px 8px 8px",
              }}
            >
              {hasReasoning && (
                <div
                  className="thinking-status__trace jx-mono"
                  role="region"
                  aria-label="Reasoning trace"
                  style={{
                    fontFamily: "var(--font-mono)",
                    fontSize: 12,
                    borderRadius: 14,
                    background: "var(--paper)",
                    boxShadow: "var(--hairline-inset)",
                    padding: "10px 12px",
                  }}
                >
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
                <div
                  className="activity-timeline__live jx-row"
                  role="status"
                  aria-live="polite"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    padding: "8px 12px",
                    borderRadius: 14,
                    background: "var(--paper)",
                    boxShadow: "var(--hairline-inset)",
                  }}
                >
                  <span
                    className="activity-ticker__icon jx-icon shrink-0"
                    style={{
                      width: 24,
                      height: 24,
                      borderRadius: 8,
                      display: "inline-flex",
                      alignItems: "center",
                      justifyContent: "center",
                      background: "var(--action-soft, rgba(255, 70, 106, 0.14))",
                      color: "var(--action)",
                    }}
                    aria-hidden="true"
                  >
                    <ActiveIcon size={13} strokeWidth={1.6} />
                  </span>
                  <span
                    className="activity-ticker__verb thinking-status__label--shimmer"
                    style={{ fontWeight: 560, letterSpacing: "-0.02em" }}
                  >
                    {activeMeta.verb}
                  </span>
                  {activeMeta.target && (
                    <span
                      className="activity-ticker__target jx-mono jx-tabular"
                      style={{
                        fontFamily: "var(--font-mono)",
                        fontVariantNumeric: "tabular-nums",
                        fontSize: 11.5,
                        marginLeft: "auto",
                      }}
                    >
                      {activeMeta.target}
                    </span>
                  )}
                </div>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
