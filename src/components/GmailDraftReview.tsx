import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError } from "../api/bots";
import type { GmailDraftSendResult } from "../types/bot";
import { AlertTriangle, Check, SolidSend } from "./icons";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Textarea } from "./ui/textarea";

export interface GmailDraft {
  account: string;
  message: string;
  subject: string;
  from: string;
  body: string;
  thread_id?: string | null;
  reply_to?: string | null;
  sending?: boolean;
  digest_sha256?: string;
  can_send?: boolean;
}

export function GmailDraftReview({ bot, draft, onClose, onUpdated }: {
  bot: string;
  draft: GmailDraft;
  onClose: () => void;
  onUpdated?: () => void;
}) {
  const [savedDraft, setSavedDraft] = useState<GmailDraft>(draft);
  const [copy, setCopy] = useState(draft.body);
  const [copied, setCopied] = useState(false);
  const [pending, setPending] = useState(false);
  const [confirmingSend, setConfirmingSend] = useState(false);
  const [sentResult, setSentResult] = useState<GmailDraftSendResult | null>(null);
  const [error, setError] = useState("");

  const recipient = (savedDraft.reply_to || savedDraft.from || "").trim();
  const canSend = savedDraft.can_send === true;
  const bodyEdited = copy !== savedDraft.body;

  async function dismiss() {
    setPending(true);
    setError("");
    try {
      await invoke("gmail_watch_dismiss", { bot, account: savedDraft.account, message: savedDraft.message });
      onUpdated?.();
      onClose();
    } catch (err) {
      setError(formatBackendError(err));
      setPending(false);
    }
  }

  async function copyReply() {
    try {
      await navigator.clipboard.writeText(copy);
      setCopied(true);
      setError("");
    } catch {
      setError("Could not copy the reply. Select the text and press Ctrl+C.");
    }
  }

  async function approveAndSend() {
    if (!canSend || !recipient || !copy.trim() || pending) return;
    setPending(true);
    setError("");
    try {
      let activeDraft = savedDraft;
      if (bodyEdited) {
        activeDraft = await invoke<GmailDraft>("gmail_watch_update_draft", {
          bot,
          account: savedDraft.account,
          message: savedDraft.message,
          body: copy,
        });
        setSavedDraft(activeDraft);
      }
      const result = await invoke<GmailDraftSendResult>("gmail_watch_send_draft", {
        bot,
        account: activeDraft.account,
        message: activeDraft.message,
        to: recipient,
        subject: activeDraft.subject,
        body: copy,
        expectedDigest: activeDraft.digest_sha256 ?? "",
      });
      setSentResult(result);
      setConfirmingSend(false);
      onUpdated?.();
    } catch (err) {
      setError(formatBackendError(err));
    } finally {
      setPending(false);
    }
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !pending) onClose(); }}>
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        <DialogHeader className="min-w-0 pr-6">
          <DialogTitle className="break-words">{savedDraft.subject}</DialogTitle>
          <DialogDescription className="break-words">
            From {savedDraft.from || "unknown sender"} · {savedDraft.account}
          </DialogDescription>
        </DialogHeader>

        {sentResult ? (
          <div
            className="rounded-lg p-3 space-y-1.5 text-[13px]"
            style={{ background: "var(--brand-emerald-soft)", color: "var(--brand-emerald-ink)" }}
            role="status"
          >
            <div className="flex items-center gap-1.5 font-semibold">
              <Check size={15} strokeWidth={1.75} aria-hidden="true" />
              <span>Reply sent</span>
            </div>
            <p className="break-words">{sentResult.message || `Sent to ${sentResult.to}`}</p>
            <div className="text-[12px] opacity-85 space-y-0.5 break-words">
              <div>To: {sentResult.to}</div>
              <div>Subject: {sentResult.subject}</div>
              {sentResult.sent_id && <div>Message ID: {sentResult.sent_id}</div>}
            </div>
          </div>
        ) : (
          <>
            <label className="field">
              <span className="field__label">Reply draft</span>
              <Textarea
                className="min-h-36 max-h-[40vh] overflow-y-auto"
                value={copy}
                disabled={pending || Boolean(savedDraft.sending)}
                onChange={(event) => {
                  setCopy(event.target.value);
                  setCopied(false);
                  setConfirmingSend(false);
                }}
              />
              <span className="field__hint">
                {canSend
                  ? "Review or edit your reply, then approve sending via Gmail or copy it manually."
                  : "Copy your edits before closing. Send the reply manually in Gmail."}
              </span>
            </label>

            {savedDraft.sending && (
              <p role="status" className="field__hint">
                This draft is already marked as sending. Refresh the inbox before retrying.
              </p>
            )}

            {confirmingSend && canSend && (
              <div
                className="rounded-lg p-3 space-y-2 text-[12.5px]"
                style={{ background: "var(--bg-sidebar)", color: "var(--text-primary)" }}
                role="region"
                aria-label="Confirm email send"
              >
                <div className="font-semibold">Confirm exact email to send</div>
                <div className="space-y-0.5 break-words" style={{ color: "var(--text-secondary)" }}>
                  <div>
                    <strong style={{ color: "var(--text-primary)" }}>To:</strong> {recipient || "Missing recipient"}
                  </div>
                  <div>
                    <strong style={{ color: "var(--text-primary)" }}>Subject:</strong> {savedDraft.subject}
                  </div>
                  <div>
                    <strong style={{ color: "var(--text-primary)" }}>Account:</strong> {savedDraft.account}
                  </div>
                </div>
                {bodyEdited && (
                  <p className="text-[12px]" style={{ color: "var(--text-muted)" }}>
                    Your edited reply will be saved and its digest verified before sending.
                  </p>
                )}
              </div>
            )}
          </>
        )}

        {error && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-lg px-3 py-2 text-[12.5px] break-words"
            style={{ background: "var(--danger-bg)", color: "var(--danger-text)" }}
          >
            <AlertTriangle size={14} strokeWidth={1.6} className="mt-0.5 shrink-0" aria-hidden="true" />
            <span>{error}</span>
          </div>
        )}

        <DialogFooter className="flex-wrap">
          {sentResult ? (
            <Button type="button" onClick={onClose}>
              Done
            </Button>
          ) : confirmingSend && canSend ? (
            <>
              <Button
                type="button"
                variant="ghost"
                disabled={pending}
                onClick={() => setConfirmingSend(false)}
              >
                Back
              </Button>
              <Button
                type="button"
                disabled={pending || !copy.trim() || !recipient || Boolean(savedDraft.sending)}
                onClick={() => void approveAndSend()}
              >
                <SolidSend size={14} aria-hidden="true" />
                {pending ? "Sending…" : "Confirm & Send"}
              </Button>
            </>
          ) : (
            <>
              <Button type="button" variant="ghost" disabled={pending} onClick={() => void dismiss()}>
                Dismiss draft
              </Button>
              <Button
                type="button"
                variant={canSend ? "secondary" : "default"}
                disabled={pending || !copy.trim()}
                onClick={() => void copyReply()}
              >
                {copied ? "Copied" : "Copy reply"}
              </Button>
              {canSend && (
                <Button
                  type="button"
                  disabled={pending || !copy.trim() || !recipient || Boolean(savedDraft.sending)}
                  onClick={() => {
                    setError("");
                    setConfirmingSend(true);
                  }}
                >
                  <SolidSend size={14} aria-hidden="true" />
                  Approve &amp; Send
                </Button>
              )}
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
