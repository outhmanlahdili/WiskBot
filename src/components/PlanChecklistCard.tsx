import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Check, ChevronRight, Clock, Play } from "@/components/icons";
import type { ChatPlanState } from "../types/bot";

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;

interface PlanChecklistCardProps {
  plan: ChatPlanState;
}

export function PlanChecklistCard({ plan }: PlanChecklistCardProps) {
  const [expanded, setExpanded] = useState(true);
  if (!plan.steps.length) return null;

  const doneCount = plan.steps.filter((s) => s.status === "done").length;
  const totalCount = plan.steps.length;
  const progressPct = Math.round((doneCount / totalCount) * 100);
  const title = plan.title?.trim() || "Plan";

  return (
    <section
      className="plan-card jx-face"
      aria-label={`${title} (${doneCount} of ${totalCount} done)`}
      style={{
        borderRadius: 20,
        background: "var(--faint)",
        boxShadow: "var(--shadow-stage-item), var(--hairline-inset)",
        overflow: "hidden",
      }}
    >
      <button
        type="button"
        className="plan-card__head jx-row jelly-pressable"
        onClick={() => setExpanded((prev) => !prev)}
        aria-expanded={expanded}
        style={{
          width: "100%",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 10,
          padding: "10px 14px 10px 10px",
        }}
      >
        <span className="plan-card__title-wrap" style={{ display: "inline-flex", alignItems: "center", gap: 10, minWidth: 0 }}>
          <span
            className="jx-icon shrink-0"
            style={{
              width: 28,
              height: 28,
              borderRadius: 10,
              display: "inline-flex",
              alignItems: "center",
              justifyContent: "center",
              background: doneCount === totalCount ? "var(--action)" : "var(--paper)",
              color: doneCount === totalCount ? "var(--action-ink, #ffffff)" : "var(--ink)",
              boxShadow: "var(--hairline-inset)",
            }}
            aria-hidden="true"
          >
            <Check size={14} strokeWidth={2} />
          </span>
          <span
            className="plan-card__title truncate"
            title={title}
            style={{ fontWeight: 600, letterSpacing: "-0.02em", color: "var(--ink)" }}
          >
            {title}
          </span>
        </span>
        <span className="jx-end" style={{ display: "inline-flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
          <span
            className="plan-card__count jx-mono jx-num jx-tabular"
            style={{
              fontFamily: "var(--font-mono)",
              fontVariantNumeric: "tabular-nums",
              fontSize: 11.5,
              fontWeight: 600,
              padding: "2px 9px",
              borderRadius: 999,
              background: doneCount === totalCount ? "var(--action-soft, rgba(255, 70, 106, 0.14))" : "var(--paper)",
              color: doneCount === totalCount ? "var(--action)" : "var(--sub)",
              boxShadow: "var(--hairline-inset)",
            }}
          >
            {doneCount}/{totalCount}
          </span>
          <motion.span
            animate={{ rotate: expanded ? 90 : 0 }}
            transition={CHEVRON_SPRING}
            aria-hidden="true"
            style={{ display: "inline-flex", alignItems: "center", color: "var(--sub)" }}
          >
            <ChevronRight size={14} strokeWidth={1.6} />
          </motion.span>
        </span>
      </button>

      <div
        aria-hidden="true"
        style={{
          height: 3,
          margin: "0 14px 4px",
          borderRadius: 999,
          background: "var(--control-gray)",
          overflow: "hidden",
        }}
      >
        <motion.div
          initial={false}
          animate={{ width: `${progressPct}%` }}
          transition={FOLD_SPRING}
          style={{
            height: "100%",
            borderRadius: 999,
            background: "var(--action)",
          }}
        />
      </div>

      <AnimatePresence initial={false}>
        {expanded && (
          <motion.div
            key="plan-fold"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden" }}
          >
            <ul
              className="plan-card__list"
              style={{
                display: "flex",
                flexDirection: "column",
                gap: 4,
                padding: "6px 10px 10px",
              }}
            >
              {plan.steps.map((step, idx) => (
                <li
                  key={`${idx}-${step.title}`}
                  className={`plan-card__item plan-card__item--${step.status}`}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    padding: "7px 10px",
                    borderRadius: 12,
                    background: step.status === "in_progress" ? "var(--paper)" : "transparent",
                    boxShadow: step.status === "in_progress" ? "var(--hairline-inset)" : "none",
                  }}
                >
                  <span
                    className="plan-card__indicator shrink-0"
                    aria-hidden="true"
                    style={{
                      width: 20,
                      height: 20,
                      borderRadius: "50%",
                      display: "inline-flex",
                      alignItems: "center",
                      justifyContent: "center",
                      background:
                        step.status === "done"
                          ? "var(--action)"
                          : step.status === "in_progress"
                            ? "var(--action-soft, rgba(255, 70, 106, 0.14))"
                            : "var(--control-gray)",
                      color:
                        step.status === "done"
                          ? "var(--action-ink, #ffffff)"
                          : step.status === "in_progress"
                            ? "var(--action)"
                            : "var(--sub)",
                    }}
                  >
                    {step.status === "done" ? (
                      <Check size={11} strokeWidth={2.2} />
                    ) : step.status === "in_progress" ? (
                      <Play size={10} />
                    ) : step.status === "skipped" ? (
                      <span className="plan-card__dash">–</span>
                    ) : (
                      <Clock size={11} />
                    )}
                  </span>
                  <span
                    className="plan-card__label"
                    style={{
                      fontWeight: step.status === "in_progress" ? 600 : 500,
                      letterSpacing: "-0.02em",
                      color: step.status === "done" || step.status === "skipped" ? "var(--sub)" : "var(--ink)",
                      textDecoration: step.status === "done" ? "line-through" : "none",
                    }}
                  >
                    {step.title}
                  </span>
                </li>
              ))}
            </ul>
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}
