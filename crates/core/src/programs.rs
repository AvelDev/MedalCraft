//! Programs that have their own tracks of sound: what they are and how a file says it.
use crate::media::TrackId;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Tracks for programs in one session. The last one is shared by everybody without an own one.
/// Each costs one encoder of silence, so the number is a compromise.
pub const PROGRAM_TRACKS: u8 = 12;
/// The track that several programs share.
pub const SHARED_TRACK: u8 = PROGRAM_TRACKS - 1;

/// In the order of the tracks in a file. Players that play one track play the first one.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Game,
    Voice,
    Music,
    Browser,
    #[default]
    Other,
}

impl Category {
    pub const ALL: [Self; 5] = [
        Self::Game,
        Self::Voice,
        Self::Music,
        Self::Browser,
        Self::Other,
    ];

    /// Written into files since the first version, so it never changes and is never translated.
    /// That is why these are Polish.
    fn title(self) -> &'static str {
        match self {
            Self::Game => "Gra",
            Self::Voice => "Rozmowa",
            Self::Music => "Muzyka",
            Self::Browser => "Przeglądarka",
            Self::Other => "Inne",
        }
    }
}

/// Whose sound a track holds. Without a file name: several programs together.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Program {
    pub category: Category,
    /// As its maker calls it, for example "Google Chrome".
    pub name: String,
    /// File name, for example "chrome.exe".
    pub file: String,
}

/// Longest name in a file.
const LONGEST: usize = 80;

fn tidy(text: &str) -> String {
    let plain = text.chars().filter(|c| !c.is_control()).map(|c| match c {
        '[' => '(',
        ']' => ')',
        c => c,
    });
    let short: String = plain.take(LONGEST).collect();
    short.trim().to_owned()
}

impl Program {
    pub fn new(category: Category, name: &str, file: &str) -> Self {
        let file = tidy(file);
        let name = Some(tidy(name)).filter(|n| !n.is_empty());
        Self {
            category,
            name: name.unwrap_or_else(|| without_exe(&file).to_owned()),
            file,
        }
    }

    /// For a file that is written while nobody knows yet who will use the track.
    pub fn of_slot(number: u8) -> Self {
        Self::new(
            Category::Other,
            &format!("Program {}", number + 1),
            &format!("#{number}"),
        )
    }

    pub fn slot(&self) -> Option<u8> {
        self.file.strip_prefix('#')?.parse().ok()
    }

    pub fn is_shared(&self) -> bool {
        self.file.is_empty()
    }

    /// Name of the track in a file: "Muzyka: Spotify [Spotify.exe]". Other players show it,
    /// and it tells later which program it was.
    pub fn title(&self) -> String {
        let kind = self.category.title();
        if self.is_shared() {
            return format!("{kind}: różne []");
        }
        format!("{kind}: {} [{}]", self.name, self.file)
    }

    pub fn from_title(title: &str) -> Option<Self> {
        let (kind, rest) = title.trim().split_once(": ")?;
        let category = Category::ALL.into_iter().find(|c| c.title() == kind)?;
        let (name, file) = rest.strip_suffix(']')?.rsplit_once(" [")?;
        if file.is_empty() {
            return Some(Self {
                category,
                ..Self::default()
            });
        }
        Some(Self::new(category, name, file))
    }
}

fn without_exe(file: &str) -> &str {
    match file
        .len()
        .checked_sub(4)
        .and_then(|at| file.split_at_checked(at))
    {
        Some((name, end)) if end.eq_ignore_ascii_case(".exe") => name,
        _ => file,
    }
}

/// A program that was heard in this session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub program: Program,
    /// Its own file, for the icon. Never written anywhere.
    pub path: Option<PathBuf>,
}

/// Which program each track of a session holds. Shared by those who record and those who write
/// files, because a program may appear at any moment.
#[derive(Clone, Debug, Default)]
pub struct TrackNames(Arc<Mutex<BTreeMap<u8, Heard>>>);

impl TrackNames {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u8, Heard>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set(&self, number: u8, heard: Heard) {
        self.lock().insert(number, heard);
    }

    pub fn all(&self) -> BTreeMap<u8, Heard> {
        self.lock().clone()
    }

    /// As they are written with a recording.
    pub fn slots(&self) -> BTreeMap<u8, Program> {
        let all = self.lock();
        all.iter().map(|(n, h)| (*n, h.program.clone())).collect()
    }

    pub fn from_slots(slots: &BTreeMap<u8, Program>) -> Self {
        let names = Self::default();
        for (n, program) in slots {
            let program = program.clone();
            names.set(
                *n,
                Heard {
                    program,
                    path: None,
                },
            );
        }
        names
    }

    pub fn program(&self, track: TrackId) -> Option<Program> {
        let number = track.program_number()?;
        self.lock().get(&number).map(|h| h.program.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_keeps_who_it_was() {
        for (category, name, file) in [
            (Category::Browser, "Google Chrome", "chrome.exe"),
            (Category::Game, "Wiedźmin: Dziki Gon", "witcher3.exe"),
            (
                Category::Music,
                "Żółty [beta] = 100%; \\ 'x'",
                "żółty [2].exe",
            ),
            (Category::Voice, "", "Discord.exe"),
            (Category::Other, "a\nb", "a"),
        ] {
            let program = Program::new(category, name, file);
            assert!(!program.name.is_empty() && !program.title().contains('\n'));
            assert_eq!(Program::from_title(&program.title()), Some(program));
        }
        assert_eq!(
            Program::new(Category::Voice, " ", "Discord.EXE").name,
            "Discord"
        );
        let shared = Program::default();
        assert!(shared.is_shared());
        assert_eq!(Program::from_title(&shared.title()), Some(shared));
        for other in [
            "Gra",
            "Mikrofon",
            "Track: x",
            "Gra: x",
            "SoundHandler",
            "Gra: x]",
            "",
        ] {
            assert_eq!(Program::from_title(other), None, "{other}");
        }
        assert_eq!(
            Program::from_title(&Program::of_slot(4).title())
                .unwrap()
                .slot(),
            Some(4)
        );
        let long = Program::new(Category::Other, &"ż".repeat(500), "x.exe");
        assert_eq!(long.name.chars().count(), LONGEST);
    }
}
