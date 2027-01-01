import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { formatBackendError, isTauriRuntime } from "../api/bots";
import { Button } from "@/components/ui/button-clean";
import { ConnectorLogo } from "./ConnectorLogo";
import { AlertTriangle, Check, ChevronRight, PencilEdit, X } from "./icons";

type Access = "off" | "read_only" | "writes_ask_first";

interface Watch {
  bot: string;
  access: Access;
  repo: string;
  cursor: number;
  since: string;
  notice: string;
  has_token?: boolean;
  draft: { number: number; title: string; body: string; sending: boolean } | null;
}

export function GitHubWorkflow({
  bot = "",
  view = "chat",
  onOpenConnectors,
}: {
  bot?: string;
  view?: "chat" | "routines";
  onOpenConnectors?: () => void;
}) {
  const [watch, setWatch] = useState<Watch | null>();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [tone, setTone] = useState<"ok" | "warn" | "error" | "info">("info");
  const [postingReady, setPostingReady] = useState<boolean>();
  const [editing, setEditing] = useState(false);
  const [draftText, setDraftText] = useState("");

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let version = 0;
    let mounted = true;
    function refresh() {
      if (!mounted) return;
      const id = ++version;
      void invoke<Watch | null>("github_status", { bot: bot || null })
        .then(async (value) => {
          if (!mounted || version !== id) return;
          setWatch(value);
          if (value?.draft && !editing) {
            setDraftText(value.draft.body);
          }
          if (
            view === "chat" &&
            value?.bot === bot &&
            value.draft &&
            !value.draft.sending &&
            value.access === "writes_ask_first"
          ) {
            if (typeof value.has_token === "boolean") {
              setPostingReady(value.has_token);
            } else {
              const ready = await invoke<boolean>("github_posting_ready", { bot: bot || null });
              if (mounted && version === id) setPostingReady(ready);
            }
          } else {
            setPostingReady(false);
          }
        })
        .catch((error) => {
          if (mounted && version === id) {
            setPostingReady(false);
            setTone("error");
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
      void off.then((unlisten) => unlisten());
    };
  }, [bot, view, editing]);

  async function run(
    command: string,
    args: Record<string, unknown>,
    success = "",
    pending = "",
    nextTone: "ok" | "warn" | "error" | "info" = "ok",
  ) {
    setBusy(true);
    setTone("info");
    setMessage(pending);
    try {
      const result = await invoke<unknown>(command, args);
      setTone(nextTone);
      setMessage(typeof result === "string" ? result : success);
      if (command === "github_update_draft") {
        setEditing(false);
      }
    } catch (error) {
      setTone("error");
      setMessage(formatBackendError(error));
    } finally {
      window.dispatchEvent(new Event("github-refresh"));
      setBusy(false);
    }
  }

  if (!isTauriRuntime()) return null;
  const draft = watch?.draft;

  if (view === "chat") {
    if (!watch || watch.bot !== bot) return null;
    if (!draft) {
      return message ? (
        <div className="github-review-result" data-tone={tone} role="status">
          <span className="github-review-result__icon" aria-hidden="true">
            {tone === "ok" && <Check size={13} strokeWidth={1.6} />}
            {(tone === "error" || tone === "warn") && <AlertTriangle size={13} strokeWidth={1.6} />}
          </span>
          <span className="github-review-result__text">{message}</span>
          <button
            type="button"
            className="github-review-result__close"
            aria-label="Dismiss message"
            onClick={() => setMessage("")}
          >
            <X size={12} strokeWidth={1.6} aria-hidden="true" />
          </button>
        </div>
      ) : null;
    }

    const needsToken =
      !draft.sending && watch.access === "writes_ask_first" && postingReady === false;
    const status =
      message ||
      (draft.sending
        ? watch.notice
        : watch.access !== "writes_ask_first"
          ? "Enable Writes ask first in this bot's Details to approve posting"
          : needsToken
            ? "Add a GitHub token in Settings → Connectors to publish"
            : watch.notice.startsWith("GitHub ")
              ? watch.notice
              : "");
    const statusTone: "ok" | "warn" | "error" | "info" = message
      ? tone
      : needsToken || watch.access !== "writes_ask_first"
        ? "warn"
        : "info";

    const decide = (approve: boolean) =>
      void run(
        "github_decide",
        { review: watch, approve },
        approve
          ? draft.sending
            ? "Matching reply found on GitHub"
            : `Reply posted to ${watch.repo}#${draft.number}`
          : draft.sending
            ? "Unconfirmed result dismissed"
            : "GitHub draft rejected",
        approve
          ? draft.sending
            ? "Checking GitHub…"
            : "Posting reply…"
          : "Updating draft…",
        approve ? "ok" : "info",
      );

    return (
      <section
        className="approval-card github-review"
        data-risk="medium"
        aria-label="GitHub comment review"
        aria-busy={busy}
      >
        <header className="approval-card__head">
          <div className="approval-card__lead">
            <span className="approval-card__icon-tile" aria-hidden="true">
              <ConnectorLogo service="github" size={17} />
            </span>
            <div className="approval-card__heading">
              <span className="approval-card__title">Review GitHub reply</span>
              <span className="approval-card__subtitle" dir="auto" title={draft.title}>
                {watch.repo}#{draft.number} · {draft.title}
              </span>
            </div>
          </div>
          <div className="approval-card__head-actions">
            <span className="approval-card__risk approval-card__risk--medium">
              Public comment
            </span>
            {!draft.sending && !editing && (
              <button
                type="button"
                className="github-review__edit-btn"
                disabled={busy}
                onClick={() => {
                  setDraftText(draft.body);
                  setEditing(true);
                }}
              >
                <PencilEdit size={13} strokeWidth={1.5} aria-hidden="true" />
                <span>Edit</span>
              </button>
            )}
          </div>
        </header>

        {editing ? (
          <div className="approval-card__code-wrap">
            <div className="github-review__editor">
              <textarea
                aria-label="Edit GitHub reply draft"
                className="github-review__textarea"
                rows={4}
                dir="auto"
                value={draftText}
                onChange={(e) => setDraftText(e.target.value)}
              />
              <div className="approval-card__footer-actions">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    setEditing(false);
                    setDraftText(draft.body);
                  }}
                >
                  Cancel
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={busy || !draftText.trim() || draftText.trim() === draft.body.trim()}
                  loading={busy}
                  onClick={() =>
                    void run(
                      "github_update_draft",
                      { review: watch, body: draftText },
                      "Draft updated",
                      "Saving draft…",
                      "info",
                    )
                  }
                >
                  Save draft
                </Button>
              </div>
            </div>
          </div>
        ) : (
          <div className="approval-card__prose" dir="auto">
            {draft.body}
          </div>
        )}

        {status && (
          <p className="github-review__notice" data-tone={statusTone} role="status">
            {(statusTone === "warn" || statusTone === "error") && (
              <AlertTriangle size={13} strokeWidth={1.5} aria-hidden="true" />
            )}
            {statusTone === "ok" && (
              <Check size={13} strokeWidth={1.5} aria-hidden="true" />
            )}
            <span>{status}</span>
          </p>
        )}

        <footer className="approval-card__footer">
          <div className="approval-card__footer-left">
            <span className="approval-card__scope-note">Once only · public reply</span>
          </div>
          <div className="approval-card__footer-actions">
            <Button type="button" size="md" variant="secondary" disabled={busy} onClick={() => decide(false)}>
              {draft.sending ? "Dismiss" : "Reject"}
            </Button>
            {needsToken && onOpenConnectors ? (
              <Button type="button" size="md" variant="primary" disabled={busy} onClick={onOpenConnectors}>
                Open Connectors
              </Button>
            ) : (
              <Button
                type="button"
                size="md"
                variant="primary"
                loading={busy}
                disabled={
                  busy ||
                  editing ||
                  (!draft.sending && (watch.access !== "writes_ask_first" || !postingReady))
                }
                onClick={() => decide(true)}
              >
                {draft.sending ? "Verify on GitHub" : "Approve & post"}
              </Button>
            )}
          </div>
        </footer>
      </section>
    );
  }

  const assigned = watch?.bot === bot ? watch : null;
  if (!assigned) return null;

  return (
    <details className="routine-disclosure">
      <summary>
        <ConnectorLogo service="github" size={18} />
        <span>GitHub issue watch</span>
        <small>{tone === "error" ? "Needs attention" : draft ? "Review" : assigned.access === "off" ? "Off" : "On"}</small>
        <ChevronRight size={15} aria-hidden="true" />
      </summary>
      <section className="routine-item">
        <p className="field__hint">
          {assigned.repo} ·{" "}
          {draft ? "Review draft in chat" : assigned.access === "off" ? "Off" : assigned.notice}
        </p>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          disabled={busy || Boolean(draft) || assigned.access === "off"}
          loading={busy}
          onClick={() =>
            void run("github_check", { bot: bot || null }, "Checked repository.", "Checking GitHub…", "ok")
          }
        >
          Check now
        </Button>
        {message && (
          <div className="connector-feedback" data-tone={tone} role="status">
            <span>{message}</span>
          </div>
        )}
      </section>
    </details>
  );
}
