//! The cursor companion: a small guide that rests beside the real cursor.
//! - Outside a tutorial it is its own small window (`src/companion/`, the comet). Rust keeps it centred on the rest spot beside
//!   the cursor (`win32::stealth::move_to`) and sends the cursor and the window origin in one `companion-pos` event; the page
//!   smooths and draws the head and tail relative to the window. It animates only while moving or in a state.
//! - During a tutorial (Tutor mode) the full-screen canvas owns the guide: it flies to the target and traces or hovers
//!   (`src/canvas/`). The canvas is click-through and never sees the mouse, so this thread sends it the cursor position.
use crate::ctl::AppState;
use crate::hud::Mode;
use crate::windows;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const POLL: Duration = Duration::from_millis(16);
const IDLE: Duration = Duration::from_millis(150);
/// Logical px right/below the real cursor where the guide's centre rests, so it never covers what is being clicked.
pub const REST_OFFSET: f64 = 18.0;
/// Last `companion-pos` sent, so a window that loads late can be told where the cursor is.
static LAST_POS: Mutex<Option<Pos>> = Mutex::new(None);

/// Whether the companion window should be showing right now. The window is built asynchronously, so a hide that arrives
/// while it is still being built must win over the show that finishes afterwards.
static WANT_WINDOW: AtomicBool = AtomicBool::new(false);

/// Cursor position payload, physical px in virtual-desktop space.
#[derive(Clone, Copy, serde::Serialize, PartialEq, Debug)]
pub struct Cursor {
    pub x: i32,
    pub y: i32,
}

/// What the comet page needs: the cursor and the window's top-left, physical px in virtual-desktop space.
#[derive(Clone, Copy, serde::Serialize, PartialEq, Debug)]
pub struct Pos {
    pub cx: i32,
    pub cy: i32,
    pub ox: i32,
    pub oy: i32,
}

/// Only a moved cursor is worth an event.
pub fn should_emit(prev: Option<Cursor>, cur: Cursor) -> bool {
    prev != Some(cur)
}

/// Window top-left (physical px) that centres a `size`-px window on the rest spot beside the cursor.
pub fn window_spot(cursor: Cursor, scale: f64, size: i32) -> (f64, f64) {
    let off = REST_OFFSET * scale;
    (cursor.x as f64 + off - size as f64 / 2.0, cursor.y as f64 + off - size as f64 / 2.0)
}

fn primary_scale() -> f64 {
    let mons = crate::win32::dpi::monitors();
    mons.iter().find(|m| m.primary).or(mons.first()).map(|m| m.scale).unwrap_or(1.0)
}

/// Start the cursor thread. It sleeps while the companion is off.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut prev: Option<Cursor> = None; // last cursor sent to the canvas
        let mut shown = false; // the companion window is (being) shown
        let mut pos = (0.0, 0.0);
        let mut last_moved = (i32::MIN, i32::MIN);
        let (mut scale, mut scale_at) = (primary_scale(), Instant::now());
        loop {
            let st = app.state::<AppState>();
            let on = st.companion.load(Ordering::Relaxed);
            let (tutor, hz) = {
                let h = st.hud.lock().unwrap();
                (h.mode == Mode::Tutor, h.companion_look.hz.max(1))
            };
            let poll = Duration::from_millis(1000 / hz as u64);
            let want_window = on && !tutor;
            if want_window != shown {
                shown = want_window;
                WANT_WINDOW.store(want_window, Ordering::SeqCst);
                #[cfg(debug_assertions)]
                eprintln!("[cue] companion window shown={want_window}");
                last_moved = (i32::MIN, i32::MIN);
                let a = app.clone();
                if want_window {
                    let cur = crate::win32::target::cursor_pos().map(|(x, y)| Cursor { x, y }).unwrap_or(Cursor { x: 0, y: 0 });
                    scale = primary_scale();
                    let size = (windows::COMPANION_SIZE * scale).round() as i32;
                    pos = window_spot(cur, scale, size);
                    // never build windows from this thread's callbacks on the main thread: use the async runtime
                    tauri::async_runtime::spawn(async move {
                        let _ = windows::show_companion(a.clone(), (pos.0.round() as i32, pos.1.round() as i32), size as u32).await;
                        if !WANT_WINDOW.load(Ordering::SeqCst) {
                            windows::hide_companion(&a); // a tutorial started (or the companion was turned off) while it was being built
                        }
                    });
                } else {
                    windows::hide_companion(&a);
                }
            }
            if !on {
                prev = None;
                std::thread::sleep(IDLE);
                continue;
            }
            let Some((x, y)) = crate::win32::target::cursor_pos() else {
                std::thread::sleep(POLL);
                continue;
            };
            let cur = Cursor { x, y };
            if tutor {
                if should_emit(prev, cur) {
                    let _ = app.emit("companion-cursor", cur);
                    prev = Some(cur);
                }
            } else if shown {
                prev = None;
                if scale_at.elapsed() > Duration::from_secs(2) {
                    scale = primary_scale();
                    scale_at = Instant::now();
                }
                let size = (windows::COMPANION_SIZE * scale).round() as i32;
                pos = window_spot(cur, scale, size); // rigid: the page does the smoothing
                let at = (pos.0.round() as i32, pos.1.round() as i32);
                if at != last_moved {
                    if let Some(raw) = windows::companion_raw(&app) {
                        crate::win32::stealth::move_to(windows::hwnd_from(raw), at.0, at.1);
                        last_moved = at;
                        let p = Pos { cx: cur.x, cy: cur.y, ox: at.0, oy: at.1 };
                        *LAST_POS.lock().unwrap() = Some(p);
                        let _ = app.emit("companion-pos", p);
                    }
                }
            }
            std::thread::sleep(if shown { poll } else { POLL });
        }
    });
}

/// The comet page finished loading: tell it where the cursor and the window are right now.
pub fn resend_pos(app: &AppHandle) {
    if let Some(p) = *LAST_POS.lock().unwrap() {
        let _ = app.emit("companion-pos", p);
    }
}

/// Payload of `companion-style`: how the comet looks and moves, and which state it shows.
#[derive(Clone, serde::Serialize)]
pub struct Style {
    #[serde(flatten)]
    pub look: crate::settings::CompanionLook,
    pub state: &'static str,
}

pub fn style_of(hud: &crate::hud::HudState) -> Style {
    Style { look: hud.companion_look.clone(), state: hud.companion_state() }
}

/// The comet page finished loading: tell it the look and state (they are not part of any position event).
pub fn resend_style(app: &AppHandle) {
    let style = style_of(&app.state::<AppState>().hud.lock().unwrap());
    let _ = app.emit("companion-style", style);
}

/// Change how the comet looks or moves: clamp, remember in settings.json, apply live.
/// A failed save is reported (the look still applies for this run), and asking again saves again.
pub fn set_look(app: &AppHandle, look: crate::settings::CompanionLook) -> Result<(), String> {
    let look = look.clamped();
    let st = app.state::<AppState>();
    let saved = crate::settings::Settings::save_key(&st.config_dir, "companion_look", serde_json::to_value(&look).unwrap_or_default());
    crate::ctl::mutate(app, |s| {
        let changed = s.companion_look != look;
        s.companion_look = look;
        changed
    });
    saved.map_err(|e| format!("Could not save the cursor look: {e}"))
}

/// A canvas finished loading: tell it where the cursor is right now.
pub fn resend_cursor(app: &AppHandle) {
    if app.state::<AppState>().companion.load(Ordering::Relaxed) {
        if let Some((x, y)) = crate::win32::target::cursor_pos() {
            let _ = app.emit("companion-cursor", Cursor { x, y });
        }
    }
}

/// Switch the companion on or off: remember it in settings.json and show it in the panel. The cursor thread reacts on its next tick.
pub fn set(app: &AppHandle, on: bool) {
    let st = app.state::<AppState>();
    if st.companion.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if let Err(e) = crate::settings::Settings::save_key(&st.config_dir, "companion", serde_json::json!(on)) {
        #[cfg(debug_assertions)]
        eprintln!("[cue] could not save the companion setting: {e}");
        let _ = e;
    }
    crate::ctl::mutate(app, |s| {
        s.companion = on;
        true
    });
}

pub fn toggle(app: &AppHandle) {
    let on = app.state::<AppState>().companion.load(Ordering::Relaxed);
    set(app, !on);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_moved_cursor_is_emitted() {
        let a = Cursor { x: 10, y: 20 };
        assert!(should_emit(None, a));
        assert!(!should_emit(Some(a), a));
        assert!(should_emit(Some(a), Cursor { x: 11, y: 20 }));
    }

    #[test]
    fn window_is_centred_on_the_rest_spot_and_scales_with_dpi() {
        let c = Cursor { x: 100, y: 200 };
        assert_eq!(window_spot(c, 1.0, 56), (100.0 + 18.0 - 28.0, 200.0 + 18.0 - 28.0));
        assert_eq!(window_spot(c, 2.0, 112), (100.0 + 36.0 - 56.0, 200.0 + 36.0 - 56.0));
    }
}
