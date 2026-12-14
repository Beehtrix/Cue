//! Ask by voice: hold right Ctrl + right Alt, speak, let go. The microphone is open only while the keys are held; the
//! sidecar turns what was said into text and the text is asked like a typed question. Nothing is stored and the text
//! is never logged. The key watching lives in `win32/ptt.rs`.
use crate::ctl::{self, mutate, AppState};
use crate::hud::Voice;
use crate::sidecar::{Handle, Reply};
use crate::win32::ptt::{self, Event, Ptt};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// A hold shorter than this is an accident (or a shortcut of another app): nothing is asked.
const MIN_HELD_MS: u64 = 700;

/// Start watching the keys. Events are handled one after the other, so a quick release never overtakes its press.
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
        let mut opened = false;
        while let Some(ev) = rx.recv().await {
            match ev {
                Event::Down => opened = down(&a).await,
                Event::Up { held_ms } => up(&a, held_ms, opened).await,
            }
        }
    });
}

fn set_voice(app: &AppHandle, v: Voice) {
    mutate(app, |s| {
        let changed = s.voice != v;
        s.voice = v;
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

async fn up(app: &AppHandle, held_ms: u64, opened: bool) {
    if !opened {
        set_voice(app, Voice::Off);
        return;
    }
    set_voice(app, Voice::Working);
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
    ask_text(app, &text);
}

/// Ask `text` like a typed question: open the card, and send "walk me through ..." to the planner.
fn ask_text(app: &AppHandle, text: &str) {
    let fg = crate::win32::focus::foreground();
    mutate(app, |s| s.open_card());
    match crate::planner::walkthrough_question(text) {
        Some(q) => crate::planner::plan(app, &q, fg, None),
        None => ctl::ask(app, text),
    }
}

/// Switch voice questions on or off: remembered in settings.json, shown in the panel.
pub fn set(app: &AppHandle, on: bool) {
    let st = app.state::<AppState>();
    if st.voice_ask.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if let Err(e) = crate::settings::Settings::save_key(&st.config_dir, "voice_ask", serde_json::json!(on)) {
        #[cfg(debug_assertions)]
        eprintln!("[cue] could not save the voice setting: {e}");
        let _ = e;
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
