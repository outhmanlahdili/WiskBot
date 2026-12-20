export interface BotAccent {
  /** Primary accent for avatar ring, active dots, and Send button in dark/light */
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

const ACCENT_MAP: Record<string, BotAccent> = {
  wisk: {
    accentLight: "#063d00",
    accentDark: "#5cb254",
    softLight: "rgba(77, 159, 70, 0.12)",
    softDark: "rgba(92, 178, 84, 0.16)",
    bubbleBgLight: "#063d00",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#1d5c1a",
    bubbleFgDark: "#f0faf0",
  },
  code: {
    accentLight: "#0f5c52",
    accentDark: "#3fc4b4",
    softLight: "rgba(15, 92, 82, 0.11)",
    softDark: "rgba(63, 196, 180, 0.15)",
    bubbleBgLight: "#0f5c52",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#165950",
    bubbleFgDark: "#ecfdfb",
  },
  research: {
    accentLight: "#8a4b08",
    accentDark: "#e5a349",
    softLight: "rgba(180, 102, 18, 0.12)",
    softDark: "rgba(229, 163, 73, 0.15)",
    bubbleBgLight: "#8a4b08",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#6e3e0c",
    bubbleFgDark: "#fef7ec",
  },
  terminal: {
    accentLight: "#254c78",
    accentDark: "#6ba6e8",
    softLight: "rgba(37, 76, 120, 0.11)",
    softDark: "rgba(107, 166, 232, 0.15)",
    bubbleBgLight: "#254c78",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#21446b",
    bubbleFgDark: "#eff6ff",
  },
  leaf: {
    accentLight: "#265928",
    accentDark: "#70c46b",
    softLight: "rgba(38, 89, 40, 0.12)",
    softDark: "rgba(112, 196, 107, 0.15)",
    bubbleBgLight: "#265928",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#245726",
    bubbleFgDark: "#f1fbf1",
  },
  compass: {
    accentLight: "#8b3a2b",
    accentDark: "#e68572",
    softLight: "rgba(139, 58, 43, 0.12)",
    softDark: "rgba(230, 133, 114, 0.15)",
    bubbleBgLight: "#8b3a2b",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#702f23",
    bubbleFgDark: "#fff2ef",
  },
  spark: {
    accentLight: "#434685",
    accentDark: "#969ae8",
    softLight: "rgba(67, 70, 133, 0.11)",
    softDark: "rgba(150, 154, 232, 0.15)",
    bubbleBgLight: "#434685",
    bubbleFgLight: "#ffffff",
    bubbleBgDark: "#383b70",
    bubbleFgDark: "#f2f3ff",
  },
};

export function getBotAccent(avatarId?: string): BotAccent {
  if (!avatarId) return ACCENT_MAP.wisk;
  return ACCENT_MAP[avatarId] ?? ACCENT_MAP.wisk;
}
