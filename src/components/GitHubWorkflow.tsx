import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { Button } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";
import { SolidPlug } from "./icons";

type Access = "off" | "read_only" | "writes_ask_first";

interface Watch {
  bot: string;
  access: Access;
  repo: string;
  cursor: number;
  since: string;
  notice: string;
  draft: { number: number; title: string; body: string; sending: boolean } | null;
}

export function GitHubWorkflow({
  bot = "",
  view = "chat",
  bots = [],
  onOpenConnectors,
}: {
  bot?: string;
  view?: "chat" | "details" | "routines" | "settings";
  bots?: { id: string; name: string }[];
  onOpenConnectors?: () => void;
}) {
  const [watch, setWatch] = useState<Watch | null>();
  const [repo, setRepo] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [selectedBot, setSelectedBot] = useState("");
  const [managing, setManaging] = useState(false);
  const [postingReady, setPostingReady] = useState<boolean>();

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let version = 0;
    let mounted = true;
    function refresh() {
      if (!mounted) return;
      const id = ++version;
      void invoke<Watch | null>("github_status").then(async value => {
        if (!mounted || version !== id) return;
        setWatch(value);
        if (view === "chat" && value?.bot === bot && value.draft &&
            !value.draft.sending && value.access === "writes_ask_first") {
          const ready = await invoke<boolean>("github_posting_ready");
          if (mounted && version === id) setPostingReady(ready);
        }
      }).catch(error => {
        if (mounted && version === id) {
          setPostingReady(false);
          setMessage(formatBackendError(error));
        }
      });
    }
    const off = listen("github-changed", refresh);
    window.addEventListener("github-refresh", refresh);
    void off.then(refresh);
    return () => {
      mounted = false;
      window.removeEventListener("github-refresh", refresh);
      void off.then(unlisten => unlisten());
    };
  }, [bot, view]);

  async function run(command: string, args: Record<string, unknown>, success = "", pending = "") {
    setBusy(true);
    setMessage(pending);
    try {
      const result = await invoke<string | null>(command, args);
      setMessage(typeof result === "string" ? result : success);
      if (command === "github_token" || command === "github_watch") setToken("");
    } catch (error) {
      setMessage(formatBackendError(error));
    } finally {
      window.dispatchEvent(new Event("github-refresh"));
      setBusy(false);
    }
  }

  if (!isTauriRuntime()) return view === "settings" ? <p>Connectors require the WiskBot desktop app.</p> : null;
  const draft = watch?.draft;
  if (view === "chat") {
    if (!watch || watch.bot !== bot) return null;
    if (!draft) return message ? (
      <p className="github-review-result" role="status">{message}</p>
    ) : null;
    const needsToken = !draft.sending && watch.access === "writes_ask_first" && postingReady === false;
    const status = message || (draft.sending ? watch.notice
      : watch.access !== "writes_ask_first" ? "Enable Writes ask first in this bot’s Details to approve posting."
      : needsToken ? "Save a GitHub token under Settings → Connectors → GitHub to publish this reply."
      : watch.notice.startsWith("GitHub ") ? watch.notice : "");
    const decide = (approve: boolean) => run("github_decide", { review: watch, approve },
      approve ? (draft.sending ? "Matching reply found on GitHub." : `Reply posted to ${watch.repo}#${draft.number}.`)
        : (draft.sending ? "Unconfirmed result dismissed." : "GitHub draft rejected."),
      approve ? (draft.sending ? "Checking GitHub…" : "Posting reply…") : "Updating the draft…");
    return (
      <section className="approval-card github-review" aria-label="GitHub comment review" aria-busy={busy}>
        <header className="approval-card__head">
          <div className="approval-card__identity">
            <SolidPlug size={15} className="approval-card__icon" aria-hidden="true" />
            <strong className="approval-card__title">GitHub reply draft</strong>
          </div>
          <span className="approval-card__risk">Public comment</span>
        </header>
        <div className="approval-card__preview-wrap">
          <p className="github-review__issue">
            <strong dir="auto">{draft.title}</strong>
            <span>{watch.repo}#{draft.number}</span>
          </p>
          <pre className="approval-card__preview" dir="auto">{draft.body}</pre>
          {status && <p role="status" className="github-review__status">{status}</p>}
        </div>
        <div className="approval-card__footer">
          <Button type="button" variant="secondary" disabled={busy} onClick={() => decide(false)}>
            {draft.sending ? "Dismiss" : "Reject"}
          </Button>
          {needsToken && onOpenConnectors ? (
            <Button type="button" variant="primary" disabled={busy} onClick={onOpenConnectors}>Open Connectors</Button>
          ) : (
            <Button type="button" variant="primary"
              disabled={busy || (!draft.sending && (watch.access !== "writes_ask_first" || !postingReady))}
              onClick={() => decide(true)}>
              {draft.sending ? "Verify on GitHub" : "Approve once"}
            </Button>
          )}
        </div>
      </section>
    );
  }

  const assigned = watch?.bot === bot ? watch : null;
  if (view === "details") return (
    <>
      <div className="inspector-summary-row">
        <span className="inspector-summary-row__label">GitHub</span>
        <select aria-label="GitHub connector access" className="rounded-md bg-[var(--bg-surface)] p-1 text-sm"
          value={assigned?.access ?? "off"} disabled={!assigned || busy || !!draft?.sending}
          onChange={e => assigned && void run("github_set_access", { previous: assigned, access: e.target.value })}>
          <option value="off">Off</option>
          <option value="read_only">Read only</option>
          <option value="writes_ask_first">Writes ask first</option>
        </select>
      </div>
      {message && <p className="field__hint px-3" role="status">{message}</p>}
    </>
  );
  if (view === "routines") return assigned && (
    <section className="field">
      <span className="field__label">GitHub issue watch</span>
      <p className="field__hint">{assigned.repo} · {draft ? "Review in chat" : assigned.access === "off" ? "Off" : assigned.notice}</p>
      <Button type="button" variant="secondary" disabled={busy || !!draft || assigned.access === "off"}
        onClick={() => run("github_check", {})}>Check now</Button>
      {message && <p className="field__hint" role="status">{message}</p>}
    </section>
  );
  const botName = bots.find(item => item.id === watch?.bot)?.name ?? watch?.bot;
  return (
    <section className="settings-group">
      <div className="settings-group__head">
        <h4 className="settings-group__heading">{watch ? "Connected" : "Available"}</h4>
      </div>
      <div className="settings-card">
        <div className="settings-row">
          <div className="settings-row__lead">
            <span className="settings-row__leading" aria-hidden="true"><SolidPlug size={17} /></span>
            <div className="settings-row__info">
              <span className="settings-row__label">GitHub</span>
              <span className="settings-row__hint">{watch ? `${watch.repo} · ${botName}` : "Watch public issues and draft replies"}</span>
            </div>
          </div>
          {watch && <span className="settings-status-pill is-muted">{watch.access === "off" ? "Off" : watch.access === "read_only" ? "Read only" : "Writes ask first"}</span>}
          <Button type="button" variant="secondary" disabled={watch === undefined}
            aria-expanded={managing} onClick={() => { setManaging(!managing); setToken(""); }}>
            {managing ? "Done" : watch ? "Manage" : "Connect"}
          </Button>
        </div>
        {managing && <div className="field px-4 pb-4">
        {watch ? <>
          <p className="field__hint">Change this bot’s access in its Details panel. Every public reply needs approval in chat.</p>
          <p className="field__hint">Posting uses a fine-grained token for this repo with Issues read and write. Use Forget token to remove it from Windows Credential Manager.</p>
          <Input type="password" autoComplete="off" aria-label="GitHub token" placeholder="GitHub token"
            value={token} onChange={e => setToken(e.target.value)} />
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="secondary" disabled={busy}
              onClick={() => run("github_test", {})}>Test connection</Button>
            <Button type="button" variant="secondary" disabled={busy || !token.trim()}
              onClick={() => run("github_token", { repo: watch.repo, token }, "Token saved.")}>Save token</Button>
            <Button type="button" variant="secondary" disabled={busy}
              onClick={() => run("github_token", { repo: watch.repo, token: "" }, "Token removed.")}>Forget token</Button>
            <Button type="button" variant="secondary" disabled={busy || !!draft}
              onClick={() => run("github_watch", { bot: watch.bot, repo: watch.repo, previous: watch }, "Repository disconnected.")}>Disconnect</Button>
          </div>
          {draft && <p className="field__hint">Resolve the pending reply in chat before disconnecting.</p>}
        </> : <>
          <p className="field__hint">One public repo and one local bot. Access starts Off. Once enabled, WiskBot checks every five minutes while it’s running. With openrouter/free, issue text goes to OpenRouter.</p>
          <Input aria-label="Public GitHub repository" placeholder="owner/repo" value={repo}
            onChange={e => setRepo(e.target.value)} />
          <select aria-label="Local bot" className="rounded-md bg-[var(--bg-surface)] p-2 text-sm" value={selectedBot}
            onChange={e => setSelectedBot(e.target.value)}>
            <option value="">Choose a local bot</option>
            {bots.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
          </select>
          <Button type="button" variant="primary" disabled={busy || !repo.trim() || !selectedBot || watch === undefined}
            onClick={() => run("github_watch", { bot: selectedBot, repo: repo.trim(), previous: null }, "Repository connected.")}>Connect repository</Button>
        </>}
        </div>}
      </div>
      {message && <p role="status" className="field__hint">{message}</p>}
    </section>
  );
}
