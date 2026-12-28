import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { Laptop, X } from "./icons";
import { Button } from "./ui/button-clean";

type BrowserStatus = { manual: boolean; origin: string };

export function BrowserControls({ bot }: { bot: string }) {
  const [status, setStatus] = useState<BrowserStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const active = !!status;

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let live = true;
    const refresh = async () => {
      try {
        const result = await invoke<BrowserStatus | null>("browser_control", { bot, command: "status" });
        if (live) {
          setStatus(result);
          setError("");
        }
      } catch (err) {
        if (live && active) setError(formatBackendError(err));
      }
    };
    const stop = listen<string>("browser-session", event => {
      if (event.payload === bot) void refresh();
    });
    void stop.then(refresh);
    const timer = active ? window.setInterval(refresh, 2500) : undefined;
    return () => {
      live = false;
      window.clearInterval(timer);
      void stop.then(unlisten => unlisten());
    };
  }, [bot, active]);

  async function control(command: string) {
    setBusy(true);
    setError("");
    try {
      setStatus(await invoke<BrowserStatus | null>("browser_control", { bot, command }));
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setBusy(false);
    }
  }

  if (!status) return null;
  const label = status.manual ? "You’re in control" : "Private browser";
  return (
    <section aria-label="Private browser" className="browser-controls">
      <span role="status" className="sr-only">{label}</span>
      <button type="button" className="browser-controls__page" title="Show private browser"
        aria-label={label + ". Show private browser at " + status.origin}
        onClick={() => void control("show")} disabled={busy}>
        <Laptop size={16} aria-hidden />
        <strong>{label}</strong>
        <span className="truncate" title={status.origin}>{status.origin}</span>
      </button>
      <Button type="button" size="sm" variant="primary" disabled={busy}
        onClick={() => void control(status.manual ? "hand_back" : "take_over")}>
        {status.manual ? "Hand back" : "Take over"}
      </Button>
      <button type="button" className="icon-sm" aria-label="Close private browser" title="Close private browser"
        disabled={busy} onClick={() => void control("close")}><X size={15} aria-hidden="true" /></button>
      {status.manual && <p className="field__hint w-full">Bot paused. Finish sign-in or verification in the browser, then hand back and ask the bot to continue.</p>}
      {error && <p role="alert" className="field__hint w-full">{error}</p>}
    </section>
  );
}
