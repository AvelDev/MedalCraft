//! The event themes on the screen: which one is on, when it is proposed, and the only timer
//! that moves it. The timer exists while the window is in front and nothing else happens;
//! otherwise there is no timer and nothing is drawn.
use super::{Gui, Look as Page, MainWindow, Season as Scene, look::event_name, tray};
use chrono::{Datelike, Local, Offset, TimeZone};
use medalcraft_core::{
    look::{Events, Mode},
    season::{self, Event, Half, Still},
};
use medalcraft_platform::appearance;
use slint::{ComponentHandle, Model, SharedString, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};

/// Snow falls slowly, so it does not need more pictures in a second.
const FRAME: Duration = Duration::from_millis(80);
/// How soon a decoration stops after the window lost the focus.
const CHECK: Duration = Duration::from_millis(250);
/// How often the date and the look of the system are read.
const SLOW: Duration = Duration::from_secs(2);
/// How often a theme can be proposed; also not in the first moments, when people came to do
/// something.
const PATIENCE: Duration = Duration::from_secs(20);

fn half_here() -> Option<Half> {
    let year = Local::now().year();
    let offset = |month| {
        let day = Local.with_ymd_and_hms(year, month, 1, 12, 0, 0).earliest();
        day.map_or(0, |d| d.offset().fix().local_minus_utc())
    };
    season::half(appearance::country().as_deref(), offset(1), offset(7))
}

/// The theme for today, by the calendar and the place of the user.
fn today(events: &Events) -> Option<(Event, i32)> {
    let now = Local::now();
    let half = events.hemisphere.half(half_here());
    season::of(now.year(), now.month(), now.day(), half)
}

pub struct Season {
    timer: RefCell<Option<Timer>>,
    event: Cell<Option<Event>>,
    checked: Cell<Instant>,
    slowly: Cell<Instant>,
    offered: Cell<Instant>,
    /// Asked about on the screen now
    asked: Cell<Option<Event>>,
}

impl Default for Season {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            timer: RefCell::default(),
            event: Cell::default(),
            checked: Cell::new(now),
            slowly: Cell::new(now),
            offered: Cell::new(now),
            asked: Cell::default(),
        }
    }
}

impl Season {
    /// Puts the theme of these choices on the screen.
    pub fn choose(&self, ui: &MainWindow, events: &Events) {
        let needs_date = events.auto || events.for_season;
        let season = needs_date.then(|| today(events)).flatten();
        let event = events.current(season);
        if self.event.replace(event) != event {
            let name = event.map_or("", Event::name);
            ui.global::<Scene>().set_event(name.into());
        }
        if event.is_none() || !events.motion {
            self.stand();
        }
    }

    pub fn stand(&self) {
        // Dropped, so that not even a stopped timer is left.
        self.timer.take();
    }

    pub fn is_moving(&self) -> bool {
        self.timer.borrow().is_some()
    }

    /// Starts or ends the movement.
    pub fn follow(&self, ui: &MainWindow, still: Still) {
        let moves = self.event.get().is_some() && still.moves();
        if moves == self.is_moving() {
            return;
        }
        tracing::debug!(moves, "decorations");
        if !moves {
            self.stand();
            return;
        }
        let (timer, weak) = (Timer::default(), ui.as_weak());
        timer.start(TimerMode::Repeated, FRAME, move || {
            if let Some(ui) = weak.upgrade() {
                let scene = ui.global::<Scene>();
                // An hour, so that the numbers do not lose their precision.
                scene.set_time((scene.get_time() + FRAME.as_secs_f32()) % 3600.0);
            }
        });
        self.timer.replace(Some(timer));
    }
}

impl Gui {
    fn stillness(&self) -> Still {
        let s = self.latest();
        let window = self.ui.window();
        let view = self.place().view;
        Still {
            switched_off: !self.shown_events().motion,
            system: !appearance::animates(),
            game: s.game.is_some(),
            recording: s.is_capturing() || s.recording.is_some() || s.saving > 0,
            hidden: self.hidden,
            minimized: window.is_minimized(),
            unfocused: !appearance::is_in_front(tray::native(window)),
            film: ["clip", "editor"].contains(&view.as_str()) || self.viewer.is_playing(),
        }
    }

    fn shown_events(&self) -> Events {
        match self.place().view.as_str() {
            "settings" => self.current_look().events.clone(),
            _ => self.settings.look.events.clone(),
        }
    }

    /// From the ticker of the window, and at once when a game or a recording starts.
    pub(super) fn follow_season(&self) {
        if self.season.event.get().is_some() {
            self.season.follow(&self.ui, self.stillness());
        }
    }

    /// Costs two comparisons of time unless it is time for something.
    pub(super) fn follow_look(&mut self) {
        if self.season.checked.get().elapsed() < CHECK {
            return;
        }
        self.season.checked.set(Instant::now());
        self.follow_season();
        if self.season.slowly.get().elapsed() < SLOW {
            return;
        }
        self.season.slowly.set(Instant::now());
        let look = match self.place().view.as_str() {
            "settings" => self.current_look().clone(),
            _ => self.settings.look.clone(),
        };
        if look.skin.mode == Mode::System || look.events.auto || look.events.for_season {
            let before = self.looks.system_light.get();
            self.show_look();
            if before != self.looks.system_light.get() {
                self.show_look_page();
            }
        }
        self.offer_season();
    }

    /// Once a season, at a quiet moment, and never again after it was seen.
    fn offer_season(&mut self) {
        let events = &self.settings.look.events;
        if !events.offer || self.first_run || self.season.offered.get().elapsed() < PATIENCE {
            return;
        }
        self.season.offered.set(Instant::now());
        let Some(season) = today(events) else { return };
        let quiet = ["home", "library"].contains(&self.place().view.as_str())
            && self.latest().game.is_none()
            && self.toasts.row_count() == 0
            && appearance::is_in_front(tray::native(self.ui.window()));
        if !quiet {
            return;
        }
        let Some(event) = events.to_offer(Some(season)) else {
            return;
        };
        // Written down before it is shown, so that it never comes back.
        if self.keep_look(|l| l.events.answer(season, false)) {
            self.season.asked.set(Some(event));
            let page = self.ui.global::<Page>();
            page.set_proposal(event_name(event).into());
        }
    }

    pub(super) fn answer_season(&mut self, yes: bool) {
        self.ui
            .global::<Page>()
            .set_proposal(SharedString::default());
        if let Some(event) = self.season.asked.take()
            && yes
        {
            self.keep_look(|l| (l.events.theme, l.events.for_season) = (Some(event), true));
            self.follow_season();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::offscreen::Offscreen;
    use slint::platform::{duration_until_next_timer_update, update_timers_and_animations};

    fn winter() -> Events {
        Events {
            theme: Some(Event::Winter),
            ..Events::default()
        }
    }

    /// Pictures drawn in `time`, as the event loop would do it.
    fn drawn(o: &Offscreen, time: Duration) -> u32 {
        let (start, mut count) = (Instant::now(), 0);
        while start.elapsed() < time {
            update_timers_and_animations();
            count += u32::from(o.draw_if_needed() > 0);
            std::thread::sleep(Duration::from_millis(4));
        }
        count
    }

    #[test]
    fn standing_means_no_timer_and_no_drawing() {
        let o = Offscreen::new(1280, 800);
        let season = Season::default();
        season.choose(&o.ui, &winter());
        o.press_nothing();
        drawn(&o, Duration::from_millis(300));
        assert_eq!(
            drawn(&o, Duration::from_millis(500)),
            0,
            "nothing has started"
        );
        season.follow(&o.ui, Still::default());
        assert!(season.is_moving());
        let moving = drawn(&o, Duration::from_secs(1));
        assert!((3..=14).contains(&moving), "{moving} pictures");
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
        for (i, reason) in reasons.iter().enumerate() {
            season.follow(&o.ui, Still::default());
            assert!(season.is_moving());
            let mut still = Still::default();
            reason(&mut still);
            season.follow(&o.ui, still);
            assert!(!season.is_moving(), "reason {i}");
            drawn(&o, Duration::from_millis(60)); // what was still waiting
            assert_eq!(duration_until_next_timer_update(), None, "a timer is left");
            assert_eq!(drawn(&o, Duration::from_millis(300)), 0, "reason {i}");
        }
        // Another choice also ends it.
        season.follow(&o.ui, Still::default());
        season.choose(&o.ui, &Events::default());
        assert!(!season.is_moving());
        assert_eq!(o.ui.global::<Scene>().get_event(), "");
    }

    #[test]
    fn nothing_is_on_without_a_choice() {
        let o = Offscreen::new(400, 300);
        let season = Season::default();
        season.choose(&o.ui, &Events::default());
        season.follow(&o.ui, Still::default());
        assert!(!season.is_moving());
        assert_eq!(o.ui.global::<Scene>().get_event(), "");
    }

    /// For people: how much one picture costs. `MEDALCRAFT_TEST_PACE=1`
    #[test]
    fn cost_of_a_picture() {
        if std::env::var_os("MEDALCRAFT_TEST_PACE").is_none() {
            return;
        }
        let o = Offscreen::new(1280, 800);
        for event in [
            None,
            Some(Event::Winter),
            Some(Event::Halloween),
            Some(Event::Summer),
        ] {
            let season = Season::default();
            let events = Events {
                theme: event,
                ..Events::default()
            };
            season.choose(&o.ui, &events);
            o.press_nothing();
            let start = Instant::now();
            for i in 0..50 {
                o.ui.global::<Scene>().set_time(40.0 + i as f32 * 0.08);
                o.draw_if_needed();
            }
            eprintln!("{event:?}: {:?} for a picture", start.elapsed() / 50);
        }
    }
}
