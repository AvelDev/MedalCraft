//! Games that say what happens in them: the card in the settings. Everything here is saved at
//! once, without the bar for saving the form.
use super::{
    EventClip, EventGameItem, GameEvents, Gui, MainWindow,
    lang::{tr, trn},
    model, with,
};
use medalcraft_core::{
    config::{EventSettings, Settings},
    events::{AutoClip, EventGame, Link, MarkKind},
};
use medalcraft_engine::EngineStatus;
use medalcraft_runtime::events::is_available;
use slint::{ComponentHandle, Model};
use std::collections::BTreeMap;

type Links = BTreeMap<EventGame, Link>;

fn clip_name(clip: AutoClip) -> &'static str {
    match clip {
        AutoClip::Ace => tr!("Ace"),
        AutoClip::FiveKills => tr!("5 kills"),
        AutoClip::FourKills => tr!("4+ kills"),
        AutoClip::ThreeKills => tr!("3+ kills"),
        AutoClip::Win => tr!("Win"),
        AutoClip::Goal => tr!("Goal"),
        AutoClip::Save => tr!("in football" => "Save"),
        AutoClip::FullCombo => tr!("Full combo"),
        AutoClip::Pass => tr!("Finished map"),
    }
}

/// What a mark says; those of the player have a text of their own.
pub(super) fn mark_name(kind: MarkKind) -> &'static str {
    match kind {
        MarkKind::Hand => "",
        MarkKind::Kill => tr!("Kill"),
        MarkKind::Death => tr!("Death"),
        MarkKind::Round => tr!("End of the round"),
        MarkKind::Match => tr!("End of the match"),
        MarkKind::Goal => tr!("Goal"),
        MarkKind::Save => tr!("in football" => "Save"),
    }
}

/// What the player has to do, before it works.
fn needs(game: EventGame) -> &'static str {
    match game {
        EventGame::Cs2 => tr!("Puts a small settings file in the folder of the game."),
        EventGame::Dota2 => tr!(
            "Puts a small settings file in the folder of the game. Add -gamestateintegration to the launch options of Dota 2 in Steam."
        ),
        EventGame::League => tr!("Works at once. In Teamfight Tactics only the end of a match."),
        EventGame::Osu => tr!(
            "Needs the program tosu or gosumemory running next to the game. They read the memory of the game, so check the rules of osu! first."
        ),
        EventGame::RocketLeague => tr!(
            "Set PacketSendRate=10 in TAGame\\Config\\DefaultStatsAPI.ini in the folder of the game, then start the game again."
        ),
    }
}

/// The text under a game, and whether something is wrong.
fn about(game: EventGame, on: bool, link: Option<Link>) -> (String, bool) {
    let needs = needs(game);
    if !on {
        return (needs.into(), false);
    }
    match link {
        Some(Link::Heard) => (tr!("Connected.").into(), false),
        Some(Link::NotFound) => (tr!("The game was not found in Steam.").into(), true),
        Some(Link::Failed) => (
            tr!("The file in the folder of the game cannot be written.").into(),
            true,
        ),
        Some(Link::Ready) | None => match game {
            EventGame::Cs2 => (tr!("Works after the next start of the game.").into(), false),
            EventGame::Dota2 => (
                tr!(
                    "Works after the next start of the game with -gamestateintegration in the launch options in Steam."
                )
                .into(),
                false,
            ),
            _ => (needs.into(), false),
        },
    }
}

fn rows(settings: &EventSettings, links: &Links) -> Vec<EventGameItem> {
    let row = |game: EventGame| {
        let choice = settings.of(game);
        let (text, problem) = about(game, choice.enabled, links.get(&game).copied());
        let clip = |clip: &AutoClip| EventClip {
            text: clip_name(*clip).into(),
            on: choice.clips.contains(clip),
        };
        EventGameItem {
            name: game.name().into(),
            on: choice.enabled,
            text: text.into(),
            problem,
            clips: model(game.clips().iter().map(clip).collect()),
        }
    };
    EventGame::ALL.map(row).into()
}

fn limit(settings: &EventSettings) -> String {
    let saves = |g: EventGame| !settings.of(g).clips.is_empty();
    if !settings.on().any(saves) {
        return String::new();
    }
    let n = settings.daily_limit as usize;
    trn!(
        "At most {n} clip a day is saved by itself, and none when little space is left.",
        "At most {n} clips a day are saved by themselves, and none when little space is left.",
        n
    )
}

pub(super) fn show(ui: &MainWindow, settings: &EventSettings, links: &Links) {
    let e = ui.global::<GameEvents>();
    e.set_available(is_available());
    let (rows, shown) = (rows(settings, links), e.get_games());
    if shown.row_count() != rows.len() {
        e.set_games(model(rows));
    } else {
        // In their places, so that the keyboard stays where it was.
        for (i, mut row) in rows.into_iter().enumerate() {
            if let Some(old) = shown.row_data(i) {
                for (n, clip) in row.clips.iter().enumerate() {
                    old.clips.set_row_data(n, clip);
                }
                row.clips = old.clips;
            }
            shown.set_row_data(i, row);
        }
    }
    e.set_limit(limit(settings).into());
}

impl Gui {
    pub(super) fn show_events(&self) {
        show(&self.ui, &self.settings.events, &self.status.links);
    }

    /// `old`: the status before.
    pub(super) fn follow_events(&self, old: &EngineStatus) {
        if old.links != self.status.links {
            self.show_events();
        }
    }

    fn change_events(&mut self, change: impl FnOnce(&mut EventSettings)) {
        self.save_at_once(|s: &mut Settings| change(&mut s.events));
        self.show_events();
    }
}

fn game(place: i32) -> Option<EventGame> {
    EventGame::ALL.get(usize::try_from(place).ok()?).copied()
}

pub fn connect(ui: &MainWindow) {
    let e = ui.global::<GameEvents>();
    e.on_turn(|place, on| {
        if let Some(game) = game(place) {
            with(|g| g.change_events(|s| s.of_mut(game).enabled = on));
        }
    });
    e.on_pick(|place, i| {
        let game = game(place);
        let clip = game.and_then(|g| g.clips().get(usize::try_from(i).ok()?).copied());
        if let (Some(game), Some(clip)) = (game, clip) {
            with(|g| {
                g.change_events(|s| {
                    let clips = &mut s.of_mut(game).clips;
                    match clips.iter().position(|c| *c == clip) {
                        Some(at) => drop(clips.remove(at)),
                        None => clips.push(clip),
                    }
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_says_what_is_on_and_what_is_wrong() {
        let mut settings = EventSettings::default();
        let off = rows(&settings, &Links::new());
        assert_eq!(off.len(), EventGame::ALL.len());
        assert!(
            off.iter()
                .all(|r| !r.on && !r.problem && !r.text.is_empty())
        );
        assert_eq!(limit(&settings), "");

        settings.cs2.enabled = true;
        assert_eq!(limit(&settings), "", "nothing is saved by itself");
        settings.cs2.clips = vec![AutoClip::FourKills];
        assert!(limit(&settings).contains("50"));
        let links = Links::from([(EventGame::Cs2, Link::NotFound)]);
        let rows = rows(&settings, &links);
        assert!(rows[0].on && rows[0].problem);
        let on: Vec<bool> = rows[0].clips.iter().map(|c| c.on).collect();
        assert_eq!(on, [false, true, false, false]);
    }
}
