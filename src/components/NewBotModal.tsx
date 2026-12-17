import { useEffect, useRef, useState } from "react";
import { Laptop, Server, X } from "lucide-react";
import { AVATAR_OPTIONS } from "../assets/avatars";
import type { CreateBotRequest, ExecutionTarget } from "../types/bot";
import { BotAvatar } from "./BotAvatar";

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

  const modalRef = useRef<HTMLDivElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    setName("");
    setCustomId("");
    setRole("");
    setDescription("");
    setAvatarId("wisk");
    setExecutionTarget("local");

    const timer = window.setTimeout(() => nameRef.current?.focus(), 20);
    return () => {
      window.clearTimeout(timer);
      previousFocusRef.current?.focus();
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !busy) {
        onClose();
        return;
      }
      if (e.key === "Tab" && modalRef.current) {
        const focusables = modalRef.current.querySelectorAll<HTMLElement>(
          'button:not([disabled]):not([tabindex="-1"]), input:not([disabled]), textarea:not([disabled]), select:not([disabled])',
        );
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, busy, onClose]);

  if (!open) return null;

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
    <div
      className="modal-backdrop"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      <div
        ref={modalRef}
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-labelledby="new-bot-modal-title"
      >
        <header className="modal__header">
          <h2 id="new-bot-modal-title" className="modal__title">
            Create New Bot
          </h2>
          <button
            type="button"
            className="btn btn--icon"
            onClick={onClose}
            disabled={busy}
            aria-label="Close modal"
          >
            <X size={15} aria-hidden="true" />
          </button>
        </header>

        <form className="modal__form" onSubmit={handleSubmit}>
          <div className="modal__body">
            {error && (
              <div className="banner banner--error" role="alert">
                <p className="banner__text">{error}</p>
              </div>
            )}

            <div className="field">
              <label className="field__label" htmlFor="new-bot-name">
                Bot Name
              </label>
              <input
                ref={nameRef}
                id="new-bot-name"
                className="input"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="e.g. Docs Writer"
                required
              />
            </div>

            <div className="field">
              <label className="field__label" htmlFor="new-bot-id">
                Folder ID (optional)
              </label>
              <input
                id="new-bot-id"
                className="input"
                value={customId}
                onChange={(e) => setCustomId(e.target.value)}
                placeholder={derivedSlug || "docs-writer"}
              />
              {explicitIdError ? (
                <span className="field__hint field__hint--error">{explicitIdError}</span>
              ) : (
                <span className="field__hint">
                  Stored locally at <code>bots/{previewId}/</code>
                </span>
              )}
            </div>

            <div className="field">
              <label className="field__label" htmlFor="new-bot-role">
                Role
              </label>
              <input
                id="new-bot-role"
                className="input"
                value={role}
                onChange={(e) => setRole(e.target.value)}
                placeholder="e.g. Technical Documentation Editor"
              />
            </div>

            <div className="field">
              <label className="field__label" htmlFor="new-bot-desc">
                Description
              </label>
              <textarea
                id="new-bot-desc"
                className="textarea"
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                placeholder="Brief summary of this bot's purpose"
              />
            </div>

            <div className="field">
              <span className="field__label">Avatar</span>
              <div className="avatar-picker" role="radiogroup" aria-label="Choose avatar">
                {AVATAR_OPTIONS.map((opt, idx) => {
                  const selected = avatarId === opt.id;
                  return (
                    <button
                      key={opt.id}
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

            <div className="field">
              <span className="field__label" id="new-bot-target-label">
                Execution Target
              </span>
              <div className="segmented" role="group" aria-labelledby="new-bot-target-label">
                <button
                  type="button"
                  aria-pressed={executionTarget === "local"}
                  className={`segmented__btn ${
                    executionTarget === "local" ? "segmented__btn--active" : ""
                  }`}
                  onClick={() => setExecutionTarget("local")}
                >
                  <Laptop size={13} aria-hidden="true" />
                  <span>Local (0 DH)</span>
                </button>
                <button
                  type="button"
                  aria-pressed={executionTarget === "remote"}
                  className={`segmented__btn ${
                    executionTarget === "remote" ? "segmented__btn--active" : ""
                  }`}
                  onClick={() => setExecutionTarget("remote")}
                >
                  <Server size={13} aria-hidden="true" />
                  <span>24/7 Daemon</span>
                </button>
              </div>
            </div>
          </div>

          <footer className="modal__footer">
            <button type="button" className="btn" onClick={onClose} disabled={busy}>
              Cancel
            </button>
            <button
              type="submit"
              className="btn btn--primary"
              disabled={busy || !name.trim() || Boolean(explicitIdError)}
            >
              {busy ? "Creating..." : "Create Bot"}
            </button>
          </footer>
        </form>
      </div>
    </div>
  );
}
