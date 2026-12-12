import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createCueCursor } from "./cue-cursor";

// Rust moves this small window onto the cursor and sends, in physical px, the cursor and the window's top-left in one
// event, so the two never disagree. The comet smooths and draws itself relative to the window.
interface Pos {
  cx: number;
  cy: number;
  ox: number;
  oy: number;
}

const cue = createCueCursor();
await listen<Pos>("companion-pos", (e) => cue.track({ x: e.payload.cx, y: e.payload.cy }, { x: e.payload.ox, y: e.payload.oy }));
// Listeners are in place: ask Rust to resend the current position (this window may have been created after it was sent).
void invoke("canvas_ready");
