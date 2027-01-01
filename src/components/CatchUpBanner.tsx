import { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import type { BotRoutineStatus, BotSummary } from "@/types/bot";
import { Clock, X } from "./icons";
import { Button } from "./ui/button";

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;

interface Props {
  bots: BotSummary[];
  runtime: Record<string, BotRoutineStatus>;
  onReview: (botId: string) => void;
}

export function CatchUpBanner({ bots, runtime, onReview }: Props) {
  const [expanded, setExpanded] = useState(false);
  const [dismissed, setDismissed] = useState<Record<string, string>>({});
  const runs = bots.flatMap((bot) =>
    Object.entries(runtime[bot.id]?.routines ?? {}).flatMap(([id, run]) => {
      const key = JSON.stringify([bot.id, id]);
      const slot = run.catch_up_slot;
      if (!slot || dismissed[key] === slot) return [];
      const status = run.retry_after ? "retry scheduled" : run.status.replace("_", " ");
      return [{ key, slot, bot, name: run.name, status }];
    }),
  );
  if (!runs.length) return null;

  const counts = new Map<string, number>();
  for (const run of runs) counts.set(run.status, (counts.get(run.status) ?? 0) + 1);

  return (
    <motion.section
      initial={{ opacity: 0, y: -6, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={FOLD_SPRING}
      className="banner catch-up jx-face"
      aria-label="Missed routines"
      style={{
        borderRadius: 20,
        background: "var(--faint)",
        boxShadow: "var(--shadow-stage-item), var(--hairline-inset)",
      }}
    >
      <div className="banner__content" role="status">
        <span
          className="jx-icon shrink-0"
          style={{
            width: 30,
            height: 30,
            borderRadius: "50%",
            display: "inline-flex",
            alignItems: "center",
            justifyContent: "center",
            background: "var(--action-soft, rgba(255, 70, 106, 0.14))",
            color: "var(--action)",
          }}
          aria-hidden="true"
        >
          <Clock size={15} strokeWidth={1.7} />
        </span>
        <div className="catch-up__summary">
          <p className="banner__title" style={{ fontWeight: 600, letterSpacing: "-0.02em" }}>
            <span className="jx-mono jx-tabular" style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}>
              {runs.length}
            </span>{" "}
            routine{runs.length === 1 ? "" : "s"} missed while you were away
          </p>
          <p
            className="banner__text jx-mono jx-tabular"
            style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}
          >
            {Array.from(counts, ([status, count]) => `${count} ${status}`).join(" · ")}
          </p>
        </div>
      </div>
      <Button
        type="button"
        variant="default"
        size="sm"
        className="jelly-pressable rounded-full"
        aria-expanded={expanded}
        style={{ background: "var(--action)", color: "var(--action-ink, #ffffff)", fontWeight: 600 }}
        onClick={() => setExpanded(!expanded)}
      >
        {expanded ? "Hide details" : "Review"}
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className="jelly-pressable rounded-full"
        aria-label="Dismiss catch-up summary"
        onClick={() => {
          setDismissed({ ...dismissed, ...Object.fromEntries(runs.map((r) => [r.key, r.slot])) });
          setExpanded(false);
        }}
      >
        <X size={15} />
      </Button>
      <AnimatePresence initial={false}>
        {expanded && (
          <motion.div
            key="catchup-fold"
            className="catch-up__list"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={FOLD_SPRING}
            style={{ overflow: "hidden", width: "100%" }}
          >
            {runs.map(({ key, bot, name, status }) => (
              <Button
                type="button"
                variant="ghost"
                key={key}
                className="jx-row jelly-pressable rounded-[14px]"
                style={{
                  background: "var(--paper)",
                  boxShadow: "var(--hairline-inset)",
                  justifyContent: "space-between",
                }}
                onClick={() => { setExpanded(false); onReview(bot.id); }}
              >
                <span className="truncate font-medium">{bot.name} · {name}</span>
                <span
                  className="banner__text jx-mono jx-tabular"
                  style={{
                    fontFamily: "var(--font-mono)",
                    fontVariantNumeric: "tabular-nums",
                    fontSize: 11,
                    padding: "2px 8px",
                    borderRadius: 999,
                    background: "var(--control-gray)",
                  }}
                >
                  {status}
                </span>
              </Button>
            ))}
          </motion.div>
        )}
      </AnimatePresence>
    </motion.section>
  );
}
