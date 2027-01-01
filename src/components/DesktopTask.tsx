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
    <div className="inspector-block">
      <div className="inspector-block__heading flex items-center justify-between gap-2">
        <span>Windows Computer Use</span>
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
          <label className="grid gap-1">
            Local Ollama vision model
            <input
              className="rounded-lg border border-current/15 bg-transparent p-2"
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
                  className="min-w-0 flex-1 rounded-lg border border-current/15 bg-transparent px-2"
                  aria-label="Target window"
                  value={selected}
                  onChange={(event) => setSelected(event.target.value)}
                >
                  <option value="">Choose a window</option>
                  {windows.map((window) => (
                    <option key={window.handle} value={String(window.handle)}>{window.title}</option>
                  ))}
                </select>
                <Button variant="secondary" onClick={() => void listWindows()}>Find windows</Button>
              </div>
              <textarea
                className="rounded-lg border border-current/15 bg-transparent p-2"
                aria-label="Computer task goal"
                placeholder="What should the bot do in this window?"
                value={goal}
                onChange={(event) => setGoal(event.target.value)}
                maxLength={4000}
              />
              <Button disabled={busy || !goal.trim() || !selected || !available} onClick={() => {
                const window = windows.find((item) => String(item.handle) === selected);
                if (window) void perform(() => control(bot, { control: "start", goal, window }), true);
              }}>Start task</Button>
            </>
          )}
          {run && (
            <>
              <p className="break-words">{run.goal}</p>
              <p role="status" className="bot-computer__notes">
                {run.status === "completed" && "Vision model observation · "}
                {busy && run.status === "running" ? "Inspecting the window…" : run.message}
              </p>
              {run.steps.length > 0 && (
                <details>
                  <summary>{run.steps.length} approved actions</summary>
                  <ol className="list-decimal pl-5">
                    {run.steps.map((step, index) => <li className="break-words" key={index}>{step}</li>)}
                  </ol>
                </details>
              )}
              {active && (
                <div className="flex flex-wrap gap-2">
                  {(run.status === "paused" || (run.status === "waiting_approval" && !view.screenshot)) && (
                    <Button variant="secondary" disabled={busy || !available} onClick={() =>
                      void perform(() => control(bot, { control: "resume", window: run.target[0] }), true)
                    }>Review and resume</Button>
                  )}
                  {run.status === "running" && !busy && (
                    <Button variant="secondary" disabled={!available} onClick={() => void perform(() => Promise.resolve(view), true)}>Continue</Button>
                  )}
                  {(run.status === "running" || run.status === "waiting_approval") && (
                    <Button variant="secondary" onClick={() => void perform(() => control(bot, { control: "pause" }))}>Pause</Button>
                  )}
                  <Button variant="secondary" onClick={() => void perform(() => control(bot, { control: "cancel" }))}>Cancel</Button>
                </div>
              )}
              {view.screenshot && (
                <div className="relative">
                  <img className="block w-full rounded-lg" src={view.screenshot} alt={`Window preview: ${run.target[0].title}`} />
                  {pending && action && action.kind !== "type" && (
                    <span
                      className="pointer-events-none absolute size-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white bg-[#063d00] shadow"
                      aria-hidden="true"
                      style={{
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
