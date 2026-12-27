//! How loud the recorded sources are, next to them in Settings → Audio. Only what is recorded
//! anyway is measured, and only while somebody can see it.
use super::{Form, Gui, Meters};
use medalcraft_core::{
    media::TrackId,
    programs::{Category, TrackNames},
};
use slint::ComponentHandle;
use std::{collections::BTreeMap, time::Duration};

/// At most 15 changes in a second.
const PACE: Duration = Duration::from_millis(67);
/// What is left of the bar with every change, when it gets quiet.
const FALL: f32 = 0.7;

/// Game or whole system, voice, microphone, music, browsers and other programs.
type Bars = [f32; 6];

fn bars(loud: &BTreeMap<TrackId, f32>, programs: &TrackNames) -> Bars {
    let mut bars = Bars::default();
    for (track, level) in loud {
        let category = || programs.program(*track).map(|p| p.category);
        let bar = match *track {
            TrackId::GAME_AUDIO => 0,
            TrackId::VOICE => 1,
            TrackId::MICROPHONE => 2,
            _ => match category() {
                Some(Category::Game) => 0,
                Some(Category::Voice) => 1,
                Some(Category::Music) => 3,
                Some(Category::Browser) => 4,
                Some(Category::Other) => 5,
                None => continue,
            },
        };
        bars[bar] = level.max(bars[bar]);
    }
    bars
}

/// Up at once and down slowly, in steps that can be seen, so that silence draws nothing.
fn next(shown: f32, level: f32) -> f32 {
    let falling = ((shown * FALL).min(shown - 0.01) * 100.0).floor() / 100.0;
    ((level * 100.0).round() / 100.0).max(falling).max(0.0)
}

impl Gui {
    /// From the ticker, which stops with the window.
    pub(super) fn follow_levels(&mut self) {
        let seen = self.place().view == "settings"
            && self.ui.global::<Form>().get_section() == "audio"
            && !self.ui.window().is_minimized();
        if !seen || self.meters_read.elapsed() < PACE {
            return;
        }
        self.meters_read = std::time::Instant::now();
        let status = self.latest();
        let new = bars(&status.levels.take(), &status.programs);
        let m = self.ui.global::<Meters>();
        m.set_game(next(m.get_game(), new[0]));
        m.set_voice(next(m.get_voice(), new[1]));
        m.set_microphone(next(m.get_microphone(), new[2]));
        m.set_music(next(m.get_music(), new[3]));
        m.set_browsers(next(m.get_browsers(), new[4]));
        m.set_others(next(m.get_others(), new[5]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::programs::{Heard, Program};

    #[test]
    fn every_track_has_its_bar() {
        let programs = TrackNames::default();
        for (n, category) in [Category::Browser, Category::Browser, Category::Game]
            .into_iter()
            .enumerate()
        {
            let program = Program::new(category, "A", "a.exe");
            let path = None;
            programs.set(n as u8, Heard { program, path });
        }
        let loud = [
            (TrackId::MICROPHONE, 0.5),
            (TrackId::program(0), 0.3),
            (TrackId::program(1), 0.8),
            (TrackId::program(2), 0.6),
            // Nobody knows it yet.
            (TrackId::program(3), 1.0),
        ];
        let bars = bars(&loud.into(), &programs);
        assert_eq!(bars, [0.6, 0.0, 0.5, 0.0, 0.8, 0.0]);
    }

    #[test]
    fn a_bar_falls_to_nothing_and_stays_there() {
        assert_eq!(next(0.2, 0.9), 0.9);
        let mut shown = 1.0;
        let mut changes = 0;
        while shown > 0.0 {
            shown = next(shown, 0.0);
            changes += 1;
            assert!(changes < 30, "{shown}");
        }
        assert_eq!(next(0.0, 0.0), 0.0);
    }
}
