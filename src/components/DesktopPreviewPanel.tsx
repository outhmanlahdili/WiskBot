import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Laptop,
  Maximize,
  Minimize,
  Play,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Square,
  X,
} from "@/components/icons";
import {
  desktopControl,
  desktopStatus,
  formatBackendError,
  isTauriRuntime,
} from "../api/bots";
import type { DesktopSessionStatus } from "../types/bot";
import { Button as ActionButton } from "@/components/ui/button-clean";

interface DesktopPreviewPanelProps {
  botId: string;
  expanded: boolean;
  onToggleExpand: () => void;
  onClose: () => void;
}

export function DesktopPreviewPanel({
  botId,
  expanded,
  onToggleExpand,
  onClose,
}: DesktopPreviewPanelProps) {
  const [status, setStatus] = useState<DesktopSessionStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState("");
  const inTauri = isTauriRuntime();

  const refresh = useCallback(async () => {
    if (!inTauri) {
      setLoading(false);
      return;
    }
    try {
      const next = await desktopStatus(botId);
      setStatus(next);
      setError("");
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setLoading(false);
    }
  }, [botId, inTauri]);

  useEffect(() => {
    setLoading(true);
    void refresh();
    if (!inTauri) return;
    let live = true;
    const stop = listen<string>("desktop-session", (event) => {
      if (live && event.payload === botId) {
        void refresh();
      }
    });
    return () => {
      live = false;
      void stop.then((unlisten) => unlisten());
    };
  }, [botId, inTauri, refresh]);

  async function run(command: "start" | "stop" | "restart" | "take_over" | "hand_back") {
    if (!inTauri || busy) return;
    setBusy(command);
    setError("");
    try {
      const next = await desktopControl(botId, command);
      setStatus(next);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(null);
    }
  }

  const running = Boolean(status?.running);
  const manual = Boolean(status?.manual);
  const pausedReason = status?.paused_reason ?? null;
  const tone = !running
    ? "off"
    : pausedReason
      ? "warn"
      : manual
        ? "manual"
        : "running";
  const label = !running
    ? "Desktop stopped"
    : pausedReason
      ? "Paused · Your turn"
      : manual
        ? "You’re in control"
        : "Live desktop";

  return (
    <aside
      className={`desktop-preview ${expanded ? "desktop-preview--expanded" : ""}`}
      aria-label="Isolated Linux desktop preview"
    >
      <header className="desktop-preview__head">
        <div className="desktop-preview__title-group">
          <Laptop size={15} aria-hidden="true" />
          <div className="desktop-preview__meta">
            <span className="desktop-preview__title" data-tone={tone}>
              <span className="desktop-preview__dot" aria-hidden="true" />
              {label}
            </span>
            <span
              className="desktop-preview__window truncate"
              title={status?.active_window || "1280×800 isolated Docker desktop"}
            >
              {status?.active_window || "1280×800 · Filtered HTTPS"}
            </span>
          </div>
        </div>

        <div className="desktop-preview__actions">
          {running && (
            <ActionButton
              type="button"
              size="sm"
              variant={manual ? "primary" : "secondary"}
              loading={busy === "take_over" || busy === "hand_back"}
              disabled={busy !== null}
              onClick={() => void run(manual ? "hand_back" : "take_over")}
            >
              {manual ? "Hand back" : "Take over"}
            </ActionButton>
          )}
          <button
            type="button"
            className="bot-computer__icon-btn"
            aria-label="Refresh desktop status"
            title="Refresh"
            disabled={busy !== null}
            onClick={() => void refresh()}
          >
            <RefreshCw size={14} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="bot-computer__icon-btn"
            aria-label={expanded ? "Dock desktop preview" : "Expand desktop preview"}
            title={expanded ? "Dock" : "Expand"}
            onClick={onToggleExpand}
          >
            {expanded ? (
              <Minimize size={14} aria-hidden="true" />
            ) : (
              <Maximize size={14} aria-hidden="true" />
            )}
          </button>
          <button
            type="button"
            className="bot-computer__icon-btn"
            aria-label="Close desktop preview"
            title="Close preview"
            onClick={onClose}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      </header>

      {pausedReason && (
        <div className="desktop-preview__banner" data-tone="warn" role="alert">
          <AlertTriangle size={14} aria-hidden="true" />
          <span>{pausedReason}</span>
        </div>
      )}

      {status && !status.vision_supported && (
        <div className="desktop-preview__banner" data-tone="warn" role="status">
          <AlertTriangle size={14} aria-hidden="true" />
          <span>
            Active model may not support vision screenshots. Switch to Gemini, GPT-4o/5, Claude, or a local VL model to drive this desktop.
          </span>
        </div>
      )}

      {error && (
        <div className="desktop-preview__banner" data-tone="error" role="alert">
          <AlertTriangle size={14} aria-hidden="true" />
          <span>{error}</span>
        </div>
      )}

      <div className="desktop-preview__stage">
        {running && status?.novnc_url ? (
          <iframe
            key={manual ? "rw" : "ro"}
            title={`Linux desktop for ${botId}`}
            src={status.novnc_url}
            className="desktop-preview__iframe"
            sandbox="allow-scripts allow-same-origin"
            referrerPolicy="no-referrer"
          />
        ) : (
          <div className="desktop-preview__empty">
            <Laptop size={24} aria-hidden="true" />
            <strong>
              {!inTauri
                ? "Desktop app required"
                : loading
                  ? "Checking Docker desktop…"
                  : status && !status.docker_available
                    ? "Docker with Linux containers required"
                    : "Desktop is stopped"}
            </strong>
            <p>
              {status && !status.docker_available
                ? "Install and start Docker Desktop (WSL2 / Linux containers) to launch an isolated per-bot desktop. Meanwhile, Private browser (WebView2) still works without Docker."
                : "Starts an isolated 1280×800 XFCE desktop + Chromium behind a filtered HTTPS proxy. Your Windows mouse, keyboard, and files are never touched."}
            </p>
            {inTauri && status?.docker_available && (
              <ActionButton
                type="button"
                size="sm"
                variant="primary"
                loading={busy === "start"}
                disabled={busy !== null}
                icon={<Play size={13} />}
                onClick={() => void run("start")}
              >
                {busy === "start" ? "Starting desktop…" : "Start desktop"}
              </ActionButton>
            )}
          </div>
        )}
      </div>

      <footer className="desktop-preview__foot">
        <span className="desktop-preview__trust">
          <ShieldCheck size={13} aria-hidden="true" />
          {status?.allowed_domains?.length
            ? `HTTPS allowlist: ${status.allowed_domains.join(", ")}`
            : "Filtered public HTTPS · LAN/localhost blocked"}
        </span>
        {running && (
          <div className="desktop-preview__foot-actions">
            <ActionButton
              type="button"
              size="sm"
              variant="ghost"
              loading={busy === "restart"}
              disabled={busy !== null}
              icon={<RotateCcw size={12} />}
              onClick={() => void run("restart")}
            >
              Restart
            </ActionButton>
            <ActionButton
              type="button"
              size="sm"
              variant="ghost"
              loading={busy === "stop"}
              disabled={busy !== null}
              icon={<Square size={11} />}
              onClick={() => void run("stop")}
            >
              Stop
            </ActionButton>
          </div>
        )}
      </footer>
    </aside>
  );
}
