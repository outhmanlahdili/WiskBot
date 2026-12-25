import { useEffect, useRef, useState } from "react";

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined") return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * Smoothly reveals bursty/chunky streamed text at display refresh rate using
 * an adaptive `requestAnimationFrame` cadence. Uses zero CPU when caught up
 * and bypasses pacing when `prefers-reduced-motion` is enabled or inactive.
 */
export function useSmoothedStreamText(targetText: string, active: boolean): string {
  const [displayedLen, setDisplayedLen] = useState(() =>
    !active || prefersReducedMotion() ? targetText.length : 0,
  );

  const targetRef = useRef(targetText);
  const displayedRef = useRef(displayedLen);
  const rafRef = useRef<number | null>(null);
  const reducedRef = useRef(prefersReducedMotion());

  targetRef.current = targetText;
  displayedRef.current = displayedLen;

  useEffect(() => {
    if (typeof window === "undefined") return;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = () => {
      reducedRef.current = mq.matches;
      if (mq.matches) {
        if (rafRef.current !== null) {
          window.cancelAnimationFrame(rafRef.current);
          rafRef.current = null;
        }
        displayedRef.current = targetRef.current.length;
        setDisplayedLen(targetRef.current.length);
      }
    };
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    const targetLen = targetText.length;

    if (!active || reducedRef.current || targetLen === 0 || targetLen < displayedRef.current) {
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      if (displayedRef.current !== targetLen) {
        displayedRef.current = targetLen;
        setDisplayedLen(targetLen);
      }
      return;
    }

    if (displayedRef.current >= targetLen || rafRef.current !== null) {
      return;
    }

    const tick = () => {
      rafRef.current = null;
      const latest = targetRef.current;
      const cur = displayedRef.current;
      const backlog = latest.length - cur;

      if (backlog <= 0) return;

      let step: number;
      if (backlog <= 6) {
        step = backlog <= 2 ? backlog : 2;
      } else if (backlog <= 40) {
        step = Math.max(2, Math.ceil(backlog * 0.22));
        // Snap gently forward to a word boundary when revealing medium bursts.
        if (backlog > 8) {
          const limit = Math.min(latest.length, cur + step + 4);
          for (let i = cur + step; i < limit; i++) {
            const ch = latest[i];
            if (ch === " " || ch === "\n") {
              step = i - cur + 1;
              break;
            }
          }
        }
      } else {
        step = Math.ceil(backlog * 0.35);
      }

      const next = Math.min(latest.length, cur + step);
      displayedRef.current = next;
      setDisplayedLen(next);

      if (next < latest.length) {
        rafRef.current = window.requestAnimationFrame(tick);
      }
    };

    rafRef.current = window.requestAnimationFrame(tick);
  }, [targetText, active]);

  useEffect(() => {
    return () => {
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
    };
  }, []);

  if (!active || reducedRef.current) {
    return targetText;
  }

  return targetText.slice(0, Math.min(displayedLen, targetText.length));
}
