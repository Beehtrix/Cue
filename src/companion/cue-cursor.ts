// Cue cursor companion: a comet (head, three tails, soft glow). Defaults: green, size 13. Sizes: 8-22.
// Ported from the supplied cue-cursor.js; the look is unchanged. Differences, all for CPU or for the desktop window:
//  - `track()` feeds the SYSTEM cursor (physical px) and the window's own origin, instead of page pointer events.
//  - the animation loop stops once the head and tails have settled, and the breathing pauses while idle and still;
//  - the glow is a wider radial gradient, not a `drop-shadow` filter.
export type CueState = "idle" | "listening" | "thinking" | "speaking";
export const COLORS = { pink: "#ff6ec7", green: "#5cff9d", blue: "#4dc9ff", yellow: "#ffe45c" } as const;
export type CueColor = keyof typeof COLORS;
export interface CueOptions {
  color?: string;
  size?: number;
}
interface Pt {
  x: number;
  y: number;
}

const OFFSET = 20; // css px right/below the real cursor, so the comet never covers what is being clicked
const SETTLE = 0.05; // css px: closer than this to the target counts as arrived

export function createCueCursor(opts: CueOptions = {}) {
  const o = { color: "green" as CueColor, size: 13 }; // the only user settings
  const css = document.createElement("style");
  css.textContent = `
  .cue{position:fixed;left:0;top:0;width:0;height:0;pointer-events:none;z-index:2147483647}
  .cue i,.cue b,.cue s{position:absolute;left:0;top:0;border-radius:50%;translate:-50% -50%;box-sizing:border-box;text-decoration:none}
  .cue i{width:calc(var(--s)*1.9 + 20px);height:calc(var(--s)*1.9 + 20px);animation:cue-breathe 3.2s ease-in-out infinite;
    background:radial-gradient(circle calc(var(--s)*.95 + 10px),color-mix(in srgb,var(--c) 45%,#fff) 0 calc(var(--s)*.152),var(--c) calc(var(--s)*.342),color-mix(in srgb,var(--c) 45%,transparent) calc(var(--s)*.589),color-mix(in srgb,var(--c) 14%,transparent) calc(var(--s)*.95),color-mix(in srgb,var(--c) 4%,transparent) calc(var(--s)*.95 + 5px),transparent calc(var(--s)*.95 + 10px))}
  .cue s{position:absolute;left:0;top:0;translate:-50% -50%;width:calc(var(--s)*1.1);height:calc(var(--s)*1.1);border-radius:50%;background:radial-gradient(circle closest-side,var(--c) 30%,transparent)}
  .cue b{width:calc(var(--s)*2.4);height:calc(var(--s)*2.4);border:1.5px solid var(--c);opacity:0}
  .cue[data-state=listening] b{animation:cue-ripple 1.5s ease-out infinite}
  .cue[data-state=listening] b+b{animation-delay:.75s}
  .cue[data-state=thinking] b:first-of-type{opacity:.9;border-color:var(--c) transparent transparent;animation:cue-spin .9s linear infinite}
  .cue[data-state=speaking] i{animation:cue-talk .55s ease-in-out infinite}
  .cue[data-still][data-state=idle] i{animation:none}
  .cue span{position:absolute;left:14px;top:12px;white-space:nowrap;font:12px system-ui,sans-serif;padding:3px 9px;border-radius:8px;
    background:#10151b;color:#fff;border:1px solid color-mix(in srgb,var(--c) 45%,transparent);opacity:0;transition:opacity .2s}
  .cue span.on{opacity:1}
  @keyframes cue-breathe{50%{scale:.9}}
  @keyframes cue-ripple{from{scale:.5;opacity:.7}to{scale:1.5;opacity:0}}
  @keyframes cue-spin{to{rotate:360deg}}
  @keyframes cue-talk{30%{scale:1.3}65%{scale:.85}}
  @media(prefers-reduced-motion:reduce){.cue i,.cue b{animation:none!important}.cue[data-state=listening] b{opacity:.5}}`;
  document.head.appendChild(css);

  const el = document.createElement("div");
  el.className = "cue";
  el.style.visibility = "hidden"; // until the first cursor position arrives
  el.innerHTML = "<s></s><s></s><s></s><b></b><b></b><i></i><span></span>";
  document.body.appendChild(el);
  const tails = [...el.querySelectorAll("s")];
  const label = el.querySelector("span") as HTMLSpanElement;

  // World space = css px of the virtual desktop. The window sits on the cursor, so the head is drawn at (world - window origin).
  let target: Pt = { x: 0, y: 0 };
  let origin: Pt = { x: 0, y: 0 };
  let pinned: Pt | null = null;
  const pos: Pt = { x: 0, y: 0 };
  const trail: Pt[] = tails.map(() => ({ x: 0, y: 0 }));
  let seen = false;
  let frame = 0;
  let last = 0;
  let tau = 35; // smoothing time constant, ms
  let gap = 0; // min ms between redraws (0 = every frame)

  /** Keep `p` inside the window around `c`: on a fast move the smoothing would otherwise carry the tail (or the ripple ring) out of it.
   *  The cursor is not centred in the window, so each side has its own room; `m` is the largest radius drawn around the head. */
  function within(p: Pt, c: Pt, m: number) {
    const left = c.x - origin.x; // room from the window's left edge to the cursor
    const top = c.y - origin.y;
    p.x = Math.min(c.x + Math.max(10, innerWidth - left - m), Math.max(c.x - Math.max(10, left - m), p.x));
    p.y = Math.min(c.y + Math.max(10, innerHeight - top - m), Math.max(c.y - Math.max(10, top - m), p.y));
  }

  function draw() {
    el.style.transform = `translate(${pos.x - origin.x}px,${pos.y - origin.y}px)`;
    trail.forEach((p, n) => {
      tails[n].style.transform = `translate(${p.x - pos.x}px,${p.y - pos.y}px) scale(${1 - n * 0.22})`;
      tails[n].style.opacity = String(0.55 - n * 0.13);
    });
  }

  function tick(now: number) {
    if (last && now - last < gap) {
      frame = requestAnimationFrame(tick); // too soon for the redraw cap: skip this frame, no paint
      return;
    }
    const k = 1 - Math.exp(-Math.min(100, now - (last || now)) / tau); // time-based: the same feel at any redraw rate
    last = now;
    const t = pinned ?? target;
    const reach = Math.max(o.size * 0.95 + 14, o.size * 1.8); // glow radius, or the listening ring at its largest (1.8 x size)
    pos.x += (t.x - pos.x) * k;
    pos.y += (t.y - pos.y) * k;
    within(pos, t, reach);
    let lead = pos;
    let moving = Math.hypot(t.x - pos.x, t.y - pos.y) > SETTLE;
    for (const p of trail) {
      p.x += (lead.x - p.x) * k;
      p.y += (lead.y - p.y) * k;
      within(p, t, reach);
      if (Math.hypot(lead.x - p.x, lead.y - p.y) > SETTLE) moving = true;
      lead = p;
    }
    draw();
    if (moving) {
      frame = requestAnimationFrame(tick);
    } else {
      frame = 0;
      last = 0;
      el.toggleAttribute("data-still", true); // nothing moves: the breathing pauses too (idle only), so the page stops repainting
    }
  }

  function wake() {
    el.toggleAttribute("data-still", false);
    if (!frame) frame = requestAnimationFrame(tick);
  }

  const api = {
    set({ color, size }: { color?: string; size?: number } = {}) {
      // bad or missing values are ignored
      if (color !== undefined && Object.hasOwn(COLORS, color)) o.color = color as CueColor;
      if (typeof size === "number" && Number.isFinite(size)) o.size = Math.min(22, Math.max(8, size));
      el.style.setProperty("--c", COLORS[o.color]);
      el.style.setProperty("--s", o.size + "px");
    },
    setState(s: CueState) {
      el.dataset.state = s; // idle | listening | thinking | speaking
      if (s === "idle" && !frame) el.toggleAttribute("data-still", true);
    },
    /** Redraw cap (Hz) and smoothing time constant (ms). */
    configure({ hz, tau: ms }: { hz: number; tau: number }) {
      if (hz > 0) gap = 1000 / hz - 4; // frames land every ~16.7 ms: leave slack so 30 Hz is not 20
      if (ms > 0) tau = ms;
    },
    /** Feed the system cursor and this window's top-left, both in physical px of the virtual desktop. */
    track(cursor: Pt, windowOrigin: Pt) {
      const d = devicePixelRatio;
      target = { x: cursor.x / d + OFFSET, y: cursor.y / d + OFFSET };
      origin = { x: windowOrigin.x / d, y: windowOrigin.y / d };
      if (!seen) {
        seen = true;
        Object.assign(pos, target);
        trail.forEach((p) => Object.assign(p, target));
        el.style.visibility = "visible";
      }
      wake();
    },
    /** The window's top-left (physical px), for a page that calls `moveTo` without ever calling `track` (the walkthrough canvas). */
    setOrigin(windowOrigin: Pt) {
      origin = { x: windowOrigin.x / devicePixelRatio, y: windowOrigin.y / devicePixelRatio };
    },
    /** Fly to a spot (world css px) and label it; the walkthrough canvas calls this every frame for the guide. */
    moveTo(x: number, y: number, text = "", snap = false) {
      pinned = { x, y };
      if (!seen || snap) { // `snap`: appear at the spot at once (reduced motion)
        seen = true;
        Object.assign(pos, pinned);
        trail.forEach((p) => Object.assign(p, pinned));
        el.style.visibility = "visible";
      }
      label.textContent = text;
      label.classList.toggle("on", !!text);
      wake();
    },
    /** Hide the comet until the next `track` or `moveTo` (no cursor position is known to go back to). */
    hide() {
      pinned = null;
      seen = false;
      label.classList.remove("on");
      el.style.visibility = "hidden";
    },
    release() {
      pinned = null;
      label.classList.remove("on");
      wake(); // follow the cursor again
    },
    destroy() {
      cancelAnimationFrame(frame);
      el.remove();
      css.remove();
    },
  };
  api.set(opts);
  api.setState("idle");
  return api;
}
