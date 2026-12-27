import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { SolidPlug } from "./icons";

type Service = "calendar" | "gmail";
type Status = { connected: boolean; read_only: boolean };
type CalendarEvent = { title: string; start: string; end: string };
type Mail = { id: string; from: string; subject: string; date: string };

function eventTime(value: string) {
  if (!value.includes("T")) return value;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}

export function GoogleConnector({ service, bot }: { service: Service; bot?: string }) {
  const calendar = service === "calendar";
  const name = calendar ? "Google Calendar" : "Gmail";
  const [status, setStatus] = useState<Status>();
  const [open, setOpen] = useState(false);
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [events, setEvents] = useState<CalendarEvent[]>();
  const [mails, setMails] = useState<Mail[]>();
  const [selected, setSelected] = useState("");
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let version = 0;
    function refresh() {
      const request = ++version;
      void invoke<Status>("google_status", { service, bot: bot ?? null })
        .then(next => {
          if (request !== version) return;
          setStatus(next);
          if (!next.connected || !next.read_only) {
            setEvents(undefined);
            setMails(undefined);
            setSelected("");
            setDraft("");
          }
        })
        .catch(error => {
          if (request !== version) return;
          setStatus(undefined);
          setMessage(formatBackendError(error));
        });
    }
    refresh();
    window.addEventListener("google-connector-changed", refresh);
    return () => {
      version++;
      window.removeEventListener("google-connector-changed", refresh);
    };
  }, [service, bot]);

  async function run<T>(command: string, args: Record<string, unknown>, done: (result: T) => void, pending = "") {
    setBusy(true);
    setMessage(pending);
    try {
      done(await invoke<T>(command, args));
    } catch (error) {
      setMessage(formatBackendError(error));
    } finally {
      setBusy(false);
      window.dispatchEvent(new Event("google-connector-changed"));
    }
  }

  if (!isTauriRuntime()) return null;
  const selectedMail = mails?.find(mail => mail.id === selected);

  if (bot) return (
    <>
      <div className="flex items-center justify-between gap-2 px-2.5 py-2">
        <span className="inspector-summary-row__label">{name}</span>
        <select aria-label={`${name} connector access`} className="rounded-md bg-[var(--bg-surface)] p-1 text-sm"
          value={status?.read_only ? "read" : "off"} disabled={busy || !status || (!status.connected && !status.read_only)}
          onChange={event => void run("google_set_access", { service, bot, enabled: event.target.value === "read" }, () => {})}>
          <option value="off">Off</option>
          <option value="read">Read only</option>
        </select>
      </div>
      {status?.connected && status.read_only && (
        <div className="field px-3 pb-3">
          {calendar ? (
            <>
              <Button type="button" variant="secondary" loading={busy} disabled={busy}
                onClick={() => {
                  setEvents(undefined);
                  void run<CalendarEvent[]>("google_events", { bot }, next => { setEvents(next); setMessage(""); });
                }}>Load upcoming events</Button>
              {events?.length === 0 && <p className="field__hint">No upcoming events.</p>}
              {events && events.length > 0 && <ul className="max-h-60 space-y-2 overflow-auto" aria-label="Upcoming events">
                {events.map((event, index) => <li key={index} className="text-sm">
                  <p className="break-words" dir="auto">{event.title}</p>
                  <p className="field__hint">{event.start.includes("T")
                    ? `${eventTime(event.start)}${event.end ? ` → ${eventTime(event.end)}` : ""}`
                    : `All day · ${event.start}`}</p>
                </li>)}
              </ul>}
            </>
          ) : (
            <>
              <Button type="button" variant="secondary" disabled={busy}
                onClick={() => {
                  setMails(undefined);
                  setSelected("");
                  setDraft("");
                  void run<Mail[]>("gmail_messages", { bot }, next => { setMails(next); setMessage(""); }, "Loading recent inbox messages…");
                }}>Load recent inbox</Button>
              {mails?.length === 0 && <p className="field__hint">No inbox messages found.</p>}
              {mails && mails.length > 0 && (
                <>
                  <select aria-label="Inbox message" className="min-w-0 rounded-md bg-[var(--bg-surface)] p-2 text-sm"
                    value={selected} disabled={busy} onChange={event => { setSelected(event.target.value); setDraft(""); }}>
                    <option value="">Choose a message</option>
                    {mails.map(mail => <option key={mail.id} value={mail.id}>{mail.subject || "(No subject)"}{mail.from && ` · ${mail.from}`}</option>)}
                  </select>
                  {selectedMail?.date && (
                    <p className="field__hint">{selectedMail.date}</p>
                  )}
                  <p className="field__hint">Drafts a reply with the bot’s local Ollama or LM Studio model.</p>
                  <Button type="button" variant="secondary" disabled={!selected || busy}
                    onClick={() => {
                      setDraft("");
                      void run<string>("gmail_draft", { bot, message: selected }, reply => { setDraft(reply); setMessage(""); }, "Drafting with the local model…");
                    }}>Draft reply</Button>
                  {draft && <p role="status" dir="auto" className="max-h-60 overflow-auto whitespace-pre-wrap break-words text-sm">{draft}</p>}
                </>
              )}
            </>
          )}
        </div>
      )}
      {message && <p className="field__hint px-3" role="status">{message}</p>}
    </>
  );

  return (
    <section className="settings-group">
      <div className="settings-group__head">
        <h4 className="settings-group__heading">{status?.connected ? "Connected" : "Available"}</h4>
      </div>
      <div className="settings-card">
        <div className="settings-row">
          <div className="settings-row__lead">
            <span className="settings-row__leading" aria-hidden="true"><SolidPlug size={17} /></span>
            <div className="settings-row__info">
              <span className="settings-row__label">{name}</span>
              <span className="settings-row__hint">{calendar ? "Read upcoming events from your primary calendar" : "Read recent inbox messages and draft replies locally"}</span>
            </div>
          </div>
          <Button type="button" variant="secondary" aria-expanded={open} disabled={!status || busy}
            onClick={() => {
              setOpen(!open);
              setClientId("");
              setClientSecret("");
              setMessage("");
            }}>{open ? "Done" : status?.connected ? "Manage" : "Connect"}</Button>
        </div>
        {open && <div className="field px-4 pb-4">
          <p className="field__hint">Enable the {name} API in your Google Cloud project and use a Desktop OAuth client. Sign-in opens in your browser. Credentials stay in Windows Credential Manager.</p>
          <Input aria-label={`${name} OAuth client ID`} placeholder="Desktop OAuth client ID" autoComplete="off"
            value={clientId} onChange={event => setClientId(event.target.value)} />
          <Input aria-label={`${name} OAuth client secret`} type="password" placeholder="Desktop OAuth client secret" autoComplete="off"
            value={clientSecret} onChange={event => setClientSecret(event.target.value)} />
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="primary" disabled={busy || !clientId.trim() || !clientSecret.trim()}
              onClick={() => run("google_connect", { service, clientId, clientSecret }, () => {
                setClientId("");
                setClientSecret("");
                setMessage("Connected. Enable Read only in the bot’s Details.");
              }, "Finish signing in to Google in your browser.")}>{status?.connected ? "Reconnect" : "Sign in with Google"}</Button>
            {status?.connected && <>
              <Button type="button" variant="secondary" disabled={busy}
                onClick={() => run("google_test", { service }, () => setMessage("Read connection verified."), "Checking connection…")}>Test connection</Button>
              <Button type="button" variant="secondary" disabled={busy}
                onClick={() => run("google_disconnect", { service }, () => setMessage("Disconnected on this device."))}>Disconnect</Button>
            </>}
          </div>
        </div>}
      </div>
      {message && <p className="field__hint" role="status">{message}</p>}
    </section>
  );
}
