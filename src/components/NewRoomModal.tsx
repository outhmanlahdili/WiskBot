import { useState } from "react";
import { createRoom, formatBackendError } from "@/api/bots";
import type { BotSummary, Room } from "@/types/bot";
import { BotAvatar } from "./BotAvatar";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

interface Props {
  bots: BotSummary[];
  onClose: () => void;
  onCreated: (room: Room) => void;
}

export function NewRoomModal({ bots, onClose, onCreated }: Props) {
  const [name, setName] = useState("");
  const [members, setMembers] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);

  return (
    <Dialog open onOpenChange={(open) => { if (!open && !saving) onClose(); }}>
      <DialogContent
        className="room-dialog"
        style={{
          borderRadius: 28,
          background: "var(--paper)",
          boxShadow: "var(--shadow-modal), var(--hairline-inset)",
        }}
      >
        <DialogHeader>
          <DialogTitle style={{ fontWeight: 700, letterSpacing: "-0.03em" }}>
            New room
          </DialogTitle>
          <DialogDescription>
            Choose at least two bots. Each bot you address receives the shared conversation through its own provider.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={async (e) => {
          e.preventDefault();
          if (saving || members.length < 2 || !name.trim()) return;
          setSaving(true);
          try {
            onCreated(await createRoom(name.trim(), members));
          } catch (err) {
            setError(formatBackendError(err));
            setSaving(false);
          }
        }}>
          <label className="field">Room name
            <Input
              autoFocus
              className="rounded-full"
              value={name}
              placeholder="Website project"
              maxLength={80}
              onChange={(e) => setName(e.target.value)}
              required
            />
          </label>
          <fieldset>
            <legend className="flex items-center gap-2">
              <span>Members</span>
              <span
                className="jx-mono jx-tabular"
                style={{
                  fontFamily: "var(--font-mono)",
                  fontVariantNumeric: "tabular-nums",
                  fontSize: 11,
                  fontWeight: 600,
                  padding: "1px 8px",
                  borderRadius: 999,
                  background: members.length >= 2 ? "var(--action)" : "var(--control-gray)",
                  color: members.length >= 2 ? "var(--action-ink, #ffffff)" : "var(--sub)",
                }}
              >
                {members.length} selected
              </span>
            </legend>
            <div
              className="room-picker jx-face"
              style={{
                borderRadius: 20,
                background: "var(--faint)",
                boxShadow: "var(--hairline-inset)",
              }}
            >
              {bots.map((bot) => (
                <label key={bot.id} className="jx-row jelly-pressable" style={{ borderRadius: 14 }}>
                  <BotAvatar avatarId={bot.avatar_id} name={bot.name} size="sm" decorative />
                  <span className="truncate font-medium">
                    {bot.name}{" "}
                    <small className="jx-mono" style={{ fontFamily: "var(--font-mono)", color: "var(--sub)" }}>
                      @{bot.id}
                    </small>
                  </span>
                  {bot.status.kind !== "ok" && <small style={{ color: "var(--warning-text)" }}>Repair config</small>}
                  <input
                    type="checkbox"
                    checked={members.includes(bot.id)}
                    disabled={saving || bot.status.kind !== "ok"}
                    onChange={(e) => setMembers(e.target.checked
                      ? [...members, bot.id] : members.filter((id) => id !== bot.id))}
                  />
                </label>
              ))}
            </div>
          </fieldset>
          {bots.filter((b) => b.status.kind === "ok").length < 2 &&
            <p className="banner__text">Create or repair a second bot to start a room.</p>}
          {error && <p role="alert" className="field__hint--error">{error}</p>}
          <div className="room-dialog__actions">
            <Button
              type="button"
              variant="ghost"
              className="jelly-pressable rounded-full"
              onClick={onClose}
              disabled={saving}
            >
              Cancel
            </Button>
            <Button
              type="submit"
              className="jelly-pressable rounded-full"
              style={{
                background: "var(--action)",
                color: "var(--action-ink, #ffffff)",
                fontWeight: 600,
              }}
              disabled={saving || !name.trim() || members.length < 2}
            >
              Create room
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
