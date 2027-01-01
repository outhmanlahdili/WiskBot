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
      <DialogContent className="room-dialog">
        <DialogHeader>
          <DialogTitle>New room</DialogTitle>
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
            <Input autoFocus value={name} placeholder="Website project" maxLength={80}
              onChange={(e) => setName(e.target.value)} required />
          </label>
          <fieldset>
            <legend>Members · {members.length} selected</legend>
            <div className="room-picker">
              {bots.map((bot) => (
                <label key={bot.id}>
                  <BotAvatar avatarId={bot.avatar_id} name={bot.name} size="sm" decorative />
                  <span className="truncate">{bot.name} <small>@{bot.id}</small></span>
                  {bot.status.kind !== "ok" && <small>Repair config</small>}
                  <input type="checkbox" checked={members.includes(bot.id)}
                    disabled={saving || bot.status.kind !== "ok"}
                    onChange={(e) => setMembers(e.target.checked
                      ? [...members, bot.id] : members.filter((id) => id !== bot.id))} />
                </label>
              ))}
            </div>
          </fieldset>
          {bots.filter((b) => b.status.kind === "ok").length < 2 &&
            <p className="banner__text">Create or repair a second bot to start a room.</p>}
          {error && <p role="alert" className="field__hint--error">{error}</p>}
          <div className="room-dialog__actions">
            <Button type="button" variant="ghost" onClick={onClose} disabled={saving}>Cancel</Button>
            <Button type="submit" disabled={saving || !name.trim() || members.length < 2}>Create room</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
