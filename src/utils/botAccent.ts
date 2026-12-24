import { resolveAvatar, type BotColorId } from "../components/bot-avatar/shapes";

export interface BotAccent {
  /** Primary accent for avatar ring, active dots, and highlights in dark/light */
  accentLight: string;
  accentDark: string;
  /** Soft tint for subtle highlights */
  softLight: string;
  softDark: string;
  /** User message bubble background & readable foreground */
  bubbleBgLight: string;
  bubbleFgLight: string;
  bubbleBgDark: string;
  bubbleFgDark: string;
}

const COLOR_ACCENT_MAP: Record<BotColorId, BotAccent> = {
  emerald: {
    accentLight: "#1f5f1a",
    accentDark: "#5cc26c",
    softLight: "rgba(31, 95, 26, 0.12)",
    softDark: "rgba(92, 194, 108, 0.16)",
    bubbleBgLight: "#1e5e18",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#1d5c1a",
    bubbleFgDark: "#f0faf0",
  },
  forest: {
    accentLight: "#063d00",
    accentDark: "#4d9f46",
    softLight: "rgba(6, 61, 0, 0.11)",
    softDark: "rgba(77, 159, 70, 0.16)",
    bubbleBgLight: "#063d00",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#164d14",
    bubbleFgDark: "#eef9ee",
  },
  teal: {
    accentLight: "#0f5c52",
    accentDark: "#3fc4b4",
    softLight: "rgba(15, 92, 82, 0.11)",
    softDark: "rgba(63, 196, 180, 0.15)",
    bubbleBgLight: "#0f5c52",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#165950",
    bubbleFgDark: "#ecfdfb",
  },
  amber: {
    accentLight: "#8a4b08",
    accentDark: "#e5a349",
    softLight: "rgba(180, 102, 18, 0.12)",
    softDark: "rgba(229, 163, 73, 0.15)",
    bubbleBgLight: "#8a4b08",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#6e3e0c",
    bubbleFgDark: "#fef7ec",
  },
  cobalt: {
    accentLight: "#254c78",
    accentDark: "#6ba6e8",
    softLight: "rgba(37, 76, 120, 0.11)",
    softDark: "rgba(107, 166, 232, 0.15)",
    bubbleBgLight: "#254c78",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#21446b",
    bubbleFgDark: "#eff6ff",
  },
  rose: {
    accentLight: "#9d2b58",
    accentDark: "#eb7da6",
    softLight: "rgba(214, 69, 122, 0.12)",
    softDark: "rgba(235, 125, 166, 0.16)",
    bubbleBgLight: "#9d2b58",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#7a2144",
    bubbleFgDark: "#fff1f6",
  },
  coral: {
    accentLight: "#8b3a2b",
    accentDark: "#e68572",
    softLight: "rgba(139, 58, 43, 0.12)",
    softDark: "rgba(230, 133, 114, 0.15)",
    bubbleBgLight: "#8b3a2b",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#702f23",
    bubbleFgDark: "#fff2ef",
  },
  indigo: {
    accentLight: "#434685",
    accentDark: "#969ae8",
    softLight: "rgba(67, 70, 133, 0.11)",
    softDark: "rgba(150, 154, 232, 0.15)",
    bubbleBgLight: "#434685",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#383b70",
    bubbleFgDark: "#f2f3ff",
  },
  slate: {
    accentLight: "#27272a",
    accentDark: "#a7b0a7",
    softLight: "rgba(39, 39, 42, 0.10)",
    softDark: "rgba(167, 176, 167, 0.14)",
    bubbleBgLight: "#27272a",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#2b302b",
    bubbleFgDark: "#f0f4f0",
  },
  ivory: {
    accentLight: "#57534e",
    accentDark: "#e4e2da",
    softLight: "rgba(87, 83, 78, 0.10)",
    softDark: "rgba(228, 226, 218, 0.14)",
    bubbleBgLight: "#3f3f46",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#323531",
    bubbleFgDark: "#f1f3ef",
  },
};

export function getBotAccent(avatarId?: string): BotAccent {
  const { colorId } = resolveAvatar(avatarId);
  return COLOR_ACCENT_MAP[colorId] ?? COLOR_ACCENT_MAP.emerald;
}
