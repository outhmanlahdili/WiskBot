import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  createReminder,
  dismissReminder,
  formatBackendError,
  isTauriRuntime,
  listReminders,
  snoozeReminder,
  updateReminder,
} from "../api/bots";
import {
  computeSnoozeUntil,
  formatLocalDateTime,
  fromDatetimeLocalValue,
  toDatetimeLocalValue,
} from "../lib/proactiveHelpers";
import type { Reminder, ReminderParseResult } from "../types/bot";
import { Clock, MoreHorizontal, X } from "./icons";
import { Button } from "./ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { Input } from "./ui/input";

interface ReminderConfirmCardProps {
  botId: string;
  originalText: string;
  parsed: Exclude<ReminderParseResult, { kind: "none" }>;
  onSaved: (remainingDraft: string) => void;
  onCancel: () => void;
  onSendAsChat: (text: string) => void;
}

export function ReminderConfirmCard({
  botId,
  originalText,
  parsed,
  onSaved,
  onCancel,
  onSendAsChat,
}: ReminderConfirmCardProps) {
  const initialIso =
    parsed.kind === "resolved"
      ? parsed.candidate.due_at
      : parsed.options[0]?.due_at ?? computeSnoozeUntil("1h");
  const [title, setTitle] = useState(parsed.title);
  const [editing, setEditing] = useState(false);
  const [localInput, setLocalInput] = useState(() => toDatetimeLocalValue(initialIso));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const isFollowUp = parsed.item_kind === "follow_up";
  const noun = isFollowUp ? "follow-up" : "reminder";
  const Noun = isFollowUp ? "Follow-up" : "Reminder";

  async function save(dueIso: string) {
    if (!title.trim()) {
      setError(`${Noun} text cannot be empty.`);
      return;
    }
    setBusy(true);
    setError("");
    try {
      await createReminder({
        bot: botId,
        title: title.trim(),
        dueAt: dueIso,
        kind: parsed.item_kind,
        sourceText: parsed.matched_text ?? originalText,
      });
      onSaved(parsed.remaining_draft ?? "");
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div
      className="mb-2 rounded-xl border border-[var(--border-subtle)] px-3.5 py-2.5 text-[12.5px] space-y-2"
      style={{
        background: "var(--bg-surface)",
        color: "var(--text-primary)",
      }}
      role="region"
      aria-label="Confirm reminder"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-start gap-2 min-w-0">
          <Clock size={14} className="mt-0.5 shrink-0" aria-hidden="true" />
          <div className="min-w-0 space-y-0.5">
            {parsed.kind === "resolved" ? (
              <>
                <div className="font-medium truncate">Save {noun}: {title}</div>
                <div className="text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
                  {parsed.candidate.label} · local desktop, saved to Inbox
                </div>
              </>
            ) : (
              <>
                <div className="font-medium">{parsed.question}</div>
                <div className="text-[11.5px]" style={{ color: "var(--text-secondary)" }}>
                  {Noun}: {title}
                </div>
              </>
            )}
            {parsed.remaining_draft && (
              <div className="text-[11.5px]" style={{ color: "var(--text-muted)" }}>
                The rest of your message stays in the composer to send separately.
              </div>
            )}
          </div>
        </div>
        <Button
          type="button"
          size="icon-xs"
          variant="ghost"
          aria-label="Cancel reminder"
          onClick={onCancel}
        >
          <X size={12} aria-hidden="true" />
        </Button>
      </div>

      {editing && (
        <div className="flex flex-wrap items-center gap-2">
          <Input
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            placeholder="Reminder text"
            className="flex-1 min-w-[160px] h-8 text-[12px]"
          />
          <Input
            type="datetime-local"
            value={localInput}
            onChange={(e) => setLocalInput(e.target.value)}
            className="h-8 text-[12px]"
          />
          <Button
            type="button"
            size="xs"
            disabled={busy}
            onClick={() => {
              const iso = fromDatetimeLocalValue(localInput);
              if (!iso) {
                setError("Choose a valid date and time.");
                return;
              }
              void save(iso);
            }}
          >
            Save
          </Button>
        </div>
      )}

      {!editing && (
        <div className="flex flex-wrap items-center gap-1.5">
          {parsed.kind === "resolved" ? (
            <Button
              type="button"
              size="xs"
              disabled={busy}
              onClick={() => void save(parsed.candidate.due_at)}
            >
              {busy ? "Saving…" : `Save ${noun}`}
            </Button>
          ) : (
            parsed.options.map((opt) => (
              <Button
                key={opt.due_at}
                type="button"
                size="xs"
                variant="secondary"
                disabled={busy}
                onClick={() => void save(opt.due_at)}
              >
                {opt.label}
              </Button>
            ))
          )}
          <Button
            type="button"
            size="xs"
            variant="ghost"
            disabled={busy}
            onClick={() => setEditing(true)}
          >
            Edit time
          </Button>
          <Button
            type="button"
            size="xs"
            variant="ghost"
            disabled={busy}
            onClick={() => onSendAsChat(originalText)}
          >
            Send as chat
          </Button>
        </div>
      )}

      {error && (
        <div className="text-[11.5px]" style={{ color: "var(--danger-text)" }} role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

export function ActiveRemindersBar({ botId }: { botId: string }) {
  const [items, setItems] = useState<Reminder[]>([]);
  const [editing, setEditing] = useState<Reminder | null>(null);
  const [editTitle, setEditTitle] = useState("");
  const [editLocal, setEditLocal] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const list = await listReminders(botId);
      setItems(
        list.filter(
          (r) => r.status === "scheduled" || r.status === "snoozed" || r.status === "delivered",
        ),
      );
    } catch {
      // Keep chat composer clean on transient errors.
    }
  }, [botId]);

  useEffect(() => {
    void load();
    if (!isTauriRuntime()) return;
    const sub = listen("proactive-inbox-changed", () => void load());
    return () => {
      void sub.then((u) => u());
    };
  }, [load]);

  if (items.length === 0) return null;

  return (
    <div className="mb-2 space-y-1.5" role="region" aria-label="Active reminders">
      {items.slice(0, 3).map((r) => (
        <div
          key={r.id}
          className="rounded-xl border border-[var(--border-subtle)] px-3 py-2 text-[12px]"
          style={{
            background: "var(--bg-surface)",
            color: "var(--text-primary)",
          }}
        >
          {editing?.id === r.id ? (
            <div className="flex flex-wrap items-center gap-1.5">
              <Input
                value={editTitle}
                onChange={(e) => setEditTitle(e.target.value)}
                className="flex-1 min-w-[140px] h-7 text-[12px]"
              />
              <Input
                type="datetime-local"
                value={editLocal}
                onChange={(e) => setEditLocal(e.target.value)}
                className="h-7 text-[12px]"
              />
              <Button
                type="button"
                size="xs"
                disabled={busyId === r.id}
                onClick={async () => {
                  const iso = fromDatetimeLocalValue(editLocal);
                  if (!iso || !editTitle.trim()) return;
                  setBusyId(r.id);
                  try {
                    await updateReminder({ bot: r.bot_id, id: r.id, title: editTitle.trim(), dueAt: iso });
                    setEditing(null);
                    void load();
                  } finally {
                    setBusyId(null);
                  }
                }}
              >
                Save
              </Button>
              <Button type="button" size="xs" variant="ghost" onClick={() => setEditing(null)}>
                Cancel
              </Button>
            </div>
          ) : (
            <div className="flex items-center justify-between gap-2.5">
              <div className="flex items-center gap-2 min-w-0 flex-1">
                <Clock size={13} className="shrink-0 opacity-65" aria-hidden="true" />
                <span
                  className="shrink-0 text-[10.5px] font-medium px-1.5 py-0.5 rounded-md"
                  style={{
                    background: r.kind === "follow_up" ? "var(--brand-emerald-soft)" : "var(--bg-surface-hover)",
                    color: r.kind === "follow_up" ? "var(--brand-emerald-ink)" : "var(--text-secondary)",
                  }}
                >
                  {r.kind === "follow_up" ? "Follow-up" : "Reminder"}
                </span>
                <span className="truncate font-medium min-w-0">{r.title}</span>
                <span className="shrink-0 text-[11px] whitespace-nowrap" style={{ color: "var(--text-muted)" }}>
                  {formatLocalDateTime(r.due_at)} ({r.timezone_label})
                  {r.status === "delivered" ? " · Due" : r.status === "snoozed" ? " · Snoozed" : ""}
                </span>
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <Button
                  type="button"
                  size="xs"
                  variant="secondary"
                  disabled={busyId === r.id}
                  onClick={async () => {
                    setBusyId(r.id);
                    try {
                      await dismissReminder({ bot: r.bot_id, id: r.id, status: "done" });
                      void load();
                    } finally {
                      setBusyId(null);
                    }
                  }}
                >
                  Done
                </Button>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      size="icon-xs"
                      variant="ghost"
                      disabled={busyId === r.id}
                      aria-label={`More actions for ${r.title}`}
                    >
                      <MoreHorizontal size={14} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem
                      onSelect={async () => {
                        setBusyId(r.id);
                        try {
                          await snoozeReminder({
                            bot: r.bot_id,
                            id: r.id,
                            until: computeSnoozeUntil("1h"),
                          });
                          void load();
                        } finally {
                          setBusyId(null);
                        }
                      }}
                    >
                      Snooze 1h
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onSelect={() => {
                        setEditing(r);
                        setEditTitle(r.title);
                        setEditLocal(toDatetimeLocalValue(r.due_at));
                      }}
                    >
                      Edit
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem
                      variant="destructive"
                      onSelect={async () => {
                        setBusyId(r.id);
                        try {
                          await dismissReminder({ bot: r.bot_id, id: r.id, status: "dismissed" });
                          void load();
                        } finally {
                          setBusyId(null);
                        }
                      }}
                    >
                      Dismiss
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
