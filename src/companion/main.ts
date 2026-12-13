import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createCueCursor, type CueState } from "./cue-cursor";

// Rust moves this small window onto the cursor and sends, in physical px, the cursor and the window's top-left in one
// event, so the two never disagree. The comet smooths and draws itself relative to the window.
interface Pos {
  cx: number;
  cy: number;
  ox: number;
  oy: number;
}
// How it looks and moves (settings) and which state it shows (derived from what the app is doing).
interface Style {
  color: string;
  size: number;
  hz: number; // redraw cap
  tau: number; // smoothing time constant, ms
  state: CueState;
}

const cue = createCueCursor();
await listen<Pos>("companion-pos", (e) => cue.track({ x: e.payload.cx, y: e.payload.cy }, { x: e.payload.ox, y: e.payload.oy }));
await listen<Style>("companion-style", (e) => {
  cue.set({ color: e.payload.color, size: e.payload.size });
  cue.configure(e.payload);
  cue.setState(e.payload.state);
});
// Listeners are in place: ask Rust to resend the current position and style (this window may have been created after they were sent).
void invoke("canvas_ready");
