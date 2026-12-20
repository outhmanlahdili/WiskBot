/**
 * WiskBot character shapes, brand/accent colors, and backwards-compatible avatar_id codec.
 *
 * Legacy config.json avatar IDs ("wisk", "code", "research", "terminal", "leaf", "compass",
 * "spark") map seamlessly to distinctive default shape+color pairs, while new user selections
 * persist cleanly as "<shape>:<color>" strings inside the existing `avatar_id` field.
 */

import {
  PROFILE_SAMPLES,
  normalizeProfile,
  regularPolygonProfile,
  scallopedProfile,
  superellipseProfile,
  unionOfCirclesProfile,
} from "./shape";

export type BotShapeId =
  | "circle"
  | "squircle"
  | "cat"
  | "cloud"
  | "drop"
  | "diamond"
  | "triangle"
  | "hexagon"
  | "petal"
  | "star"
  | "heart"
  | "ghost"
  | "spark"
  | "pebble";

export interface BotShapeDef {
  id: BotShapeId;
  label: string;
  radii: number[];
  /** Optical center nudge for eyes (in body-radius units) so faces sit comfortably inside asymmetric shapes. */
  eyeOffsetY?: number;
  /** Gentle eye scale multiplier for narrower shapes like triangle/diamond. */
  eyeScale?: number;
}

const ANGLES = Array.from(
  { length: PROFILE_SAMPLES },
  (_, i) => (i / PROFILE_SAMPLES) * Math.PI * 2,
);

function shortestAngleDiff(a: number, b: number): number {
  let d = (a - b) % (Math.PI * 2);
  if (d > Math.PI) d -= Math.PI * 2;
  if (d < -Math.PI) d += Math.PI * 2;
  return d;
}

const catRadii = normalizeProfile(
  ANGLES.map((a) => {
    const leftEar = Math.exp(-((shortestAngleDiff(a, -2.26) / 0.27) ** 2));
    const rightEar = Math.exp(-((shortestAngleDiff(a, -0.88) / 0.27) ** 2));
    // Soft rounded head slightly fuller at the cheeks, with two crisp cat ears on top
    return 0.87 + 0.045 * Math.sin(a) + 0.34 * (leftEar + rightEar);
  }),
  1.12,
);

const dropRadii = normalizeProfile(
  ANGLES.map((a) => {
    const apex = Math.exp(-((shortestAngleDiff(a, -Math.PI / 2) / 0.5) ** 2));
    return 0.86 + 0.1 * Math.sin(a) + 0.32 * apex;
  }),
  1.1,
);

const starRadii = normalizeProfile(
  ANGLES.map((a) => 0.86 + 0.18 * Math.cos(5 * (a + Math.PI / 2))),
  1.08,
);

const sparkRadii = normalizeProfile(
  ANGLES.map((a) => 0.84 + 0.19 * Math.cos(4 * (a + Math.PI / 2))),
  1.1,
);

const heartRadii = normalizeProfile(
  unionOfCirclesProfile([
    { x: -0.35, y: -0.22, r: 0.55 },
    { x: 0.35, y: -0.22, r: 0.55 },
    { x: 0.0, y: 0.14, r: 0.55 },
    { x: 0.0, y: 0.52, r: 0.29 },
  ]),
  1.08,
);

const ghostRadii = normalizeProfile(
  unionOfCirclesProfile([
    { x: 0.0, y: -0.14, r: 0.78 },
    { x: -0.44, y: 0.42, r: 0.34 },
    { x: 0.0, y: 0.48, r: 0.35 },
    { x: 0.44, y: 0.42, r: 0.34 },
  ]),
  1.06,
);

const pebbleRadii = normalizeProfile(
  ANGLES.map(
    (a) =>
      1 + 0.072 * Math.cos(2 * a + 0.45) + 0.038 * Math.cos(3 * a + 2.1),
  ),
  1.02,
);

const cloudRadii = normalizeProfile(
  unionOfCirclesProfile([
    { x: -0.46, y: 0.16, r: 0.54 },
    { x: 0.46, y: 0.16, r: 0.52 },
    { x: 0.0, y: 0.28, r: 0.6 },
    { x: -0.25, y: -0.28, r: 0.49 },
    { x: 0.28, y: -0.24, r: 0.46 },
  ]),
  1.04,
);

export const BOT_SHAPES: BotShapeDef[] = [
  {
    id: "circle",
    label: "Orb",
    radii: new Array<number>(PROFILE_SAMPLES).fill(1),
  },
  {
    id: "squircle",
    label: "Squircle",
    radii: normalizeProfile(superellipseProfile(4.2), 1.13),
  },
  {
    id: "cat",
    label: "Cat",
    radii: catRadii,
    eyeOffsetY: 0.09,
    eyeScale: 0.94,
  },
  {
    id: "cloud",
    label: "Cloud",
    radii: cloudRadii,
    eyeOffsetY: 0.04,
    eyeScale: 0.94,
  },
  {
    id: "drop",
    label: "Drop",
    radii: dropRadii,
    eyeOffsetY: 0.1,
    eyeScale: 0.92,
  },
  {
    id: "diamond",
    label: "Diamond",
    radii: regularPolygonProfile(4, 1.12, 0.3, -90),
    eyeScale: 0.88,
  },
  {
    id: "triangle",
    label: "Triangle",
    radii: regularPolygonProfile(3, 1.14, 0.34, -90),
    eyeOffsetY: 0.14,
    eyeScale: 0.86,
  },
  {
    id: "hexagon",
    label: "Hexagon",
    radii: regularPolygonProfile(6, 1.06, 0.24, 0),
    eyeScale: 0.95,
  },
  {
    id: "petal",
    label: "Bloom",
    radii: normalizeProfile(scallopedProfile(8, 0.09, 22.5), 1.05),
    eyeScale: 0.94,
  },
  {
    id: "star",
    label: "Star",
    radii: starRadii,
    eyeOffsetY: 0.04,
    eyeScale: 0.88,
  },
  {
    id: "heart",
    label: "Heart",
    radii: heartRadii,
    eyeOffsetY: -0.02,
    eyeScale: 0.88,
  },
  {
    id: "ghost",
    label: "Ghost",
    radii: ghostRadii,
    eyeOffsetY: -0.06,
    eyeScale: 0.92,
  },
  {
    id: "spark",
    label: "Spark",
    radii: sparkRadii,
    eyeScale: 0.86,
  },
  {
    id: "pebble",
    label: "Pebble",
    radii: pebbleRadii,
  },
];

export const BOT_SHAPE_BY_ID = new Map<BotShapeId, BotShapeDef>(
  BOT_SHAPES.map((s) => [s.id, s]),
);

export type BotColorId =
  | "emerald"
  | "forest"
  | "teal"
  | "cobalt"
  | "indigo"
  | "rose"
  | "coral"
  | "amber"
  | "slate"
  | "ivory";

export interface BotColorDef {
  id: BotColorId;
  label: string;
  /** Primary body fill (light theme) */
  fill: string;
  /** Primary body fill (dark theme) — tuned so deep tones stay crisp on #121213 */
  fillDark: string;
  /** High-contrast eye fill */
  eye: string;
  /** Subtle outline stroke so light/dark shapes never vanish into the canvas */
  rimLight: string;
  rimDark: string;
}

export const BOT_COLORS: BotColorDef[] = [
  {
    id: "emerald",
    label: "Emerald",
    fill: "#4d9f46",
    fillDark: "#4d9f46",
    eye: "#ffffff",
    rimLight: "rgba(6, 61, 0, 0.14)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "forest",
    label: "Forest",
    fill: "#063d00",
    fillDark: "#1d6e21",
    eye: "#ffffff",
    rimLight: "rgba(6, 61, 0, 0.18)",
    rimDark: "rgba(92, 178, 84, 0.34)",
  },
  {
    id: "teal",
    label: "Teal",
    fill: "#0f766e",
    fillDark: "#1b948a",
    eye: "#ffffff",
    rimLight: "rgba(15, 118, 110, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "cobalt",
    label: "Cobalt",
    fill: "#2563eb",
    fillDark: "#3b82f6",
    eye: "#ffffff",
    rimLight: "rgba(37, 99, 235, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "indigo",
    label: "Indigo",
    fill: "#5b4ce6",
    fillDark: "#7368f5",
    eye: "#ffffff",
    rimLight: "rgba(79, 70, 229, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "rose",
    label: "Rose",
    fill: "#d6457a",
    fillDark: "#e35d8f",
    eye: "#ffffff",
    rimLight: "rgba(190, 45, 98, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "coral",
    label: "Coral",
    fill: "#d45142",
    fillDark: "#e06455",
    eye: "#ffffff",
    rimLight: "rgba(185, 55, 42, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "amber",
    label: "Amber",
    fill: "#d97706",
    fillDark: "#e59024",
    eye: "#ffffff",
    rimLight: "rgba(180, 83, 9, 0.16)",
    rimDark: "rgba(255, 255, 255, 0.12)",
  },
  {
    id: "slate",
    label: "Graphite",
    fill: "#27272a",
    fillDark: "#3f3f46",
    eye: "#ffffff",
    rimLight: "rgba(0, 0, 0, 0.18)",
    rimDark: "rgba(255, 255, 255, 0.16)",
  },
  {
    id: "ivory",
    label: "Chalk",
    fill: "#eceae2",
    fillDark: "#e4e2da",
    eye: "#161618",
    rimLight: "rgba(0, 0, 0, 0.14)",
    rimDark: "rgba(255, 255, 255, 0.22)",
  },
];

export const BOT_COLOR_BY_ID = new Map<BotColorId, BotColorDef>(
  BOT_COLORS.map((c) => [c.id, c]),
);

const COLOR_ALIASES: Record<string, BotColorId> = {
  sage: "emerald",
};

export interface ResolvedAvatar {
  shapeId: BotShapeId;
  colorId: BotColorId;
  shape: BotShapeDef;
  color: BotColorDef;
}

const LEGACY_PRESETS: Record<string, { shape: BotShapeId; color: BotColorId }> = {
  wisk: { shape: "circle", color: "emerald" },
  code: { shape: "squircle", color: "teal" },
  research: { shape: "cloud", color: "amber" },
  terminal: { shape: "hexagon", color: "cobalt" },
  leaf: { shape: "petal", color: "forest" },
  compass: { shape: "triangle", color: "coral" },
  spark: { shape: "spark", color: "indigo" },
};

function lookupColor(key: string): BotColorDef | undefined {
  const aliased = COLOR_ALIASES[key] ?? (key as BotColorId);
  return BOT_COLOR_BY_ID.get(aliased);
}

/** Resolves any `config.json` `avatar_id` (legacy preset OR `<shape>:<color>`) safely. */
export function resolveAvatar(avatarId?: string | null): ResolvedAvatar {
  const raw = (avatarId ?? "").trim().toLowerCase();

  if (raw && LEGACY_PRESETS[raw]) {
    const preset = LEGACY_PRESETS[raw];
    return {
      shapeId: preset.shape,
      colorId: preset.color,
      shape: BOT_SHAPE_BY_ID.get(preset.shape)!,
      color: BOT_COLOR_BY_ID.get(preset.color)!,
    };
  }

  if (raw.includes(":")) {
    const [sPart, cPart] = raw.split(":");
    const shape = BOT_SHAPE_BY_ID.get(sPart as BotShapeId);
    const color = lookupColor(cPart);
    if (shape && color) {
      return { shapeId: shape.id, colorId: color.id, shape, color };
    }
    if (shape) {
      const fallbackColor = BOT_COLOR_BY_ID.get("emerald")!;
      return { shapeId: shape.id, colorId: fallbackColor.id, shape, color: fallbackColor };
    }
    if (color) {
      const fallbackShape = BOT_SHAPE_BY_ID.get("circle")!;
      return { shapeId: fallbackShape.id, colorId: color.id, shape: fallbackShape, color };
    }
  }

  const directShape = BOT_SHAPE_BY_ID.get(raw as BotShapeId);
  if (directShape) {
    const fallbackColor = BOT_COLOR_BY_ID.get("emerald")!;
    return {
      shapeId: directShape.id,
      colorId: fallbackColor.id,
      shape: directShape,
      color: fallbackColor,
    };
  }

  const defShape = BOT_SHAPE_BY_ID.get("circle")!;
  const defColor = BOT_COLOR_BY_ID.get("emerald")!;
  return { shapeId: defShape.id, colorId: defColor.id, shape: defShape, color: defColor };
}

/** Encodes shape + color back into a compact `config.json` `avatar_id` (preserving legacy IDs when matching). */
export function encodeAvatarId(shapeId: BotShapeId, colorId: BotColorId): string {
  for (const [legacyKey, preset] of Object.entries(LEGACY_PRESETS)) {
    if (preset.shape === shapeId && preset.color === colorId) {
      return legacyKey;
    }
  }
  return `${shapeId}:${colorId}`;
}
