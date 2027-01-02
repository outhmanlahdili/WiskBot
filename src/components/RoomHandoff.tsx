import { useState } from "react";
import type { BotSummary, ChatMessage } from "@/types/bot";
import { roomAddress } from "@/lib/rooms";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "./ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./ui/select";
import { Textarea } from "./ui/textarea";

interface Props {
  reply: ChatMessage;
  members: BotSummary[];
  onConfirm: (content: string, source: string) => Promise<boolean>;
}

export function RoomHandoff({ reply, members, onConfirm }: Props) {
  const targets = members.filter((m) => m.id !== reply.room_bot_id);
  const proposal = roomAddress(reply.content.trim().split("\n").pop() ?? "", targets);
  const [open, setOpen] = useState(false);
  const [target, setTarget] = useState(proposal?.bot?.id ?? targets[0]?.id);
  const [task, setTask] = useState(proposal?.bot ? proposal.task : "");
  const [sending, setSending] = useState(false);
  if (!targets.length || !reply.room_bot_id) return null;

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <Button type="button" variant="ghost" size="sm" className="room-handoff" onClick={() => setOpen(true)}>
        {proposal?.bot ? "Review handoff to @" + proposal.bot.id : "Hand off task"}
      </Button>
      <DialogContent className="room-dialog">
        <DialogHeader>
          <DialogTitle>Hand off from @{reply.room_bot_id}</DialogTitle>
          <DialogDescription>
            The recipient will see this room’s conversation. This sends one task. Tool actions still need approval.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={async (event) => {
          event.preventDefault();
          if (sending || !target || !task.trim()) return;
          setSending(true);
          const ok = await onConfirm("@" + target + " " + task.trim(), reply.id);
          setSending(false);
          if (ok) setOpen(false);
        }}>
          <div className="field">
            <span className="field__label" id="room-handoff-target-label">Send to</span>
            <Select value={target} onValueChange={setTarget}>
              <SelectTrigger aria-labelledby="room-handoff-target-label" className="w-full">
                <SelectValue placeholder="Choose a bot" />
              </SelectTrigger>
              <SelectContent>
                {targets.map((b) => (
                  <SelectItem key={b.id} value={b.id}>
                    {b.name} · @{b.id}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <label className="field">Task
            <Textarea value={task} placeholder="What should the next bot do?" required
              onChange={(e) => setTask(e.target.value)} />
          </label>
          <div className="room-dialog__actions">
            <Button type="button" variant="ghost" onClick={() => setOpen(false)}>Cancel</Button>
            <Button type="submit" disabled={!task.trim() || !target || sending}>Confirm handoff</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
