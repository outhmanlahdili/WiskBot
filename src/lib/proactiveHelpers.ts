import type { WatchedSource } from "../types/bot";

export type SnoozePreset = "15m" | "1h" | "2h" | "tomorrow_9am";

/** Compute an RFC3339 UTC timestamp for a snooze preset relative to `now`. */
export function computeSnoozeUntil(preset: SnoozePreset, now: Date = new Date()): string {
  const target = new Date(now.getTime());
  if (preset === "15m") {
    target.setMinutes(target.getMinutes() + 15);
    return target.toISOString();
  }
  if (preset === "1h") {
    target.setHours(target.getHours() + 1);
    return target.toISOString();
  }
  if (preset === "2h") {
    target.setHours(target.getHours() + 2);
    return target.toISOString();
  }
  target.setDate(target.getDate() + 1);
  target.setHours(9, 0, 0, 0);
  return target.toISOString();
}

export function formatLocalDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, {
    weekday: "short",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function toDatetimeLocalValue(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function fromDatetimeLocalValue(value: string): string | null {
  if (!value.trim()) return null;
  const d = new Date(value);
  if (Number.isNaN(d.getTime())) return null;
  return d.toISOString();
}

export function isValidHHMM(value: string): boolean {
  return /^([01]\d|2[0-3]):[0-5]\d$/.test(value);
}

export function sourceStatusLabel(status: WatchedSource["status"]): string {
  switch (status) {
    case "active":
      return "Active";
    case "privacy_blocked":
      return "Blocked";
    default:
      return "Off";
  }
}

export function sourceRefDestination(
  sourceRef?: string | null,
): "review" | "chat" | "routines" | "memory" {
  if (!sourceRef) return "chat";
  if (sourceRef === "files:memory") return "memory";
  if (sourceRef.startsWith("routines")) return "routines";
  if (sourceRef === "review") return "review";
  return "chat";
}

function matchFollowUpVerbPrefix(lowerBody: string): boolean {
  const verbMatch = lowerBody.match(
    /^(?:track|add|schedule|create|log|note)\s+(?:(?:a|an|this|the)\s+)?(?:open\s+)?follow[- ]up(?::\s*|\s+)/,
  );
  return Boolean(verbMatch);
}

function isPoliteCommandQuestion(trimmed: string): boolean {
  const lower = trimmed.toLowerCase();
  const after = lower.startsWith("can you ")
    ? lower.slice("can you ".length).trimStart()
    : lower.startsWith("could you ")
      ? lower.slice("could you ".length).trimStart()
      : null;
  if (after === null) return false;
  return (
    [
      "remind me ",
      "set a reminder ",
      "set reminder ",
      "create a reminder ",
      "follow up ",
      "follow-up ",
    ].some((p) => after.startsWith(p)) || matchFollowUpVerbPrefix(after)
  );
}

function matchesProactiveSegmentPrefix(segment: string): boolean {
  const trimmed = segment.trim();
  if (!trimmed) return false;
  let lower = trimmed.toLowerCase();
  let politeRequest = false;
  for (const lead of ["please ", "could you ", "can you ", "help me "]) {
    if (lower.startsWith(lead)) {
      politeRequest = lead === "could you " || lead === "can you ";
      lower = lower.slice(lead.length).trimStart();
      break;
    }
  }
  if (trimmed.endsWith("?") && !politeRequest) {
    return false;
  }
  const prefixes = [
    "remind me ",
    "set a reminder ",
    "set reminder ",
    "create a reminder ",
    "reminder: ",
    "follow-up: ",
    "follow up: ",
    "follow-up on ",
    "follow-up with ",
    "follow-up for ",
    "follow up on ",
    "follow up with ",
    "follow up for ",
  ];
  if (prefixes.some((p) => lower.startsWith(p)) || matchFollowUpVerbPrefix(lower)) {
    return true;
  }
  const dateWord =
    /^(?:follow[- ]up)\s+(?:today|tomorrow|next|mon(?:day)?|tue(?:s|sday)?|wed(?:nesday)?|thu(?:r|rs|rsday)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?|\d{4}-\d{2}-\d{2})\b/;
  return dateWord.test(lower);
}

function splitTopLevelSentences(raw: string): Array<{ text: string; quoted: boolean }> {
  const segments: Array<{ text: string; quoted: boolean }> = [];
  let quoteChar: string | null = null;
  let segStart = 0;

  const pushSeg = (start: number, end: number) => {
    const slice = raw.slice(start, end).trim();
    if (!slice) return;
    const first = slice[0] ?? " ";
    const quoted =
      ['"', "'", "\u201C", "\u2018", "`", ">"].includes(first) ||
      slice.includes(': "') ||
      slice.includes(": \u201C") ||
      slice.includes(": `") ||
      slice.includes(": '");
    segments.push({ text: slice, quoted });
  };

  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (quoteChar !== null) {
      const closes =
        quoteChar === "\u201C"
          ? ch === "\u201D"
          : quoteChar === "\u2018"
            ? ch === "\u2019"
            : ch === quoteChar;
      if (closes) quoteChar = null;
      continue;
    }
    if (ch === '"' || ch === "\u201C" || ch === "`") {
      quoteChar = ch;
      continue;
    }
    if (ch === "'" || ch === "\u2018") {
      const prevAlnum = i > 0 && /[a-z0-9]/i.test(raw[i - 1]);
      const nextAlnum = i + 1 < raw.length && /[a-z0-9]/i.test(raw[i + 1]);
      if (!(prevAlnum && nextAlnum)) {
        quoteChar = ch;
        continue;
      }
    }
    if (ch === "\n") {
      pushSeg(segStart, i);
      segStart = i + 1;
      continue;
    }
    if (ch === "." || ch === "!" || ch === "?") {
      if (i + 1 >= raw.length || /\s/.test(raw[i + 1])) {
        pushSeg(segStart, i + 1);
        segStart = i + 1;
      }
    }
  }
  if (segStart < raw.length) {
    pushSeg(segStart, raw.length);
  }
  return segments;
}

/** Fast client-side gate mirroring the Rust deterministic reminder/follow-up parser. */
export function looksLikeProactiveChatIntent(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed) return false;
  if (trimmed.endsWith("?") && !isPoliteCommandQuestion(trimmed)) {
    return false;
  }

  const segments = splitTopLevelSentences(trimmed);
  if (segments.length <= 1) {
    if (segments[0]?.quoted) return false;
    return matchesProactiveSegmentPrefix(trimmed);
  }

  for (let i = 0; i < Math.min(segments.length, 2); i += 1) {
    const seg = segments[i];
    if (seg.quoted) break;
    if (i === 1) {
      const prev = segments[0];
      if (
        prev.quoted ||
        prev.text.length > 60 ||
        prev.text.endsWith("?") ||
        prev.text.endsWith(":")
      ) {
        break;
      }
    }
    if (matchesProactiveSegmentPrefix(seg.text)) {
      return true;
    }
  }
  return false;
}
