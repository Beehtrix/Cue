// Pure geometry and easing for the cursor companion. Everything here is in one coordinate space (the caller decides which).

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Controls this small are not worth tracing: the guide hovers on them instead. */
export function isSmall(w: number, h: number): boolean {
  return Math.min(w, h) < 24 || w * h < 3600;
}

export const easeInOutCubic = (t: number): number => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);

export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));

/** Corner radius used for the traced outline (UI Automation gives only a box, so this is a look, not a measurement). */
export function cornerRadius(b: Box): number {
  return Math.min(6, b.w / 2, b.h / 2);
}

/**
 * Point at fraction `t` (0..1) along the outline of a rounded rectangle, clockwise from the end of the top-left corner.
 * Matches how an SVG `<rect>` is stroked, so the guide can ride the line that is being drawn.
 */
export function perimeterPoint(b: Box, r: number, t: number): { x: number; y: number } {
  const top = b.w - 2 * r;
  const side = b.h - 2 * r;
  const arc = (Math.PI * r) / 2;
  const total = 2 * top + 2 * side + 4 * arc;
  let d = clamp(t, 0, 1) * total;
  const x2 = b.x + b.w;
  const y2 = b.y + b.h;
  const onArc = (cx: number, cy: number, a0: number, len: number) => {
    const a = a0 + (r > 0 ? d / r : 0);
    d -= len;
    return { x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) };
  };
  if (d <= top) return { x: b.x + r + d, y: b.y };
  d -= top;
  if (d <= arc) return onArc(x2 - r, b.y + r, -Math.PI / 2, arc);
  d -= arc;
  if (d <= side) return { x: x2, y: b.y + r + d };
  d -= side;
  if (d <= arc) return onArc(x2 - r, y2 - r, 0, arc);
  d -= arc;
  if (d <= top) return { x: x2 - r - d, y: y2 };
  d -= top;
  if (d <= arc) return onArc(b.x + r, y2 - r, Math.PI / 2, arc);
  d -= arc;
  if (d <= side) return { x: b.x, y: y2 - r - d };
  d -= side;
  return onArc(b.x + r, b.y + r, Math.PI, arc);
}

/** Distance kept between the bubble and the screen edge. */
const SCREEN_MARGIN = 8;

/** Area where two boxes overlap (0 when they only touch or are apart). */
function overlapArea(a: Box, b: Box): number {
  const w = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
  const h = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
  return w > 0 && h > 0 ? w * h : 0;
}

/**
 * Where the instruction bubble goes. Tries below, above, right, then left of the target, each kept inside the screen, and
 * takes the first that does not cover the target. If every side would, it takes the one that covers the least (the first on
 * a tie). Coordinates are the canvas's own CSS pixels, so a monitor's position on the desktop does not matter here.
 */
export function bubbleSpot(target: Box, bubbleW: number, bubbleH: number, screenW: number, screenH: number, gap = 14): { x: number; y: number } {
  const inX = (x: number) => clamp(x, SCREEN_MARGIN, Math.max(SCREEN_MARGIN, screenW - bubbleW - SCREEN_MARGIN));
  const inY = (y: number) => clamp(y, SCREEN_MARGIN, Math.max(SCREEN_MARGIN, screenH - bubbleH - SCREEN_MARGIN));
  const sides = [
    { x: target.x, y: target.y + target.h + gap }, // below
    { x: target.x, y: target.y - gap - bubbleH }, // above
    { x: target.x + target.w + gap, y: target.y }, // right
    { x: target.x - gap - bubbleW, y: target.y }, // left
  ].map((s) => ({ x: inX(s.x), y: inY(s.y) }));
  let best = sides[0];
  let least = Infinity;
  for (const s of sides) {
    const covered = overlapArea({ ...s, w: bubbleW, h: bubbleH }, target);
    if (covered === 0) return s;
    if (covered < least) [best, least] = [s, covered];
  }
  return best;
}
