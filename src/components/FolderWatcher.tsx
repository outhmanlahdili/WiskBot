import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { ChevronRight, FolderOpen, RotateCcw } from "./icons";
import { Button } from "./ui/button-clean";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch-clean";
import { Textarea } from "./ui/textarea";

type Watch = { folder: string; prompt: string; filter: string; enabled: boolean };
type Status = { busy: boolean; checked: number | null; message: string };

export function FolderWatcher({ bot }: { bot: string }) {
  const [watch, setWatch] = useState<Watch>();
  const [status, setStatus] = useState<Status>();
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const [editing, setEditing] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime() || pending) return;
    let active = true;
    async function refresh() {
      try {
        const [config, current] = await invoke<[Watch, Status]>("folder_watch_status", { bot });
        if (active) {
          setWatch(prev => prev && !prev.enabled && !config.enabled ? prev : config);
          setStatus(current);
          setError("");
        }
      } catch (err) {
        if (active) setError(formatBackendError(err));
      }
    }
    void refresh();
    const timer = watch?.enabled ? window.setInterval(refresh, 5000) : undefined;
    return () => { active = false; window.clearInterval(timer); };
  }, [bot, pending, watch?.enabled]);

  async function run(action: () => Promise<void>) {
    setPending(true);
    setError("");
    try { await action(); }
    catch (err) { setError(formatBackendError(err)); }
    finally { setPending(false); }
  }

  if (!isTauriRuntime()) return null;
  const busy = pending || status?.busy;
  const ready = !!watch?.folder && !!watch?.prompt.trim();
  const expanded = editing || !!watch?.folder || !!watch?.enabled;
  const summaryStatus = error ? "Needs attention" : !watch ? "Loading…" : watch.enabled ? "On" : "Off";
  return (
    <details className="routine-disclosure">
      <summary>
        <FolderOpen size={18} aria-hidden="true" />
        <span>Folder watcher</span>
        <small>{summaryStatus}</small>
        <ChevronRight size={15} aria-hidden="true" />
      </summary>
      <section className="routine-item" aria-label="Local folder watcher">
        <Switch
          placement="end" size="sm" label="Watch folder"
          description="Watch new and changed files on this PC"
          checked={watch?.enabled ?? false} disabled={busy || !watch || (expanded && !watch.enabled && !ready)}
          onChange={() => {
            if (!watch) return;
            if (!watch.enabled && !ready) { setEditing(true); return; }
            const next = { ...watch, enabled: !watch.enabled };
            void run(async () => {
              setStatus(await invoke<Status>("folder_watch_save", { bot, watch: next }));
              setWatch(next);
            });
          }}
        />
        {watch && !watch.enabled && (
          <Button type="button" variant="secondary" size="sm" disabled={busy}
            icon={<FolderOpen size={14} aria-hidden="true" />}
            onClick={() => void run(async () => {
              const folder = await invoke<string | null>("pick_watch_folder");
              if (folder) setWatch({ ...watch, folder });
            })}>
            {watch.folder ? "Change folder" : "Choose folder"}
          </Button>
        )}
        {watch && expanded && (
          <>
            {watch.folder && <p className="watch-folder" title={watch.folder}>
              <FolderOpen size={14} aria-hidden="true" />
              <span className="truncate">{watch.folder}</span>
            </p>}
            {watch.enabled ? (
              <>
                <p className="routine-item__prompt">{watch.prompt}</p>
                <p className="field__hint">{watch.filter || "All files"} · Every 30s · Pause to edit</p>
              </>
            ) : (
              <>
                <label className="field">
                  <span className="field__label">File filter (optional)</span>
                  <Input value={watch.filter} placeholder="*.pdf, *.csv" disabled={busy}
                    onKeyDown={e => { if (e.key === "Enter") e.preventDefault(); }}
                    onChange={e => setWatch({ ...watch, filter: e.target.value })} />
                </label>
                <label className="field">
                  <span className="field__label">Prompt</span>
                  <Textarea value={watch.prompt} disabled={busy} placeholder="Summarize new invoices."
                    onChange={e => setWatch({ ...watch, prompt: e.target.value })} />
                </label>
                <p className="field__hint">Turn on to save. Existing files and subfolders are skipped. Paths go to your model. File access still requires an allowed workspace.</p>
              </>
            )}
          </>
        )}
        {error && <p role="alert" className="field__hint break-words">{error}</p>}
        {watch?.enabled && (
          <div className="routine-item__footer">
            <span role="status" className="field__hint min-w-0 break-words">
              {busy ? "Checking…" : status?.message || "Watching"}
              {!busy && status?.checked && <> · {new Date(status.checked).toLocaleTimeString()}</>}
            </span>
            <Button type="button" size="sm" variant="primary" disabled={busy}
              icon={<RotateCcw size={13} aria-hidden="true" />}
              onClick={() => void run(async () => setStatus(await invoke<Status>("folder_watch_check", { bot })))}>
              Check now
            </Button>
          </div>
        )}
      </section>
    </details>
  );
}
