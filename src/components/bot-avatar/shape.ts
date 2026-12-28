/**
 * 64-sample radial silhouette & SVG path primitives.
 * Adapted from jeremy-prt/bloub (MIT License, Copyright 2026 Jeremy Perret).
 */

import { TAU, lerp, r2 } from "./math";

export const PROFILE_SAMPLES = 64;

export interface Point {
  x: number;
  y: number;
}

export interface Silhouette {
  radii: number[];
  /** Rotation in radians */
  rot: number;
  /** Center offset in body-radius units */
  cx: number;
  cy: number;
  /** Screen-space squash & stretch */
  sx: number;
  sy: number;
}

const ANGLES = Array.from(
  { length: PROFILE_SAMPLES },
  (_, i) => (i / PROFILE_SAMPLES) * TAU,
);
const COS = ANGLES.map(Math.cos);
const SIN = ANGLES.map(Math.sin);
// Stable tufts follow the body through each pose without animating the fur itself.
const FUR_EDGE = ANGLES.map((_, i) => Math.sin(i * 2.39) * 0.028 + Math.sin(i * 1.13) * 0.015);

export function circleSilhouette(
  radius = 1,
  pose: Partial<Silhouette> = {},
): Silhouette {
  return {
    radii: new Array<number>(PROFILE_SAMPLES).fill(radius),
    rot: 0,
    cx: 0,
    cy: 0,
    sx: 1,
    sy: 1,
    ...pose,
  };
}

export function fromRadii(
  radii: number[],
  pose: Partial<Silhouette> = {},
): Silhouette {
  return {
    radii,
    rot: 0,
    cx: 0,
    cy: 0,
    sx: 1,
    sy: 1,
    ...pose,
  };
}

/** Interpolates two radial silhouettes smoothly without allocating when `out` is reused. */
export function blendSilhouette(
  a: Silhouette,
  b: Silhouette,
  t: number,
  out?: Silhouette,
): Silhouette {
  const dst = out ?? {
    radii: new Array<number>(PROFILE_SAMPLES),
    rot: 0,
    cx: 0,
    cy: 0,
    sx: 1,
    sy: 1,
  };
  for (let i = 0; i < PROFILE_SAMPLES; i++) {
    dst.radii[i] = lerp(a.radii[i] ?? 1, b.radii[i] ?? 1, t);
  }
  let dRot = b.rot - a.rot;
  while (dRot > Math.PI) dRot -= TAU;
  while (dRot < -Math.PI) dRot += TAU;
  dst.rot = a.rot + dRot * t;
  dst.cx = lerp(a.cx, b.cx, t);
  dst.cy = lerp(a.cy, b.cy, t);
  dst.sx = lerp(a.sx, b.sx, t);
  dst.sy = lerp(a.sy, b.sy, t);
  return dst;
}

/** Projects a radial silhouette into viewBox coordinates. */
export function toPoints(s: Silhouette, scale: number, out: Point[] = []): Point[] {
  const cr = Math.cos(s.rot);
  const sr = Math.sin(s.rot);
  for (let i = 0; i < PROFILE_SAMPLES; i++) {
    const r = (s.radii[i] ?? 1) + FUR_EDGE[i];
    const x = r * COS[i];
    const y = r * SIN[i];
    const rx = x * cr - y * sr;
    const ry = x * sr + y * cr;
    const p = out[i] ?? { x: 0, y: 0 };
    p.x = (rx * s.sx + s.cx) * scale;
    p.y = (ry * s.sy + s.cy) * scale;
    out[i] = p;
  }
  out.length = PROFILE_SAMPLES;
  return out;
}

/** Closed Catmull-Rom spline converted to smooth SVG cubic Beziers. */
export function closedPath(pts: Point[], tension = 1 / 6): string {
  const n = pts.length;
  if (n < 3) return "";
  const first = pts[0];
  let d = `M${r2(first.x)} ${r2(first.y)}`;
  for (let i = 0; i < n; i++) {
    const p0 = pts[(i - 1 + n) % n];
    const p1 = pts[i];
    const p2 = pts[(i + 1) % n];
    const p3 = pts[(i + 2) % n];
    const c1x = p1.x + (p2.x - p0.x) * tension;
    const c1y = p1.y + (p2.y - p0.y) * tension;
    const c2x = p2.x - (p3.x - p1.x) * tension;
    const c2y = p2.y - (p3.y - p1.y) * tension;
    d += `C${r2(c1x)} ${r2(c1y)} ${r2(c2x)} ${r2(c2y)} ${r2(p2.x)} ${r2(p2.y)}`;
  }
  return `${d}Z`;
}

/** Interpolates the silhouette's radius at any angle (used to keep eyes inside non-round bodies). */
export function radiusAtAngle(radii: number[], angle: number): number {
  const n = radii.length;
  const t = ((((angle / TAU) % 1) + 1) % 1) * n;
  const i = Math.floor(t);
  return lerp(radii[i % n] ?? 1, radii[(i + 1) % n] ?? 1, t - i);
}

/** Normalizes a radial profile so its peak radius equals `max`. */
export function normalizeProfile(radii: number[], max = 1): number[] {
  const peak = Math.max(...radii);
  if (peak <= 0) return radii;
  const k = max / peak;
  return radii.map((r) => r * k);
}

/** Superellipse |x/sx|^n + |y/sy|^n = 1 (n ~ 4.2 produces a crisp friendly squircle). */
export function superellipseProfile(n: number, sx = 1, sy = 1): number[] {
  return ANGLES.map((_, i) => {
    const c = Math.abs(COS[i] / sx) ** n;
    const s = Math.abs(SIN[i] / sy) ** n;
    return (c + s) ** (-1 / n);
  });
}

/** Radial profile of a union of discs (forms plump multi-lobe clouds cleanly). */
export function unionOfCirclesProfile(
  circles: Array<{ x: number; y: number; r: number }>,
): number[] {
  const out = new Array<number>(PROFILE_SAMPLES).fill(0);
  for (let i = 0; i < PROFILE_SAMPLES; i++) {
    const dx = COS[i];
    const dy = SIN[i];
    let best = 0;
    for (const c of circles) {
      const b = dx * c.x + dy * c.y;
      const disc = b * b - (c.x * c.x + c.y * c.y - c.r * c.r);
      if (disc < 0) continue;
      const t = b + Math.sqrt(disc);
      if (t > best) best = t;
    }
    out[i] = best;
  }
  return out;
}

/** Smooth cosine-scalloped gear / flower bloom profile. */
export function scallopedProfile(
  lobes: number,
  depth = 0.095,
  phaseDeg = 0,
): number[] {
  const phase = (phaseDeg * Math.PI) / 180;
  return ANGLES.map((a) => 1 + depth * Math.cos(lobes * (a - phase)));
}

/** Ray-casts a closed polygon into a 64-sample radial profile. */
export function profileFromPolygon(poly: Point[], cx = 0, cy = 0): number[] {
  const radii = new Array<number>(PROFILE_SAMPLES).fill(0);
  const n = poly.length;
  for (let k = 0; k < PROFILE_SAMPLES; k++) {
    const dx = COS[k];
    const dy = SIN[k];
    let best = 0;
    for (let i = 0; i < n; i++) {
      const a = poly[i];
      const b = poly[(i + 1) % n];
      const ex = b.x - a.x;
      const ey = b.y - a.y;
      const den = dx * ey - dy * ex;
      if (Math.abs(den) < 1e-9) continue;
      const px = a.x - cx;
      const py = a.y - cy;
      const t = (px * ey - py * ex) / den;
      const u = (px * dy - py * dx) / den;
      if (t > best && u >= 0 && u <= 1) best = t;
    }
    radii[k] = best;
  }
  return radii;
}

function roundedPolygon(verts: Point[], rc: number, arcSteps = 10): Point[] {
  const n = verts.length;
  const out: Point[] = [];
  const normal = (a: Point, b: Point) => {
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const len = Math.hypot(dx, dy) || 1;
    return Math.atan2(-dx / len, dy / len);
  };
  for (let i = 0; i < n; i++) {
    const prev = verts[(i - 1 + n) % n];
    const cur = verts[i];
    const next = verts[(i + 1) % n];
    const a0 = normal(prev, cur);
    const a1 = normal(cur, next);
    let d = a1 - a0;
    while (d > Math.PI) d -= TAU;
    while (d < -Math.PI) d += TAU;
    for (let k = 0; k <= arcSteps; k++) {
      const a = a0 + (d * k) / arcSteps;
      out.push({ x: cur.x + Math.cos(a) * rc, y: cur.y + Math.sin(a) * rc });
    }
  }
  return out;
}

/** Regular rounded polygon profile inscribed in `radius`. */
export function regularPolygonProfile(
  sides: number,
  radius: number,
  rc: number,
  rotationDeg = 0,
): number[] {
  const rot = (rotationDeg * Math.PI) / 180;
  const verts = Array.from({ length: sides }, (_, i) => {
    const a = rot + (i / sides) * TAU;
    return { x: Math.cos(a) * (radius - rc), y: Math.sin(a) * (radius - rc) };
  });
  return profileFromPolygon(roundedPolygon(verts, rc), 0, 0);
}

/** Centered capsule (stadium) path used for WiskBot's expressive eyes. */
export function capsulePath(w: number, h: number, arch = 0): string {
  const hw = Math.max(w, 0.01) / 2;
  const hh = Math.max(h, 0.01) / 2;
  const r = Math.min(hw, hh);
  // Bend both edges together so smiling eyes keep rounded ends as they morph.
  if (arch > 0 && hw > hh) {
    const x = r2(hw - r);
    const y = arch * (hw - r);
    return (
      `M${-x} ${r2(y - r)} Q0 ${r2(-3 * y - r)} ${x} ${r2(y - r)}` +
      `a${r2(r)} ${r2(r)} 0 0 1 0 ${r2(2 * r)}` +
      `Q0 ${r2(-3 * y + r)} ${-x} ${r2(y + r)}` +
      `a${r2(r)} ${r2(r)} 0 0 1 0 ${r2(-2 * r)}Z`
    );
  }
  return (
    `M${r2(-hw)} ${r2(-hh + r)}` +
    `A${r2(r)} ${r2(r)} 0 0 1 ${r2(-hw + r)} ${r2(-hh)}` +
    `L${r2(hw - r)} ${r2(-hh)}` +
    `A${r2(r)} ${r2(r)} 0 0 1 ${r2(hw)} ${r2(-hh + r)}` +
    `L${r2(hw)} ${r2(hh - r)}` +
    `A${r2(r)} ${r2(r)} 0 0 1 ${r2(hw - r)} ${r2(hh)}` +
    `L${r2(-hw + r)} ${r2(hh)}` +
    `A${r2(r)} ${r2(r)} 0 0 1 ${r2(-hw)} ${r2(hh - r)}Z`
  );
}
