import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Brain, ChevronRight } from "@/components/icons";
import type { ToolCallRecord } from "@/types/bot";

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;

export interface ExtractedReasoning {
  reasoning: string;
  reasoningActive: boolean;
  answer: string;
}

const REASONING_TAGS = ["think", "thinking", "thought"] as const;

function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${s % 60}s`;
}

/**
 * Extracts `<think>...</think>`, `<thinking>...</thinking>`, or `<thought>...</thought>`
 * blocks outside fenced code blocks, including an unclosed streaming block.
 */
export function extractReasoning(input: string): ExtractedReasoning {
  if (!input || !input.includes("<")) {
    return { reasoning: "", reasoningActive: false, answer: input };
  }

  const normalized = input.replace(/\r\n/g, "\n");
  const reasoningParts: string[] = [];
  const answerParts: string[] = [];
  let reasoningActive = false;

  let i = 0;
  let inFence = false;
  const len = normalized.length;

  while (i < len) {
    // Track fenced code blocks so literal `<think>` inside examples is untouched.
    if (normalized.startsWith("```", i)) {
      inFence = !inFence;
      answerParts.push("```");
      i += 3;
      continue;
    }

    if (!inFence && normalized[i] === "<") {
      let matchedTag: (typeof REASONING_TAGS)[number] | null = null;
      let openEnd = -1;

      for (const tag of REASONING_TAGS) {
        const prefix = `<${tag}`;
        if (normalized.slice(i, i + prefix.length).toLowerCase() === prefix) {
          const nextChar = normalized[i + prefix.length];
          if (nextChar === ">") {
            matchedTag = tag;
            openEnd = i + prefix.length + 1;
            break;
          }
        }
      }

      if (matchedTag && openEnd !== -1) {
        const closeRe = new RegExp(`</${matchedTag}\\s*>`, "i");
        const rest = normalized.slice(openEnd);
        const closeMatch = closeRe.exec(rest);

        if (closeMatch) {
          const thought = rest.slice(0, closeMatch.index).trim();
          if (thought) reasoningParts.push(thought);
          i = openEnd + closeMatch.index + closeMatch[0].length;
          // Trim blank line immediately following closing tag before answer starts.
          while (i < len && (normalized[i] === "\n" || normalized[i] === "\r")) {
            i++;
          }
          continue;
        }

        const liveThought = rest.trim();
        if (liveThought) reasoningParts.push(liveThought);
        reasoningActive = true;
        i = len;
        continue;
      }
    }

    const nextSpecial = inFence
      ? normalized.indexOf("```", i)
      : (() => {
          const nextLt = normalized.indexOf("<", i + 1);
          const nextFence = normalized.indexOf("```", i + 1);
          if (nextLt === -1) return nextFence;
          if (nextFence === -1) return nextLt;
          return Math.min(nextLt, nextFence);
        })();

    const stop = nextSpecial === -1 ? len : nextSpecial;
    answerParts.push(normalized.slice(i, stop));
    i = stop;
  }

  return {
    reasoning: reasoningParts.join("\n\n").trim(),
    reasoningActive,
    answer: answerParts.join("").trim(),
  };
}

export function deriveWorkingPhase({
  streamingText,
  streamingTools,
  reasoningActive,
}: {
  streamingText: string | null;
  streamingTools: ToolCallRecord[];
  reasoningActive: boolean;
}): string {
  if (reasoningActive) return "Thinking";
  if (streamingText && streamingText.includes("```wiskbot_tool")) {
    return "Running tool";
  }
  if (streamingTools.length > 0) {
    const lastTool = streamingTools[streamingTools.length - 1].tool.toLowerCase();
    if (lastTool === "web_search" || lastTool === "web_browse" || lastTool === "web_fetch") {
      return "Reviewing results";
    }
    if (lastTool === "read_file" || lastTool === "list_dir") {
      return "Reading context";
    }
    if (lastTool === "update_memory") {
      return "Updating memory";
    }
    return "Reviewing results";
  }
  return "Thinking";
}

interface ThinkingStatusProps {
  active: boolean;
  phase?: string;
  reasoning?: string;
  reasoningActive?: boolean;
}

export function ThinkingStatus({
  active,
  phase = "Thinking",
  reasoning = "",
  reasoningActive = false,
}: ThinkingStatusProps) {
  const [expanded, setExpanded] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [finalSeconds, setFinalSeconds] = useState<number | null>(null);

  useEffect(() => {
    if (!active) return;
    const startedAt = Date.now();
    setElapsed(0);
    setFinalSeconds(null);

    const id = window.setInterval(() => {
      setElapsed(Math.floor((Date.now() - startedAt) / 1000));
    }, 1000);

    return () => {
      window.clearInterval(id);
      const took = Math.floor((Date.now() - startedAt) / 1000);
      if (took > 0) setFinalSeconds(took);
    };
  }, [active]);

  const hasReasoning = reasoning.trim().length > 0;

  if (!active && !hasReasoning) return null;

  const isInteractive = hasReasoning;
  const label = active
    ? phase
    : finalSeconds !== null && finalSeconds > 0
      ? `Thought for ${formatDuration(finalSeconds)}`
      : "Reasoning";

  const showElapsed = active && elapsed >= 3;
  const showTrace = isInteractive && expanded;

  return (
    <div
      className="thinking-status"
      data-active={active ? "true" : "false"}
      data-reasoning={reasoningActive ? "streaming" : hasReasoning ? "done" : "none"}
    >
      {isInteractive ? (
        <button
          type="button"
          className="thinking-status__trigger jelly-pressable"
          aria-expanded={expanded}
          onClick={() => setExpanded((prev) => !prev)}
          style={{
            display: "inline-flex",
            alignItems: "center",
            gap: 8,
            padding: "5px 10px 5px 8px",
            borderRadius: 999,
            background: "var(--faint)",
            boxShadow: "var(--hairline-inset)",
            fontWeight: 560,
            letterSpacing: "-0.02em",
          }}
        >
          {active && (
            <motion.span
              aria-hidden="true"
              animate={{ opacity: [1, 0.35, 1], scale: [1, 0.82, 1] }}
              transition={{ duration: 1.4, repeat: Infinity, ease: "easeInOut" }}
              style={{
                width: 7,
                height: 7,
                borderRadius: "50%",
                background: "var(--action)",
                flexShrink: 0,
              }}
            />
          )}
          <Brain size={14} aria-hidden="true" />
          <span className={active ? "thinking-status__label--shimmer" : "jx-tabular"}>
            {label}
          </span>
          {showElapsed && (
            <span
              className="thinking-status__elapsed jx-mono jx-tabular"
              style={{
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: 11,
                padding: "1px 7px",
                borderRadius: 999,
                background: "var(--paper)",
                color: "var(--sub)",
              }}
            >
              {formatDuration(elapsed)}
            </span>
          )}
          <motion.span
            className="thinking-status__chevron"
            animate={{ rotate: expanded ? 90 : 0 }}
            transition={CHEVRON_SPRING}
            aria-hidden="true"
            style={{ display: "inline-flex", alignItems: "center" }}
          >
            <ChevronRight size={13} strokeWidth={1.6} />
          </motion.span>
        </button>
      ) : (
        <div
          className="thinking-status__row"
          role="status"
          aria-live="polite"
          style={{
            display: "inline-flex",
            alignItems: "center",
            gap: 8,
            padding: "5px 12px 5px 10px",
            borderRadius: 999,
            background: "var(--faint)",
            boxShadow: "var(--hairline-inset)",
            fontWeight: 560,
            letterSpacing: "-0.02em",
          }}
        >
          {active && (
            <motion.span
              aria-hidden="true"
              animate={{ opacity: [1, 0.35, 1], scale: [1, 0.82, 1] }}
              transition={{ duration: 1.4, repeat: Infinity, ease: "easeInOut" }}
              style={{
                width: 7,
                height: 7,
                borderRadius: "50%",
                background: "var(--action)",
                flexShrink: 0,
              }}
            />
          )}
          <Brain size={14} aria-hidden="true" />
          <span className="thinking-status__label--shimmer">{label}</span>
          {showElapsed && (
            <span
              className="thinking-status__elapsed jx-mono jx-tabular"
              style={{
                fontFamily: "var(--font-mono)",
                fontVariantNumeric: "tabular-nums",
                fontSize: 11,
                padding: "1px 7px",
                borderRadius: 999,
                background: "var(--paper)",
                color: "var(--sub)",
              }}
            >
              {formatDuration(elapsed)}
            </span>
          )}
        </div>
      )}

      <AnimatePresence initial={false}>
        {showTrace && (
          <motion.div
            key="thinking-fold"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
            <div
              className="thinking-status__trace jx-mono"
              role="region"
              aria-label="Reasoning trace"
              style={{
                fontFamily: "var(--font-mono)",
                marginTop: 8,
                borderRadius: 16,
                background: "var(--faint)",
                boxShadow: "var(--hairline-inset)",
                padding: "10px 14px",
              }}
            >
              {reasoning}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
