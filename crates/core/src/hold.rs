//! Hotkeys that are tapped or held down. Only the times are here: the adapters tell when a key
//! goes down and up, and the caller asks at `next` whether something is due.
use crate::hotkey::{Chord, Shortcut};
use std::time::{Duration, Instant};

struct Down {
    /// In the list of the chords.
    place: usize,
    /// `None` after the action has run: the same press must not run anything again.
    due: Option<Instant>,
}

/// Which keys are down, and for how long they still have to be.
pub struct Holds {
    chords: Vec<Chord>,
    time: Duration,
    down: Vec<Down>,
}

impl Holds {
    /// `time`: how long the keys have to be down for what they do when they are held.
    pub fn new(chords: Vec<Chord>, time: Duration) -> Self {
        Self {
            chords,
            time,
            down: Vec::new(),
        }
    }

    fn held(&self, place: usize) -> Option<Shortcut> {
        self.chords.get(place)?.held
    }

    /// What has to run now. A tap waits for the release only where holding does something else.
    pub fn press(&mut self, place: usize, now: Instant) -> Option<Shortcut> {
        if self.held(place).is_none() {
            return self.chords.get(place)?.tap;
        }
        // Down already: the keyboard repeats a held key.
        if self.down.iter().all(|d| d.place != place) {
            let due = Some(now + self.time);
            self.down.push(Down { place, due });
        }
        None
    }

    /// What has to run now: the tap, or the other one when its time had passed and nobody
    /// asked yet.
    pub fn release(&mut self, place: usize, now: Instant) -> Option<Shortcut> {
        let i = self.down.iter().position(|d| d.place == place)?;
        let due = self.down.remove(i).due?;
        if due <= now {
            self.held(place)
        } else {
            self.chords[place].tap
        }
    }

    /// When to call `due`.
    pub fn next(&self) -> Option<Instant> {
        self.down.iter().filter_map(|d| d.due).min()
    }

    /// What the keys that have been down long enough do, each one once.
    pub fn due(&mut self, now: Instant) -> Vec<Shortcut> {
        let mut ready = Vec::new();
        for down in &mut self.down {
            if down.due.take_if(|due| *due <= now).is_some() {
                ready.extend(self.chords[down.place].held);
            }
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::HotkeyAction::{SaveClip, TakeScreenshot};

    const SHOT: Shortcut = Shortcut {
        action: TakeScreenshot,
        seconds: None,
    };
    const SHORT: Shortcut = Shortcut {
        action: SaveClip,
        seconds: Some(30),
    };
    const LONG: Shortcut = Shortcut {
        action: SaveClip,
        seconds: Some(180),
    };
    const TAP: usize = 0;
    const HOLD: usize = 1;
    const BOTH: usize = 2;

    fn holds() -> (Holds, impl Fn(u64) -> Instant) {
        let begin = Instant::now();
        let chord = |tap, held| Chord {
            keys: None,
            tap,
            held,
        };
        let chords = vec![
            chord(Some(SHOT), None),
            chord(None, Some(LONG)),
            chord(Some(SHORT), Some(LONG)),
        ];
        let holds = Holds::new(chords, Duration::from_millis(500));
        (holds, move |ms| begin + Duration::from_millis(ms))
    }

    #[test]
    fn a_tap_alone_runs_at_once_every_time() {
        let (mut h, at) = holds();
        assert_eq!(h.press(TAP, at(0)), Some(SHOT));
        assert_eq!(h.press(TAP, at(10)), Some(SHOT));
        assert_eq!(h.release(TAP, at(20)), None);
        assert_eq!(h.next(), None);
        assert_eq!((h.press(9, at(30)), h.release(9, at(40))), (None, None));
    }

    #[test]
    fn a_held_one_runs_once_after_its_time() {
        let (mut h, at) = holds();
        assert_eq!(h.press(HOLD, at(0)), None);
        assert_eq!(h.next(), Some(at(500)));
        assert!(h.due(at(499)).is_empty());
        // The keyboard repeats the key; the time still counts from the beginning.
        assert_eq!(h.press(HOLD, at(400)), None);
        assert_eq!(h.due(at(500)), [LONG]);
        for ms in [501, 530, 5000] {
            assert_eq!(h.press(HOLD, at(ms)), None);
            assert!(h.due(at(ms)).is_empty());
        }
        assert_eq!(h.next(), None);
        assert_eq!(h.release(HOLD, at(5001)), None);
        // And again with the next press.
        h.press(HOLD, at(6000));
        assert_eq!(h.due(at(6500)), [LONG]);
    }

    #[test]
    fn a_short_press_of_a_held_one_does_nothing() {
        let (mut h, at) = holds();
        h.press(HOLD, at(0));
        assert_eq!(h.release(HOLD, at(300)), None);
        assert_eq!(h.next(), None);
        assert!(h.due(at(900)).is_empty());
        // Two short presses are not one long one.
        h.press(HOLD, at(1000));
        h.release(HOLD, at(1300));
        h.press(HOLD, at(1400));
        assert!(h.due(at(1600)).is_empty());
        assert_eq!(h.release(HOLD, at(1700)), None);
        // Not pressed at all.
        assert_eq!(h.release(HOLD, at(1800)), None);
    }

    #[test]
    fn the_same_keys_do_one_thing_or_the_other_and_never_both() {
        let (mut h, at) = holds();
        // Tapped: nothing until the release, whatever the keyboard repeats.
        assert_eq!(h.press(BOTH, at(0)), None);
        assert_eq!(h.press(BOTH, at(40)), None);
        assert_eq!(h.release(BOTH, at(120)), Some(SHORT));
        assert!(h.due(at(900)).is_empty());
        assert_eq!(h.release(BOTH, at(910)), None);
        // Held: the release adds nothing.
        assert_eq!(h.press(BOTH, at(1000)), None);
        assert_eq!(h.due(at(1500)), [LONG]);
        assert_eq!(h.press(BOTH, at(1530)), None);
        assert_eq!(h.release(BOTH, at(1600)), None);
        // A new press starts from the beginning.
        h.press(BOTH, at(1700));
        assert_eq!(h.release(BOTH, at(1750)), Some(SHORT));
    }

    #[test]
    fn a_late_question_loses_nothing() {
        let (mut h, at) = holds();
        h.press(HOLD, at(0));
        assert_eq!(h.release(HOLD, at(520)), Some(LONG));
        h.press(BOTH, at(1000));
        assert_eq!(h.release(BOTH, at(1500)), Some(LONG));
        assert!(h.due(at(1530)).is_empty());
    }

    #[test]
    fn every_chord_has_its_own_time() {
        let (mut h, at) = holds();
        h.press(HOLD, at(0));
        h.press(BOTH, at(100));
        assert_eq!(h.next(), Some(at(500)));
        assert_eq!(h.due(at(550)), [LONG]);
        assert_eq!(h.next(), Some(at(600)));
        assert_eq!(h.release(HOLD, at(560)), None);
        assert_eq!(h.release(BOTH, at(570)), Some(SHORT));
        assert_eq!(h.next(), None);
    }
}
