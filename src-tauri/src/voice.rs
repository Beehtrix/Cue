//! Ask by voice: hold right Ctrl + right Alt, speak, let go. The microphone is open only while the keys are held; the
//! sidecar turns what was said into text and the text is asked like a typed question. Nothing is stored and the text
//! is never logged. The key watching lives in `win32/ptt.rs`; a hold ends by itself after `ptt::MAX_HOLD_MS`.
use crate::ctl::{self, mutate, AppState};
use crate::hud::Voice;
use crate::sidecar::{Handle, Reply};
use crate::win32::ptt::{self, Event, Ptt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// A hold shorter than this is an accident (or a shortcut of another app): nothing is asked.
const MIN_HELD_MS: u64 = 700;

/// Start watching the keys. Presses and releases are handled in order, so a quick release never overtakes its press.
/// The slow part (turning the audio into text) runs on its own task, so the next press is seen at once: while a
/// question is still being worked out a new hold is refused (the sidecar keeps one `voice_stop` per kind, and a mic
/// that opens after its own release would capture nothing).
pub fn start(app: &AppHandle) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Event>();
    let a = app.clone();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let mut ptt = Ptt::default();
        loop {
            let on = a.state::<AppState>().voice_ask.load(Ordering::Relaxed);
            if let Some(ev) = ptt.step(t0.elapsed().as_millis() as u64, ptt::read(), on) {
                let _ = tx.send(ev);
            }
            std::thread::sleep(Duration::from_millis(if on { 30 } else { 250 }));
        }
    });
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let busy = Arc::new(AtomicBool::new(false)); // a released hold is still being turned into text
        let mut opened = false;
        while let Some(ev) = rx.recv().await {
            match ev {
                Event::Down if busy.load(Ordering::SeqCst) => {
                    opened = false;
                    ctl::flash(&a, "Still working on your last question");
                }
                Event::Down => opened = down(&a).await,
                Event::Left(secs) => set_left(&a, secs),
                Event::Up { held_ms } => {
                    if !std::mem::take(&mut opened) {
                        set_voice(&a, if busy.load(Ordering::SeqCst) { Voice::Working } else { Voice::Off });
                        continue;
                    }
                    busy.store(true, Ordering::SeqCst);
                    set_voice(&a, Voice::Working);
                    let fg = crate::win32::focus::foreground(); // the window the question is about, before any waiting
                    let (a, busy) = (a.clone(), busy.clone());
                    tauri::async_runtime::spawn(async move {
                        up(&a, held_ms, fg).await;
                        busy.store(false, Ordering::SeqCst);
                    });
                }
            }
        }
    });
}

fn set_voice(app: &AppHandle, v: Voice) {
    mutate(app, |s| {
        let changed = s.voice != v || (v != Voice::Listening && s.voice_left.is_some());
        s.voice = v;
        if v != Voice::Listening {
            s.voice_left = None;
        }
        changed
    });
}

/// The sidecar could not take the question (e.g. the speech model failed to load) while the keys are still held: say so
/// now, instead of leaving "Listening…" up until they are let go.
pub fn failed(app: &AppHandle, message: &str) {
    set_voice(app, Voice::Off);
    ctl::flash(app, &format!("Voice: {message}"));
}

/// The hold is about to hit its cap: the pill shows the seconds left.
fn set_left(app: &AppHandle, secs: u32) {
    mutate(app, |s| {
        let changed = s.voice == Voice::Listening && s.voice_left != Some(secs);
        if changed {
            s.voice_left = Some(secs);
        }
        changed
    });
}

/// Debug builds can answer from a wav file instead of the microphone: `CUE_VOICE_FILE=<wav>`.
fn start_payload() -> serde_json::Value {
    #[cfg(debug_assertions)]
    if let Some(f) = std::env::var_os("CUE_VOICE_FILE") {
        return serde_json::json!({"file": f.to_string_lossy(), "realtime": true});
    }
    serde_json::json!({})
}

async fn down(app: &AppHandle) -> bool {
    #[cfg(debug_assertions)]
    eprintln!("[cue] voice down");
    set_voice(app, Voice::Listening);
    let handle = app.state::<Handle>().inner().clone();
    match handle.request("voice_start", start_payload()).await {
        Reply::Result(_) => true,
        Reply::Error(e) => {
            set_voice(app, Voice::Off);
            ctl::flash(app, &format!("Voice: {e}"));
            false
        }
        Reply::Cancelled => {
            set_voice(app, Voice::Off);
            false
        }
    }
}

async fn up(app: &AppHandle, held_ms: u64, fg: isize) {
    let handle = app.state::<Handle>().inner().clone();
    let reply = handle.request("voice_stop", serde_json::json!({})).await;
    set_voice(app, Voice::Off);
    let text = match reply {
        Reply::Result(v) => v["text"].as_str().unwrap_or("").trim().to_string(),
        Reply::Error(e) => return ctl::flash(app, &format!("Voice: {e}")),
        Reply::Cancelled => return,
    };
    #[cfg(debug_assertions)]
    eprintln!("[cue] voice up held_ms={held_ms} text_len={}", text.len()); // never the text itself
    if held_ms < MIN_HELD_MS {
        return;
    }
    if text.is_empty() {
        return ctl::flash(app, "Didn't catch that");
    }
    ask_text(app, &text, fg);
}

/// Ask `text` like a typed question: open the card, and send "walk me through ..." to the planner.
fn ask_text(app: &AppHandle, text: &str, fg: isize) {
    mutate(app, |s| s.open_card());
    match crate::planner::walkthrough_question(text) {
        Some(q) => crate::planner::plan(app, &q, fg, None),
        None => ctl::ask(app, text),
    }
}

/// Switch voice questions on or off: remembered in settings.json, shown in the panel.
pub fn set(app: &AppHandle, on: bool) {
    let st = app.state::<AppState>();
    let changed = st.voice_ask.swap(on, Ordering::Relaxed) != on;
    // Always try to save, so a failed write can be retried by switching again; the switch itself takes effect at once.
    if let Err(e) = crate::settings::Settings::save_key(&st.config_dir, "voice_ask", serde_json::json!(on)) {
        #[cfg(debug_assertions)]
        eprintln!("[cue] could not save the voice setting: {e}");
        let _ = e;
        ctl::flash(app, "Couldn't save this setting");
    }
    if !changed {
        return;
    }
    mutate(app, |s| {
        s.voice_ask = on;
        true
    });
}

pub fn toggle(app: &AppHandle) {
    let on = app.state::<AppState>().voice_ask.load(Ordering::Relaxed);
    set(app, !on);
}
