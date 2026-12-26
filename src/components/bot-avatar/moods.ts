import { useCallback, useEffect, useRef, useState } from "react";
import type { ChatStreamDoneEvent, Reaction } from "../../types/bot";
import type { BotMood } from "./engine";

export type MoodFor = (thread: string, botId?: string) => BotMood;

export function reactionMood(emoji: Reaction): BotMood {
  switch (emoji) {
    case "😂": return "laughing";
    case "👀": return "surprised";
    case "🔥": case "✅": return "celebrating";
    default: return "done";
  }
}

export function completionMood({ cancelled, message, reaction }: ChatStreamDoneEvent): BotMood {
  if (cancelled) return "idle";
  const tools = message?.tool_calls ?? [];
  if (tools.some(t => t.decision === "denied" || t.decision === "blocked" || t.decision === "queued")) return "idle";
  if (tools.some(t => !t.ok)) return "error";
  if (tools.length) return "celebrating";
  if (reaction) return reactionMood(reaction[1]);

  // Only take tone cues from the edges of short conversational replies.
  const text = message?.content.trim() ?? "";
  if (text.length > 180 || text.includes("`")) return "idle";
  const cue = text.match(/^(😂|🤣|😮|😲|🎉|🥳|😊|😉)|(😂|🤣|😮|😲|🎉|🥳|😊|😉)[.!?]*$/u);
  if (!cue) return "idle";
  switch (cue[1] ?? cue[2]) {
    case "😂": case "🤣": return "laughing";
    case "😮": case "😲": return "surprised";
    case "🎉": case "🥳": return "celebrating";
    default: return "done";
  }
}

// Trigger only on live events, never when history is loaded.
export function useMoodPulses() {
  const [pulses, setPulses] = useState<Record<string, { botId: string; mood: BotMood }>>({});
  const timers = useRef(new Map<string, number>());

  useEffect(() => () => {
    timers.current.forEach(timer => window.clearTimeout(timer));
    timers.current.clear();
  }, []);

  const pulse = useCallback((thread: string, botId: string, mood: BotMood) => {
    window.clearTimeout(timers.current.get(thread));
    const clear = () => {
      timers.current.delete(thread);
      setPulses(prev => {
        if (!prev[thread]) return prev;
        const next = { ...prev };
        delete next[thread];
        return next;
      });
    };
    if (mood === "idle") return clear();
    setPulses(prev => ({ ...prev, [thread]: { botId, mood } }));
    timers.current.set(thread, window.setTimeout(clear, 1600));
  }, []);

  return { pulses, pulse };
}
