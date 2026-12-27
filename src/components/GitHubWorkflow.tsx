import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "../api/bots";
import { Button } from "@/components/ui/button-clean";
import { Input } from "@/components/ui/input";

interface Watch {
  bot: string;
  repo: string;
  cursor: number;
  since: string;
  notice: string;
  draft: { number: number; title: string; body: string; sending: boolean } | null;
}

export function GitHubWorkflow({ bot, settings = false }: { bot: string; settings?: boolean }) {
  const [watch, setWatch] = useState<Watch | null>();
  const [repo, setRepo] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let version = 0;
    function refresh() {
      const id = ++version;
      void invoke<Watch | null>("github_status").then(value => {
        if (version === id) setWatch(value);
      }).catch(error => setMessage(String(error)));
    }
    const off = listen("github-changed", refresh);
    window.addEventListener("github-refresh", refresh);
    refresh();
    return () => {
      version++;
      window.removeEventListener("github-refresh", refresh);
      void off.then(unlisten => unlisten());
    };
  }, []);

  async function run(command: string, args: Record<string, unknown>, success = "") {
    setBusy(true);
    setMessage("");
    try {
      await invoke(command, args);
      setMessage(success);
      if (command === "github_token" || command === "github_watch") setToken("");
    } catch (error) {
      setMessage(String(error));
    } finally {
      window.dispatchEvent(new Event("github-refresh"));
      setBusy(false);
    }
  }

  if (!isTauriRuntime()) return null;
  const draft = watch?.draft;
  if (!settings) {
    if (!watch || watch.bot !== bot || !draft) return null;
    const decide = (approve: boolean) => run("github_decide", { review: watch, approve });
    return (
      <section className="approval-card mx-auto mb-3 max-h-[40vh] max-w-[760px] overflow-auto" aria-label="GitHub comment review">
        <strong className="approval-card__title">Public reply · {watch.repo}#{draft.number}</strong>
        <p className="approval-card__context" dir="auto">{draft.title}</p>
        <pre className="approval-card__preview" dir="auto">{draft.body}</pre>
        {(message || draft.sending || watch.notice.startsWith("GitHub ")) &&
          <p role="status" className="field__hint">{message || watch.notice}</p>}
        <div className="approval-card__footer">
          <Button type="button" variant="secondary" disabled={busy} onClick={() => decide(false)}>
            {draft.sending ? "Dismiss" : "Reject"}
          </Button>
          <Button type="button" variant="primary" disabled={busy} onClick={() => decide(true)}>
            {draft.sending ? "Verify on GitHub" : "Approve once"}
          </Button>
        </div>
      </section>
    );
  }

  const other = watch && watch.bot !== bot;
  return (
    <section className="field" onKeyDown={e => {
      if (e.key === "Enter" && e.target instanceof HTMLInputElement) e.preventDefault();
      e.stopPropagation();
    }}>
      <span className="field__label">GitHub issues</span>
      {other ? <p className="field__hint">Watching {watch.repo} with {watch.bot}.</p> :
        watch ? <>
          <p className="field__hint">{watch.repo} · {draft ? "Review in chat" : watch.notice}</p>
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="secondary" disabled={busy || !!draft}
              onClick={() => run("github_check", {})}>Check now</Button>
            <Button type="button" variant="secondary" disabled={busy || !!draft}
              onClick={() => run("github_watch", { bot, repo: watch.repo, previous: watch })}>Stop watching</Button>
          </div>
          <p className="field__hint">For posting only. Use a fine-grained token for this repo with Issues read and write. Stored in Windows Credential Manager.</p>
          <Input type="password" autoComplete="off" aria-label="GitHub token" placeholder="GitHub token"
            value={token} onChange={e => setToken(e.target.value)} />
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="secondary" disabled={busy || !token.trim()}
              onClick={() => run("github_token", { repo: watch.repo, token }, "Token saved.")}>Save token</Button>
            <Button type="button" variant="secondary" disabled={busy}
              onClick={() => run("github_token", { repo: watch.repo, token: "" }, "Token removed.")}>Forget token</Button>
          </div>
        </> : <>
          <p className="field__hint">Check a public repo every 5 minutes while WiskBot runs. Only new issues. Use local Ollama or LM Studio. With openrouter/free, issue text goes to OpenRouter. Posting always needs approval.</p>
          <Input aria-label="Public GitHub repository" placeholder="owner/repo" value={repo}
            onChange={e => setRepo(e.target.value)} />
          <Button type="button" variant="secondary" disabled={busy || !repo.trim() || watch === undefined}
            onClick={() => run("github_watch", { bot, repo: repo.trim(), previous: null })}>Watch issues</Button>
        </>}
      {message && <p role="status" className="field__hint">{message}</p>}
    </section>
  );
}
