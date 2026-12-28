import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBackendError } from "../api/bots";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { Textarea } from "./ui/textarea";

export interface GmailDraft {
  account: string;
  message: string;
  subject: string;
  from: string;
  body: string;
}

export function GmailDraftReview({ bot, draft, onClose }: {
  bot: string;
  draft: GmailDraft;
  onClose: () => void;
}) {
  const [copy, setCopy] = useState(draft.body);
  const [copied, setCopied] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  async function dismiss() {
    setPending(true);
    try {
      await invoke("gmail_watch_dismiss", { bot, account: draft.account, message: draft.message });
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

  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent className="max-h-[90vh] overflow-y-auto">
        <DialogHeader className="min-w-0 pr-6">
          <DialogTitle className="break-words">{draft.subject}</DialogTitle>
          <DialogDescription className="break-words">
            From {draft.from || "unknown sender"} · {draft.account}
          </DialogDescription>
        </DialogHeader>
        <label className="field">
          <span className="field__label">Reply draft</span>
          <Textarea className="min-h-36 max-h-[40vh] overflow-y-auto" value={copy}
            onChange={(event) => { setCopy(event.target.value); setCopied(false); }} />
          <span className="field__hint">Copy your edits before closing. Send the reply manually in Gmail.</span>
        </label>
        {error && <p role="alert" className="field__hint">{error}</p>}
        <DialogFooter>
          <Button type="button" variant="ghost" disabled={pending} onClick={() => void dismiss()}>
            Dismiss draft
          </Button>
          <Button type="button" disabled={pending || !copy.trim()} onClick={() => void copyReply()}>
            {copied ? "Copied" : "Copy reply"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
