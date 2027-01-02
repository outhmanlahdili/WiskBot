import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { buildBrowserResumePrompt, shouldShowResumeTask } from "../lib/browserUiHelpers";
import type { BotEffectiveRouting, BrowserSessionStatus } from "../types/bot";
import { AlertTriangle, Laptop, ShieldCheck, Square, Trash2, X } from "./icons";
import { Button } from "./ui/button-clean";

const PHASE_LABEL: Record<string, string> = {
  idle: "Ready",
  running: "Running",
  waiting_approval: "Waiting for approval",
  recovering: "Recovering",
  manual_takeover: "Manual takeover",
  stopped: "Stopped",
  uncertain: "Uncertain outcome",
  failed: "Failed",
  completed: "Step verified",
};

const ACTIVITY_LABEL: Record<string, string> = {
  idle: "Ready",
  opening: "Opening page…",
  reading: "Reading page…",
  clicking: "Clicking…",
  filling: "Filling field…",
  recovering: "Recovering…",
  downloading: "Downloading…",
  uploading: "Attaching file…",
  waiting_approval: "Waiting for approval",
  paused_user: "Paused (user control)",
  stopped: "Stopped",
  uncertain: "Action outcome uncertain",
};

function formatBytes(n?: number | null): string {
  if (typeof n !== "number" || n < 0) return "";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

export function BrowserControls({
  bot,
  botName,
  effectiveRouting = null,
  onResumeTask,
}: {
  bot: string;
  botName?: string;
  effectiveRouting?: BotEffectiveRouting | null;
  onResumeTask?: (prompt: string) => void;
}) {
  const [status, setStatus] = useState<BrowserSessionStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [justHandedBack, setJustHandedBack] = useState(false);
  const active = !!status;

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let live = true;
    const refresh = async () => {
      try {
        const result = await invoke<BrowserSessionStatus | null>("browser_control", {
          bot,
          command: "status",
        });
        if (live) {
          setStatus(result);
          setError("");
        }
      } catch (err) {
        if (live && active) setError(formatBackendError(err));
      }
    };
    const stop = listen<string>("browser-session", (event) => {
      if (event.payload === bot) void refresh();
    });
    void stop.then(refresh);
    const timer = active ? window.setInterval(refresh, 2500) : undefined;
    return () => {
      live = false;
      window.clearInterval(timer);
      void stop.then((unlisten) => unlisten());
    };
  }, [bot, active]);

  async function control(command: string) {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const next = await invoke<BrowserSessionStatus | null>("browser_control", {
        bot,
        command,
      });
      setStatus(next);
      if (command === "hand_back") {
        setJustHandedBack(true);
      } else if (command === "take_over" || command === "stop" || command === "close") {
        setJustHandedBack(false);
      }
      if (command === "clear_session") {
        setNotice("Saved browser session cleared.");
      }
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  }

  if (!status) return null;

  const ownerLabel = status.manual
    ? "You’re in control"
    : status.stopped
      ? "Stopped"
      : `${botName || bot} active`;
  const phaseLabel = status.phase ? PHASE_LABEL[status.phase] ?? status.phase : null;
  const activityText = phaseLabel ?? ACTIVITY_LABEL[status.activity] ?? status.activity;
  const route = status.active_route ?? effectiveRouting?.interactive.route ?? null;
  const routeLabel = route
    ? `${route.provider} · ${route.model_id} (${route.transport === "local" ? "Local" : "Cloud"})`
    : "Route unavailable";
  const pageTitle = status.title?.trim() || status.domain || status.origin;

  return (
    <section aria-label="Private browser" className="browser-controls flex-wrap gap-2">
      <span role="status" className="sr-only">
        {ownerLabel}. {activityText}.
      </span>
      <button
        type="button"
        className="browser-controls__page min-w-0 flex-1"
        title={`Show private browser — ${pageTitle} (${status.origin})`}
        aria-label={`${ownerLabel}. Show private browser at ${status.domain || status.origin}`}
        onClick={() => void control("show")}
        disabled={busy}
      >
        <Laptop size={16} aria-hidden="true" />
        <strong className="shrink-0">{ownerLabel}</strong>
        <span className="truncate">{pageTitle}</span>
        {status.domain && status.title?.trim() && (
          <span className="text-[11px] text-[var(--text-muted)] shrink-0">
            {status.domain}
          </span>
        )}
      </button>

      <div className="browser-controls__actions flex items-center gap-1.5 shrink-0">
        {!status.manual && !status.stopped && (
          <Button
            type="button"
            size="sm"
            variant="secondary"
            className="whitespace-nowrap shrink-0"
            disabled={busy}
            onClick={() => void control("stop")}
            icon={<Square size={12} aria-hidden="true" />}
          >
            Stop
          </Button>
        )}
        <Button
          type="button"
          size="sm"
          variant="primary"
          className="whitespace-nowrap shrink-0"
          disabled={busy}
          onClick={() => void control(status.manual ? "hand_back" : "take_over")}
        >
          {status.manual ? "Hand back" : "Take over"}
        </Button>
        {status.persisted_session && (
          <button
            type="button"
            className="icon-sm"
            aria-label="Clear saved browser session"
            title="Clear saved browser session"
            disabled={busy}
            onClick={() => void control("clear_session")}
          >
            <Trash2 size={14} aria-hidden="true" />
          </button>
        )}
        <button
          type="button"
          className="icon-sm"
          aria-label="Close private browser"
          title="Close private browser"
          disabled={busy}
          onClick={() => void control("close")}
        >
          <X size={15} aria-hidden="true" />
        </button>
      </div>

      <div className="flex w-full flex-wrap items-center gap-x-3 gap-y-0.5 text-[11px] text-[var(--text-muted)]">
        <span>{activityText}</span>
        <span>{status.persisted_session ? "Saved session" : "Ephemeral session"}</span>
        <span className="inline-flex items-center gap-1" title="Inference route receiving page content">
          <ShieldCheck size={12} aria-hidden="true" />
          <span>{routeLabel}</span>
        </span>
      </div>

      {status.manual && (
        <p className="field__hint w-full">
          {status.pause_reason ||
            "Bot paused. Complete sign-in, verification, or file selection in the browser, then Hand back to refresh the snapshot."}
        </p>
      )}

      {status.recovery_note && (
        <p className="field__hint w-full">{status.recovery_note}</p>
      )}

      {status.last_error && !status.uncertain_outcome && (
        <p role="alert" className="field__hint w-full">
          {status.last_error}
        </p>
      )}

      {justHandedBack && !status.manual && !status.uncertain_outcome && onResumeTask && (
        !shouldShowResumeTask({
          justHandedBack,
          manual: status.manual,
          hasUncertainOutcome: Boolean(status.uncertain_outcome),
          endedOnRejection: status.ended_on_rejection,
        }) ? (
          <p className="field__hint w-full">
            Control returned with a fresh page snapshot. The previous action was rejected — send a new message if you want to continue.
          </p>
        ) : (
          <div className="flex w-full flex-wrap items-center justify-between gap-2 text-[12px]">
            <span className="text-[var(--text-muted)]">
              Control returned with a fresh page snapshot.
            </span>
            <Button
              type="button"
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => {
                setJustHandedBack(false);
                onResumeTask(
                  buildBrowserResumePrompt({
                    origin: status.origin,
                    taskPrompt: status.task_prompt,
                    completedSteps: status.completed_steps,
                    rejectedActions: status.rejected_actions,
                  }),
                );
              }}
            >
              Resume task
            </Button>
          </div>
        )
      )}

      {status.uncertain_outcome && (
        <div role="alert" className="flex w-full flex-wrap items-center justify-between gap-2 text-[12px]">
          <span className="inline-flex items-center gap-1.5 min-w-0">
            <AlertTriangle size={14} aria-hidden="true" />
            <span>
              Previous <strong>{status.uncertain_outcome.action}</strong> ({status.uncertain_outcome.destination}) has an uncertain outcome. Inspect the browser before retrying.
            </span>
          </span>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void control("confirm_uncertain_reviewed")}
          >
            I checked the page — allow resume
          </Button>
        </div>
      )}

      {status.last_blocked_redirect && (
        <p role="alert" className="field__hint w-full">
          Blocked navigation/redirect to {status.last_blocked_redirect.attempted_target}:{" "}
          {status.last_blocked_redirect.reason}
        </p>
      )}

      {status.last_download && (
        <p className="field__hint w-full">
          {status.last_download.ok
            ? `Verified download: ${status.last_download.relative_path}${
                status.last_download.bytes != null
                  ? ` (${formatBytes(status.last_download.bytes)})`
                  : ""
              }`
            : `Download failed (${status.last_download.filename}): ${status.last_download.error ?? "interrupted"}`}
        </p>
      )}

      {status.session_cleanup_warning && (
        <p role="alert" className="field__hint w-full">
          {status.session_cleanup_warning}
        </p>
      )}
      {notice && <p className="field__hint w-full">{notice}</p>}
      {error && (
        <p role="alert" className="field__hint w-full">
          {error}
        </p>
      )}
    </section>
  );
}
