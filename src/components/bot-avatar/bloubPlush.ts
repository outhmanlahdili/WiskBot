import { useEffect, useState } from "react";
import {
  defineColor,
  defineShape,
  type ActionValue,
  type CustomColor,
  type ExpressionValue,
  type ShapeId,
  type ShapeValue,
  type StateValue,
  type Theme,
} from "@meowsora/bloub-core";
import type { BotMood } from "./engine";
import { radiusAtAngle } from "./shape";
import type { BotColorDef, BotColorId, BotShapeDef, BotShapeId } from "./shapes";

/**
 * Canvas dimensions are slightly larger than the `.bot-avatar--*` layout box
 * because Bloub's VIEW_EXTENT is 3.05 (guard hairs extend past the core body).
 */
export const BLOUB_CANVAS_SIZE = {
  xs: 30,
  sm: 38,
  md: 50,
  lg: 66,
  xl: 104,
} as const;

const DIRECT_SHAPE_PRESETS: Partial<Record<BotShapeId, ShapeId>> = {
  circle: "circle",
  squircle: "squircle",
  cloud: "cloud",
  drop: "droplet",
  diamond: "diamond",
  triangle: "triangle",
  hexagon: "hexagon",
  petal: "flower",
  ghost: "ghost",
  spark: "spark",
  pebble: "pebble",
};

const shapeCache = new Map<BotShapeId, ShapeValue>();
const colorCache = new Map<BotColorId, CustomColor>();

export function toBloubShape(shape: BotShapeDef): ShapeValue {
  const cached = shapeCache.get(shape.id);
  if (cached) return cached;

  const preset = DIRECT_SHAPE_PRESETS[shape.id];
  const resolved: ShapeValue =
    preset ??
    defineShape({
      name: shape.id,
      radius: (angle) => radiusAtAngle(shape.radii, angle),
      faceY: shape.eyeOffsetY ?? 0,
    });

  shapeCache.set(shape.id, resolved);
  return resolved;
}

export function toBloubColor(color: BotColorDef): CustomColor {
  const cached = colorCache.get(color.id);
  if (cached) return cached;

  const resolved = defineColor({
    name: color.id,
    body: color.fill as `#${string}`,
    eyes: color.eye as `#${string}`,
    dark: {
      body: color.fillDark as `#${string}`,
      eyes: color.eye as `#${string}`,
    },
  });

  colorCache.set(color.id, resolved);
  return resolved;
}

export interface BloubMoodSpec {
  state: StateValue;
  expression: ExpressionValue;
  action?: ActionValue;
  pipTone: "amber" | "red" | null;
}

export function toBloubMood(mood: BotMood): BloubMoodSpec {
  switch (mood) {
    case "thinking":
      return { state: "think", expression: "focus", pipTone: null };
    case "approval":
      return { state: "listen", expression: "curious", pipTone: "amber" };
    case "error":
      return { state: "idle", expression: "concern", action: "shake", pipTone: "red" };
    case "done":
      return { state: "idle", expression: "smile", action: "nod", pipTone: null };
    case "laughing":
      return { state: "idle", expression: "smile", action: "laugh", pipTone: null };
    case "celebrating":
      return { state: "idle", expression: "smile", action: "hop", pipTone: null };
    case "surprised":
      return { state: "idle", expression: "surprise", action: "startle", pipTone: null };
    case "idle":
    default:
      return { state: "idle", expression: "natural", pipTone: null };
  }
}

// Single shared MutationObserver watching `<html data-theme>` across all mounted avatars.
type ThemeListener = (theme: Theme) => void;
const themeListeners = new Set<ThemeListener>();
let themeObserver: MutationObserver | null = null;

function readDocumentTheme(): Theme {
  if (typeof document === "undefined") return "light";
  return document.documentElement.getAttribute("data-theme") === "dark" ? "dark" : "light";
}

function subscribeDocumentTheme(listener: ThemeListener): () => void {
  themeListeners.add(listener);
  if (!themeObserver && typeof MutationObserver !== "undefined" && typeof document !== "undefined") {
    themeObserver = new MutationObserver(() => {
      const next = readDocumentTheme();
      themeListeners.forEach((cb) => cb(next));
    });
    themeObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });
  }
  return () => {
    themeListeners.delete(listener);
    if (themeListeners.size === 0 && themeObserver) {
      themeObserver.disconnect();
      themeObserver = null;
    }
  };
}

export function useDocumentTheme(): Theme {
  const [theme, setTheme] = useState<Theme>(readDocumentTheme);

  useEffect(() => {
    setTheme(readDocumentTheme());
    return subscribeDocumentTheme(setTheme);
  }, []);

  return theme;
}
