import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import type { BotRoutineStatus, BotSummary, QueuedApproval, ToolApprovalRequest } from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { ChevronRight, Inbox as InboxIcon, RotateCcw } from "./icons";
import { Popover, PopoverClose, PopoverContent, PopoverTitle, PopoverTrigger } from "./ui/chatcn/popover";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { Button } from "./ui/button";
import { Textarea } from "./ui/textarea";
import { GmailDraftReview, type GmailDraft } from "./GmailDraftReview";

type Brief = {
  created_at: string;
  approvals: number;
  github_review: boolean;
  failed: number;
  completed: number;
  sources_unavailable: boolean;
};
type InitiativeProposal = {
  key: string;
  topic: string;
  title: string;
  proposal: string;
};
type InitiativeState = {
  summary: string;
  proposals: InitiativeProposal[];
  accepted: InitiativeProposal[];
  muted: string[];
};
type InitiativeAction = "approve" | "dismiss" | "mute" | "unmute" | "done";
type Inbox = {
  briefs: [string, Brief][];
  gmail_drafts: [string, GmailDraft][];
  gmail_issues: [string, string][];
  github_review: { bot_id: string; repo: string; number: number; title: string } | null;
  initiatives?: [string, InitiativeState][];
  unavailable: string[];
  any_enabled?: boolean;
};
type Destination = "review" | "chat" | "routines";
type Props = {
  bots: BotSummary[];
  queued: QueuedApproval[];
  active: Record<string, ToolApprovalRequest | undefined>;
  routines: Record<string, BotRoutineStatus>;
  onOpen: (id: string, destination: Destination) => void;
};

function Row({
  title,
  detail,
  avatar,
  onClick,
}: {
  title: string;
  detail: ReactNode;
  avatar?: { avatarId?: string; name: string };
  onClick: () => void;
}) {
  return (
    <li>
      <PopoverClose asChild>
        <button type="button" className="proactive-inbox__row" onClick={onClick}>
          <span className="proactive-inbox__row-lead">
            {avatar && (
              <BotAvatar
                avatarId={avatar.avatarId}
                name={avatar.name}
                size="xs"
                animated={false}
                decorative
              />
            )}
            <span className="proactive-inbox__row-body">
              <strong>{title}</strong>
              <small>{detail}</small>
            </span>
          </span>
          <ChevronRight
            size={14}
            strokeWidth={1.5}
            className="proactive-inbox__chevron"
            aria-hidden="true"
          />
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

function ProposalReview({
  bot,
  botLabel,
  item,
  onClose,
  onDecided,
}: {
  bot: string;
  botLabel: string;
  item: InitiativeProposal;
  onClose: () => void;
  onDecided: () => void;
}) {
  const [text, setText] = useState(item.proposal);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  async function decide(action: Extract<InitiativeAction, "approve" | "dismiss" | "mute">) {
    setPending(true);
    setError("");
    try {
      await invoke<void>("initiative_decide", {
        bot,
        key: item.key,
        action,
        text: action === "approve" ? text.trim() : "",
      });
      onDecided();
      onClose();
    } catch (err) {
      setError(formatBackendError(err));
      setPending(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !pending) onClose(); }}>
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        <DialogHeader className="min-w-0 pr-6">
          <DialogTitle className="break-words">{item.title || "Proposal"}</DialogTitle>
          <DialogDescription className="break-words">
            {item.topic ? `${botLabel} · ${item.topic}` : botLabel}
          </DialogDescription>
        </DialogHeader>
        <label className="field">
          <span className="field__label">Proposal</span>
          <Textarea
            className="min-h-36 max-h-[40vh] overflow-y-auto"
            value={text}
            disabled={pending}
            onChange={(event) => setText(event.target.value)}
          />
          <span className="field__hint">
            Approve once saves this proposal locally only. It never sends messages or runs actions—those require separate approval.
          </span>
        </label>
        {error && <p role="alert" className="field__hint break-words">{error}</p>}
        <DialogFooter className="flex-wrap">
          {item.topic.trim() && (
            <Button type="button" variant="ghost" disabled={pending} onClick={() => void decide("mute")}>
              Mute topic
            </Button>
          )}
          <Button type="button" variant="ghost" disabled={pending} onClick={() => void decide("dismiss")}>
            Dismiss
          </Button>
          <Button type="button" disabled={pending || !text.trim()} onClick={() => void decide("approve")}>
            Approve once
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function ProactiveInbox({ bots, queued, active, routines, onOpen }: Props) {
  const [open, setOpen] = useState(false);
  const [inbox, setInbox] = useState<Inbox>();
  const [error, setError] = useState("");
  const [seen, setSeen] = useState("");
  const [review, setReview] = useState<[string, GmailDraft]>();
  const [proposalReview, setProposalReview] = useState<{ bot: string; item: InitiativeProposal }>();
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const requestRef = useRef(0);

  const refresh = useCallback(() => {
    if (!isTauriRuntime() || !mountedRef.current) return;
    const id = ++requestRef.current;
    void invoke<Inbox>("get_proactive_inbox").then((result) => {
      if (mountedRef.current && id === requestRef.current) {
        setInbox(result);
        setError("");
      }
    }).catch((err) => {
      if (mountedRef.current && id === requestRef.current) setError(formatBackendError(err));
    });
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    mountedRef.current = true;
    const listeners = [
      listen("proactive-inbox-changed", refresh),
      listen("github-changed", refresh),
    ];
    window.addEventListener("github-refresh", refresh);
    void Promise.all(listeners).then(refresh);
    return () => {
      mountedRef.current = false;
      window.removeEventListener("github-refresh", refresh);
      for (const listener of listeners) void listener.then((unlisten) => unlisten());
    };
  }, [refresh]);

  useEffect(() => {
    if (open) refresh();
  }, [open, refresh]);

  const latest = inbox?.briefs[0]?.[1].created_at ?? "";
  useEffect(() => { if (open && latest) setSeen(latest); }, [open, latest]);
  if (!isTauriRuntime()) return null;

  async function decideInline(
    bot: string,
    key: string,
    action: Extract<InitiativeAction, "unmute" | "done">,
  ) {
    const id = `${action}:${bot}:${key}`;
    setBusyKey(id);
    setError("");
    try {
      await invoke<void>("initiative_decide", { bot, key, action, text: "" });
      refresh();
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusyKey((current) => (current === id ? null : current));
    }
  }

  const botInfo = (id: string) => {
    const found = bots.find((bot) => bot.id === id);
    return { name: found?.name ?? id, avatarId: found?.avatar_id };
  };
  const botName = (id: string) => botInfo(id).name;
  const currentApprovals = [
    ...Object.entries(active).flatMap(([id, item]) => item ? [{ id, ...item, title: "Tool approval" }] : []),
    ...queued.map((item) => ({ id: item.bot_id, ...item, title: item.routine_name || "Background approval" })),
  ];
  const github = inbox?.github_review;
  const initiatives = inbox?.initiatives ?? [];
  const seenBriefBots = new Set<string>();
  const initiativeBriefs = initiatives.flatMap(([bot, state]) => {
    const summary = state.summary.trim();
    if (!summary || seenBriefBots.has(bot)) return [];
    seenBriefBots.add(bot);
    return [{ bot, summary }];
  });
  const initiativeProposals = initiatives.flatMap(([bot, state]) =>
    state.proposals.map((item) => ({ bot, item })),
  );
  const initiativeAccepted = initiatives.flatMap(([bot, state]) =>
    state.accepted.map((item) => ({ bot, item })),
  );
  const initiativeMuted = initiatives.flatMap(([bot, state]) =>
    state.muted.map((topic) => ({ bot, topic })),
  );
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
    + (inbox?.gmail_drafts.length ?? 0) + (inbox?.gmail_issues.length ?? 0)
    + initiativeProposals.length;
  const hasNew = !open && latest > seen;
  const hasInitiatives = initiativeBriefs.length > 0 || initiativeAccepted.length > 0 || initiativeMuted.length > 0;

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
        <div className="proactive-inbox__header">
          <div className="proactive-inbox__title-group">
            <PopoverTitle className="proactive-inbox__title">Inbox</PopoverTitle>
            {count > 0 && (
              <span className="proactive-inbox__count" aria-label={`${count} awaiting review`}>
                {count}
              </span>
            )}
          </div>
          <button
            type="button"
            className="proactive-inbox__refresh"
            onClick={refresh}
            aria-label="Refresh inbox"
            title="Refresh"
          >
            <RotateCcw size={14} strokeWidth={1.5} aria-hidden="true" />
          </button>
        </div>

        <div className="proactive-inbox__body">
          {error && <div className="proactive-inbox__feedback" role="alert">
            <p>{error}</p>
            <Button type="button" size="sm" variant="ghost" onClick={refresh}>Retry</Button>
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
                  avatar={botInfo(item.bot_id)}
                  onClick={() => onOpen(item.id, "review")} />
              ))}
              {github && <Row title={github.title || "GitHub draft ready"}
                detail={`${botName(github.bot_id)} · ${github.repo} #${github.number}`}
                avatar={botInfo(github.bot_id)}
                onClick={() => onOpen(github.bot_id, "review")} />}
              {inbox?.gmail_drafts.map(([id, draft]) => (
                <Row key={`${id}:${draft.account}:${draft.message}`} title={draft.subject}
                  detail={`${botName(id)} · Gmail reply · ${draft.from}`}
                  avatar={botInfo(id)}
                  onClick={() => setReview([id, draft])} />
              ))}
              {inbox?.gmail_issues.map(([id, issue]) => (
                <Row key={`gmail-error:${id}`} title={`${botName(id)} · Gmail watcher`}
                  detail={issue} avatar={botInfo(id)} onClick={() => onOpen(id, "routines")} />
              ))}
              {initiativeProposals.map(({ bot, item }) => (
                <Row key={`proposal:${bot}:${item.key}`}
                  title={item.title || "Proposal"}
                  detail={item.topic ? `${botName(bot)} · Proposal · ${item.topic}` : `${botName(bot)} · Proposal`}
                  avatar={botInfo(bot)}
                  onClick={() => setProposalReview({ bot, item })} />
              ))}
            </ul>
          </section>}
          {initiativeBriefs.length > 0 && <section aria-label="Teammate briefs">
            <h3>Teammate briefs</h3>
            <ul className="proactive-inbox__list">
              {initiativeBriefs.map(({ bot, summary }) => {
                const info = botInfo(bot);
                return (
                  <li key={`brief:${bot}`} className="proactive-inbox__card">
                    <div className="proactive-inbox__card-brand">
                      <BotAvatar avatarId={info.avatarId} name={info.name} size="xs" animated={false} decorative />
                      <strong>{info.name}</strong>
                    </div>
                    <p className="proactive-inbox__text">{summary}</p>
                  </li>
                );
              })}
            </ul>
          </section>}
          {initiativeAccepted.length > 0 && <section aria-label="Approved proposals">
            <h3>Approved proposals</h3>
            <ul className="proactive-inbox__list">
              {initiativeAccepted.map(({ bot, item }) => {
                const id = `done:${bot}:${item.key}`;
                const info = botInfo(bot);
                return (
                  <li key={id} className="proactive-inbox__card">
                    <div className="proactive-inbox__card-head">
                      <div className="proactive-inbox__card-brand">
                        <BotAvatar avatarId={info.avatarId} name={info.name} size="xs" animated={false} decorative />
                        <div className="proactive-inbox__card-meta">
                          <strong>{item.title || "Saved proposal"}</strong>
                          <small>{item.topic ? `${info.name} · ${item.topic}` : info.name}</small>
                        </div>
                      </div>
                      <Button type="button" size="xs" variant="secondary"
                        disabled={busyKey === id}
                        onClick={() => void decideInline(bot, item.key, "done")}>
                        Done
                      </Button>
                    </div>
                    <p className="proactive-inbox__text">{item.proposal}</p>
                  </li>
                );
              })}
            </ul>
          </section>}
          {Boolean(inbox?.briefs.length) && <section aria-label="Daily check-ins">
            <h3>Daily check-ins</h3>
            <ul>{inbox?.briefs.map(([id, brief]) => (
              <Row key={id} title={botName(id)}
                avatar={botInfo(id)}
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
                avatar={botInfo(id)}
                detail={`${botName(id)} · ${run.status === "interrupted" ? "Interrupted" : failed ? "Failed" : "Completed"}`}
                onClick={() => onOpen(id, failed ? "routines" : "chat")} />
            ))}</ul>
          </section>}
          {initiativeMuted.length > 0 && <section aria-label="Muted topics">
            <h3>Muted topics</h3>
            <ul className="proactive-inbox__list">
              {initiativeMuted.map(({ bot, topic }) => {
                const id = `unmute:${bot}:${topic}`;
                return (
                  <li key={id} className="proactive-inbox__muted">
                    <div className="proactive-inbox__card-meta">
                      <strong>{topic}</strong>
                      <small>{botName(bot)}</small>
                    </div>
                    <Button type="button" size="xs" variant="ghost"
                      disabled={busyKey === id}
                      onClick={() => void decideInline(bot, topic, "unmute")}>
                      Unmute
                    </Button>
                  </li>
                );
              })}
            </ul>
          </section>}
          {inbox && !count && !hasInitiatives && !inbox.briefs.length && !recent.length && !inbox.unavailable.length && (
            <div className="proactive-inbox__empty">
              <InboxIcon size={20} strokeWidth={1.5} aria-hidden="true" />
              <p>
                {inbox.any_enabled
                  ? "You’re caught up. No new items right now — click Check now in Daily check-in to refresh."
                  : "You’re caught up. Turn on Daily check-in in a bot’s Routines tab to get its daily brief."}
              </p>
            </div>
          )}
        </div>
      </PopoverContent>
      {review && <GmailDraftReview bot={review[0]} draft={review[1]} onClose={() => setReview(undefined)} />}
      {proposalReview && (
        <ProposalReview
          key={`${proposalReview.bot}:${proposalReview.item.key}`}
          bot={proposalReview.bot}
          botLabel={botName(proposalReview.bot)}
          item={proposalReview.item}
          onClose={() => setProposalReview(undefined)}
          onDecided={refresh}
        />
      )}
    </Popover>
  );
}
