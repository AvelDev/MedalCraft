//! Themes for a time of the year: when they are proposed, and when they may move.

/// Drawn over the skin of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Winter,
    NewYear,
    Spring,
    Summer,
    Halloween,
}

impl Event {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Winter, "winter"),
        (Self::NewYear, "new-year"),
        (Self::Spring, "spring"),
        (Self::Summer, "summer"),
        (Self::Halloween, "halloween"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(e, _)| *e)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    North,
    South,
}

/// Countries of ISO 3166 mostly south of the equator, with seasons of their own.
const SOUTH: [&str; 22] = [
    "AR", "AU", "BO", "BR", "BW", "CL", "FJ", "FK", "LS", "MG", "MU", "MZ", "NA", "NC", "NZ", "PY",
    "RE", "SZ", "UY", "ZA", "ZM", "ZW",
];
/// Around the equator there is no winter or summer to speak of.
const TROPICS: [&str; 46] = [
    "AO", "BB", "BD", "BJ", "BN", "BZ", "CD", "CF", "CG", "CI", "CM", "CO", "CR", "CU", "DO", "EC",
    "ET", "GA", "GD", "GH", "GN", "GT", "GY", "HN", "HT", "ID", "JM", "KE", "KH", "LK", "LR", "MM",
    "MV", "MY", "NG", "NI", "PA", "PE", "PG", "PH", "RW", "SG", "SV", "TH", "TZ", "UG",
];

/// From the country in the settings of the system; without it from the clock, which is ahead
/// in the summer: `january` and `july` are offsets from UTC. `None` = no seasons, or unknown.
pub fn half(country: Option<&str>, january: i32, july: i32) -> Option<Half> {
    let country = country.map(|c| c.trim().to_ascii_uppercase());
    match country.as_deref() {
        Some(c) if SOUTH.contains(&c) => Some(Half::South),
        Some(c) if TROPICS.contains(&c) => None,
        Some(c) if c.len() == 2 => Some(Half::North),
        _ if january > july => Some(Half::South),
        _ if january < july => Some(Half::North),
        _ => None,
    }
}

/// The theme for a day of the local calendar and the year in which its time began, so that
/// one winter is one winter also after the New Year.
pub fn of(year: i32, month: u32, day: u32, half: Option<Half>) -> Option<(Event, i32)> {
    match (month, day) {
        (12, 30..) => return Some((Event::NewYear, year)),
        (1, ..=2) => return Some((Event::NewYear, year - 1)),
        (10, 24..) | (11, 1) => return Some((Event::Halloween, year)),
        _ => {}
    }
    let month = match half? {
        Half::North => month,
        Half::South => (month + 5) % 12 + 1,
    };
    // In the south the months of the winter are in the middle of the year.
    let began = |north_january: bool| match half {
        Some(Half::North) if north_january => year - 1,
        _ => year,
    };
    match month {
        12 => Some((Event::Winter, year)),
        1 | 2 => Some((Event::Winter, began(true))),
        3..=5 => Some((Event::Spring, year)),
        6..=8 => {
            // The southern summer crosses the New Year.
            let after = half == Some(Half::South) && month > 6;
            Some((Event::Summer, if after { year - 1 } else { year }))
        }
        _ => None,
    }
}

/// What a decoration needs to move. Every `true` stops it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Still {
    /// Switched off in the settings
    pub switched_off: bool,
    /// The system asks for no animations.
    pub system: bool,
    pub game: bool,
    /// Clips or a long recording are being recorded.
    pub recording: bool,
    pub hidden: bool,
    pub minimized: bool,
    pub unfocused: bool,
    /// A film is on the screen or is being edited.
    pub film: bool,
}

impl Still {
    pub fn moves(self) -> bool {
        self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;

    #[test]
    fn names_there_and_back() {
        for (event, name) in Event::ALL {
            assert_eq!((event.name(), Event::parse(name)), (name, Some(event)));
        }
        assert_eq!(Event::parse("Winter"), None);
    }

    #[test]
    fn the_same_day_on_both_halves() {
        let north = |m, d| of(2026, m, d, Some(Half::North));
        let south = |m, d| of(2026, m, d, Some(Half::South));
        for (month, day, in_north, in_south) in [
            (12, 1, Some((Winter, 2026)), Some((Summer, 2026))),
            (12, 29, Some((Winter, 2026)), Some((Summer, 2026))),
            (12, 30, Some((NewYear, 2026)), Some((NewYear, 2026))),
            (12, 31, Some((NewYear, 2026)), Some((NewYear, 2026))),
            (1, 1, Some((NewYear, 2025)), Some((NewYear, 2025))),
            (1, 2, Some((NewYear, 2025)), Some((NewYear, 2025))),
            (1, 3, Some((Winter, 2025)), Some((Summer, 2025))),
            (2, 28, Some((Winter, 2025)), Some((Summer, 2025))),
            (2, 29, Some((Winter, 2025)), Some((Summer, 2025))),
            (3, 1, Some((Spring, 2026)), None),
            (5, 31, Some((Spring, 2026)), None),
            (6, 1, Some((Summer, 2026)), Some((Winter, 2026))),
            (7, 15, Some((Summer, 2026)), Some((Winter, 2026))),
            (8, 31, Some((Summer, 2026)), Some((Winter, 2026))),
            (9, 1, None, Some((Spring, 2026))),
            (10, 23, None, Some((Spring, 2026))),
            (10, 24, Some((Halloween, 2026)), Some((Halloween, 2026))),
            (11, 1, Some((Halloween, 2026)), Some((Halloween, 2026))),
            (11, 2, None, Some((Spring, 2026))),
        ] {
            assert_eq!(north(month, day), in_north, "{month}/{day} in the north");
            assert_eq!(south(month, day), in_south, "{month}/{day} in the south");
        }
    }

    #[test]
    fn without_a_half_only_the_days_that_everybody_has() {
        let events: Vec<_> = (1..=12)
            .flat_map(|m| (1..=31).map(move |d| (m, d)))
            .filter_map(|(m, d)| Some(of(2026, m, d, None)?.0))
            .collect();
        assert_eq!(events.len(), 4 + 9);
        assert!(events.iter().all(|e| [NewYear, Halloween].contains(e)));
    }

    #[test]
    fn where_on_the_earth() {
        assert_eq!(half(Some("PL"), 60, 120), Some(Half::North));
        assert_eq!(half(Some("au"), 600, 600), Some(Half::South));
        assert_eq!(half(Some("ZA"), 120, 120), Some(Half::South));
        assert_eq!(half(Some("SG"), 480, 480), None);
        // An unknown country: the clock tells.
        assert_eq!(half(None, 780, 720), Some(Half::South));
        assert_eq!(half(Some("001"), -300, -240), Some(Half::North));
        assert_eq!(half(None, 480, 480), None);
    }

    #[test]
    fn one_reason_is_enough_to_stand_still() {
        assert!(Still::default().moves());
        let reasons: [fn(&mut Still); 8] = [
            |s| s.switched_off = true,
            |s| s.system = true,
            |s| s.game = true,
            |s| s.recording = true,
            |s| s.hidden = true,
            |s| s.minimized = true,
            |s| s.unfocused = true,
            |s| s.film = true,
        ];
        for reason in reasons {
            let mut still = Still::default();
            reason(&mut still);
            assert!(!still.moves(), "{still:?}");
        }
    }
}
