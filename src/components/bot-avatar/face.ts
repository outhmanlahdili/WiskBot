/**
 * 3D spherical eye projection and calm ambient liveliness (blink + gaze drift).
 * Adapted from jeremy-prt/bloub (MIT License, Copyright 2026 Jeremy Perret).
 */

import { clamp, createRng, loopNoise } from "./math";

type Vec3 = [number, number, number];

export const EYE_SPLIT = 16.5;
export const EYE_W = 0.2;
export const EYE_H = 0.42;

/** Calm, friendly resting gaze (slightly looking forward-right with subtle character). */
export const REST_GAZE: HeadGaze = { yaw: 10, pitch: 8, roll: -4 };

export interface EyePose {
  x: number;
  y: number;
  a: number;
  b: number;
  c: number;
  d: number;
  depth: number;
}

export interface HeadGaze {
  /** Degrees, positive = looking right */
  yaw: number;
  /** Degrees, positive = looking up */
  pitch: number;
  /** Degrees, head tilt */
  roll: number;
}

const deg = (d: number) => (d * Math.PI) / 180;

function spin(u: Vec3, v: Vec3, angle: number): [Vec3, Vec3] {
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  return [
    [u[0] * c + v[0] * s, u[1] * c + v[1] * s, u[2] * c + v[2] * s],
    [v[0] * c - u[0] * s, v[1] * c - u[1] * s, v[2] * c - u[2] * s],
  ];
}

/** Projects left & right eyes onto the character's tangent sphere frame. */
export function eyePoses(
  gaze: HeadGaze,
  scale: number,
  split = EYE_SPLIT,
): [EyePose, EyePose] {
  let f: Vec3 = [0, 0, 1];
  let right: Vec3 = [1, 0, 0];
  let down: Vec3 = [0, 1, 0];

  [f, right] = spin(f, right, deg(gaze.yaw));
  [down, f] = spin(down, f, deg(gaze.pitch));
  [right, down] = spin(right, down, deg(gaze.roll));

  const build = (side: number): EyePose => {
    const [ef, er] = spin(f, right, deg(split * side));
    return {
      x: ef[0] * scale,
      y: ef[1] * scale,
      a: er[0],
      b: er[1],
      c: down[0],
      d: down[1],
      depth: ef[2],
    };
  };

  return [build(-1), build(1)];
}

export interface Liveliness {
  dYaw: number;
  dPitch: number;
  dRoll: number;
  /** 1 = open, 0 = closed */
  lid: number;
  driftX: number;
  driftY: number;
  breath: number;
}

const BLINK_RNG = createRng(0x5eed);
const BLINK_CYCLE = 120;
const BLINKS: number[] = (() => {
  const out: number[] = [];
  let t = 1.8;
  while (t < BLINK_CYCLE - 1.5) {
    out.push(t);
    // Calm natural cadence: 2.6s to 5.4s between blinks, with occasional double blink.
    t += 2.6 + BLINK_RNG() * 2.8;
    if (BLINK_RNG() < 0.14 && t < BLINK_CYCLE - 1.5) {
      out.push(t);
      t += 0.24;
    }
  }
  return out;
})();

const BLINK_DUR = 0.17;

function blinkLid(t: number): number {
  const wrapped = ((t % BLINK_CYCLE) + BLINK_CYCLE) % BLINK_CYCLE;
  for (let i = 0; i < BLINKS.length; i++) {
    const start = BLINKS[i];
    if (wrapped < start) break;
    const k = (wrapped - start) / BLINK_DUR;
    if (k >= 0 && k <= 1) {
      return k < 0.42 ? 1 - k / 0.42 : (k - 0.42) / 0.58;
    }
  }
  return 1;
}

export interface LivelinessOptions {
  wander?: number;
  blink?: boolean;
  float?: boolean;
}

/** Pure time-sampled ambient life: gentle gaze drift, occasional blink, microscopic breath. */
export function liveliness(t: number, opt: LivelinessOptions = {}): Liveliness {
  const { wander = 1, blink = true, float = true } = opt;
  return {
    dYaw: (loopNoise(t, 11.7, 0.4) * 5.2 + loopNoise(t, 4.1, 2.1) * 1.4) * wander,
    dPitch: (loopNoise(t, 9.3, 1.3) * 3.8 + loopNoise(t, 4.7, 0.7) * 1.1) * wander,
    dRoll: loopNoise(t, 14.1, 3.2) * 1.8 * wander,
    lid: blink ? blinkLid(t) : 1,
    driftX: float ? loopNoise(t, 8.3, 1.9) * 0.005 : 0,
    driftY: float ? loopNoise(t, 5.9, 0.3) * 0.006 : 0,
    breath: float ? 1 + Math.sin((t / 3.8) * Math.PI * 2) * 0.006 : 1,
  };
}

/** Vertical screen-space squash for natural eyelid closure. */
export function blinkScale(lid: number): number {
  return 0.08 + 0.92 * clamp(lid);
}
