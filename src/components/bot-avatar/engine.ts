/**
 * Pure time-sampled morphing & expression engine for WiskBot character avatars.
 * Adapted from jeremy-prt/bloub (MIT License, Copyright 2026 Jeremy Perret).
 */

import {
  EYE_H,
  EYE_SPLIT,
  EYE_W,
  REST_GAZE,
  blinkScale,
  eyePoses,
  liveliness,
  type HeadGaze,
} from "./face";
import { TAU, clamp, easings, lerp, r2 } from "./math";
import {
  blendSilhouette,
  capsulePath,
  closedPath,
  fromRadii,
  radiusAtAngle,
  toPoints,
  type Point,
  type Silhouette,
} from "./shape";
import type { BotShapeDef } from "./shapes";

export type BotMood = "idle" | "thinking" | "approval" | "error" | "done" | "laughing" | "celebrating" | "surprised";

export interface EyeCfg {
  w: number;
  h: number;
  open: number;
  tilt: number;
  arch: number;
}

export interface RenderedEye {
  d: string;
  matrix: string;
  alpha: number;
}

export interface BotFrame {
  bodyPath: string;
  eyes: RenderedEye[];
  /** Optional subtle orbit arc path shown during `thinking` */
  orbitArc: { d: string; opacity: number } | null;
  /** Optional status badge pip tucked into the upper-right silhouette contour */
  pip: { x: number; y: number; r: number; notchR: number; tone: "amber" | "red" } | null;
}

interface MoodPose {
  rot: number;
  cx: number;
  cy: number;
  sx: number;
  sy: number;
  gaze: HeadGaze;
  split: number;
  eyes: [EyeCfg, EyeCfg];
  wander: number;
  blink: boolean;
  orbitOpacity: number;
  orbitPhase: number;
  pipTone: "amber" | "red" | null;
  pipScale: number;
}

const eye = (w: number, h: number, tilt = 0, open = 1, arch = 0): EyeCfg => ({
  w,
  h,
  tilt,
  arch,
  open,
});

const pair = (w: number, h: number, tilt = 0, open = 1): [EyeCfg, EyeCfg] => [
  eye(w, h, tilt, open),
  eye(w, h, -tilt, open),
];

function sampleMood(mood: BotMood, localT: number): MoodPose {
  switch (mood) {
    case "thinking": {
      // Smooth focused thinking orbit: gentle head scan + subtle breathing squash, zero jarring bounce.
      const wave = Math.sin(localT * 2.2);
      const cosWave = Math.cos(localT * 2.2);
      const pulse = 1 + Math.sin(localT * 3.1) * 0.025;
      const enter = easings.easeOutCubic(clamp(localT / 0.35));
      return {
        rot: Math.sin(localT * 1.4) * 0.09,
        cx: cosWave * 0.014,
        cy: Math.sin(localT * 2.8) * 0.016,
        sx: 1 / Math.sqrt(pulse),
        sy: pulse,
        gaze: {
          yaw: wave * 24,
          pitch: 11 + cosWave * 8,
          roll: -wave * 6,
        },
        split: 16.2,
        eyes: pair(0.21, 0.36, 0, 0.94),
        wander: 0.15,
        blink: true,
        orbitOpacity: 0.72 * enter,
        orbitPhase: localT * 2.4,
        pipTone: null,
        pipScale: 0,
      };
    }

    case "approval": {
      // Attentive, alert expression with wide eyes looking slightly up-left & amber pip.
      const p = clamp(localT / 0.42);
      const pop =
        p < 1 ? 1 + 0.14 * Math.sin(p * Math.PI) * (1 - p * 0.3) : 1;
      return {
        rot: 0,
        cx: 0,
        cy: Math.sin(localT * 2.4) * 0.01,
        sx: 1,
        sy: 1,
        gaze: { yaw: -11, pitch: 8, roll: -5 },
        split: 18.2,
        eyes: pair(0.29, 0.48),
        wander: 0.35,
        blink: true,
        orbitOpacity: 0,
        orbitPhase: 0,
        pipTone: "amber",
        pipScale: pop,
      };
    }

    case "error": {
      // Distinct mirrored angled brow-squint eyes + subtle crimson indicator pip.
      const p = clamp(localT / 0.36);
      const settle = p < 1 ? Math.sin(p * Math.PI * 3) * (1 - p) * 0.035 : 0;
      return {
        rot: settle,
        cx: settle * 0.6,
        cy: 0.015,
        sx: 1.02,
        sy: 0.97,
        gaze: { yaw: 0, pitch: -4, roll: 0 },
        split: 17.5,
        eyes: pair(0.32, 0.15, 26),
        wander: 0.1,
        blink: false,
        orbitOpacity: 0,
        orbitPhase: 0,
        pipTone: "red",
        pipScale: 1,
      };
    }

    case "surprised": {
      const pop = Math.sin(Math.PI * clamp(localT / 0.5));
      return {
        ...sampleMood("idle", localT),
        cy: -0.055 * pop,
        sy: 1 + 0.045 * pop,
        eyes: pair(0.34, 0.49),
        gaze: { yaw: 0, pitch: 7, roll: -4 },
        blink: false,
        wander: 0,
      };
    }

    case "laughing":
    case "celebrating": {
      const laughing = mood === "laughing";
      const beat = Math.sin(Math.PI * (laughing ? 4 : 2.4) * localT);
      const bounce = Math.abs(beat) * clamp(1 - localT / 1.3);
      return {
        ...sampleMood("done", localT),
        rot: beat * bounce * 0.11,
        cy: -(laughing ? 0.07 : 0.14) * bounce,
        sx: 1.03 - bounce * 0.06,
        sy: 0.96 + bounce * 0.08,
        gaze: { yaw: 0, pitch: 6, roll: 0 },
        eyes: laughing
          ? [eye(0.4, 0.13, 0, 1, 0.42), eye(0.4, 0.13, 0, 1, 0.42)]
          : [eye(0.24, 0.44), eye(0.4, 0.12, 6, 1, 0.25)],
      };
    }

    case "done": {
      // Playful happy wink beat (one bright open eye, one wide curved wink dash).
      const beat = clamp(localT / 0.25);
      const lift = Math.sin(beat * Math.PI) * -0.025;
      return {
        rot: -0.04,
        cx: 0,
        cy: lift,
        sx: 1.02,
        sy: 0.99,
        gaze: { yaw: -4, pitch: 8, roll: 6 },
        split: 16.5,
        eyes: [eye(0.23, 0.45), eye(0.4, 0.1, 6)],
        wander: 0.2,
        blink: false,
        orbitOpacity: 0,
        orbitPhase: 0,
        pipTone: null,
        pipScale: 0,
      };
    }

    case "idle":
    default:
      return {
        rot: 0,
        cx: 0,
        cy: 0,
        sx: 1,
        sy: 1,
        gaze: { ...REST_GAZE },
        split: EYE_SPLIT,
        eyes: pair(EYE_W, EYE_H),
        wander: 1,
        blink: true,
        orbitOpacity: 0,
        orbitPhase: 0,
        pipTone: null,
        pipScale: 0,
      };
  }
}

function blendEye(a: EyeCfg, b: EyeCfg, t: number): EyeCfg {
  return {
    w: lerp(a.w, b.w, t),
    h: lerp(a.h, b.h, t),
    open: lerp(a.open, b.open, t),
    tilt: lerp(a.tilt, b.tilt, t),
    arch: lerp(a.arch, b.arch, t),
  };
}

function blendMoodPose(a: MoodPose, b: MoodPose, t: number): MoodPose {
  return {
    rot: lerp(a.rot, b.rot, t),
    cx: lerp(a.cx, b.cx, t),
    cy: lerp(a.cy, b.cy, t),
    sx: lerp(a.sx, b.sx, t),
    sy: lerp(a.sy, b.sy, t),
    gaze: {
      yaw: lerp(a.gaze.yaw, b.gaze.yaw, t),
      pitch: lerp(a.gaze.pitch, b.gaze.pitch, t),
      roll: lerp(a.gaze.roll, b.gaze.roll, t),
    },
    split: lerp(a.split, b.split, t),
    eyes: [blendEye(a.eyes[0], b.eyes[0], t), blendEye(a.eyes[1], b.eyes[1], t)],
    wander: lerp(a.wander, b.wander, t),
    blink: t < 0.5 ? a.blink : b.blink,
    orbitOpacity: lerp(a.orbitOpacity, b.orbitOpacity, t),
    orbitPhase: b.orbitOpacity > 0.01 ? b.orbitPhase : a.orbitPhase,
    pipTone: t < 0.5 ? a.pipTone : b.pipTone,
    pipScale: lerp(a.pipScale, b.pipScale, t),
  };
}

function orbitArcPath(radius: number, phase: number): string {
  const start = phase;
  const span = Math.PI * 0.62;
  const end = start + span;
  const x1 = Math.cos(start) * radius;
  const y1 = Math.sin(start) * radius;
  const x2 = Math.cos(end) * radius;
  const y2 = Math.sin(end) * radius;
  return `M${r2(x1)} ${r2(y1)} A${r2(radius)} ${r2(radius)} 0 0 1 ${r2(x2)} ${r2(y2)}`;
}

export class WiskBotEngine {
  readonly scale: number;
  private readonly phaseOffset: number;

  private shape: BotShapeDef;
  private shapePrev: BotShapeDef | null = null;
  private shapeAt = -10;

  private mood: BotMood;
  private moodPrev: BotMood | null = null;
  private moodAt: number;
  private moodPrevAt = -10;
  private blinkAt = -10;

  private pts: Point[] = [];
  private blendedSil: Silhouette;

  static readonly SHAPE_MORPH = 0.42;
  static readonly MOOD_MORPH = 0.34;

  constructor(
    shape: BotShapeDef,
    mood: BotMood = "idle",
    scale = 40,
    phaseOffset = 0,
    startedAt = 0,
  ) {
    this.scale = scale;
    this.shape = shape;
    this.mood = mood;
    this.moodAt = startedAt;
    this.phaseOffset = phaseOffset;
    this.blendedSil = fromRadii([...shape.radii]);
  }

  setShape(next: BotShapeDef, now: number) {
    if (next.id === this.shape.id) return;
    this.shapePrev = this.shape;
    this.shape = next;
    this.shapeAt = now;
    this.blinkAt = now;
  }

  setMood(next: BotMood, now: number) {
    if (next === this.mood) return;
    this.moodPrev = this.mood;
    this.moodPrevAt = this.moodAt;
    this.mood = next;
    this.moodAt = now;
    if (next === "approval" || next === "done") {
      this.blinkAt = now;
    }
  }

  sample(now: number, animated = true): BotFrame {
    const R = this.scale;

    // 1. Blend body shape profile & optical eye adjustments
    let shapeT = 1;
    if (animated && this.shapePrev) {
      const k = (now - this.shapeAt) / WiskBotEngine.SHAPE_MORPH;
      shapeT = k >= 1 ? 1 : easings.easeOutQuint(clamp(k));
    }

    const eyeOffsetY =
      this.shapePrev && shapeT < 1
        ? lerp(this.shapePrev.eyeOffsetY ?? 0, this.shape.eyeOffsetY ?? 0, shapeT)
        : (this.shape.eyeOffsetY ?? 0);
    const eyeScale =
      this.shapePrev && shapeT < 1
        ? lerp(this.shapePrev.eyeScale ?? 1, this.shape.eyeScale ?? 1, shapeT)
        : (this.shape.eyeScale ?? 1);

    // 2. Sample & blend mood pose
    const localT = animated ? Math.max(0, now - this.moodAt) : 0.6;
    let pose = sampleMood(this.mood, localT);
    if (animated && this.moodPrev) {
      const since = now - this.moodAt;
      if (since < WiskBotEngine.MOOD_MORPH) {
        const prevPose = sampleMood(
          this.moodPrev,
          Math.max(0, now - this.moodPrevAt),
        );
        const mt = easings.easeOutQuint(clamp(since / WiskBotEngine.MOOD_MORPH));
        pose = blendMoodPose(prevPose, pose, mt);
      }
    }

    // 3. Ambient liveliness (disabled cleanly when static / prefers-reduced-motion)
    const life = animated
      ? liveliness(now + this.phaseOffset, {
          wander: pose.wander,
          blink: pose.blink,
          float: true,
        })
      : { dYaw: 0, dPitch: 0, dRoll: 0, lid: 1, driftX: 0, driftY: 0, breath: 1 };

    const forcedK = animated ? clamp((now - this.blinkAt) / 0.18) : 1;
    const forcedLid = forcedK < 1 ? Math.abs(forcedK * 2 - 1) : 1;
    const lid = Math.min(life.lid, forcedLid);

    // 4. Build final silhouette path
    const targetSil = fromRadii(this.shape.radii, {
      rot: pose.rot,
      cx: pose.cx + life.driftX,
      cy: pose.cy + life.driftY,
      sx: pose.sx,
      sy: pose.sy * life.breath,
    });
    const sil =
      this.shapePrev && shapeT < 1
        ? blendSilhouette(
            fromRadii(this.shapePrev.radii, {
              rot: pose.rot,
              cx: pose.cx + life.driftX,
              cy: pose.cy + life.driftY,
              sx: pose.sx,
              sy: pose.sy * life.breath,
            }),
            targetSil,
            shapeT,
            this.blendedSil,
          )
        : targetSil;

    const bodyPath = closedPath(toPoints(sil, R, this.pts));

    // 5. Project 3D capsule eyes fitted inside the active silhouette
    const gaze: HeadGaze = {
      yaw: pose.gaze.yaw + life.dYaw,
      pitch: pose.gaze.pitch + life.dPitch,
      roll: pose.gaze.roll + life.dRoll,
    };
    const poses = eyePoses(gaze, R, pose.split);
    const bodyRadius = (x: number, y: number) =>
      radiusAtAngle(sil.radii, Math.atan2(y, x) - sil.rot);

    const eyes: RenderedEye[] = [];
    for (let i = 0; i < 2; i++) {
      const e = poses[i];
      if (e.depth <= 0.05) continue;
      const cfg = pose.eyes[i];
      const fit = Math.min(1.04, bodyRadius(e.x, e.y) * 0.88);
      const phi = (cfg.tilt * Math.PI) / 180;
      const cp = Math.cos(phi);
      const sp = Math.sin(phi);
      const ax = e.a * cp + e.c * sp;
      const ay = e.b * cp + e.d * sp;
      const cx2 = -e.a * sp + e.c * cp;
      const cy2 = -e.b * sp + e.d * cp;
      const k = blinkScale(Math.min(lid, cfg.open));
      const ex = e.x * fit + sil.cx * R;
      const ey = e.y * fit + (sil.cy + eyeOffsetY) * R;
      eyes.push({
        d: capsulePath(cfg.w * eyeScale * R, cfg.h * eyeScale * R, cfg.arch),
        matrix: `matrix(${r2(ax)},${r2(ay * k)},${r2(cx2)},${r2(cy2 * k)},${r2(ex)},${r2(ey)})`,
        alpha: clamp(e.depth / 0.14),
      });
    }

    // 6. Optional orbit ring (thinking) & alert/error pip
    const orbitArc =
      pose.orbitOpacity > 0.02
        ? {
            d: orbitArcPath(R * 1.18, pose.orbitPhase % TAU),
            opacity: r2(pose.orbitOpacity),
          }
        : null;

    let pip: BotFrame["pip"] = null;
    if (pose.pipTone && pose.pipScale > 0.05) {
      const angle = (-42 * Math.PI) / 180;
      const dirX = Math.cos(angle);
      const dirY = Math.sin(angle);
      const rim = radiusAtAngle(sil.radii, angle - sil.rot);
      const dist = Math.min(1.06, rim * 0.92);
      const pr = 0.21 * pose.pipScale * R;
      pip = {
        x: r2((dirX * dist + sil.cx) * R),
        y: r2((dirY * dist + sil.cy) * R),
        r: r2(pr),
        notchR: r2(pr + 0.085 * R),
        tone: pose.pipTone,
      };
    }

    return { bodyPath, eyes, orbitArc, pip };
  }
}
