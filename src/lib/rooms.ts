import type { BotSummary } from "@/types/bot";

export function roomAddress(text: string, members: BotSummary[]) {
  const match = /^@([a-z0-9_-]+)(?=$|[\s,:])[\s,:]*/i.exec(text.trim());
  if (!match) return null;
  const id = match[1].toLowerCase();
  const byName = members.filter((b) => b.name.toLowerCase() === id);
  const bot = members.find((b) => b.id === id) ?? (byName.length === 1 ? byName[0] : undefined);
  return { bot, task: text.trim().slice(match[0].length) };
}
