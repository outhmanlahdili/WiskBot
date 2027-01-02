import { useCallback, useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  dismissReminder,
  formatBackendError,
  isTauriRuntime,
  snoozeReminder,
  updateReminder,
} from "../api/bots";
import {
  computeSnoozeUntil,
  formatLocalDateTime,
  fromDatetimeLocalValue,
  sourceRefDestination,
  toDatetimeLocalValue,
} from "../lib/proactiveHelpers";
import type {
  BotRoutineStatus,
  BotSummary,
  InitiativeDecisionResponse,
  ProposalOutcome,
  ProposalOutcomeStatus,
  ProposedAction,
  QueuedApproval,
  Reminder,
  ToolApprovalRequest,
} from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { AlertTriangle, Check, ChevronDown, ChevronRight, Clock, Inbox as InboxIcon, MessageSquare, MoreHorizontal, RefreshCw, ShieldCheck } from "./icons";
import { Popover, PopoverClose, PopoverContent, PopoverTitle, PopoverTrigger } from "./ui/chatcn/popover";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Textarea } from "./ui/textarea";
import { GmailDraftReview, type GmailDraft } from "./GmailDraftReview";

const LAST_SEEN_STORAGE_KEY = "inbox_last_seen_at";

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
  action?: ProposedAction | null;
  payload_digest_sha256?: string | null;
  signal_revision?: string | null;
  outcome?: ProposalOutcome | null;
  created_at?: string | null;
  source_label?: string | null;
  source_ref?: string | null;
  reason?: string | null;
};
type InitiativeState = {
  summary: string;
  proposals: InitiativeProposal[];
  accepted: InitiativeProposal[];
  muted: string[];
  updated_at?: string | null;
};
type InitiativeAction = "approve" | "approve_edited" | "dismiss" | "mute" | "unmute" | "done" | "snooze";
type Inbox = {
  briefs: [string, Brief][];
  gmail_drafts: [string, GmailDraft][];
  gmail_issues: [string, string][];
  github_review: { bot_id: string; repo: string; number: number; title: string } | null;
  initiatives?: [string, InitiativeState][];
  reminders?: Reminder[];
  unavailable: string[];
  any_enabled?: boolean;
  any_initiative_enabled?: boolean;
};
type Destination = "review" | "chat" | "routines" | "memory";
type Props = {
  bots: BotSummary[];
  queued: QueuedApproval[];
  active: Record<string, ToolApprovalRequest | undefined>;
  routines: Record<string, BotRoutineStatus>;
  onOpen: (id: string, destination: Destination, prompt?: string) => void;
  onNotify?: (kind: "success" | "info" | "warning" | "error", message: string) => void;
};

function readStoredLastSeen(): string {
  if (typeof window === "undefined") return "";
  try {
    return window.localStorage.getItem(LAST_SEEN_STORAGE_KEY) ?? "";
  } catch {
    return "";
  }
}

function writeStoredLastSeen(value: string) {
  if (typeof window === "undefined" || !value) return;
  try {
    window.localStorage.setItem(LAST_SEEN_STORAGE_KEY, value);
  } catch {
    // Ignore storage quota / privacy mode errors.
  }
}

function isNewerTimestamp(candidate: string, baseline: string): boolean {
  if (!candidate) return false;
  if (!baseline) return true;
  const candMs = Date.parse(candidate);
  const baseMs = Date.parse(baseline);
  if (!Number.isNaN(candMs) && !Number.isNaN(baseMs)) {
    return candMs > baseMs;
  }
  return candidate > baseline;
}

function latestInboxTimestamp(inbox?: Inbox): string {
  if (!inbox) return "";
  let latest = "";
  const consider = (ts?: string | null) => {
    if (ts && isNewerTimestamp(ts, latest)) {
      latest = ts;
    }
  };
  for (const [, brief] of inbox.briefs) {
    consider(brief.created_at);
  }
  for (const [, state] of inbox.initiatives ?? []) {
    consider(state.updated_at);
    for (const proposal of state.proposals) {
      consider(proposal.created_at);
      consider(proposal.outcome?.at);
    }
    for (const accepted of state.accepted) {
      consider(accepted.created_at);
      consider(accepted.outcome?.at);
    }
  }
  return latest;
}

function formatSourceLabel(topic: string): string {
  const normalized = topic.trim().toLowerCase();
  switch (normalized) {
    case "gmail":
      return "Gmail";
    case "calendar":
      return "Calendar";
    case "github":
      return "GitHub";
    case "notion":
      return "Notion";
    case "folder":
      return "Folder";
    case "routines":
      return "Routines";
    case "follow_up":
      return "Follow-up";
    default:
      return topic.trim();
  }
}

function describeAction(action?: ProposedAction | null): string {
  if (!action) return "Save proposal locally";
  const target = action.target?.trim();
  switch (action.kind) {
    case "open_chat":
      return target ? `Open in chat (${target})` : "Open in chat";
    case "draft_gmail_reply":
      return target ? `Prepare Gmail reply draft (${target})` : "Prepare Gmail reply draft";
    case "save_memory_note":
      return target ? `Append note to ${target}` : "Append note to MEMORY.md";
    case "create_deliverable":
      return target ? `Save deliverable (${target})` : "Save deliverable file";
    case "sandbox_check":
      return target ? `Check Linux computer (${target})` : "Check Linux computer";
    default:
      return "Run proposal action";
  }
}

function outcomeStyle(status: ProposalOutcomeStatus): { label: string; style: CSSProperties } {
  switch (status) {
    case "executed":
      return {
        label: "Executed",
        style: { background: "var(--brand-emerald-soft)", color: "var(--brand-emerald-ink)" },
      };
    case "failed":
      return {
        label: "Failed",
        style: { background: "var(--danger-bg)", color: "var(--danger-text)" },
      };
    case "stale":
      return {
        label: "Stale",
        style: { background: "var(--warning-bg)", color: "var(--warning-text)" },
      };
    case "dismissed":
      return {
        label: "Dismissed",
        style: { background: "var(--bg-surface-hover)", color: "var(--text-secondary)" },
      };
  }
}

function OutcomeBadge({ outcome }: { outcome?: ProposalOutcome | null }) {
  if (!outcome) return null;
  const { label, style } = outcomeStyle(outcome.status);
  return (
    <span
      className="inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-medium shrink-0"
      style={style}
      title={outcome.detail || outcome.message}
    >
      {label}
    </span>
  );
}

function SourceBadge({ topic }: { topic: string }) {
  const label = formatSourceLabel(topic);
  if (!label) return null;
  return (
    <span
      className="inline-flex items-center rounded-full px-1.5 py-0.5 text-[10px] font-medium shrink-0"
      style={{ background: "var(--bg-surface-hover)", color: "var(--text-secondary)" }}
    >
      {label}
    </span>
  );
}

function Row({
  title,
  detail,
  badge,
  avatar,
  onClick,
}: {
  title: string;
  detail: ReactNode;
  badge?: ReactNode;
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
              <span className="flex items-center gap-1.5 min-w-0">
                <strong className="truncate">{title}</strong>
                {badge}
              </span>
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
  onOpenChat,
  onNotify,
}: {
  bot: string;
  botLabel: string;
  item: InitiativeProposal;
  onClose: () => void;
  onDecided: () => void;
  onOpenChat: (prompt?: string) => void;
  onNotify?: (kind: "success" | "info" | "warning" | "error", message: string) => void;
}) {
  const [currentItem, setCurrentItem] = useState<InitiativeProposal>(item);
  const [text, setText] = useState(item.proposal);
  const [editedSaved, setEditedSaved] = useState(false);
  const [pending, setPending] = useState(false);
  const [savingEdit, setSavingEdit] = useState(false);
  const [error, setError] = useState("");
  const [outcome, setOutcome] = useState<ProposalOutcome | null>(item.outcome ?? null);

  const hasUnsavedEdit = text.trim() !== currentItem.proposal.trim();
  const sourceLabel = formatSourceLabel(currentItem.topic);
  const isOpenChat = currentItem.action?.kind === "open_chat";
  const digestShort = currentItem.payload_digest_sha256
    ? currentItem.payload_digest_sha256.slice(0, 12)
    : null;

  async function saveEdit() {
    if (!text.trim() || savingEdit || pending) return;
    setSavingEdit(true);
    setError("");
    try {
      const updated = await invoke<InitiativeProposal>("initiative_edit_proposal", {
        bot,
        key: currentItem.key,
        text: text.trim(),
      });
      setCurrentItem(updated);
      setText(updated.proposal);
      setEditedSaved(true);
      setOutcome(updated.outcome ?? null);
      onDecided();
    } catch (err) {
      const msg = formatBackendError(err);
      setError(msg);
      onNotify?.("error", msg);
    } finally {
      setSavingEdit(false);
    }
  }

  async function decide(
    action: Extract<InitiativeAction, "approve" | "approve_edited" | "dismiss" | "mute" | "snooze" | "done">,
    overrideText?: string,
  ) {
    setPending(true);
    setError("");
    try {
      const res = await invoke<InitiativeDecisionResponse>("initiative_decide", {
        bot,
        key: currentItem.key,
        action,
        text:
          overrideText !== undefined
            ? overrideText
            : action === "approve" || action === "approve_edited"
              ? text.trim()
              : "",
        expectedDigest: currentItem.payload_digest_sha256 ?? null,
      });
      onDecided();
      if (res.outcome && (res.outcome.status === "failed" || res.outcome.status === "stale")) {
        setOutcome(res.outcome);
        setError(res.outcome.message || res.message);
        onNotify?.(res.outcome.status === "stale" ? "warning" : "error", res.outcome.message || res.message);
        setPending(false);
        return;
      }
      if (action === "approve" || action === "approve_edited") {
        onNotify?.("success", res.message || "Proposal approved");
        if (res.open_chat_prompt || isOpenChat) {
          onClose();
          onOpenChat(res.open_chat_prompt ?? text.trim());
          return;
        }
      } else if (action === "mute") {
        onNotify?.("info", res.message || `Muted ${sourceLabel || currentItem.topic}`);
      } else if (action === "dismiss") {
        onNotify?.("info", res.message || "Proposal dismissed");
      }
      onClose();
    } catch (err) {
      const msg = formatBackendError(err);
      setError(msg);
      onNotify?.("error", msg);
      setPending(false);
    }
  }

  const approveAction: "approve" | "approve_edited" = editedSaved ? "approve_edited" : "approve";
  const approveLabel = editedSaved
    ? "Approve & Run Edited"
    : isOpenChat
      ? "Open in Chat"
      : "Approve once";

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !pending && !savingEdit) onClose(); }}>
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        <DialogHeader className="min-w-0 pr-6">
          <div className="flex items-center gap-2 flex-wrap">
            <DialogTitle className="break-words">{currentItem.title || "Proposal"}</DialogTitle>
            {sourceLabel && <SourceBadge topic={currentItem.topic} />}
            <OutcomeBadge outcome={outcome} />
          </div>
          <DialogDescription className="break-words">
            {sourceLabel ? `${botLabel} · ${sourceLabel}` : botLabel}
          </DialogDescription>
        </DialogHeader>

        <div
          className="rounded-lg px-3 py-2 text-[12px] space-y-1"
          style={{ background: "var(--bg-sidebar)", color: "var(--text-secondary)" }}
        >
          <div className="flex items-center gap-1.5 font-medium" style={{ color: "var(--text-primary)" }}>
            <ShieldCheck size={13} strokeWidth={1.6} aria-hidden="true" />
            <span>Action: {describeAction(currentItem.action)}</span>
          </div>
          {digestShort && (
            <div className="text-[11px]" style={{ color: "var(--text-muted)" }}>
              Bound digest: <code>{digestShort}…</code>
            </div>
          )}
        </div>

        <label className="field">
          <span className="field__label">Proposal</span>
          <Textarea
            className="min-h-36 max-h-[40vh] overflow-y-auto"
            value={text}
            disabled={pending || savingEdit}
            onChange={(event) => setText(event.target.value)}
          />
          <span className="field__hint">
            {hasUnsavedEdit
              ? "You edited this proposal. Save your edit to update its bound action digest before approving."
              : editedSaved
                ? "Edit saved and action digest updated. Click Approve & Run Edited to execute."
                : "Approve once executes only this bound local action. External sends always require separate approval."}
          </span>
        </label>

        {editedSaved && !hasUnsavedEdit && (
          <div
            className="flex items-center gap-1.5 rounded-lg px-3 py-2 text-[12px]"
            style={{ background: "var(--brand-emerald-soft)", color: "var(--brand-emerald-ink)" }}
            role="status"
          >
            <Check size={13} strokeWidth={1.75} aria-hidden="true" />
            <span>Updated action ready for explicit approval.</span>
          </div>
        )}

        {error && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12.5px] break-words"
            style={{ background: "var(--danger-bg)", color: "var(--danger-text)" }}
          >
            <AlertTriangle size={14} strokeWidth={1.6} className="mt-0.5 shrink-0" aria-hidden="true" />
            <span>{error}</span>
          </div>
        )}

        {(currentItem.source_label || currentItem.reason) && (
          <div
            className="flex flex-wrap items-center justify-between gap-2 rounded-lg px-3 py-2 text-[12px]"
            style={{ background: "var(--bg-sidebar)", color: "var(--text-secondary)" }}
          >
            <span>
              {currentItem.source_label ? <strong style={{ color: "var(--text-primary)" }}>{currentItem.source_label}</strong> : null}
              {currentItem.source_label && currentItem.reason ? " · " : ""}
              {currentItem.reason ?? ""}
            </span>
          </div>
        )}

        <DialogFooter className="flex-wrap">
          <Button
            type="button"
            variant="ghost"
            disabled={pending || savingEdit}
            onClick={() => void decide("snooze", computeSnoozeUntil("2h"))}
          >
            Snooze 2h
          </Button>
          <Button
            type="button"
            variant="ghost"
            disabled={pending || savingEdit}
            onClick={() => void decide("done", "")}
          >
            Done
          </Button>
          {currentItem.topic.trim() && (
            <Button
              type="button"
              variant="ghost"
              disabled={pending || savingEdit}
              onClick={() => void decide("mute")}
            >
              Mute topic
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            disabled={pending || savingEdit}
            onClick={() => void decide("dismiss")}
          >
            Dismiss
          </Button>
          {hasUnsavedEdit ? (
            <Button
              type="button"
              disabled={pending || savingEdit || !text.trim()}
              onClick={() => void saveEdit()}
            >
              {savingEdit ? "Saving edit…" : "Save edit"}
            </Button>
          ) : (
            <Button
              type="button"
              disabled={pending || savingEdit || !text.trim()}
              onClick={() => void decide(approveAction)}
            >
              {isOpenChat && !editedSaved && <MessageSquare size={14} aria-hidden="true" />}
              {pending ? "Running…" : approveLabel}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function ProactiveInbox({ bots, queued, active, routines, onOpen, onNotify }: Props) {
  const [open, setOpen] = useState(false);
  const [inbox, setInbox] = useState<Inbox>();
  const [error, setError] = useState("");
  const [seen, setSeen] = useState<string>(readStoredLastSeen);
  const [review, setReview] = useState<[string, GmailDraft]>();
  const [proposalReview, setProposalReview] = useState<{ bot: string; item: InitiativeProposal }>();
  const [editingReminder, setEditingReminder] = useState<Reminder | null>(null);
  const [editRemTitle, setEditRemTitle] = useState("");
  const [editRemLocal, setEditRemLocal] = useState("");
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

  const latest = latestInboxTimestamp(inbox);
  useEffect(() => {
    if (open && latest && isNewerTimestamp(latest, seen)) {
      setSeen(latest);
      writeStoredLastSeen(latest);
    }
  }, [open, latest, seen]);
  if (!isTauriRuntime()) return null;

  async function decideInline(
    bot: string,
    key: string,
    action: Extract<InitiativeAction, "unmute" | "done" | "snooze">,
    text = "",
  ) {
    const id = `${action}:${bot}:${key}`;
    setBusyKey(id);
    setError("");
    try {
      await invoke<InitiativeDecisionResponse>("initiative_decide", {
        bot,
        key,
        action,
        text,
        expectedDigest: null,
      });
      if (action === "snooze") {
        onNotify?.("info", "Snoozed for 2 hours.");
      } else if (action === "done") {
        onNotify?.("success", "Marked done — won't nudge again.");
      }
      refresh();
    } catch (err) {
      const msg = formatBackendError(err);
      setError(msg);
      onNotify?.("error", msg);
    } finally {
      setBusyKey((current) => (current === id ? null : current));
    }
  }

  async function handleReminderAction(
    rem: Reminder,
    kind: "snooze_15m" | "snooze_1h" | "snooze_tomorrow" | "dismiss" | "done",
  ) {
    const id = `rem:${kind}:${rem.id}`;
    setBusyKey(id);
    setError("");
    try {
      if (kind === "dismiss" || kind === "done") {
        await dismissReminder({ bot: rem.bot_id, id: rem.id, status: kind === "done" ? "done" : "dismissed" });
        onNotify?.("info", kind === "done" ? "Marked done." : `${rem.kind === "follow_up" ? "Follow-up" : "Reminder"} dismissed.`);
      } else {
        const preset =
          kind === "snooze_15m" ? "15m" : kind === "snooze_1h" ? "1h" : "tomorrow_9am";
        await snoozeReminder({
          bot: rem.bot_id,
          id: rem.id,
          until: computeSnoozeUntil(preset),
        });
        onNotify?.("info", `${rem.kind === "follow_up" ? "Follow-up" : "Reminder"} snoozed.`);
      }
      refresh();
    } catch (err) {
      const msg = formatBackendError(err);
      setError(msg);
      onNotify?.("error", msg);
    } finally {
      setBusyKey((current) => (current === id ? null : current));
    }
  }

  async function saveReminderEdit() {
    if (!editingReminder) return;
    const iso = fromDatetimeLocalValue(editRemLocal);
    if (!editRemTitle.trim() || !iso) {
      setError("Enter reminder text and a valid date/time.");
      return;
    }
    const id = `rem:edit:${editingReminder.id}`;
    setBusyKey(id);
    setError("");
    try {
      await updateReminder({
        bot: editingReminder.bot_id,
        id: editingReminder.id,
        title: editRemTitle.trim(),
        dueAt: iso,
      });
      setEditingReminder(null);
      onNotify?.("success", "Reminder updated.");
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
  const reminders = inbox?.reminders ?? [];
  const count = currentApprovals.length + Number(Boolean(github))
    + (inbox?.gmail_drafts.length ?? 0) + (inbox?.gmail_issues.length ?? 0)
    + initiativeProposals.length
    + reminders.filter((r) => r.status === "delivered").length;
  const hasNew = !open && isNewerTimestamp(latest, seen);
  const hasInitiatives = initiativeBriefs.length > 0 || initiativeAccepted.length > 0 || initiativeMuted.length > 0;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip>
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            <button type="button" className={`rail-btn ${open ? "rail-btn--active" : ""}`}
              aria-label={`Inbox${count ? `, ${count} awaiting review` : hasNew ? ", new check-in" : ""}`}>
              <InboxIcon size={18} aria-hidden="true" />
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
            <RefreshCw size={14} aria-hidden="true" />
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
                badge={<SourceBadge topic="github" />}
                avatar={botInfo(github.bot_id)}
                onClick={() => onOpen(github.bot_id, "review")} />}
              {inbox?.gmail_drafts.map(([id, draft]) => (
                <Row key={`${id}:${draft.account}:${draft.message}`} title={draft.subject}
                  detail={`${botName(id)} · ${draft.can_send ? "Ready to send" : "Reply draft"} · ${draft.from}`}
                  badge={<SourceBadge topic="gmail" />}
                  avatar={botInfo(id)}
                  onClick={() => setReview([id, draft])} />
              ))}
              {inbox?.gmail_issues.map(([id, issue]) => (
                <Row key={`gmail-error:${id}`} title={`${botName(id)} · Gmail watcher`}
                  detail={issue} badge={<SourceBadge topic="gmail" />} avatar={botInfo(id)} onClick={() => onOpen(id, "routines")} />
              ))}
              {initiativeProposals.map(({ bot, item }) => {
                const src = formatSourceLabel(item.topic);
                const dest = sourceRefDestination(item.source_ref);
                return (
                  <li key={`proposal:${bot}:${item.key}`} className="proactive-inbox__card">
                    <div className="proactive-inbox__card-head">
                      <button
                        type="button"
                        className="appearance-none border-0 bg-transparent p-0 text-left flex items-center gap-2 min-w-0 flex-1 cursor-pointer"
                        onClick={() => setProposalReview({ bot, item })}
                      >
                        <BotAvatar avatarId={botInfo(bot).avatarId} name={botInfo(bot).name} size="xs" animated={false} decorative />
                        <div className="proactive-inbox__card-meta min-w-0">
                          <div className="flex items-center gap-1.5 flex-wrap">
                            <strong className="truncate">{item.title || "Proposal"}</strong>
                            {src && <SourceBadge topic={item.topic} />}
                            <OutcomeBadge outcome={item.outcome} />
                          </div>
                          <small>
                            {botName(bot)} · {item.reason || describeAction(item.action)}
                          </small>
                        </div>
                      </button>
                      <div className="flex items-center gap-1 shrink-0">
                        <Button
                          type="button"
                          size="xs"
                          variant="ghost"
                          disabled={busyKey === `snooze:${bot}:${item.key}`}
                          onClick={() => void decideInline(bot, item.key, "snooze", computeSnoozeUntil("2h"))}
                        >
                          Snooze
                        </Button>
                        <Button
                          type="button"
                          size="xs"
                          variant="secondary"
                          disabled={busyKey === `done:${bot}:${item.key}`}
                          onClick={() => void decideInline(bot, item.key, "done")}
                        >
                          Done
                        </Button>
                      </div>
                    </div>
                    {item.source_label && (
                      <div className="mt-1 flex items-center justify-between gap-2 text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                        <PopoverClose asChild>
                          <Button
                            type="button"
                            size="xs"
                            variant="ghost"
                            className="h-auto px-1.5 py-0.5 text-[11.5px] font-normal max-w-[70%] truncate"
                            onClick={() => onOpen(bot, dest)}
                          >
                            Source: {item.source_label}
                          </Button>
                        </PopoverClose>
                        <Button
                          type="button"
                          size="xs"
                          variant="ghost"
                          onClick={() => setProposalReview({ bot, item })}
                        >
                          Review
                        </Button>
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>}
          {reminders.length > 0 && <section aria-label="Reminders & follow-ups">
            <h3>Reminders &amp; follow-ups</h3>
            <ul className="proactive-inbox__list">
              {reminders.map((rem) => {
                const isFollowUp = rem.kind === "follow_up";
                return (
                <li key={`rem:${rem.id}`} className="proactive-inbox__card">
                  <div className="proactive-inbox__card-head">
                    <div className="proactive-inbox__card-brand min-w-0">
                      <Clock size={14} className="mt-0.5 shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
                      <div className="proactive-inbox__card-meta min-w-0">
                        <div className="flex items-center gap-1.5 flex-wrap">
                          <strong className="truncate">{rem.title}</strong>
                          <span
                            className="inline-flex items-center rounded-full px-1.5 py-0.5 text-[10px] font-medium"
                            style={{
                              background: isFollowUp ? "var(--brand-emerald-soft)" : "var(--bg-surface-hover)",
                              color: isFollowUp ? "var(--brand-emerald-ink)" : "var(--text-secondary)",
                            }}
                          >
                            {isFollowUp ? "Follow-up" : "Reminder"}
                          </span>
                        </div>
                        <small>
                          {botName(rem.bot_id)} · {formatLocalDateTime(rem.due_at)} ({rem.timezone_label})
                          {rem.status === "delivered" ? " · Due" : rem.status === "snoozed" ? " · Snoozed" : " · Scheduled"}
                        </small>
                      </div>
                    </div>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          size="icon-xs"
                          variant="ghost"
                          disabled={Boolean(busyKey)}
                          aria-label={`More actions for ${rem.title}`}
                        >
                          <MoreHorizontal size={14} aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem
                          onSelect={() => {
                            setOpen(false);
                            onOpen(rem.bot_id, "chat");
                          }}
                        >
                          Open chat
                        </DropdownMenuItem>
                        <DropdownMenuItem
                          onSelect={() => {
                            setEditingReminder(rem);
                            setEditRemTitle(rem.title);
                            setEditRemLocal(toDatetimeLocalValue(rem.due_at));
                          }}
                        >
                          Edit reminder
                        </DropdownMenuItem>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem
                          variant="destructive"
                          onSelect={() => void handleReminderAction(rem, "dismiss")}
                        >
                          Dismiss
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                  <div className="mt-2 flex items-center gap-1.5">
                    <Button
                      type="button"
                      size="xs"
                      variant="secondary"
                      disabled={Boolean(busyKey)}
                      onClick={() => void handleReminderAction(rem, "done")}
                    >
                      Done
                    </Button>
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          type="button"
                          size="xs"
                          variant="ghost"
                          disabled={Boolean(busyKey)}
                        >
                          <span>Snooze</span>
                          <ChevronDown size={12} className="opacity-70" aria-hidden="true" />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent align="start">
                        <DropdownMenuItem onSelect={() => void handleReminderAction(rem, "snooze_15m")}>
                          +15 minutes
                        </DropdownMenuItem>
                        <DropdownMenuItem onSelect={() => void handleReminderAction(rem, "snooze_1h")}>
                          +1 hour
                        </DropdownMenuItem>
                        <DropdownMenuItem onSelect={() => void handleReminderAction(rem, "snooze_tomorrow")}>
                          Tomorrow morning
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </div>
                </li>
                );
              })}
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
                const src = formatSourceLabel(item.topic);
                return (
                  <li key={id} className="proactive-inbox__card">
                    <div className="proactive-inbox__card-head">
                      <div className="proactive-inbox__card-brand min-w-0">
                        <BotAvatar avatarId={info.avatarId} name={info.name} size="xs" animated={false} decorative />
                        <div className="proactive-inbox__card-meta min-w-0">
                          <div className="flex items-center gap-1.5 flex-wrap">
                            <strong className="truncate">{item.title || "Saved proposal"}</strong>
                            {src && <SourceBadge topic={item.topic} />}
                            <OutcomeBadge outcome={item.outcome} />
                          </div>
                          <small>{info.name} · {describeAction(item.action)}</small>
                        </div>
                      </div>
                      <div className="flex items-center gap-1 shrink-0">
                        {item.action?.kind === "open_chat" && (
                          <PopoverClose asChild>
                            <Button
                              type="button"
                              size="xs"
                              variant="ghost"
                              onClick={() => onOpen(bot, "chat", item.proposal)}
                            >
                              Chat
                            </Button>
                          </PopoverClose>
                        )}
                        <Button type="button" size="xs" variant="secondary"
                          disabled={busyKey === id}
                          onClick={() => void decideInline(bot, item.key, "done")}>
                          Done
                        </Button>
                      </div>
                    </div>
                    <p className="proactive-inbox__text">{item.proposal}</p>
                    {item.outcome?.message && (
                      <p className="text-[11.5px] mt-1" style={{ color: "var(--text-muted)" }}>
                        {item.outcome.message}
                      </p>
                    )}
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
                      <strong>{formatSourceLabel(topic)}</strong>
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
          {inbox && !inbox.any_initiative_enabled && (count > 0 || hasInitiatives || reminders.length > 0 || inbox.briefs.length > 0 || recent.length > 0) && (
            <p className="proactive-inbox__feedback" role="status">
              Automatic suggestions are off — turn on Teammate initiative in a bot’s Routines tab.
            </p>
          )}
          {inbox && !count && !hasInitiatives && !reminders.length && !inbox.briefs.length && !recent.length && !inbox.unavailable.length && (
            <div className="proactive-inbox__empty">
              <InboxIcon size={18} aria-hidden="true" />
              <p>
                {inbox.any_enabled
                  ? "You’re caught up. No new items right now — click Check now in Daily check-in to refresh."
                  : "You’re caught up. Turn on Daily check-in in a bot’s Routines tab to get its daily brief."}
              </p>
            </div>
          )}
        </div>
      </PopoverContent>
      {editingReminder && (
        <Dialog open onOpenChange={(isOpen) => !isOpen && setEditingReminder(null)}>
          <DialogContent className="sm:max-w-[420px]">
            <DialogHeader>
              <DialogTitle>Edit reminder</DialogTitle>
              <DialogDescription>
                Update the reminder text and exact local date and time.
              </DialogDescription>
            </DialogHeader>
            <div className="space-y-3">
              <label className="block space-y-1">
                <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                  Reminder
                </span>
                <Input
                  value={editRemTitle}
                  onChange={(e) => setEditRemTitle(e.target.value)}
                  placeholder="What should I remind you about?"
                />
              </label>
              <label className="block space-y-1">
                <span className="text-[12px] font-medium" style={{ color: "var(--text-secondary)" }}>
                  Local date &amp; time
                </span>
                <Input
                  type="datetime-local"
                  value={editRemLocal}
                  onChange={(e) => setEditRemLocal(e.target.value)}
                />
              </label>
            </div>
            <DialogFooter>
              <Button type="button" variant="ghost" onClick={() => setEditingReminder(null)}>
                Cancel
              </Button>
              <Button type="button" disabled={Boolean(busyKey)} onClick={() => void saveReminderEdit()}>
                Save reminder
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      )}
      {review && (
        <GmailDraftReview
          bot={review[0]}
          draft={review[1]}
          onClose={() => setReview(undefined)}
          onUpdated={refresh}
        />
      )}
      {proposalReview && (
        <ProposalReview
          key={`${proposalReview.bot}:${proposalReview.item.key}`}
          bot={proposalReview.bot}
          botLabel={botName(proposalReview.bot)}
          item={proposalReview.item}
          onClose={() => setProposalReview(undefined)}
          onDecided={refresh}
          onOpenChat={(prompt) => onOpen(proposalReview.bot, "chat", prompt)}
          onNotify={onNotify}
        />
      )}
    </Popover>
  );
}
