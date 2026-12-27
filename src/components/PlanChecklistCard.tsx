import { useState } from "react";
import { Check, ChevronDown, ChevronRight } from "@/components/icons";
import type { ChatPlanState } from "../types/bot";

interface PlanChecklistCardProps {
  plan: ChatPlanState;
}

export function PlanChecklistCard({ plan }: PlanChecklistCardProps) {
  const [expanded, setExpanded] = useState(true);
  if (!plan.steps.length) return null;

  const doneCount = plan.steps.filter((s) => s.status === "done").length;
  const totalCount = plan.steps.length;
  const pct = Math.round((doneCount / totalCount) * 100);
  const title = plan.title?.trim() || "Plan";

  return (
    <section
      className="plan-card"
      aria-label={`${title} (${doneCount} of ${totalCount} done)`}
    >
      <button
        type="button"
        className="plan-card__head"
        onClick={() => setExpanded((prev) => !prev)}
        aria-expanded={expanded}
      >
        <span className="plan-card__title-wrap">
          {expanded ? (
            <ChevronDown size={14} strokeWidth={1.5} aria-hidden="true" />
          ) : (
            <ChevronRight size={14} strokeWidth={1.5} aria-hidden="true" />
          )}
          <span className="plan-card__title">{title}</span>
        </span>
        <span className="plan-card__count">
          {doneCount} / {totalCount}
        </span>
      </button>

      <div className="plan-card__bar" aria-hidden="true">
        <div className="plan-card__bar-fill" style={{ width: `${pct}%` }} />
      </div>

      {expanded && (
        <ul className="plan-card__list">
          {plan.steps.map((step, idx) => (
            <li
              key={`${idx}-${step.title}`}
              className={`plan-card__item plan-card__item--${step.status}`}
            >
              <span className="plan-card__indicator" aria-hidden="true">
                {step.status === "done" ? (
                  <Check size={12} strokeWidth={2} />
                ) : step.status === "in_progress" ? (
                  <span className="plan-card__dot plan-card__dot--active" />
                ) : step.status === "skipped" ? (
                  <span className="plan-card__dash">–</span>
                ) : (
                  <span className="plan-card__dot" />
                )}
              </span>
              <span className="plan-card__label">{step.title}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
