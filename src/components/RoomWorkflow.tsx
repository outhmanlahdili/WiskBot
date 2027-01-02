import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  formatBackendError,
  isTauriRuntime,
  roomWorkflow,
  type RoomRun,
  type WorkflowControl,
} from "@/api/bots";
import type { BotSummary } from "@/types/bot";
import { Play, ShieldCheck } from "./icons";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog";
import { Textarea } from "./ui/textarea";

interface Props {
  roomId: string;
  members: BotSummary[];
  streaming: boolean;
  approval?: string;
}

export function RoomWorkflow({ roomId, members, streaming, approval }: Props) {
  const [run, setRun] = useState<RoomRun | null>(null);
  const [open, setOpen] = useState(false);
  const [order, setOrder] = useState<string[]>([]);
  const [task, setTask] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const version = useRef(0);
  const key = run && run.id + "_" + run.current;
  const active =
    run && ["queued", "running", "waiting_approval", "paused"].includes(run.status);
  const interrupted = run?.status === "interrupted";

  const update = useCallback(
    async (control: WorkflowControl, expected?: string) => {
      const request = ++version.current;
      try {
        const next = await roomWorkflow(roomId, control, expected);
        if (version.current === request) {
          setRun(next);
          setError("");
        }
        return true;
      } catch (err) {
        if (version.current === request) setError(formatBackendError(err));
        return false;
      }
    },
    [roomId],
  );

  // Pure view & control layer: Rust's Scheduler owns autonomous workflow dispatch.
  // Always reload authoritative persisted state on mount, room switch, approval change,
  // focus/visibility return, and backend `workflow-state-changed` events.
  useEffect(() => {
    void update({ action: "read" });
  }, [update, streaming, approval]);

  useEffect(() => {
    const onRefresh = () => {
      if (document.visibilityState === "visible") {
        void update({ action: "read" });
      }
    };
    window.addEventListener("focus", onRefresh);
    document.addEventListener("visibilitychange", onRefresh);
    if (!isTauriRuntime()) {
      return () => {
        window.removeEventListener("focus", onRefresh);
        document.removeEventListener("visibilitychange", onRefresh);
      };
    }
    const unlisten = listen<string>("workflow-state-changed", ({ payload }) => {
      if (!payload || payload === roomId) {
        void update({ action: "read" });
      }
    });
    return () => {
      window.removeEventListener("focus", onRefresh);
      document.removeEventListener("visibilitychange", onRefresh);
      void unlisten.then((stop) => stop());
    };
  }, [roomId, update]);

  async function change(control: WorkflowControl) {
    setBusy(true);
    if ((await update(control, key ?? undefined)) && control.action === "start") {
      setOpen(false);
      setOrder([]);
      setTask("");
    }
    setBusy(false);
  }

  const statusLabel =
    run?.status === "waiting_approval"
      ? "Awaiting approval"
      : run && run.status.charAt(0).toUpperCase() + run.status.slice(1).replace("_", " ");
  const paused = run?.status === "paused" || run?.pause_after;
  const missingDeliverables =
    run?.steps?.flatMap((s) => s.missing_deliverables ?? []) ?? [];
  const missingNote =
    missingDeliverables.length > 0
      ? `Missing file(s): ${Array.from(new Set(missingDeliverables)).join(", ")}`
      : null;

  return (
    <div className="room-workflow">
      {run && <Play size={14} aria-hidden="true" />}
      {run && (
        <div
          className="room-workflow__progress"
          role="status"
          tabIndex={0}
          title={[run.task, run.members.join(" → "), run.error, missingNote]
            .filter(Boolean)
            .join("\n")}
        >
          <strong>
            {statusLabel}
            {run.pause_after && active ? " · pausing after reply" : ""}
          </strong>
          {" · "}
          {Math.min(run.current + 1, run.members.length)}/{run.members.length} ·{" "}
          {run.members.map((id, i) => (
            <span
              key={id}
              aria-current={active && i === run.current ? "step" : undefined}
            >
              {i > 0 && " → "}@{id}
            </span>
          ))}
          {run.error && " · " + run.error}
          {!run.error && missingNote && " · " + missingNote}
        </div>
      )}
      {error && !open && (
        <button
          type="button"
          className="appearance-none border-0 bg-transparent p-0 text-current underline cursor-pointer"
          onClick={() => void update({ action: "read" })}
        >
          {error} · Refresh
        </button>
      )}
      {active ? (
        <>
          <Button
            size="sm"
            variant="ghost"
            disabled={busy}
            onClick={() => change({ action: "cancel" })}
          >
            Cancel
          </Button>
          {run?.status !== "waiting_approval" && (
            <Button
              size="sm"
              variant="default"
              disabled={busy}
              onClick={() => change({ action: paused ? "resume" : "pause" })}
            >
              {run?.pause_after && active
                ? "Pausing…"
                : paused
                  ? "Resume"
                  : "Pause"}
            </Button>
          )}
        </>
      ) : (
        <Dialog open={open} onOpenChange={setOpen}>
          {interrupted && (
            <Button
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => change({ action: "cancel" })}
            >
              Dismiss
            </Button>
          )}
          <Button
            size="sm"
            variant="ghost"
            disabled={streaming || busy}
            onClick={() => setOpen(true)}
          >
            <Play size={14} /> Workflow
          </Button>
          <DialogContent className="room-dialog">
            <DialogHeader>
              <DialogTitle>Run a room workflow</DialogTitle>
              <DialogDescription>
                Choose 2–8 bots in order (local or cloud/BYOK). Steps run autonomously in the background using shared room history.
              </DialogDescription>
            </DialogHeader>
            <div className="safety-strip" role="note">
              <ShieldCheck size={14} strokeWidth={1.5} aria-hidden="true" />
              <span>
                Room isolation: bots see only this room&apos;s messages — never private MEMORY.md or personal connectors — and every tool action asks for approval separately.
              </span>
            </div>
            <form
              onSubmit={(event) => {
                event.preventDefault();
                void change({ action: "start", members: order, task: task.trim() });
              }}
            >
              <label className="field">
                Task
                <Textarea
                  required
                  value={task}
                  onChange={(e) => setTask(e.target.value)}
                />
              </label>
              <fieldset>
                <legend>Members · {order.length}/8 steps</legend>
                {members.length < 2 ? (
                  <p className="field__hint">
                    At least 2 active bots are required. Edit this room in the sidebar to add or repair members.
                  </p>
                ) : (
                  <div className="room-picker">
                    {members.map(({ id, name }) => (
                      <label key={id}>
                        {name} <small>@{id}</small>
                        <Checkbox
                          checked={order.includes(id)}
                          disabled={order.length === 8 && !order.includes(id)}
                          onCheckedChange={(val) => {
                            const isChecked = val === true;
                            setOrder((prev) =>
                              isChecked
                                ? prev.includes(id)
                                  ? prev
                                  : [...prev, id]
                                : prev.filter((x) => x !== id),
                            );
                          }}
                        />
                      </label>
                    ))}
                  </div>
                )}
              </fieldset>
              <strong>{order.map((id) => "@" + id).join(" → ")}</strong>
              {error && <p role="alert">{error}</p>}
              <div className="room-dialog__actions">
                <Button
                  type="submit"
                  disabled={busy || streaming || order.length < 2 || !task.trim()}
                >
                  Approve &amp; run
                </Button>
              </div>
            </form>
          </DialogContent>
        </Dialog>
      )}
    </div>
  );
}
