import { useEffect, useId, useMemo, useRef, useState, type CSSProperties } from "react";
import furTexture from "../assets/avatars/bloub-fur.webp";
import { WiskBotEngine, type BotFrame, type BotMood } from "./bot-avatar/engine";
import { hashString } from "./bot-avatar/math";
import { resolveAvatar } from "./bot-avatar/shapes";
import { currentAvatarTime, subscribeAvatarTick } from "./bot-avatar/ticker";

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
  const rawId = useId();
  const maskId = `bot-mask-${rawId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
  const furId = `${maskId}-fur`;
  const reducedMotion = useReducedMotion();
  const shouldAnimate = animated && !reducedMotion;

  const resolved = useMemo(() => resolveAvatar(avatarId), [avatarId]);
  const phaseOffset = useMemo(
    () => (hashString(`${name}:${avatarId ?? ""}`) % 10000) / 100,
    [name, avatarId],
  );

  const rootRef = useRef<HTMLSpanElement>(null);
  const bodyRef = useRef<SVGPathElement>(null);
  const eye0Ref = useRef<SVGPathElement>(null);
  const eye1Ref = useRef<SVGPathElement>(null);
  const orbitRef = useRef<SVGPathElement>(null);
  const notchRef = useRef<SVGCircleElement>(null);
  const pipRef = useRef<SVGCircleElement>(null);

  const engineRef = useRef<WiskBotEngine | null>(null);
  if (!engineRef.current) {
    engineRef.current = new WiskBotEngine(resolved.shape, mood, SCALE, phaseOffset, currentAvatarTime());
  }

  const initialFrame = useMemo<BotFrame>(
    () => engineRef.current!.sample(currentAvatarTime(), shouldAnimate),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [],
  );

  const applyFrame = (frame: BotFrame) => {
    bodyRef.current?.setAttribute("d", frame.bodyPath);

    const eyeRefs = [eye0Ref.current, eye1Ref.current];
    for (let i = 0; i < 2; i++) {
      const el = eyeRefs[i];
      if (!el) continue;
      const eye = frame.eyes[i];
      if (eye) {
        el.setAttribute("d", eye.d);
        el.setAttribute("transform", eye.matrix);
        el.setAttribute("opacity", String(eye.alpha));
      } else {
        el.setAttribute("opacity", "0");
      }
    }

    const orbitEl = orbitRef.current;
    if (orbitEl) {
      if (frame.orbitArc) {
        orbitEl.setAttribute("d", frame.orbitArc.d);
        orbitEl.setAttribute("opacity", String(frame.orbitArc.opacity));
      } else {
        orbitEl.setAttribute("opacity", "0");
      }
    }

    const notchEl = notchRef.current;
    const pipEl = pipRef.current;
    if (notchEl && pipEl) {
      if (frame.pip) {
        notchEl.setAttribute("cx", String(frame.pip.x));
        notchEl.setAttribute("cy", String(frame.pip.y));
        notchEl.setAttribute("r", String(frame.pip.notchR));
        pipEl.setAttribute("cx", String(frame.pip.x));
        pipEl.setAttribute("cy", String(frame.pip.y));
        pipEl.setAttribute("r", String(frame.pip.r));
        pipEl.setAttribute(
          "fill",
          frame.pip.tone === "red" ? "#e5484d" : "#f59e0b",
        );
        pipEl.setAttribute("opacity", "1");
      } else {
        notchEl.setAttribute("r", "0");
        pipEl.setAttribute("r", "0");
        pipEl.setAttribute("opacity", "0");
      }
    }
  };

  // Sync shape & mood transitions smoothly into the engine
  useEffect(() => {
    const engine = engineRef.current;
    if (!engine) return;
    const now = currentAvatarTime();
    engine.setShape(resolved.shape, now);
    engine.setMood(mood, now);
    if (!shouldAnimate) {
      applyFrame(engine.sample(now, false));
    }
  }, [resolved.shape, mood, shouldAnimate]);

  // Run shared RAF loop only while visible and motion is enabled
  useEffect(() => {
    const engine = engineRef.current;
    const el = rootRef.current;
    if (!engine || !el) return;

    if (!shouldAnimate) {
      applyFrame(engine.sample(currentAvatarTime(), false));
      return;
    }

    let visible = true;
    let unsubscribe: (() => void) | null = null;

    const start = () => {
      if (!unsubscribe && visible) {
        unsubscribe = subscribeAvatarTick((now) => {
          applyFrame(engine.sample(now, true));
        });
      }
    };

    const stop = () => {
      if (unsubscribe) {
        unsubscribe();
        unsubscribe = null;
      }
    };

    if (typeof IntersectionObserver !== "undefined") {
      const io = new IntersectionObserver(
        ([entry]) => {
          visible = Boolean(entry?.isIntersecting);
          if (visible) start();
          else stop();
        },
        { threshold: 0 },
      );
      io.observe(el);
      start();
      return () => {
        stop();
        io.disconnect();
      };
    }

    start();
    return stop;
  }, [shouldAnimate]);

  const colorStyle = {
    "--bot-svg-fill": resolved.color.fill,
    "--bot-svg-fill-dark": resolved.color.fillDark,
    "--bot-svg-eye": resolved.color.eye,
    "--bot-svg-rim": resolved.color.rimLight,
    "--bot-svg-rim-dark": resolved.color.rimDark,
  } as CSSProperties;

  return (
    <span
      ref={rootRef}
      style={colorStyle}
      className={`bot-avatar bot-avatar--${size} ${className ?? ""}`}
      data-mood={mood}
      aria-hidden={decorative ? "true" : undefined}
      aria-label={decorative ? undefined : `${name} avatar`}
    >
      <svg
        viewBox={VIEWBOX}
        className="bot-avatar__svg"
        focusable="false"
        aria-hidden="true"
      >
        <defs>
          {/* Relief from Bloub's plush circle texture (MIT). See bloub-avatar-license.txt. */}
          <pattern id={furId} width="1" height="1" patternContentUnits="objectBoundingBox">
            <rect width="1" height="1" className="bot-avatar__coat" />
            <image className="bot-avatar__fur" href={furTexture} width="1" height="1" preserveAspectRatio="none" />
          </pattern>
          <mask id={maskId}>
            <rect x="-60" y="-60" width="120" height="120" fill="#ffffff" />
            <circle
              ref={notchRef}
              cx={initialFrame.pip?.x ?? 0}
              cy={initialFrame.pip?.y ?? 0}
              r={initialFrame.pip?.notchR ?? 0}
              fill="#000000"
            />
          </mask>
        </defs>

        <path
          ref={orbitRef}
          className="bot-avatar__orbit"
          d={initialFrame.orbitArc?.d ?? ""}
          opacity={initialFrame.orbitArc?.opacity ?? 0}
          fill="none"
          strokeWidth="3.2"
          strokeLinecap="round"
        />

        <g mask={`url(#${maskId})`}>
          <path
            ref={bodyRef}
            className="bot-avatar__body"
            d={initialFrame.bodyPath}
            fill={`url(#${furId})`}
            strokeWidth="0.8"
            strokeLinejoin="round"
          />
          <path
            ref={eye0Ref}
            className="bot-avatar__eye"
            d={initialFrame.eyes[0]?.d ?? ""}
            transform={initialFrame.eyes[0]?.matrix ?? ""}
            opacity={initialFrame.eyes[0]?.alpha ?? 0}
          />
          <path
            ref={eye1Ref}
            className="bot-avatar__eye"
            d={initialFrame.eyes[1]?.d ?? ""}
            transform={initialFrame.eyes[1]?.matrix ?? ""}
            opacity={initialFrame.eyes[1]?.alpha ?? 0}
          />
        </g>

        <circle
          ref={pipRef}
          cx={initialFrame.pip?.x ?? 0}
          cy={initialFrame.pip?.y ?? 0}
          r={initialFrame.pip?.r ?? 0}
          fill={initialFrame.pip?.tone === "red" ? "#e5484d" : "#f59e0b"}
          opacity={initialFrame.pip ? 1 : 0}
        />
      </svg>
    </span>
  );
}
