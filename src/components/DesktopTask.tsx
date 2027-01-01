import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button-clean";
import { Switch } from "@/components/ui/switch-clean";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import type { ApprovalDecision } from "../types/bot";
import { Dialog, DialogContent, DialogTitle } from "@/components/ui/dialog";
import { ApprovalCard } from "./ApprovalCard";

type Window = { handle: number; pid: number; title: string };
type Action =
  | { kind: "click"; x: number; y: number }
  | { kind: "scroll"; x: number; y: number; ticks: number }
  | { kind: "type"; text: string };

type Pending = { action: Action; window: Window; frame: string; width: number; height: number; session: string };
type Run = {
  id: string;
  revision: number;
  goal: string;
  status: "running" | "waiting_approval" | "executing" | "paused" | "completed" | "cancelled";
  pending: Pending | null;
  target: [Window, string];
  steps: string[];
  message: string;
};
type View = { enabled: boolean; run: Run | null; screenshot: string | null };

const viewChanged = "wiskbot-computer-view";

const control = (bot: string, request: object) =>
  invoke<View>("computer_task_control", { bot, request });

export function ComputerProposal({ bot, goal }: { bot: string; goal: string }) {
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <Button variant="secondary" onClick={() => setOpen(true)}>Review on this PC</Button>
      <DialogContent className="max-h-[85vh] overflow-y-auto" aria-describedby={undefined}>
        <DialogTitle>Review computer task</DialogTitle>
        <p className="break-words">{goal}</p>
        <DesktopTask bot={bot} available initialGoal={goal} />
      </DialogContent>
    </Dialog>
  );
}

export function DesktopTask({ bot, available, initialGoal = "" }: { bot: string; available: boolean; initialGoal?: string }) {
  const [view, setView] = useState<View>();
  const [goal, setGoal] = useState(initialGoal);
  const [visionModel, setVisionModel] = useState(() =>
    localStorage.getItem(`computer-vision:${bot}`) ?? "gemma3:4b"
  );
  const [windows, setWindows] = useState<Window[]>([]);
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const requestNumber = useRef(0);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    const sync = (event: Event) => {
      const detail = (event as CustomEvent<{ bot: string; view: View }>).detail;
      if (detail.bot !== bot) return;
      setView(detail.view);
    };
    window.addEventListener(viewChanged, sync);
    control(bot, { control: "read" }).then((next) => {
      if (active) setView((previous) => previous ?? next);
    }).catch((err) => {
      if (active) setError(formatBackendError(err));
    });
    return () => {
      window.removeEventListener(viewChanged, sync);
      active = false;
      requestNumber.current += 1;
    };
  }, [bot]);

  if (!isTauriRuntime()) return null;

  const run = view?.run;
  const active = run && run.status !== "completed" && run.status !== "cancelled";
  const pending = run?.pending;

  function publish(view: View) {
    window.dispatchEvent(new CustomEvent(viewChanged, { detail: { bot, view } }));
  }

  async function advance(next: View, request: number) {
    if (next.run?.status !== "running" || request !== requestNumber.current) return;
    const { id, revision } = next.run;
    localStorage.setItem(`computer-vision:${bot}`, visionModel.trim());
    const result = await invoke<View>("computer_task_advance", { bot, id, revision, visionModel: visionModel.trim() || null });
    if (request === requestNumber.current) publish(result);
  }

  async function perform(op: () => Promise<View>, keepGoing = false) {
    const request = ++requestNumber.current;
    setBusy(true);
    setError("");
    try {
      const next = await op();
      if (request !== requestNumber.current) return;
      publish(next);
      if (keepGoing) await advance(next, request);
    } catch (err) {
      if (request === requestNumber.current) setError(formatBackendError(err));
    } finally {
      if (request === requestNumber.current) setBusy(false);
    }
  }

  async function decide(_id: string, _bot: string, decision: ApprovalDecision) {
    if (!run || !pending) return;
    await perform(() => invoke<View>("computer_task_decide", {
      bot, id: run.id, revision: run.revision, reviewed: pending, decision,
    }), decision === "approve_once");
  }

  async function listWindows() {
    try {
      setSelected("");
      setWindows(await invoke<Window[]>("computer_windows"));
    } catch (err) {
      setError(formatBackendError(err));
    }
  }

  const action = pending?.action;
  const preview = action?.kind === "type"
    ? JSON.stringify(action.text)
    : action
      ? `${action.kind === "click" ? "Click" : `Scroll ${action.ticks} ticks`} at (${action.x}, ${action.y})`
      : "";

  return (
    <div
      className="inspector-block jx-face"
      style={{
        borderRadius: 20,
        background: "var(--faint)",
        boxShadow: "var(--hairline-inset)",
        padding: 14,
      }}
    >
      <div className="inspector-block__heading flex items-center justify-between gap-2">
        <span style={{ fontWeight: 600, letterSpacing: "-0.02em", color: "var(--ink)" }}>
          Windows Computer Use
        </span>
        <Switch
          aria-label="Windows Computer Use"
          checked={view?.enabled ?? false}
          disabled={!view || (!available && !view.enabled)}
          onChange={(event) => {
            const enabled = event.target.checked;
            void perform(() => control(bot, { control: "enable", enabled }));
          }}
        />
      </div>
      {view?.enabled && (
        <div className="grid gap-3">
          <p className="bot-computer__notes">
            Select a window on this PC. Review each input before it runs.
          </p>
          <label className="grid gap-1.5 text-[12.5px] font-medium" style={{ color: "var(--sub)" }}>
            <span>Local Ollama vision model</span>
            <input
              className="rounded-full border-0 px-3.5 py-2 text-[13px] font-medium jx-mono outline-none focus-visible:ring-2 focus-visible:ring-[var(--action)]"
              style={{
                background: "var(--paper)",
                color: "var(--ink)",
                boxShadow: "var(--hairline-inset)",
                fontFamily: "var(--font-mono)",
              }}
              value={visionModel}
              disabled={busy || (!!pending && !!view.screenshot)}
              onChange={(event) => setVisionModel(event.target.value)}
              placeholder="Use this bot's local model"
            />
          </label>
          {!active && (
            <>
              <div className="flex flex-wrap gap-2">
                <select
                  className="min-w-0 flex-1 rounded-full border-0 px-3.5 py-2 text-[13px] font-medium outline-none focus-visible:ring-2 focus-visible:ring-[var(--action)]"
                  style={{
                    background: "var(--paper)",
                    color: "var(--ink)",
                    boxShadow: "var(--hairline-inset)",
                  }}
                  aria-label="Target window"
                  value={selected}
                  onChange={(event) => setSelected(event.target.value)}
                >
                  <option value="">Choose a window</option>
                  {windows.map((window) => (
                    <option key={window.handle} value={String(window.handle)}>{window.title}</option>
                  ))}
                </select>
                <Button variant="secondary" className="jelly-pressable rounded-full" onClick={() => void listWindows()}>
                  Find windows
                </Button>
              </div>
              <textarea
                className="rounded-[16px] border-0 p-3 text-[13px] font-medium outline-none focus-visible:ring-2 focus-visible:ring-[var(--action)]"
                style={{
                  background: "var(--paper)",
                  color: "var(--ink)",
                  boxShadow: "var(--hairline-inset)",
                }}
                aria-label="Computer task goal"
                placeholder="What should the bot do in this window?"
                value={goal}
                onChange={(event) => setGoal(event.target.value)}
                maxLength={4000}
              />
              <Button
                className="jelly-pressable rounded-full"
                style={{ background: "var(--action)", color: "var(--action-ink, #ffffff)", fontWeight: 600 }}
                disabled={busy || !goal.trim() || !selected || !available}
                onClick={() => {
                  const window = windows.find((item) => String(item.handle) === selected);
                  if (window) void perform(() => control(bot, { control: "start", goal, window }), true);
                }}
              >
                Start task
              </Button>
            </>
          )}
          {run && (
            <>
              <p className="break-words font-medium" style={{ color: "var(--ink)" }}>{run.goal}</p>
              <p role="status" className="bot-computer__notes">
                {run.status === "completed" && "Vision model observation · "}
                {busy && run.status === "running" ? "Inspecting the window…" : run.message}
              </p>
              {run.steps.length > 0 && (
                <details
                  className="rounded-[14px] px-3 py-2"
                  style={{ background: "var(--paper)", boxShadow: "var(--hairline-inset)" }}
                >
                  <summary className="cursor-pointer font-semibold text-[12.5px] jx-tabular">
                    {run.steps.length} approved actions
                  </summary>
                  <ol className="list-decimal pl-5 mt-1.5 space-y-1 text-[12px] jx-mono" style={{ fontFamily: "var(--font-mono)" }}>
                    {run.steps.map((step, index) => <li className="break-words" key={index}>{step}</li>)}
                  </ol>
                </details>
              )}
              {active && (
                <div className="flex flex-wrap gap-2">
                  {(run.status === "paused" || (run.status === "waiting_approval" && !view.screenshot)) && (
                    <Button variant="secondary" className="jelly-pressable rounded-full" disabled={busy || !available} onClick={() =>
                      void perform(() => control(bot, { control: "resume", window: run.target[0] }), true)
                    }>Review and resume</Button>
                  )}
                  {run.status === "running" && !busy && (
                    <Button variant="secondary" className="jelly-pressable rounded-full" disabled={!available} onClick={() => void perform(() => Promise.resolve(view), true)}>Continue</Button>
                  )}
                  {(run.status === "running" || run.status === "waiting_approval") && (
                    <Button variant="secondary" className="jelly-pressable rounded-full" onClick={() => void perform(() => control(bot, { control: "pause" }))}>Pause</Button>
                  )}
                  <Button variant="secondary" className="jelly-pressable rounded-full" onClick={() => void perform(() => control(bot, { control: "cancel" }))}>Cancel</Button>
                </div>
              )}
              {view.screenshot && (
                <div
                  className="relative overflow-hidden rounded-[16px]"
                  style={{ boxShadow: "var(--hairline-inset)" }}
                >
                  <img className="block w-full" src={view.screenshot} alt={`Window preview: ${run.target[0].title}`} />
                  {pending && action && action.kind !== "type" && (
                    <span
                      className="pointer-events-none absolute size-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow"
                      aria-hidden="true"
                      style={{
                        background: "var(--action)",
                        left: `${action.x / pending.width * 100}%`,
                        top: `${action.y / pending.height * 100}%`,
                      }}
                    />
                  )}
                </div>
              )}
              {pending && view.screenshot && (
                <ApprovalCard
                  request={{
                    request_id: `${run.id}:${run.revision}`,
                    stream_id: run.id,
                    bot_id: bot,
                    tool: "Windows input",
                    arguments_preview: preview,
                    risk_level: "high",
                    allow_session_option: false,
                  }}
                  submitting={busy}
                  sourceLabel={pending.window.title}
                  enableShortcuts={false}
                  onDecide={decide}
                />
              )}
            </>
          )}
        </div>
      )}
      {error && <p role="alert" className="bot-computer__error">{error}</p>}
    </div>
  );
}
