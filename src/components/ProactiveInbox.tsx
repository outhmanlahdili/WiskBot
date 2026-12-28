import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import type { BotRoutineStatus, BotSummary, QueuedApproval, ToolApprovalRequest } from "../types/bot";
import { ChevronRight, Inbox as InboxIcon } from "./icons";
import { Popover, PopoverClose, PopoverContent, PopoverTitle, PopoverTrigger } from "./ui/chatcn/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { Button } from "./ui/button";
import { GmailDraftReview, type GmailDraft } from "./GmailDraftReview";

type Brief = {
  created_at: string;
  approvals: number;
  github_review: boolean;
  failed: number;
  completed: number;
  sources_unavailable: boolean;
};
type Inbox = {
  briefs: [string, Brief][];
  gmail_drafts: [string, GmailDraft][];
  gmail_issues: [string, string][];
  github_review: { bot_id: string; repo: string; number: number; title: string } | null;
  unavailable: string[];
};
type Destination = "review" | "chat" | "routines";
type Props = {
  bots: BotSummary[];
  queued: QueuedApproval[];
  active: Record<string, ToolApprovalRequest | undefined>;
  routines: Record<string, BotRoutineStatus>;
  onOpen: (id: string, destination: Destination) => void;
};

function Row({ title, detail, onClick }: { title: string; detail: ReactNode; onClick: () => void }) {
  return (
    <li>
      <PopoverClose asChild>
        <button type="button" className="proactive-inbox__row" onClick={onClick}>
          <span>
            <strong>{title}</strong>
            <small>{detail}</small>
          </span>
          <ChevronRight size={15} aria-hidden="true" />
        </button>
      </PopoverClose>
    </li>
  );
}

function briefSummary(brief: Brief) {
  const parts = [
    brief.approvals > 0 && `${brief.approvals} awaiting approval`,
    brief.github_review && "GitHub draft ready",
    brief.failed > 0 && `${brief.failed} routine${brief.failed === 1 ? "" : "s"} need attention`,
    brief.completed > 0 && `${brief.completed} routine${brief.completed === 1 ? "" : "s"} completed`,
    brief.sources_unavailable && "Some activity could not be checked",
  ].filter(Boolean);
  return parts.length ? parts.join(" · ") : "No activity to review";
}

export function ProactiveInbox({ bots, queued, active, routines, onOpen }: Props) {
  const [open, setOpen] = useState(false);
  const [inbox, setInbox] = useState<Inbox>();
  const [error, setError] = useState("");
  const [retry, setRetry] = useState(0);
  const [seen, setSeen] = useState("");
  const [review, setReview] = useState<[string, GmailDraft]>();

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let mounted = true;
    let request = 0;
    function refresh() {
      if (!mounted) return;
      const id = ++request;
      void invoke<Inbox>("get_proactive_inbox").then((result) => {
        if (mounted && id === request) {
          setInbox(result);
          setError("");
        }
      }).catch((err) => {
        if (mounted && id === request) setError(formatBackendError(err));
      });
    }
    const listeners = [
      listen("proactive-inbox-changed", refresh),
      listen("github-changed", refresh),
    ];
    window.addEventListener("github-refresh", refresh);
    void Promise.all(listeners).then(refresh);
    return () => {
      mounted = false;
      window.removeEventListener("github-refresh", refresh);
      for (const listener of listeners) void listener.then((unlisten) => unlisten());
    };
  }, [open, retry]);

  const latest = inbox?.briefs[0]?.[1].created_at ?? "";
  useEffect(() => { if (open && latest) setSeen(latest); }, [open, latest]);
  if (!isTauriRuntime()) return null;

  const botName = (id: string) => bots.find((bot) => bot.id === id)?.name ?? id;
  const currentApprovals = [
    ...Object.entries(active).flatMap(([id, item]) => item ? [{ id, ...item, title: "Tool approval" }] : []),
    ...queued.map((item) => ({ id: item.bot_id, ...item, title: item.routine_name || "Background approval" })),
  ];
  const github = inbox?.github_review;
  const recent = Object.entries(routines).flatMap(([id, bot]) =>
    Object.entries(bot.routines).flatMap(([key, run]) => {
      const failed = run.status === "failed" || run.status === "interrupted";
      const completed = run.status === "completed" && run.last_completed_at
        && Date.now() - Date.parse(run.last_completed_at) < 86_400_000;
      return failed || completed ? [{ id, key, run, failed }] : [];
    }),
  ).sort((a, b) => Number(b.failed) - Number(a.failed)
    || (b.run.last_completed_at ?? "").localeCompare(a.run.last_completed_at ?? ""));
  const count = currentApprovals.length + Number(Boolean(github))
    + (inbox?.gmail_drafts.length ?? 0) + (inbox?.gmail_issues.length ?? 0);
  const hasNew = !open && latest > seen;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip>
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            <button type="button" className={`rail-btn ${open ? "rail-btn--active" : ""}`}
              aria-label={`Inbox${count ? `, ${count} awaiting review` : hasNew ? ", new check-in" : ""}`}>
              <InboxIcon size={22} aria-hidden="true" />
              {count > 0 ? <span className="rail-btn__badge" aria-hidden="true">{count > 9 ? "9+" : count}</span>
                : hasNew && <span className="rail-btn__dot rail-btn__dot--online" aria-hidden="true" />}
            </button>
          </PopoverTrigger>
        </TooltipTrigger>
        <TooltipContent side="right">Inbox</TooltipContent>
      </Tooltip>
      <PopoverContent side="right" align="start" sideOffset={12} className="proactive-inbox">
        <PopoverTitle className="proactive-inbox__title">Inbox</PopoverTitle>
        {error && <div className="proactive-inbox__feedback" role="alert">
          <p>{error}</p>
          <Button type="button" size="sm" variant="ghost" onClick={() => setRetry((n) => n + 1)}>Retry</Button>
        </div>}
        {Boolean(inbox?.unavailable.length) && <p className="proactive-inbox__feedback" role="status">
          Could not load check-in activity for {inbox?.unavailable.join(", ")}.
        </p>}
        {!inbox && !error && <p className="proactive-inbox__feedback" role="status">Loading check-ins…</p>}
        {count > 0 && <section aria-label="Needs review">
          <h3>Needs review</h3>
          <ul>
            {currentApprovals.map((item) => (
              <Row key={item.request_id} title={item.title} detail={`${botName(item.bot_id)} · ${item.tool}`}
                onClick={() => onOpen(item.id, "review")} />
            ))}
            {github && <Row title={github.title || "GitHub draft ready"}
              detail={`${botName(github.bot_id)} · ${github.repo} #${github.number}`}
              onClick={() => onOpen(github.bot_id, "review")} />}
            {inbox?.gmail_drafts.map(([id, draft]) => (
              <Row key={`${id}:${draft.account}:${draft.message}`} title={draft.subject}
                detail={`${botName(id)} · Gmail reply · ${draft.from}`}
                onClick={() => setReview([id, draft])} />
            ))}
            {inbox?.gmail_issues.map(([id, issue]) => (
              <Row key={`gmail-error:${id}`} title={`${botName(id)} · Gmail watcher`}
                detail={issue} onClick={() => onOpen(id, "routines")} />
            ))}
          </ul>
        </section>}
        {Boolean(inbox?.briefs.length) && <section aria-label="Daily check-ins">
          <h3>Daily check-ins</h3>
          <ul>{inbox?.briefs.map(([id, brief]) => (
            <Row key={id} title={botName(id)}
              detail={<>
                <time dateTime={brief.created_at}>{new Date(brief.created_at).toLocaleString(undefined, {
                  month: "short", day: "numeric", hour: "numeric", minute: "2-digit",
                })}</time>{" · "}{briefSummary(brief)}
              </>}
              onClick={() => onOpen(id, brief.approvals || brief.github_review ? "review" : brief.failed ? "routines" : "chat")} />
          ))}</ul>
        </section>}
        {recent.length > 0 && <section aria-label="Recent routines">
          <h3>Recent routines</h3>
          <ul>{recent.map(({ id, key, run, failed }) => (
            <Row key={`${id}:${key}`} title={run.name}
              detail={`${botName(id)} · ${run.status === "interrupted" ? "Interrupted" : failed ? "Failed" : "Completed"}`}
              onClick={() => onOpen(id, failed ? "routines" : "chat")} />
          ))}</ul>
        </section>}
        {inbox && !count && !inbox.briefs.length && !recent.length && !inbox.unavailable.length && (
          <p className="proactive-inbox__feedback">You’re caught up. Turn on Daily check-in in a bot’s Routines tab to get its daily brief.</p>
        )}
      </PopoverContent>
      {review && <GmailDraftReview bot={review[0]} draft={review[1]} onClose={() => setReview(undefined)} />}
    </Popover>
  );
}
