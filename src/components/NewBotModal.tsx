import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronRight, Dice, Laptop, Server } from "@/components/icons";

const FOLD_SPRING = { type: "spring", stiffness: 420, damping: 32, mass: 0.72 } as const;
const CHEVRON_SPRING = { type: "spring", stiffness: 460, damping: 28, mass: 0.65 } as const;
import type { CreateBotRequest, ExecutionTarget } from "../types/bot";
import { BotAvatar, type BotMood } from "./BotAvatar";
import { AvatarPicker } from "./bot-avatar/AvatarPicker";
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
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

const WINDOWS_RESERVED = new Set([
  "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
  "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
]);

const SUGGESTED_NAMES = [
  "Milo",
  "Lumi",
  "Koda",
  "Sora",
  "Nova",
  "Moss",
  "Pip",
  "Vega",
  "Fern",
  "Ori",
  "Atlas",
  "Echo",
  "Bramble",
  "Cinder",
  "Clover",
  "Nori",
];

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
  const [editingRole, setEditingRole] = useState(false);
  const [description, setDescription] = useState("");
  const [avatarId, setAvatarId] = useState("wisk");
  const [previewMood, setPreviewMood] = useState<BotMood>("idle");
  const [executionTarget, setExecutionTarget] = useState<ExecutionTarget>("local");
  const [showAdvanced, setShowAdvanced] = useState(false);

  const nameRef = useRef<HTMLInputElement>(null);
  const roleRef = useRef<HTMLInputElement>(null);
  const winkTimerRef = useRef<number | null>(null);

  // Radix Dialog handles focus trap, Escape and focus restore; we only reset the form.
  useEffect(() => {
    if (!open) return;
    setName("");
    setCustomId("");
    setRole("");
    setEditingRole(false);
    setDescription("");
    setAvatarId("wisk");
    setPreviewMood("idle");
    setExecutionTarget("local");
    setShowAdvanced(false);
  }, [open]);

  useEffect(() => {
    return () => {
      if (winkTimerRef.current !== null) window.clearTimeout(winkTimerRef.current);
    };
  }, []);

  function triggerPreviewWink() {
    setPreviewMood("done");
    if (winkTimerRef.current !== null) window.clearTimeout(winkTimerRef.current);
    winkTimerRef.current = window.setTimeout(() => setPreviewMood("idle"), 950);
  }

  function handleAvatarChange(nextId: string) {
    setAvatarId(nextId);
    triggerPreviewWink();
  }

  function handleShuffleName() {
    const current = name.trim().toLowerCase();
    const pool = SUGGESTED_NAMES.filter((n) => n.toLowerCase() !== current);
    const next = pool[Math.floor(Math.random() * pool.length)] ?? SUGGESTED_NAMES[0];
    setName(next);
    triggerPreviewWink();
    nameRef.current?.focus();
  }

  function openRoleInput() {
    setEditingRole(true);
    window.requestAnimationFrame(() => roleRef.current?.focus());
  }

  const trimmedCustomId = customId.trim();
  const explicitIdError = trimmedCustomId ? validateExplicitId(trimmedCustomId) : null;
  const derivedSlug = sanitizeFromName(name);
  const previewId = trimmedCustomId || derivedSlug || "my-bot";
  const canCreate = Boolean(name.trim()) && !busy && !explicitIdError;

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!canCreate) return;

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
        style={{
          borderRadius: 28,
          background: "var(--paper)",
          boxShadow: "var(--shadow-modal), var(--hairline-inset)",
        }}
        onOpenAutoFocus={(e) => {
          e.preventDefault();
          nameRef.current?.focus();
        }}
      >
        <DialogHeader className="creator-header">
          <DialogTitle
            className="creator-header__title"
            style={{ fontWeight: 700, letterSpacing: "-0.03em" }}
          >
            Create new bot
          </DialogTitle>
          <DialogDescription className="sr-only">
            Pick a mascot, give your bot a name, and create its local folder.
          </DialogDescription>
        </DialogHeader>

        <form className="modal__form" onSubmit={handleSubmit}>
          <div className="creator-stage">
            {error && (
              <div className="banner banner--error creator-stage__banner" role="alert">
                <p className="banner__text">{error}</p>
              </div>
            )}

            <div className="creator-hero">
              <button
                type="button"
                className="creator-preview__avatar-btn jelly-mascot jelly-pressable"
                onClick={triggerPreviewWink}
                aria-label="Preview mascot reaction"
                title="Click to test expression"
              >
                <BotAvatar
                  avatarId={avatarId}
                  name={name.trim() || "New bot"}
                  size="xl"
                  mood={previewMood}
                  decorative
                />
              </button>
            </div>

            <div className="creator-identity">
              <div
                className="creator-name-pill"
                style={{
                  borderRadius: 999,
                  background: "var(--faint)",
                  boxShadow: "var(--hairline-inset)",
                }}
              >
                <input
                  ref={nameRef}
                  id="new-bot-name"
                  type="text"
                  className="creator-name-pill__input"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="Name your bot"
                  aria-label="Bot name"
                  autoComplete="off"
                  required
                />
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      type="button"
                      className="creator-name-pill__shuffle jelly-pressable"
                      onClick={handleShuffleName}
                      aria-label="Suggest a random bot name"
                      style={{ borderRadius: "50%" }}
                    >
                      <Dice size={15} strokeWidth={1.6} aria-hidden="true" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent>Random name</TooltipContent>
                </Tooltip>
              </div>

              {editingRole || role.trim().length > 0 ? (
                <input
                  ref={roleRef}
                  id="new-bot-role"
                  type="text"
                  className="creator-role-inline"
                  value={role}
                  onChange={(e) => setRole(e.target.value)}
                  onBlur={() => {
                    if (!role.trim()) setEditingRole(false);
                  }}
                  placeholder="Add a role (e.g. Research & writing)"
                  aria-label="Bot role (optional)"
                  autoComplete="off"
                />
              ) : (
                <button
                  type="button"
                  className="creator-role-trigger jelly-pressable"
                  onClick={openRoleInput}
                  style={{ borderRadius: 999 }}
                >
                  Add a role
                </button>
              )}
            </div>

            <div className="creator-picker-stage">
              <AvatarPicker value={avatarId} onChange={handleAvatarChange} />
            </div>

            <AnimatePresence initial={false}>
              {showAdvanced && (
                <motion.div
                  key="creator-advanced-fold"
                  initial={{ height: 0, opacity: 0 }}
                  animate={{ height: "auto", opacity: 1 }}
                  exit={{ height: 0, opacity: 0 }}
                  transition={FOLD_SPRING}
                  style={{ overflow: "hidden", width: "100%" }}
                >
                  <div
                    className="creator-drawer jx-face"
                    role="region"
                    aria-label="Folder and execution options"
                    style={{
                      borderRadius: 20,
                      background: "var(--faint)",
                      boxShadow: "var(--hairline-inset)",
                    }}
                  >
                    <div className="field">
                      <label className="field__label" htmlFor="new-bot-id">
                        Folder ID
                      </label>
                      <Input
                        id="new-bot-id"
                        className="rounded-full jx-mono"
                        style={{ fontFamily: "var(--font-mono)" }}
                        value={customId}
                        onChange={(e) => setCustomId(e.target.value)}
                        placeholder={derivedSlug || "my-bot"}
                      />
                      {explicitIdError ? (
                        <span className="field__hint field__hint--error">{explicitIdError}</span>
                      ) : (
                        <span className="field__hint">
                          Stored on disk at{" "}
                          <code className="jx-mono" style={{ fontFamily: "var(--font-mono)" }}>
                            bots/{previewId}/
                          </code>
                        </span>
                      )}
                    </div>

                    <div className="field">
                      <label className="field__label" htmlFor="new-bot-desc">
                        Description
                      </label>
                      <Textarea
                        id="new-bot-desc"
                        className="rounded-[16px]"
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
                </motion.div>
              )}
            </AnimatePresence>
          </div>

          <footer className="creator-footer">
            <button
              type="button"
              className={`creator-footer__options jelly-pressable ${showAdvanced ? "creator-footer__options--open" : ""} ${explicitIdError ? "creator-footer__options--error" : ""}`}
              aria-expanded={showAdvanced}
              onClick={() => setShowAdvanced((v) => !v)}
              title="Customize folder ID, description, and Local vs. 24/7 mode"
              style={{ borderRadius: 999 }}
            >
              <span
                className="creator-footer__path jx-mono jx-tabular"
                style={{ fontFamily: "var(--font-mono)", fontVariantNumeric: "tabular-nums" }}
              >
                bots/{previewId}/ · {executionTarget === "remote" ? "24/7" : "Local"}
              </span>
              <motion.span
                animate={{ rotate: showAdvanced ? 90 : 0 }}
                transition={CHEVRON_SPRING}
                style={{ display: "inline-flex", alignItems: "center" }}
                aria-hidden="true"
              >
                <ChevronRight size={13} strokeWidth={1.6} />
              </motion.span>
            </button>

            <div className="creator-footer__actions">
              <button
                type="button"
                className="creator-btn creator-btn--ghost jelly-pressable"
                onClick={onClose}
                disabled={busy}
                style={{ borderRadius: 999, fontWeight: 600 }}
              >
                Cancel
              </button>
              <button
                type="submit"
                className="creator-btn creator-btn--primary jelly-pressable"
                disabled={!canCreate}
                style={{
                  borderRadius: 999,
                  background: "var(--action)",
                  color: "var(--action-ink, #ffffff)",
                  fontWeight: 600,
                }}
              >
                {busy ? "Creating..." : "Create"}
              </button>
            </div>
          </footer>
        </form>
      </DialogContent>
    </Dialog>
  );
}
