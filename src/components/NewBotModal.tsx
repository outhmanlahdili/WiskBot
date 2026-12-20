import { useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Laptop, Server } from "@/components/icons";
import { AVATAR_OPTIONS } from "../assets/avatars";
import type { CreateBotRequest, ExecutionTarget } from "../types/bot";
import { BotAvatar } from "./BotAvatar";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { SegmentedControl } from "@/components/ui/segmented-control-clean";
import { Textarea } from "@/components/ui/textarea";

const WINDOWS_RESERVED = new Set([
  "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
  "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
]);

interface NewBotModalProps {
  open: boolean;
  busy: boolean;
  error: string | null;
  onClose: () => void;
  onCreate: (request: CreateBotRequest) => Promise<void>;
}

/** Matches Rust `sanitize_bot_id` exactly for auto-derived display-name slugs. */
function sanitizeFromName(input: string): string {
  const trimmed = input.trim().toLowerCase();
  let slug = "";
  let lastWasSep = false;

  for (const ch of trimmed) {
    if (/^[a-z0-9]$/.test(ch)) {
      slug += ch;
      lastWasSep = false;
    } else if ((ch === "-" || ch === "_" || /\s/.test(ch)) && slug.length > 0 && !lastWasSep) {
      slug += "-";
      lastWasSep = true;
    }
    if (slug.length >= 48) break;
  }

  return slug.replace(/^[-_]+|[-_]+$/g, "");
}

function validateExplicitId(id: string): string | null {
  if (id.length > 48) return "Folder ID must be at most 48 characters.";
  if (!/^[a-z0-9][a-z0-9_-]*$/.test(id) || /[-_]$/.test(id)) {
    return "Use lowercase letters, digits, '-' or '_', starting and ending with a letter/digit.";
  }
  if (WINDOWS_RESERVED.has(id)) return "Folder ID uses a reserved Windows filename.";
  return null;
}

export function NewBotModal({
  open,
  busy,
  error,
  onClose,
  onCreate,
}: NewBotModalProps) {
  const [name, setName] = useState("");
  const [customId, setCustomId] = useState("");
  const [role, setRole] = useState("");
  const [description, setDescription] = useState("");
  const [avatarId, setAvatarId] = useState("wisk");
  const [executionTarget, setExecutionTarget] = useState<ExecutionTarget>("local");
  const [showAdvanced, setShowAdvanced] = useState(false);

  const nameRef = useRef<HTMLInputElement>(null);
  const avatarBtnRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // Radix Dialog handles focus trap, Escape and focus restore; we only reset the form.
  useEffect(() => {
    if (!open) return;
    setName("");
    setCustomId("");
    setRole("");
    setDescription("");
    setAvatarId("wisk");
    setExecutionTarget("local");
    setShowAdvanced(false);
  }, [open]);

  const trimmedCustomId = customId.trim();
  const explicitIdError = trimmedCustomId ? validateExplicitId(trimmedCustomId) : null;
  const derivedSlug = sanitizeFromName(name);
  const previewId = trimmedCustomId || derivedSlug || "my-bot";

  function handleAvatarKeyDown(e: React.KeyboardEvent<HTMLButtonElement>, index: number) {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (index + 1) % AVATAR_OPTIONS.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (index - 1 + AVATAR_OPTIONS.length) % AVATAR_OPTIONS.length;
    }
    if (nextIdx !== null) {
      e.preventDefault();
      setAvatarId(AVATAR_OPTIONS[nextIdx].id);
      avatarBtnRefs.current[nextIdx]?.focus();
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!name.trim() || busy || explicitIdError) return;

    await onCreate({
      name: name.trim(),
      id: trimmedCustomId ? trimmedCustomId : null,
      role: role.trim() || "Assistant",
      description: description.trim(),
      avatar_id: avatarId,
      execution_target: executionTarget,
    });
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
    >
      <DialogContent
        className="modal modal--creator gap-0 p-0 sm:max-w-none"
        showCloseButton={!busy}
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          nameRef.current?.focus();
        }}
      >
        <DialogHeader className="modal__header">
          <DialogTitle className="modal__title">Create new bot</DialogTitle>
          <DialogDescription className="sr-only">
            Name your bot, pick a mascot, and create its local folder.
          </DialogDescription>
        </DialogHeader>

        <form className="modal__form" onSubmit={handleSubmit}>
          <div className="modal__body">
            {error && (
              <div className="banner banner--error" role="alert">
                <p className="banner__text">{error}</p>
              </div>
            )}

            <div className="creator-preview">
              <BotAvatar
                avatarId={avatarId}
                name={name.trim() || "New bot"}
                size="xl"
                decorative
              />
              <div className="creator-preview__meta">
                <span className="creator-preview__name">{name.trim() || "New bot"}</span>
                <span className="creator-preview__path">
                  {role.trim() || "Local assistant"} · <code>bots/{previewId}/</code>
                </span>
              </div>
            </div>

            <div className="field">
              <label className="field__label" htmlFor="new-bot-name">
                Name
              </label>
              <Input
                ref={nameRef}
                id="new-bot-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Bot name"
                required
              />
            </div>

            <div className="field">
              <label className="field__label" htmlFor="new-bot-role">
                Role (optional)
              </label>
              <Input
                id="new-bot-role"
                value={role}
                onChange={(e) => setRole(e.target.value)}
                placeholder="e.g. Technical documentation & review"
              />
            </div>

            <div className="field">
              <span className="field__label">Mascot</span>
              <div className="avatar-picker avatar-picker--centered" role="radiogroup" aria-label="Choose avatar">
                {AVATAR_OPTIONS.map((opt, idx) => {
                  const selected = avatarId === opt.id;
                  return (
                    <button
                      key={opt.id}
                      ref={(el) => {
                        avatarBtnRefs.current[idx] = el;
                      }}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      aria-label={opt.label}
                      tabIndex={selected ? 0 : -1}
                      title={opt.label}
                      className={`avatar-option ${selected ? "avatar-option--selected" : ""}`}
                      onClick={() => setAvatarId(opt.id)}
                      onKeyDown={(e) => handleAvatarKeyDown(e, idx)}
                    >
                      <BotAvatar avatarId={opt.id} name={opt.label} size="sm" decorative />
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="creator-advanced">
              <button
                type="button"
                className="creator-advanced__toggle"
                aria-expanded={showAdvanced}
                onClick={() => setShowAdvanced((v) => !v)}
              >
                {showAdvanced ? (
                  <ChevronDown size={13} aria-hidden="true" />
                ) : (
                  <ChevronRight size={13} aria-hidden="true" />
                )}
                <span>Folder ID, description &amp; execution mode</span>
              </button>

              {showAdvanced && (
                <div className="creator-advanced__body">
                  <div className="field">
                    <label className="field__label" htmlFor="new-bot-id">
                      Custom Folder ID
                    </label>
                    <Input
                      id="new-bot-id"
                      value={customId}
                      onChange={(e) => setCustomId(e.target.value)}
                      placeholder={derivedSlug || "my-bot"}
                    />
                    {explicitIdError ? (
                      <span className="field__hint field__hint--error">{explicitIdError}</span>
                    ) : (
                      <span className="field__hint">
                        Creates <code>bots/{previewId}/</code> with editable Markdown &amp; JSON.
                      </span>
                    )}
                  </div>

                  <div className="field">
                    <label className="field__label" htmlFor="new-bot-desc">
                      Description
                    </label>
                    <Textarea
                      id="new-bot-desc"
                      value={description}
                      onChange={(e) => setDescription(e.target.value)}
                      placeholder="Short note about what this bot focuses on"
                    />
                  </div>

                  <div className="field">
                    <span className="field__label" id="new-bot-target-label">
                      Execution Mode
                    </span>
                    <SegmentedControl<ExecutionTarget>
                      aria-labelledby="new-bot-target-label"
                      variant="tray"
                      size="sm"
                      fullWidth
                      value={executionTarget}
                      onChange={setExecutionTarget}
                      options={[
                        { value: "local", label: "Local", icon: <Laptop size={14} strokeWidth={1.5} /> },
                        { value: "remote", label: "24/7 Daemon", icon: <Server size={14} strokeWidth={1.5} /> },
                      ]}
                    />
                  </div>
                </div>
              )}
            </div>
          </div>

          <footer className="modal__footer">
            <Button type="button" variant="outline" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            <Button
              type="submit"
              disabled={!name.trim() || busy || Boolean(explicitIdError)}
            >
              {busy ? "Creating" : "Create Bot"}
            </Button>
          </footer>
        </form>
      </DialogContent>
    </Dialog>
  );
}
