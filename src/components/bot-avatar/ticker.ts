/**
 * Shared requestAnimationFrame driver for animated WiskBot avatars.
 * Keeps all visible avatars synchronized on one RAF loop and pauses automatically
 * when the window/tab is hidden or no subscribers are active.
 */

type TickListener = (nowSec: number) => void;

const listeners = new Set<TickListener>();
let rafId: number | null = null;
let startMs: number | null = null;
let visBound = false;

function stopLoop() {
  if (rafId !== null) {
    window.cancelAnimationFrame(rafId);
    rafId = null;
  }
}

function tick(ts: number) {
  if (listeners.size === 0 || (typeof document !== "undefined" && document.hidden)) {
    rafId = null;
    return;
  }
  if (startMs === null) startMs = ts;
  const nowSec = (ts - startMs) / 1000;
  for (const fn of listeners) {
    fn(nowSec);
  }
  rafId = window.requestAnimationFrame(tick);
}

function ensureLoop() {
  if (typeof window === "undefined") return;
  if (!visBound && typeof document !== "undefined") {
    visBound = true;
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) {
        stopLoop();
      } else if (listeners.size > 0 && rafId === null) {
        rafId = window.requestAnimationFrame(tick);
      }
    });
  }
  if (rafId === null && listeners.size > 0 && !document.hidden) {
    rafId = window.requestAnimationFrame(tick);
  }
}

export function currentAvatarTime(): number {
  if (typeof performance === "undefined") return 0;
  const now = performance.now();
  if (startMs === null) startMs = now;
  return Math.max(0, (now - startMs) / 1000);
}

export function subscribeAvatarTick(listener: TickListener): () => void {
  listeners.add(listener);
  ensureLoop();
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) stopLoop();
  };
}
