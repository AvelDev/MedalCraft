//! Hotkeys that have to be held down. Only the times are here: the adapters tell when a key
//! goes down and up, and the caller asks at `next` whether something is due.
use crate::hotkey::HotkeyAction;
use std::time::{Duration, Instant};

struct Down {
    action: HotkeyAction,
    /// `None` after the action has run: the same press must not run it again.
    due: Option<Instant>,
}

/// Which keys are down, and for how long they still have to be.
#[derive(Default)]
pub struct Holds {
    times: Vec<(HotkeyAction, Duration)>,
    down: Vec<Down>,
}

impl Holds {
    /// The actions that are missing from `times` run as soon as their keys go down.
    pub fn new(times: Vec<(HotkeyAction, Duration)>) -> Self {
        Self {
            times,
            down: Vec::new(),
        }
    }

    /// True when the action has to run now.
    pub fn press(&mut self, action: HotkeyAction, now: Instant) -> bool {
        let Some((_, time)) = self.times.iter().find(|(a, _)| *a == action) else {
            return true;
        };
        // Down already: the keyboard repeats a held key.
        if self.down.iter().all(|d| d.action != action) {
            let due = Some(now + *time);
            self.down.push(Down { action, due });
        }
        false
    }

    /// True when the action has to run now: its time had passed and nobody asked yet.
    pub fn release(&mut self, action: HotkeyAction, now: Instant) -> bool {
        let Some(i) = self.down.iter().position(|d| d.action == action) else {
            return false;
        };
        self.down.remove(i).due.is_some_and(|due| due <= now)
    }

    /// When to call `due`.
    pub fn next(&self) -> Option<Instant> {
        self.down.iter().filter_map(|d| d.due).min()
    }

    /// The actions whose keys have been down long enough, each one once.
    pub fn due(&mut self, now: Instant) -> Vec<HotkeyAction> {
        let ready = self.down.iter_mut();
        ready
            .filter_map(|d| d.due.take_if(|due| *due <= now).map(|_| d.action))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HotkeyAction::{SaveClip, TakeScreenshot, ToggleRecording};

    const HOLD: Duration = Duration::from_millis(500);

    fn holds() -> (Holds, impl Fn(u64) -> Instant) {
        let begin = Instant::now();
        let holds = Holds::new(vec![(SaveClip, HOLD), (ToggleRecording, 2 * HOLD)]);
        (holds, move |ms| begin + Duration::from_millis(ms))
    }

    #[test]
    fn a_plain_hotkey_runs_at_once_every_time() {
        let (mut h, at) = holds();
        assert!(h.press(TakeScreenshot, at(0)));
        assert!(h.press(TakeScreenshot, at(10)));
        assert!(!h.release(TakeScreenshot, at(20)));
        assert_eq!(h.next(), None);
    }

    #[test]
    fn a_held_one_runs_once_after_its_time() {
        let (mut h, at) = holds();
        assert!(!h.press(SaveClip, at(0)));
        assert_eq!(h.next(), Some(at(500)));
        assert!(h.due(at(499)).is_empty());
        // The keyboard repeats the key; the time still counts from the beginning.
        assert!(!h.press(SaveClip, at(400)));
        assert_eq!(h.due(at(500)), [SaveClip]);
        for ms in [501, 530, 5000] {
            assert!(!h.press(SaveClip, at(ms)));
            assert!(h.due(at(ms)).is_empty());
        }
        assert_eq!(h.next(), None);
        assert!(!h.release(SaveClip, at(5001)));
        // And again with the next press.
        h.press(SaveClip, at(6000));
        assert_eq!(h.due(at(6500)), [SaveClip]);
    }

    #[test]
    fn a_short_press_does_nothing() {
        let (mut h, at) = holds();
        h.press(SaveClip, at(0));
        assert!(!h.release(SaveClip, at(300)));
        assert_eq!(h.next(), None);
        assert!(h.due(at(900)).is_empty());
        // Two short presses are not one long one.
        h.press(SaveClip, at(1000));
        h.release(SaveClip, at(1300));
        h.press(SaveClip, at(1400));
        assert!(h.due(at(1600)).is_empty());
        assert!(!h.release(SaveClip, at(1700)));
        // Not pressed at all.
        assert!(!h.release(SaveClip, at(1800)));
    }

    #[test]
    fn a_late_question_loses_nothing() {
        let (mut h, at) = holds();
        h.press(SaveClip, at(0));
        assert!(h.release(SaveClip, at(520)));
        assert!(h.due(at(530)).is_empty());
    }

    #[test]
    fn every_hotkey_has_its_own_time() {
        let (mut h, at) = holds();
        h.press(ToggleRecording, at(0));
        h.press(SaveClip, at(100));
        assert_eq!(h.next(), Some(at(600)));
        assert_eq!(h.due(at(700)), [SaveClip]);
        assert_eq!(h.next(), Some(at(1000)));
        assert!(!h.release(SaveClip, at(800)));
        assert_eq!(h.due(at(1000)), [ToggleRecording]);
    }
}
