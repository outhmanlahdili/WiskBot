import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import {
  mountAvatar,
  type AvatarOptions,
  type MountedAvatar,
} from "@meowsora/bloub-core/player";
import {
  BLOUB_CANVAS_SIZE,
  toBloubColor,
  toBloubMood,
  toBloubShape,
  useDocumentTheme,
} from "./bot-avatar/bloubPlush";
import { WiskBotEngine, type BotMood } from "./bot-avatar/engine";
import { hashString } from "./bot-avatar/math";
import { resolveAvatar } from "./bot-avatar/shapes";
import { currentAvatarTime } from "./bot-avatar/ticker";

export type { BotMood } from "./bot-avatar/engine";

interface BotAvatarProps {
  avatarId?: string;
  name: string;
  size?: "xs" | "sm" | "md" | "lg" | "xl";
  mood?: BotMood;
  /** Disable ambient animation (e.g. for dense static picker chips). Respects prefers-reduced-motion automatically. */
  animated?: boolean;
  decorative?: boolean;
  className?: string;
}

const VIEWBOX = "-52 -52 104 104";
const SCALE = 41;

function useReducedMotion(): boolean {
  const [reduced, setReduced] = useState(() =>
    typeof window !== "undefined"
      ? window.matchMedia("(prefers-reduced-motion: reduce)").matches
      : false,
  );

  useEffect(() => {
    if (typeof window === "undefined") return;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReduced(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);

  return reduced;
}

export function BotAvatar({
  avatarId,
  name,
  size = "md",
  mood = "idle",
  animated = true,
  decorative = false,
  className,
}: BotAvatarProps) {
  const reducedMotion = useReducedMotion();
  const theme = useDocumentTheme();
  const shouldAnimate = animated && !reducedMotion;
  const interactive = shouldAnimate && !decorative && (size === "lg" || size === "xl");

  const resolved = useMemo(() => resolveAvatar(avatarId), [avatarId]);
  const moodSpec = useMemo(() => toBloubMood(mood), [mood]);
  const phaseOffset = useMemo(
    () => (hashString(`${name}:${avatarId ?? ""}`) % 10000) / 100,
    [name, avatarId],
  );

  const canvasRef = useRef<HTMLCanvasElement>(null);
  const avatarRef = useRef<MountedAvatar | null>(null);
  const prevMoodRef = useRef<BotMood>(mood);
  const [renderStatus, setRenderStatus] = useState<"loading" | "ready" | "fallback">("loading");

  const options = useMemo<AvatarOptions>(
    () => ({
      material: { type: "plush", brush: interactive },
      shape: toBloubShape(resolved.shape),
      color: toBloubColor(resolved.color),
      theme,
      state: moodSpec.state,
      expression: moodSpec.expression,
      size: BLOUB_CANVAS_SIZE[size],
      paused: !shouldAnimate,
      follow: interactive,
      onRenderStatus: (status) => {
        if (status === "ready") {
          setRenderStatus("ready");
        } else if (status === "unavailable" || status === "error") {
          setRenderStatus("fallback");
        }
      },
    }),
    [interactive, resolved.shape, resolved.color, theme, moodSpec.state, moodSpec.expression, size, shouldAnimate],
  );

  // Mount once per canvas element and tear down cleanly on unmount.
  const initialOptionsRef = useRef(options);
  initialOptionsRef.current = options;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const mounted = mountAvatar(canvas, initialOptionsRef.current);
    avatarRef.current = mounted;
    return () => {
      mounted.destroy();
      avatarRef.current = null;
    };
  }, []);

  // Morph smoothly on subsequent shape, color, mood, theme, size, or motion updates.
  useEffect(() => {
    avatarRef.current?.update(options);
  }, [options]);

  // Trigger one-shot Bloub gesture actions whenever mood transitions.
  useEffect(() => {
    const prev = prevMoodRef.current;
    prevMoodRef.current = mood;
    if (prev !== mood && shouldAnimate && moodSpec.action) {
      avatarRef.current?.play(moodSpec.action);
    }
  }, [mood, moodSpec.action, shouldAnimate]);

  // Static SVG fallback shown only before WebGL 2 is ready or if unavailable.
  const fallbackFrame = useMemo(() => {
    if (renderStatus === "ready") return null;
    const engine = new WiskBotEngine(
      resolved.shape,
      mood,
      SCALE,
      phaseOffset,
      currentAvatarTime(),
    );
    return engine.sample(currentAvatarTime(), false);
  }, [renderStatus, resolved.shape, mood, phaseOffset]);

  const colorStyle = {
    "--bot-svg-fill": resolved.color.fill,
    "--bot-svg-fill-dark": resolved.color.fillDark,
    "--bot-svg-eye": resolved.color.eye,
    "--bot-svg-rim": resolved.color.rimLight,
    "--bot-svg-rim-dark": resolved.color.rimDark,
  } as CSSProperties;

  return (
    <span
      style={colorStyle}
      className={`bot-avatar bot-avatar--${size}${interactive ? " bot-avatar--interactive" : ""}${className ? ` ${className}` : ""}`}
      data-mood={mood}
      aria-hidden={decorative ? "true" : undefined}
      aria-label={decorative ? undefined : `${name} avatar`}
    >
      <canvas
        ref={canvasRef}
        className="bot-avatar__canvas"
        aria-hidden="true"
        style={renderStatus === "fallback" ? { display: "none" } : undefined}
      />

      {fallbackFrame && (
        <svg
          viewBox={VIEWBOX}
          className="bot-avatar__svg"
          focusable="false"
          aria-hidden="true"
        >
          <path
            className="bot-avatar__body"
            d={fallbackFrame.bodyPath}
            strokeWidth="0.8"
            strokeLinejoin="round"
          />
          {fallbackFrame.eyes.map((eye, idx) => (
            <path
              key={idx}
              className="bot-avatar__eye"
              d={eye.d}
              transform={eye.matrix}
              opacity={eye.alpha}
            />
          ))}
        </svg>
      )}

      {moodSpec.pipTone && (
        <span
          className={`bot-avatar__pip bot-avatar__pip--${moodSpec.pipTone}`}
          aria-hidden="true"
        />
      )}
    </span>
  );
}
