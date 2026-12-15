import assert from "node:assert/strict";
import { test } from "node:test";
import { bubbleSpot, type Box } from "./geometry.ts";

const M = 8; // the screen margin bubbleSpot keeps
const SCREEN = { w: 1920, h: 1080 };
const BUBBLE = { w: 300, h: 80 };

const spot = (t: Box, b = BUBBLE, s = SCREEN) => bubbleSpot(t, b.w, b.h, s.w, s.h);
const covered = (p: { x: number; y: number }, t: Box, b = BUBBLE) =>
  Math.max(0, Math.min(p.x + b.w, t.x + t.w) - Math.max(p.x, t.x)) * Math.max(0, Math.min(p.y + b.h, t.y + t.h) - Math.max(p.y, t.y));
const onScreen = (p: { x: number; y: number }, b = BUBBLE, s = SCREEN) =>
  p.x >= M && p.y >= M && p.x + b.w <= s.w - M && p.y + b.h <= s.h - M;

/** Small deterministic random numbers, so a failing case can be reproduced. */
function rng(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

test("below the target when there is room (unchanged behaviour)", () => {
  assert.deepEqual(spot({ x: 100, y: 100, w: 200, h: 40 }), { x: 100, y: 154 });
});

test("a target near the top still gets the bubble below it", () => {
  const t = { x: 500, y: 0, w: 200, h: 30 };
  const p = spot(t);
  assert.equal(covered(p, t), 0);
  assert.ok(p.y >= 30);
});

test("a target as tall as the screen gets the bubble beside it, not over it", () => {
  const t = { x: 900, y: 0, w: 120, h: 1080 };
  const p = spot(t);
  assert.equal(covered(p, t), 0);
  assert.equal(p.x, 900 + 120 + 14); // right is tried before left
});

test("a target on the left edge", () => {
  assert.deepEqual(spot({ x: 0, y: 100, w: 40, h: 30 }), { x: M, y: 144 });
  const tall = { x: 0, y: 0, w: 100, h: 1080 };
  assert.equal(covered(spot(tall), tall), 0);
});

test("a target on the right edge falls back to the left side when right has no room", () => {
  const t = { x: 1820, y: 0, w: 100, h: 1080 };
  const p = spot(t);
  assert.equal(covered(p, t), 0);
  assert.equal(p.x, 1820 - 14 - BUBBLE.w);
  assert.ok(onScreen(p));
});

test("a target larger than the screen: the bubble still stays on screen", () => {
  const t = { x: -100, y: -100, w: SCREEN.w + 200, h: SCREEN.h + 200 };
  assert.ok(onScreen(spot(t)));
});

test("a bubble too big for any side takes the side it covers least, and stays on screen", () => {
  const s = { w: 1000, h: 700 };
  const b = { w: 600, h: 400 };
  const t = { x: 100, y: 100, w: 800, h: 500 };
  const p = spot(t, b, s);
  assert.deepEqual(p, { x: 100, y: 292 }); // below and above tie at 184800; below is tried first. Right and left cover 203200.
  assert.ok(onScreen(p, b, s));
});

test("a bubble bigger than the screen is pinned to the margin", () => {
  const p = bubbleSpot({ x: 50, y: 50, w: 100, h: 100 }, 2000, 2000, 800, 600);
  assert.deepEqual(p, { x: M, y: M });
});

test("always inside the screen, for any target and bubble that can fit", () => {
  const r = rng(1);
  for (let i = 0; i < 2000; i++) {
    const b = { w: 40 + r() * 600, h: 30 + r() * 300 };
    const t = { x: r() * 2400 - 300, y: r() * 1400 - 150, w: 1 + r() * 2000, h: 1 + r() * 1200 };
    const p = spot(t, b);
    assert.ok(onScreen(p, b), `off screen: ${JSON.stringify({ t, b, p })}`);
  }
});

test("never covers the target when some placement on the screen can avoid it (brute force)", () => {
  const s = { w: 160, h: 120 };
  const r = rng(7);
  const int = (n: number) => Math.floor(r() * n);
  for (let i = 0; i < 400; i++) {
    const b = { w: 10 + int(60), h: 10 + int(40) };
    const t = { x: int(200) - 20, y: int(160) - 20, w: 1 + int(150), h: 1 + int(110) };
    let possible = false;
    for (let x = M; x <= s.w - b.w - M && !possible; x++) {
      for (let y = M; y <= s.h - b.h - M && !possible; y++) possible = covered({ x, y }, t, b) === 0;
    }
    const p = spot(t, b, s);
    assert.ok(onScreen(p, b, s));
    if (possible) assert.equal(covered(p, t, b), 0, `covers the target although a free spot exists: ${JSON.stringify({ t, b, p })}`);
  }
});
