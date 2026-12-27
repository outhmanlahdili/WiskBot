import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { SolidPlug } from "./icons";

interface Status {
  pages: string[];
  connected: boolean;
  read_only: boolean;
}

export function NotionConnector({ bot }: { bot?: string }) {
  const [status, setStatus] = useState<Status>();
  const [open, setOpen] = useState(false);
  const [pages, setPages] = useState("");
  const [token, setToken] = useState("");
  const [page, setPage] = useState("");
  const [summary, setSummary] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let version = 0;

    function refresh() {
      const request = ++version;
      void invoke<Status>("notion_status", { bot: bot ?? null }).then(next => {
        if (request === version) setStatus(next);
      }).catch(error => {
        if (request === version) setMessage(formatBackendError(error));
      });
    }

    refresh();
    window.addEventListener("notion-changed", refresh);
    return () => {
      version++;
      window.removeEventListener("notion-changed", refresh);
    };
  }, [bot]);

  async function run<T>(command: string, args: Record<string, unknown>, done: (result: T) => void) {
    setBusy(true);
    setMessage("");
    try {
      done(await invoke<T>(command, args));
    } catch (error) {
      setMessage(formatBackendError(error));
    } finally {
      setBusy(false);
      window.dispatchEvent(new Event("notion-changed"));
    }
  }

  if (!isTauriRuntime()) return null;
  const selected = status?.pages.includes(page) ? page : status?.pages[0] ?? "";

  if (bot) return (
    <>
      <div className="inspector-summary-row">
        <span className="inspector-summary-row__label">Notion</span>
        <select aria-label="Notion connector access" className="rounded-md bg-[var(--bg-surface)] p-1 text-sm"
          value={status?.read_only ? "read" : "off"} disabled={busy || !status || (!status.connected && !status.read_only)}
          onChange={event => {
            setSummary("");
            void run("notion_set_access", { bot, enabled: event.target.value === "read" }, () => {});
          }}>
          <option value="off">Off</option>
          <option value="read">Read only</option>
        </select>
      </div>
      {status?.connected && status.read_only && (
        <div className="field px-3 pb-3">
          <label className="field__label" htmlFor="notion-summary-page">Allowed page</label>
          <select id="notion-summary-page" className="min-w-0 rounded-md bg-[var(--bg-surface)] p-2 text-sm"
            value={selected} disabled={busy} onChange={event => { setPage(event.target.value); setSummary(""); }}>
            {status.pages.length === 0 && <option value="">No allowed pages</option>}
            {status.pages.map(id => <option key={id} value={id}>{id}</option>)}
          </select>
          <p className="field__hint">Uses the bot’s local Ollama or LM Studio model. Reads up to 100 top-level blocks and 10,000 characters.</p>
          <Button type="button" variant="secondary" disabled={busy || !selected} loading={busy}
            onClick={() => {
              setSummary("");
              void run<string>("notion_summarize", { bot, page: selected }, setSummary);
            }}>Summarize page</Button>
          {summary && <p role="status" className="whitespace-pre-wrap break-words text-sm" dir="auto">{summary}</p>}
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
              <span className="settings-row__label">Notion</span>
              <span className="settings-row__hint">Read and summarize selected pages locally</span>
            </div>
          </div>
          <Button type="button" variant="secondary" aria-expanded={open} disabled={!status}
            onClick={() => {
              setPages(status?.pages.join("\n") ?? "");
              setToken("");
              setOpen(!open);
            }}>{open ? "Done" : status?.connected ? "Manage" : "Connect"}</Button>
        </div>
        {open && <div className="field px-4 pb-4">
          <p className="field__hint">Create a Notion internal integration with Read content, then share each allowed page with it. Tokens are stored in Windows Credential Manager.</p>
          <Input aria-label="Notion token" placeholder={status?.connected ? "Replace saved Notion token" : "Internal integration token"}
            type="password" autoComplete="off" value={token} onChange={event => setToken(event.target.value)} />
          <label className="field__label" htmlFor="notion-allowed-pages">Allowed pages</label>
          <textarea id="notion-allowed-pages" className="rounded-md bg-[var(--bg-surface)] p-3 text-sm"
            rows={4} value={pages} onChange={event => setPages(event.target.value)}
            placeholder="One Notion page URL or ID per line" />
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="primary" disabled={busy || (!status?.connected && !token.trim())}
              onClick={() => run("notion_save", { pages: pages.split(/\r?\n/).map(s => s.trim()).filter(Boolean), secret: token }, () => {
                setToken("");
                setMessage("Notion settings saved.");
              })}>Save</Button>
            {status?.connected && <Button type="button" variant="secondary" disabled={busy}
              onClick={() => run("notion_forget_token", {}, () => { setToken(""); setMessage("Notion token removed."); })}>Forget token</Button>}
          </div>
          {status?.connected && status.pages.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <select aria-label="Saved Notion page to test" className="max-w-full rounded-md bg-[var(--bg-surface)] p-2 text-sm"
                value={selected} onChange={event => setPage(event.target.value)}>
                {status.pages.map(id => <option key={id} value={id}>{id}</option>)}
              </select>
              <Button type="button" variant="secondary" disabled={busy || !selected}
                onClick={() => run("notion_test", { page: selected }, () => setMessage("Saved page is accessible."))}>Test connection</Button>
            </div>
          )}
        </div>}
      </div>
      {message && <p className="field__hint" role="status">{message}</p>}
    </section>
  );
}
