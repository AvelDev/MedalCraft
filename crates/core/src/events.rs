//! What happened to the player in a game, as the game itself says it: the port of those who
//! listen to games, and what a clip is called after. Names of players never get here.
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::mpsc;

/// Games with a local interface that is open to other programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EventGame {
    Cs2,
    Dota2,
    League,
    Osu,
    RocketLeague,
}

impl EventGame {
    pub const ALL: [Self; 5] = [
        Self::Cs2,
        Self::Dota2,
        Self::League,
        Self::Osu,
        Self::RocketLeague,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cs2 => "Counter-Strike 2",
            Self::Dota2 => "Dota 2",
            Self::League => "League of Legends",
            Self::Osu => "osu!",
            Self::RocketLeague => "Rocket League",
        }
    }

    /// By the file of its program. Teamfight Tactics runs in that of League of Legends.
    pub fn of(file: &str) -> Option<Self> {
        Some(match crate::config::plain_name(file).as_str() {
            "cs2" => Self::Cs2,
            "dota2" => Self::Dota2,
            "league of legends" => Self::League,
            "osu!" => Self::Osu,
            "rocketleague" => Self::RocketLeague,
            _ => return None,
        })
    }

    /// Number of the game in Steam, for games that need a file in their folder.
    pub fn steam_id(self) -> Option<u32> {
        match self {
            Self::Cs2 => Some(730),
            Self::Dota2 => Some(570),
            _ => None,
        }
    }

    /// What can save a clip by itself, in the order of the settings.
    pub fn clips(self) -> &'static [AutoClip] {
        use AutoClip::*;
        match self {
            Self::Cs2 => &[Ace, FourKills, ThreeKills, Win],
            Self::Dota2 | Self::League => &[FiveKills, FourKills, ThreeKills, Win],
            Self::Osu => &[FullCombo, Pass],
            Self::RocketLeague => &[Goal, Save, Win],
        }
    }
}

/// Events after which a clip can be saved by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoClip {
    /// The whole other team, by one player.
    Ace,
    FiveKills,
    /// Or more, like the others.
    FourKills,
    ThreeKills,
    Win,
    Goal,
    Save,
    FullCombo,
    /// Every finished map.
    Pass,
}

impl AutoClip {
    /// `kills`: how many there are in a row with this one.
    pub fn fits(self, event: &Happened, kills: usize) -> bool {
        let row = |least: usize| match event {
            Happened::Kill { .. } => kills >= least,
            Happened::Row(n) => usize::from(*n) >= least,
            _ => false,
        };
        match self {
            Self::Ace => *event == Happened::Ace,
            Self::FiveKills => row(5),
            Self::FourKills => row(4),
            Self::ThreeKills => row(3),
            Self::Win => *event == Happened::MatchEnd { won: Some(true) },
            Self::Goal => *event == Happened::Goal,
            Self::Save => *event == Happened::Save,
            Self::FullCombo => matches!(event, Happened::Play(p) if p.full_combo),
            Self::Pass => matches!(event, Happened::Play(_)),
        }
    }
}

/// A finished map of a rhythm game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Play {
    pub full_combo: bool,
    /// Performance points; `None` when the map gives none.
    pub points: Option<u32>,
    /// In hundredths of a percent.
    pub accuracy: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happened {
    Kill {
        headshot: bool,
    },
    /// The game itself called some kills a double (2) or a pentakill (5); comes with the kill.
    Row(u8),
    /// Comes with the last of the kills.
    Ace,
    Death,
    /// `None` = it is not known who won.
    RoundEnd {
        won: Option<bool>,
    },
    MatchEnd {
        won: Option<bool>,
    },
    Goal,
    Save,
    Play(Play),
}

impl Happened {
    /// The mark on the timeline; none for what only sums up other events.
    pub fn mark(&self) -> Option<MarkKind> {
        Some(match self {
            Self::Kill { .. } => MarkKind::Kill,
            Self::Row(_) | Self::Ace => return None,
            Self::Death => MarkKind::Death,
            Self::RoundEnd { .. } => MarkKind::Round,
            Self::MatchEnd { .. } | Self::Play(_) => MarkKind::Match,
            Self::Goal => MarkKind::Goal,
            Self::Save => MarkKind::Save,
        })
    }

    /// Something that the player did, so a clip that waits should have it too.
    pub fn is_action(&self) -> bool {
        matches!(
            self,
            Self::Kill { .. } | Self::Row(_) | Self::Ace | Self::Goal | Self::Save
        )
    }
}

/// An event of the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happening {
    pub game: EventGame,
    /// On the axis of the session, like the pictures.
    pub at: Duration,
    pub what: Happened,
    /// The map, the hero, the champion or the song.
    pub place: Option<String>,
    /// Kills with the same number are one row: one life in one round, or one fight.
    pub row: u64,
}

/// What a mark stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkKind {
    /// Made by the player.
    #[default]
    Hand,
    Kill,
    Death,
    Round,
    Match,
    Goal,
    Save,
}

/// Whether a game can be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Nothing to prepare, or the file for the game is in its place.
    Ready,
    /// The game that needs a file was not found.
    NotFound,
    /// Its file could not be written, or nobody can listen.
    Failed,
    /// The game has said something.
    Heard,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GameNews {
    Happened(Happening),
    Link(EventGame, Link),
}

/// Which games to listen to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    /// Turned on in the settings.
    pub on: Vec<EventGame>,
    /// Those of them that are running while something is recorded.
    pub playing: Vec<EventGame>,
}

/// Listens to games in tasks of its own and never holds up the caller. When the queue is full
/// the news is lost.
pub trait GameEvents: Send {
    /// Takes the place of what was wanted before. The files which some games need are put in
    /// their folders for the games that are on, and taken away for the others.
    fn follow(&mut self, wanted: Followed, news: &mpsc::Sender<GameNews>);
}

/// Kills in the row of this one, up to it. `all` are in the order in which they came.
pub fn kills_so_far(all: &[&Happening], last: &Happening) -> usize {
    let same = |e: &&&Happening| {
        let kill = matches!(e.what, Happened::Kill { .. });
        kill && e.game == last.game && e.row == last.row
    };
    all.iter().filter(same).count()
}

fn counted(n: usize, one: &str, more: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {more}"),
    }
}

/// How the game calls so many kills in a row, or their number.
fn called(game: EventGame, kills: usize, said: Option<u8>) -> String {
    match (game, said) {
        (EventGame::League, Some(2)) => "Double kill".into(),
        (EventGame::League, Some(3)) => "Triple kill".into(),
        (EventGame::League, Some(4)) => "Quadra kill".into(),
        (EventGame::League, Some(n)) if n >= 5 => "Pentakill".into(),
        (EventGame::Dota2, _) if kills >= 5 => "Rampage".into(),
        _ => counted(kills, "kill", "kills"),
    }
}

/// The name of a finished map: "412 pp FC".
fn play(p: &Play) -> String {
    let accuracy = format!("{}.{:02}%", p.accuracy / 100, p.accuracy % 100);
    match (p.points, p.full_combo) {
        (Some(points), true) => format!("{points} pp FC"),
        (Some(points), false) => format!("{points} pp, {accuracy}"),
        (None, true) => format!("{accuracy} FC"),
        (None, false) => accuracy,
    }
}

/// What a clip with these events is called, by the best thing in it: "3 kills on Mirage".
/// Kills of different rows are not added up: they were not one action.
pub fn title(events: &[&Happening]) -> Option<String> {
    // (importance, text, place); of equals the last one.
    let mut best: Option<(usize, String, &Happening)> = None;
    for e in events {
        let row = |e: &&&Happening, of: &Happening| e.game == of.game && e.row == of.row;
        let said = || {
            let rows = events.iter().filter(|o| row(o, e)).map(|o| match o.what {
                Happened::Row(n) => Some(n),
                _ => None,
            });
            rows.max().flatten()
        };
        let count = |what: Happened| events.iter().filter(|o| o.what == what).count();
        let (worth, text) = match &e.what {
            Happened::Ace => (1000, "Ace".into()),
            Happened::Kill { .. } | Happened::Row(_) => {
                let (kills, said) = (kills_so_far(events, e), said());
                let worth = kills.max(said.unwrap_or(0).into());
                (worth * 10, called(e.game, worth, said))
            }
            Happened::Goal => match count(Happened::Goal) {
                3 => (30, "Hat trick".into()),
                n => (n * 10, counted(n, "goal", "goals")),
            },
            Happened::Save => {
                let n = count(Happened::Save);
                (n * 6, counted(n, "save", "saves"))
            }
            Happened::Play(p) => (500, play(p)),
            Happened::MatchEnd { won: Some(true) } => (5, "Win".into()),
            Happened::MatchEnd { .. } | Happened::RoundEnd { .. } | Happened::Death => continue,
        };
        if best.as_ref().is_none_or(|(b, ..)| worth >= *b) {
            best = Some((worth, text, e));
        }
    }
    let (_, text, of) = best?;
    let word = match of.game {
        EventGame::Dota2 | EventGame::League => "as",
        _ => "on",
    };
    Some(match &of.place {
        Some(place) => format!("{text} {word} {place}"),
        None => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(game: EventGame, second: u64, what: Happened, row: u64) -> Happening {
        let place = match game {
            EventGame::Cs2 => Some("Mirage"),
            EventGame::Dota2 => Some("Sniper"),
            EventGame::League => Some("Jinx"),
            _ => None,
        };
        Happening {
            game,
            at: Duration::from_secs(second),
            what,
            place: place.map(Into::into),
            row,
        }
    }

    fn named(events: &[Happening]) -> Option<String> {
        title(&events.iter().collect::<Vec<_>>())
    }

    const KILL: Happened = Happened::Kill { headshot: false };

    #[test]
    fn a_clip_is_called_after_the_best_row() {
        use EventGame::*;
        let kill = |second, row| event(Cs2, second, KILL, row);
        assert_eq!(named(&[]), None);
        assert_eq!(named(&[kill(1, 1)]).unwrap(), "1 kill on Mirage");
        let rows = [kill(1, 1), kill(2, 1), kill(3, 1), kill(9, 2), kill(10, 2)];
        assert_eq!(named(&rows).unwrap(), "3 kills on Mirage");
        let mut ace: Vec<_> = (0..5).map(|s| kill(s, 4)).collect();
        ace.push(event(Cs2, 4, Happened::Ace, 4));
        ace.push(event(Cs2, 5, Happened::MatchEnd { won: Some(true) }, 4));
        assert_eq!(named(&ace).unwrap(), "Ace on Mirage");

        let mut penta: Vec<_> = (0..5).map(|s| event(League, s, KILL, 1)).collect();
        assert_eq!(named(&penta[..2]).unwrap(), "2 kills as Jinx");
        for (at, n) in [(1, 2), (2, 3), (3, 4), (4, 5)] {
            penta.insert(at * 2, event(League, at as u64, Happened::Row(n), 1));
        }
        assert_eq!(named(&penta).unwrap(), "Pentakill as Jinx");
        let dota: Vec<_> = (0..5).map(|s| event(Dota2, s, KILL, 1)).collect();
        assert_eq!(named(&dota).unwrap(), "Rampage as Sniper");
        assert_eq!(named(&dota[..4]).unwrap(), "4 kills as Sniper");
    }

    #[test]
    fn other_games_have_their_own_names() {
        use EventGame::*;
        let goals = |n| vec![event(RocketLeague, 1, Happened::Goal, 0); n];
        assert_eq!(named(&goals(1)).unwrap(), "1 goal");
        assert_eq!(named(&goals(3)).unwrap(), "Hat trick");
        let mut both = goals(1);
        both.push(event(RocketLeague, 2, Happened::Save, 0));
        assert_eq!(named(&both).unwrap(), "1 goal");
        let won = |won| event(Dota2, 1, Happened::MatchEnd { won }, 0);
        assert_eq!(named(&[won(Some(true))]).unwrap(), "Win as Sniper");
        assert_eq!(named(&[won(Some(false)), won(None)]), None);
        assert_eq!(named(&[event(Cs2, 1, Happened::Death, 0)]), None);

        let mut map = Play {
            full_combo: true,
            points: Some(412),
            accuracy: 9853,
        };
        let of = |p| named(&[event(Osu, 1, Happened::Play(p), 0)]).unwrap();
        assert_eq!(of(map), "412 pp FC");
        map.full_combo = false;
        assert_eq!(of(map), "412 pp, 98.53%");
        map.points = None;
        map.accuracy = 9805;
        assert_eq!(of(map), "98.05%");
    }

    #[test]
    fn clips_are_saved_only_after_chosen_events() {
        use AutoClip::*;
        assert!(ThreeKills.fits(&KILL, 3) && ThreeKills.fits(&KILL, 4));
        assert!(!FourKills.fits(&KILL, 3) && FiveKills.fits(&Happened::Row(5), 0));
        assert!(Ace.fits(&Happened::Ace, 5) && !Ace.fits(&KILL, 5));
        assert!(Win.fits(&Happened::MatchEnd { won: Some(true) }, 0));
        assert!(!Win.fits(&Happened::MatchEnd { won: Some(false) }, 0));
        assert!(!Win.fits(&Happened::RoundEnd { won: Some(true) }, 0));
        let p = Play {
            full_combo: false,
            points: None,
            accuracy: 0,
        };
        assert!(Pass.fits(&Happened::Play(p), 0) && !FullCombo.fits(&Happened::Play(p), 0));
    }

    #[test]
    fn games_are_known_by_their_programs() {
        for (file, game) in [
            ("cs2.exe", EventGame::Cs2),
            ("cs2", EventGame::Cs2),
            ("dota2.exe", EventGame::Dota2),
            ("League of Legends.exe", EventGame::League),
            ("osu!.exe", EventGame::Osu),
            ("RocketLeague.exe", EventGame::RocketLeague),
        ] {
            assert_eq!(EventGame::of(file), Some(game), "{file}");
        }
        assert_eq!(EventGame::of("LeagueClient.exe"), None);
    }
}
