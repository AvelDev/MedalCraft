//! The length of a clip as the user chooses it: the offered ones, the stops of a slider and what
//! is written by hand. Every place that changes the length asks here whether it may be used.
use crate::{
    config::Settings,
    memory::{self, LONGEST_CLIP, Room, SHORTEST_CLIP},
};

/// One click for each, in seconds.
pub const OFFERED: [u32; 6] = [15, 30, 60, 120, 300, 600];

/// Why a length cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not between `SHORTEST_CLIP` and `LONGEST_CLIP`.
    Range,
    /// Too little memory and space on the disk; with the other settings this much fits.
    Memory { longest: u32 },
}

pub fn is_allowed(seconds: u32) -> bool {
    (SHORTEST_CLIP..=LONGEST_CLIP).contains(&seconds)
}

/// `new` may be used instead of `old`. What is in the settings already stays correct.
pub fn check(new: &Settings, old: &Settings, room: impl Into<Room>) -> Result<(), Refused> {
    let room = room.into();
    let seconds = new.clips.clip_seconds;
    let mut more = new.hotkeys.more.iter().filter_map(|h| h.seconds);
    if !is_allowed(seconds) && seconds != old.clips.clip_seconds || more.any(|s| !is_allowed(s)) {
        return Err(Refused::Range);
    }
    if memory::is_too_much(new, old, room) {
        let longest = memory::longest(new, room).min(LONGEST_CLIP);
        return Err(Refused::Memory { longest });
    }
    Ok(())
}

/// The settings with another length of a clip, or why it cannot be used. For places that change
/// only the length.
pub fn changed(old: &Settings, seconds: u32, room: impl Into<Room>) -> Result<Settings, Refused> {
    let mut new = old.clone();
    new.clips.clip_seconds = seconds;
    check(&new, old, room)?;
    memory::make_room(&mut new, old);
    Ok(new)
}

/// From where on, and how far apart the stops of the slider are.
const STEPS: [(u32, u32); 5] = [(1, 1), (10, 5), (60, 15), (300, 60), (1200, 300)];

/// Round lengths, close to each other where a second matters.
fn stops() -> impl Iterator<Item = u32> {
    let ends = STEPS[1..].iter().map(|(from, _)| *from);
    STEPS
        .iter()
        .zip(ends.chain([LONGEST_CLIP]))
        .flat_map(|((from, step), end)| (*from..end).step_by(*step as usize))
        .chain([LONGEST_CLIP])
}

/// The number of the last stop; the first one is 0.
pub fn last_stop() -> u32 {
    stops().count() as u32 - 1
}

/// The length at a stop.
pub fn at(stop: u32) -> u32 {
    stops().nth(stop as usize).unwrap_or(LONGEST_CLIP)
}

/// The stop closest to a length.
pub fn stop_of(seconds: u32) -> u32 {
    let near = |(_, s): &(usize, u32)| s.abs_diff(seconds);
    stops()
        .enumerate()
        .min_by_key(near)
        .map_or(0, |(i, _)| i as u32)
}

/// The next round length, longer or shorter.
pub fn next(seconds: u32, longer: bool) -> u32 {
    if longer {
        stops().find(|s| *s > seconds).unwrap_or(LONGEST_CLIP)
    } else {
        let shorter = stops().take_while(|s| *s < seconds).last();
        shorter.unwrap_or(SHORTEST_CLIP)
    }
}

/// Minutes and seconds for two fields.
pub fn texts(seconds: u32) -> (String, String) {
    ((seconds / 60).to_string(), (seconds % 60).to_string())
}

/// The other way round, where one of the fields may stay empty. An unusual value that is already
/// in the settings, `now`, stays correct.
pub fn written(minutes: &str, seconds: &str, now: u32) -> Option<u32> {
    let (minutes, seconds) = (minutes.trim(), seconds.trim());
    if minutes.is_empty() && seconds.is_empty() {
        return None;
    }
    let number = |text: &str| match text {
        "" => Some(0),
        _ if text.bytes().all(|b| b.is_ascii_digit()) => text.parse::<u32>().ok(),
        _ => None,
    };
    let all = number(minutes)?
        .checked_mul(60)?
        .checked_add(number(seconds)?)?;
    (is_allowed(all) || all == now).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn the_slider_goes_through_round_lengths() {
        let all: Vec<u32> = stops().collect();
        assert!(all.is_sorted_by(|a, b| a < b), "{all:?}");
        assert_eq!((all[0], *all.last().unwrap()), (1, 3600));
        for seconds in OFFERED {
            assert_eq!(at(stop_of(seconds)), seconds);
        }
        assert_eq!((at(last_stop()), at(9999)), (3600, 3600));
        assert_eq!(at(stop_of(47)), 45);
        assert_eq!((next(47, true), next(47, false)), (50, 45));
        assert_eq!((next(60, true), next(60, false)), (75, 55));
        assert_eq!((next(3600, true), next(1, false)), (3600, 1));
        assert!(all.iter().all(|s| is_allowed(*s)));
    }

    #[test]
    fn a_length_is_written_by_hand() {
        let of = |minutes, seconds| written(minutes, seconds, 30);
        assert_eq!(of("2", ""), Some(120));
        assert_eq!((of("", "45"), of(" 0 ", "90")), (Some(45), Some(90)));
        assert_eq!((of("0", "1"), of("60", "0")), (Some(1), Some(3600)));
        for (minutes, seconds) in [
            ("", ""),
            ("0", "0"),
            ("60", "1"),
            ("-1", "90"),
            ("+1", "0"),
            ("1.5", ""),
            ("1", "x"),
            ("99999999999", "0"),
            ("4294967295", "0"),
        ] {
            assert_eq!(of(minutes, seconds), None, "{minutes}:{seconds}");
        }
        assert_eq!(written("90", "0", 5400), Some(5400), "it is there already");
        assert_eq!(texts(90), ("1".into(), "30".into()));
    }

    #[test]
    fn one_place_decides_what_may_be_used() {
        let old = Settings::default();
        let new = changed(&old, 300, Some(32 * GB)).unwrap();
        assert_eq!(new.clips.clip_seconds, 300);
        assert!(new.validate().is_ok());
        for wrong in [0, 3601, u32::MAX] {
            assert_eq!(changed(&old, wrong, None), Err(Refused::Range));
        }
        match changed(&old, 3600, Some(4 * GB)) {
            Err(Refused::Memory { longest }) => {
                assert!(changed(&old, longest, Some(4 * GB)).is_ok(), "{longest}");
                assert!(changed(&old, longest + 1, Some(4 * GB)).is_err());
            }
            other => panic!("{other:?}"),
        }
        // The clip of another hotkey takes the same memory.
        let mut more = old.clone();
        more.hotkeys.more.push(crate::config::HotkeyEntry {
            action: crate::hotkey::HotkeyAction::SaveClip,
            keys: "F9".into(),
            hold: false,
            seconds: Some(3600),
        });
        let small = check(&more, &old, Some(4 * GB));
        assert!(matches!(small, Err(Refused::Memory { .. })));
        assert_eq!(check(&more, &old, Some(64 * GB)), Ok(()));
        more.hotkeys.more[0].seconds = Some(0);
        assert_eq!(check(&more, &old, None), Err(Refused::Range));
        // A limit written by hand gives way.
        let mut limited = old.clone();
        limited.replay.max_bytes = 20 << 20;
        let new = changed(&limited, 300, Some(32 * GB)).unwrap();
        assert_ne!(new.replay.max_bytes, 20 << 20);
    }
}
