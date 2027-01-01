import { useState } from "react";
import type { BotRoutineStatus, BotSummary } from "@/types/bot";
import { Clock, X } from "./icons";
import { Button } from "./ui/button";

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
    <section className="banner catch-up" aria-label="Missed routines">
      <div className="banner__content" role="status">
        <Clock size={16} aria-hidden="true" />
        <div className="catch-up__summary">
          <p className="banner__title">
            {runs.length} routine{runs.length === 1 ? "" : "s"} missed while you were away
          </p>
          <p className="banner__text">
            {Array.from(counts, ([status, count]) => count + " " + status).join(" · ")}
          </p>
        </div>
      </div>
      <Button type="button" variant="default" size="sm" aria-expanded={expanded}
        onClick={() => setExpanded(!expanded)}>
        {expanded ? "Hide details" : "Review"}
      </Button>
      <Button type="button" variant="ghost" size="icon-sm" aria-label="Dismiss catch-up summary"
        onClick={() => {
          setDismissed({ ...dismissed, ...Object.fromEntries(runs.map((r) => [r.key, r.slot])) });
          setExpanded(false);
        }}>
        <X size={15} />
      </Button>
      {expanded && (
        <div className="catch-up__list">
          {runs.map(({ key, bot, name, status }) => (
            <Button type="button" variant="ghost" key={key}
              onClick={() => { setExpanded(false); onReview(bot.id); }}>
              <span className="truncate">{bot.name} · {name}</span>
              <span className="banner__text">{status}</span>
            </Button>
          ))}
        </div>
      )}
    </section>
  );
}
