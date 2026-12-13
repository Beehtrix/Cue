//! Push-to-talk detection: is left Ctrl + left Alt held? Polled with `GetAsyncKeyState` on three modifier keys only,
//! so there is no keyboard hook and no other key is ever read or stored. Right Alt is watched only to rule out AltGr
//! (Windows reports AltGr as left Ctrl + right Alt), so typing with AltGr never counts.
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_RMENU};

/// Held this long before it counts: a quick Ctrl+Alt+letter shortcut of another app never starts listening.
pub const ARM_MS: u64 = 250;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keys {
    pub lctrl: bool,
    pub lalt: bool,
    pub ralt: bool,
}

pub fn read() -> Keys {
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
    Keys { lctrl: down(VK_LCONTROL.0), lalt: down(VK_LMENU.0), ralt: down(VK_RMENU.0) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Held long enough: start listening.
    Down,
    /// Let go (or the feature was switched off); `held_ms` counts from the first instant both keys were down.
    Up { held_ms: u64 },
}

/// Pure state machine so the timing can be tested without a keyboard. Feed it the clock and the keys every tick.
#[derive(Default)]
pub struct Ptt {
    since: Option<u64>,
    active: bool,
}

impl Ptt {
    pub fn step(&mut self, now_ms: u64, keys: Keys, enabled: bool) -> Option<Event> {
        let combo = enabled && keys.lctrl && keys.lalt && !keys.ralt;
        if combo {
            let since = *self.since.get_or_insert(now_ms);
            if !self.active && now_ms.saturating_sub(since) >= ARM_MS {
                self.active = true;
                return Some(Event::Down);
            }
            return None;
        }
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
    const BOTH: Keys = Keys { lctrl: true, lalt: true, ralt: false };
    const NONE: Keys = Keys { lctrl: false, lalt: false, ralt: false };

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
        for rest in [Keys { lctrl: true, ..NONE }, Keys { lalt: true, ..NONE }] {
            let mut p = Ptt::default();
            p.step(0, BOTH, true);
            assert_eq!(p.step(ARM_MS, BOTH, true), Some(Event::Down));
            assert!(matches!(p.step(900, rest, true), Some(Event::Up { .. })));
        }
    }

    #[test]
    fn altgr_never_counts() {
        let altgr = Keys { lctrl: true, lalt: false, ralt: true };
        let mut p = Ptt::default();
        for t in (0..2000).step_by(30) {
            assert_eq!(p.step(t, altgr, true), None);
        }
        // left Alt together with AltGr's right Alt is not the chord either
        assert_eq!(p.step(2100, Keys { lctrl: true, lalt: true, ralt: true }, true), None);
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
    fn a_second_hold_after_release_starts_again() {
        let mut p = Ptt::default();
        p.step(0, BOTH, true);
        p.step(ARM_MS, BOTH, true);
        p.step(500, NONE, true);
        assert_eq!(p.step(600, BOTH, true), None);
        assert_eq!(p.step(600 + ARM_MS, BOTH, true), Some(Event::Down));
    }
}
