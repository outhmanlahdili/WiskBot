import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { ConnectorLogo } from "./ConnectorLogo";
import { ChevronRight } from "./icons";
import { Button } from "./ui/button-clean";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch-clean";

interface Watch {
  enabled: boolean;
  account: string;
  subject: string;
  checked_at: string | null;
  error: string | null;
}

export function GmailWatcher({ bot, onOpenConnectors }: {
  bot: string;
  onOpenConnectors: () => void;
}) {
  const [watch, setWatch] = useState<Watch>();
  const [subject, setSubject] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [access, setAccess] = useState<{ connected: boolean; read_only: boolean }>();

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let version = 0;
    async function refresh() {
      const request = ++version;
      try {
        const current = await invoke<Watch>("gmail_watch_status", { bot });
        if (!active || version !== request) return;
        setWatch(current);
        setSubject((value) => current.enabled ? current.subject : value || current.subject);
        const google = await invoke<{ connected: boolean; read_only: boolean }>("google_status", { bot, service: "gmail" });
        if (active && version === request) {
          setAccess(google);
          setError("");
        }
      } catch (err) {
        if (active && version === request) setError(formatBackendError(err));
      }
    }
    const listener = listen<string>("gmail-watch-changed", ({ payload }) => {
      if (payload === bot) void refresh();
    });
    void refresh();
    window.addEventListener("google-connector-changed", refresh);
    return () => {
      active = false;
      window.removeEventListener("google-connector-changed", refresh);
      void listener.then((stop) => stop());
    };
  }, [bot]);

  async function run(checkOnly: boolean) {
    if (!watch) return;
    setPending(true);
    setError("");
    try {
      const next = checkOnly
        ? await invoke<Watch>("gmail_watch_check", { bot })
        : await invoke<Watch>("gmail_watch_save", { bot, enabled: !watch.enabled, subject });
      setWatch(next);
      setSubject(next.subject);
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setPending(false);
    }
  }

  if (!isTauriRuntime()) return null;
  const summaryStatus =
    error || watch?.error ? "Needs attention" :
    !watch || !access ? "Loading…" :
    !access.connected ? "Not connected" :
    !access.read_only ? "Needs access" :
    watch.enabled ? "On" : "Off";
  return (
    <details className="routine-disclosure">
      <summary>
        <ConnectorLogo service="gmail" size={18} />
        <span>Gmail watcher</span>
        <small>{summaryStatus}</small>
        <ChevronRight size={15} aria-hidden="true" />
      </summary>
      <section className="routine-item" aria-label="Gmail watcher">
        <Switch size="sm" placement="end" label="Watch incoming email"
          description="Draft replies locally for new matching email."
          checked={watch?.enabled ?? false}
          disabled={pending || !watch || (!watch.enabled && (!subject.trim() || !access?.connected || !access.read_only))}
          onChange={() => void run(false)}
        />
        {watch && !watch.enabled && <>
          <label className="field">
            <span className="field__label">Subject contains</span>
            <Input value={subject} placeholder="Invoice" maxLength={120} disabled={pending}
              onChange={(event) => setSubject(event.target.value)}
              onKeyDown={(event) => { if (event.key === "Enter") event.preventDefault(); }} />
          </label>
          {access && !access.connected ? (
            <Button type="button" size="sm" variant="secondary" onClick={onOpenConnectors}>Connect Gmail</Button>
          ) : access && !access.read_only ? (
            <p className="field__hint">Enable Gmail for this bot under Details → Connectors.</p>
          ) : (
            <p className="field__hint">Turn on to watch new arrivals with Ollama or LM Studio. Review replies in Inbox and send manually in Gmail.</p>
          )}
        </>}
        {watch?.enabled && <>
          <p className="routine-item__prompt break-words">Subject contains “{watch.subject}”</p>
          <p className="field__hint break-words">{watch.account} · Every 2 minutes · Pause to edit</p>
          <div className="routine-item__footer">
            <span className="field__hint" role="status">
              {pending ? "Working…" : watch.checked_at && `Last check ${new Date(watch.checked_at).toLocaleString()}`}
            </span>
            <Button type="button" size="sm" variant="secondary" disabled={pending}
              onClick={() => void run(true)}>Check now</Button>
          </div>
        </>}
        {(error || watch?.error) && <p className="field__hint break-words" role="alert">{error || watch?.error}</p>}
      </section>
    </details>
  );
}
