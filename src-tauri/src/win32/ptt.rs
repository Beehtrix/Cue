//! Push-to-talk detection: is right Ctrl + right Alt held? Polled with `GetAsyncKeyState` on those two modifier keys
//! only, so there is no keyboard hook and no other key is ever read or stored. The left keys are never read, and
//! AltGr (Windows reports it as left Ctrl + right Alt) has no right Ctrl, so typing with AltGr never counts.
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_RCONTROL, VK_RMENU};

/// Held this long before it counts: a quick Ctrl+Alt+letter shortcut of another app never starts listening.
pub const ARM_MS: u64 = 250;
/// A hold ends by itself after this long, so a stuck modifier key cannot keep the microphone open and buffer audio forever.
pub const MAX_HOLD_MS: u64 = 60_000;
/// The pill counts the seconds down for this long before the cap.
pub const WARN_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
}

pub fn read() -> Keys {
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
    Keys { ctrl: down(VK_RCONTROL.0), alt: down(VK_RMENU.0) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Held long enough: start listening.
    Down,
    /// Let go, the feature was switched off, or the hold reached `MAX_HOLD_MS`; `held_ms` counts from the first instant
    /// both keys were down.
    Up { held_ms: u64 },
    /// Seconds left before the cap, sent once per second during the last `WARN_MS` of a hold.
    Left(u32),
}

/// Pure state machine so the timing can be tested without a keyboard. Feed it the clock and the keys every tick.
#[derive(Default)]
pub struct Ptt {
    since: Option<u64>,
    active: bool,
    /// The hold hit the cap: ignore the keys until they are let go, so the same hold cannot start a second one.
    spent: bool,
    announced: Option<u32>,
}

impl Ptt {
    pub fn step(&mut self, now_ms: u64, keys: Keys, enabled: bool) -> Option<Event> {
        let combo = enabled && keys.ctrl && keys.alt;
        if combo {
            if self.spent {
                return None;
            }
            let since = *self.since.get_or_insert(now_ms);
            let held = now_ms.saturating_sub(since);
            if !self.active {
                if held >= ARM_MS {
                    self.active = true;
                    return Some(Event::Down);
                }
                return None;
            }
            if held >= MAX_HOLD_MS {
                self.active = false;
                self.spent = true;
                self.announced = None;
                return Some(Event::Up { held_ms: held });
            }
            let left = MAX_HOLD_MS - held;
            if left <= WARN_MS {
                let secs = left.div_ceil(1000) as u32;
                if self.announced != Some(secs) {
                    self.announced = Some(secs);
                    return Some(Event::Left(secs));
                }
            }
            return None;
        }
        self.spent = false;
        self.announced = None;
        let held_ms = self.since.take().map(|s| now_ms.saturating_sub(s)).unwrap_or(0);
        if self.active {
            self.active = false;
            return Some(Event::Up { held_ms });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BOTH: Keys = Keys { ctrl: true, alt: true };
    const NONE: Keys = Keys { ctrl: false, alt: false };

    #[test]
    fn a_quick_tap_does_nothing() {
        let mut p = Ptt::default();
        assert_eq!(p.step(0, BOTH, true), None);
        assert_eq!(p.step(100, BOTH, true), None);
        assert_eq!(p.step(150, NONE, true), None);
    }

    #[test]
    fn a_hold_starts_after_the_arming_time_and_ends_on_release() {
        let mut p = Ptt::default();
        assert_eq!(p.step(1000, BOTH, true), None);
        assert_eq!(p.step(1000 + ARM_MS - 1, BOTH, true), None);
        assert_eq!(p.step(1000 + ARM_MS, BOTH, true), Some(Event::Down));
        assert_eq!(p.step(2000, BOTH, true), None, "Down is sent once");
        assert_eq!(p.step(3000, NONE, true), Some(Event::Up { held_ms: 2000 }));
        assert_eq!(p.step(3030, NONE, true), None);
    }

    #[test]
    fn letting_go_of_either_key_ends_it() {
        for rest in [Keys { ctrl: true, ..NONE }, Keys { alt: true, ..NONE }] {
            let mut p = Ptt::default();
            p.step(0, BOTH, true);
            assert_eq!(p.step(ARM_MS, BOTH, true), Some(Event::Down));
            assert!(matches!(p.step(900, rest, true), Some(Event::Up { .. })));
        }
    }

    #[test]
    fn one_key_alone_never_counts() {
        // AltGr is left Ctrl + right Alt: only the right Alt reaches us, without a right Ctrl.
        for k in [Keys { alt: true, ..NONE }, Keys { ctrl: true, ..NONE }] {
            let mut p = Ptt::default();
            for t in (0..2000).step_by(30) {
                assert_eq!(p.step(t, k, true), None);
            }
        }
    }

    #[test]
    fn switching_it_off_mid_hold_ends_it() {
        let mut p = Ptt::default();
        p.step(0, BOTH, true);
        assert_eq!(p.step(ARM_MS, BOTH, true), Some(Event::Down));
        assert!(matches!(p.step(500, BOTH, false), Some(Event::Up { .. })));
        assert_eq!(p.step(530, BOTH, false), None);
    }

    #[test]
    fn a_hold_ends_by_itself_at_the_cap_and_stays_ended_until_the_keys_are_let_go() {
        let mut p = Ptt::default();
        p.step(0, BOTH, true);
        assert_eq!(p.step(ARM_MS, BOTH, true), Some(Event::Down));
        assert_eq!(p.step(MAX_HOLD_MS - 1, BOTH, true), Some(Event::Left(1)));
        assert_eq!(p.step(MAX_HOLD_MS, BOTH, true), Some(Event::Up { held_ms: MAX_HOLD_MS }));
        // still held (a stuck key): nothing more, and in particular no new Down
        for t in [MAX_HOLD_MS + 30, MAX_HOLD_MS + 5000, MAX_HOLD_MS * 3] {
            assert_eq!(p.step(t, BOTH, true), None);
        }
        assert_eq!(p.step(MAX_HOLD_MS * 3 + 30, NONE, true), None, "letting go after the cap sends nothing");
        let t = MAX_HOLD_MS * 4;
        assert_eq!(p.step(t, BOTH, true), None);
        assert_eq!(p.step(t + ARM_MS, BOTH, true), Some(Event::Down), "a fresh hold works again");
    }

    #[test]
    fn the_last_ten_seconds_are_counted_down_once_per_second() {
        let mut p = Ptt::default();
        p.step(0, BOTH, true);
        p.step(ARM_MS, BOTH, true);
        assert_eq!(p.step(MAX_HOLD_MS - WARN_MS - 1, BOTH, true), None, "no countdown before the last 10 s");
        let mut seen = vec![];
        for t in ((MAX_HOLD_MS - WARN_MS)..MAX_HOLD_MS).step_by(30) {
            if let Some(Event::Left(n)) = p.step(t, BOTH, true) {
                seen.push(n);
            }
        }
        assert_eq!(seen, (1..=10).rev().collect::<Vec<u32>>());
    }

    #[test]
    fn a_second_hold_after_release_starts_again() {
        let mut p = Ptt::default();
        p.step(0, BOTH, true);
        p.step(ARM_MS, BOTH, true);
        p.step(500, NONE, true);
        assert_eq!(p.step(600, BOTH, true), None);
        assert_eq!(p.step(600 + ARM_MS, BOTH, true), Some(Event::Down));
    }
}
