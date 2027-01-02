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
