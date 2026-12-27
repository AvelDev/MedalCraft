//! The screen without a game: the menus that record it at once, and a part of a monitor as the
//! usual source of the picture. The part is drawn in the same way as the one of the second
//! picture.
use super::{
    App, Form, Gui, MainWindow, MenuItem,
    lang::tr,
    model,
    region::{self, Picked},
    second::{Purpose, connected, name, pixels, region_text},
    settings_io, text, with,
};
use medalcraft_core::config::{CaptureSettings, Region, ScreenPart, TargetMode};
use medalcraft_engine::Command;
use medalcraft_platform::displays::{DisplayInfo, list_displays};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::RefCell,
    sync::Arc,
    time::{Duration, Instant},
};

const WHOLE: &str = "screen:";
const PART: &str = "part:";
const LAST: &str = "last";
/// Monitors are not plugged in often. The menu in the window looks at them when it opens.
const LOOK_EVERY: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Screen {
    /// (id, text) of the entries, in the order of both menus.
    choices: Vec<(String, String)>,
    looked: Option<Instant>,
    /// What the form shows and has not saved yet.
    pub part: RefCell<ScreenPart>,
    /// The desktop was asked for a picture, to draw this on it.
    waits: Option<(Purpose, Region)>,
}

/// The system shows its own list of monitors, so there is nothing to choose here.
fn shared_by_the_desktop() -> bool {
    medalcraft_core::session::is_wayland()
}

/// Names that tell one monitor from another.
fn names(displays: &[DisplayInfo]) -> Vec<String> {
    let all: Vec<String> = displays.iter().map(name).collect();
    let alone = |n: &String| all.iter().filter(|other| *other == n).count() == 1;
    let named = displays.iter().zip(&all);
    named
        .map(|(d, n)| match alone(n) {
            true => n.clone(),
            false => format!("{n} ({})", d.index + 1),
        })
        .collect()
}

fn choices(displays: &[DisplayInfo], last: &ScreenPart) -> Vec<(String, String)> {
    let mut all = Vec::new();
    if displays.len() < 2 {
        all.push((WHOLE.into(), tr!("Record the screen").into()));
        all.push((PART.into(), tr!("Record a part of the screen").into()));
    } else {
        let names = names(displays);
        for (d, name) in displays.iter().zip(&names) {
            let text = tr!("Record the screen: {monitor}", monitor = name);
            all.push((format!("{WHOLE}{}", d.id), text));
        }
        for (d, name) in displays.iter().zip(&names) {
            let text = tr!("Record a part of the screen: {monitor}", monitor = name);
            all.push((format!("{PART}{}", d.id), text));
        }
    }
    let there = displays.is_empty()
        || last.monitor.is_empty()
        || connected(displays, &last.monitor).is_some();
    if last.is_complete() && there {
        let size = format!("{}×{}", last.region.width, last.region.height);
        let text = tr!("Record the same part again: {size}", size = size);
        all.push((LAST.into(), text));
    }
    all
}

impl Gui {
    /// The entries of both menus. Only after a change, because a new list would close them.
    pub(super) fn show_screens(&mut self, now: bool) {
        let recently = |at: Instant| at.elapsed() < LOOK_EVERY;
        if !now && self.screen.looked.is_some_and(recently) {
            return;
        }
        self.screen.looked = Some(Instant::now());
        let displays = match shared_by_the_desktop() {
            true => Vec::new(),
            false => list_displays(),
        };
        let new = choices(&displays, &self.settings.ui.last_part);
        if new == self.screen.choices {
            return;
        }
        let entry = |(id, text): &(String, String)| MenuItem {
            id: id.into(),
            text: text.into(),
            ..MenuItem::default()
        };
        let app = self.ui.global::<App>();
        app.set_screens(model(new.iter().map(entry).collect()));
        if let Some(tray) = &self.tray {
            tray.set_screens(model(new.iter().map(|(_, text)| text.into()).collect()));
        }
        self.screen.choices = new;
    }

    fn record_screen(&mut self, choice: &str) {
        if self.latest().recording.is_some() {
            return;
        }
        let last = self.settings.ui.last_part.clone();
        if let Some(id) = choice.strip_prefix(WHOLE) {
            let (monitor, region) = (id.into(), None);
            self.send(Command::RecordScreen { monitor, region });
        } else if let Some(id) = choice.strip_prefix(PART) {
            // The last one is a good start, also on another monitor.
            self.draw_on(Purpose::Once, id, last.region);
        } else if choice == LAST {
            self.record_part(last);
        }
    }

    /// The entries of the tray have only their places.
    pub(super) fn record_screen_at(&mut self, index: i32) {
        let place = usize::try_from(index).ok();
        let choice = place.and_then(|i| self.screen.choices.get(i));
        if let Some((id, _)) = choice.cloned() {
            self.record_screen(&id);
        }
    }

    fn record_part(&mut self, part: ScreenPart) {
        self.remember_part(&part);
        let (monitor, region) = (part.monitor, Some(part.region));
        self.send(Command::RecordScreen { monitor, region });
    }

    /// Only for the next time, so a failure does not stop the recording.
    fn remember_part(&mut self, part: &ScreenPart) {
        if self.settings.ui.last_part == *part {
            return;
        }
        self.settings.ui.last_part = part.clone();
        // The first steps write the file themselves: a file would end them after a restart.
        if (!self.first_run || self.config_path.exists())
            && let Err(e) = settings_io::save(&self.config_path, &self.settings)
        {
            tracing::warn!(error = %e, "settings not saved");
        }
        self.send(Command::ReloadSettings(Box::new(self.settings.clone())));
        self.show_screens(true);
    }

    /// The part in the settings, as it is in the form now.
    pub(super) fn show_part(&self) {
        let f = self.ui.global::<Form>();
        let part = self.screen.part.borrow();
        f.set_part(region_text(part.region).into());
        let displays = list_displays();
        let chosen = connected(&displays, &part.monitor);
        let place = displays.iter().position(|d| match chosen {
            Some(chosen) => d.id == chosen.id,
            None => part.monitor.is_empty() && d.primary,
        });
        f.set_part_display(place.map_or(-1, |i| i as i32));
    }

    fn change_part(&self, part: ScreenPart) {
        self.screen.part.replace(part);
        self.show_part();
        self.form_changed();
    }

    fn pick_part_display(&self, index: i32) {
        let displays = list_displays();
        let Some(d) = usize::try_from(index).ok().and_then(|i| displays.get(i)) else {
            return;
        };
        let known = self.screen.part.borrow().monitor.clone();
        if connected(&displays, &known).is_none_or(|c| c.id != d.id) {
            // A place on another screen means nothing here.
            self.change_part(ScreenPart {
                monitor: d.id.clone(),
                region: Region::default(),
            });
        }
    }

    fn draw_part(&mut self) {
        let part = self.screen.part.borrow().clone();
        self.draw_on(Purpose::Source, &part.monitor, part.region);
    }

    /// Where only the desktop may show the screen. True when it was asked.
    pub(super) fn ask_for_a_picture(&mut self, purpose: Purpose, region: Region) -> bool {
        if !shared_by_the_desktop() || purpose == Purpose::Second {
            return false;
        }
        self.screen.waits = Some((purpose, region));
        let anew = purpose == Purpose::Once;
        self.send(Command::LookAtScreen { anew });
        true
    }

    pub(super) fn screen_seen(&mut self, seen: Result<Arc<Vec<u8>>, String>) {
        let Some((purpose, region)) = self.screen.waits.take() else {
            return;
        };
        let picture = seen.and_then(|png| pixels(&png).ok_or_else(|| "damaged picture".into()));
        let opened = picture.and_then(|p| {
            // Nobody says which monitor it is; its pixels are all that matters.
            let display = DisplayInfo {
                index: 0,
                name: String::new(),
                title: String::new(),
                id: String::new(),
                handle: 0,
                x: 0,
                y: 0,
                width: p.width(),
                height: p.height(),
                primary: true,
                ..DisplayInfo::default()
            };
            region::open(&display, p, region, |t| self.paint_window(t))
        });
        self.picking_opened(opened, purpose, String::new(), false);
    }

    pub(super) fn region_drawn(&mut self, purpose: Purpose, monitor: String, picked: Picked) {
        let Picked::Region(region) = picked else {
            return;
        };
        match purpose {
            Purpose::Second => self.second_drawn(region),
            Purpose::Source => self.change_part(ScreenPart { monitor, region }),
            Purpose::Once => self.record_part(ScreenPart { monitor, region }),
        }
    }
}

/// What still has to be chosen before the settings can be saved.
pub fn missing(s: &CaptureSettings) -> Option<&'static str> {
    let open = s.target == TargetMode::Region && !s.part.is_complete();
    open.then(|| tr!("Draw the part of the screen that is to be recorded first."))
}

pub fn why_not(why: &str) -> String {
    tr!(
        "The screen cannot be shown: {why}",
        why = text::translate(why)
    )
}

pub fn connect(ui: &MainWindow) {
    let app = ui.global::<App>();
    app.on_look_at_screens(|| with(|g| g.show_screens(true)));
    app.on_record_screen(|id: SharedString| with(|g| g.record_screen(&id)));
    let f = ui.global::<Form>();
    f.on_pick_part_display(|i| with(|g| g.pick_part_display(i)));
    f.on_draw_part(|| with(Gui::draw_part));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(index: u32, id: &str, title: &str) -> DisplayInfo {
        DisplayInfo {
            index,
            name: String::new(),
            title: title.into(),
            id: id.into(),
            handle: u64::from(index) + 1,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            primary: index == 0,
            ..DisplayInfo::default()
        }
    }

    #[test]
    fn the_menu_names_monitors_only_when_there_are_more() {
        let mut last = ScreenPart::default();
        let ids = |displays: &[DisplayInfo], last: &ScreenPart| -> Vec<String> {
            choices(displays, last).into_iter().map(|c| c.0).collect()
        };
        let one = [display(0, "A#1", "DELL")];
        assert_eq!(ids(&one, &last), [WHOLE, PART]);
        assert_eq!(ids(&[], &last), [WHOLE, PART]);
        let two = [display(0, "A#1", "DELL"), display(1, "A#2", "DELL")];
        let all = ["screen:A#1", "screen:A#2", "part:A#1", "part:A#2"];
        assert_eq!(ids(&two, &last), all);
        let text = &choices(&two, &last)[1].1;
        assert_eq!(text, "Record the screen: DELL (2)");

        last.monitor = "A#2".into();
        (last.region.width, last.region.height) = (800, 600);
        let again = choices(&two, &last).pop().unwrap();
        assert_eq!(again.0, LAST);
        assert_eq!(again.1, "Record the same part again: 800×600");
        // Not on a monitor that is away.
        last.monitor = "B#1".into();
        assert_eq!(ids(&two, &last), all);
    }
}
