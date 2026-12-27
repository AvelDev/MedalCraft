//! Settings of the second picture: what is recorded next to the game, for every game or for
//! one of them. The choices wait here until the form is saved, like the rest of it.
use super::{
    App, Form, Gui, MainWindow, MonitorItem,
    lang::tr,
    model, post,
    region::{self, Picked},
    screen, text, with,
};
use medalcraft_capture::screenshot::preview;
use medalcraft_core::{
    config::{Region, SecondChoice, SecondGame, SecondSettings, SecondSource, TargetMode},
    session::is_wayland,
    video::{CaptureTarget, Monitor, Picture, PixelFormat, Screens},
};
use medalcraft_engine::{EngineStatus, SecondStatus, same_monitor};
use medalcraft_platform::{
    displays::{DisplayInfo, duplicated, list_displays},
    screens::SystemScreens,
};
use medalcraft_runtime::{locate_ffmpeg, look_at_monitor};
use slint::{ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::{cell::RefCell, collections::HashMap, time::Duration};

/// Pictures on the tiles of the monitors.
const PREVIEW: (u32, u32) = (480, 270);
/// How long a window needs to leave the screen after it was minimized.
const LEAVING: Duration = Duration::from_millis(400);
const SOURCES: [SecondSource; 4] = [
    SecondSource::Off,
    SecondSource::Monitor,
    SecondSource::Window,
    SecondSource::Region,
];

/// What the form shows and has not saved yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub choice: SecondChoice,
    pub games: Vec<SecondGame>,
    /// The game whose own choice is shown; `None` = the one for every game.
    pub scope: Option<usize>,
}

impl Draft {
    fn of(settings: &SecondSettings) -> Self {
        Self {
            choice: settings.choice.clone(),
            games: settings.games.clone(),
            scope: None,
        }
    }

    fn shown(&self) -> &SecondChoice {
        let own = self.scope.and_then(|i| self.games.get(i));
        own.map_or(&self.choice, |g| &g.choice)
    }

    fn shown_mut(&mut self) -> &mut SecondChoice {
        match self.scope.and_then(|i| self.games.get_mut(i)) {
            Some(game) => &mut game.choice,
            None => &mut self.choice,
        }
    }

    /// Starts from the choice for every game.
    fn add_game(&mut self, file: &str) {
        let mut settings = SecondSettings {
            games: std::mem::take(&mut self.games),
            ..SecondSettings::default()
        };
        settings.set_game(file, Some(self.choice.clone()));
        self.games = settings.games;
        self.scope = self.games.len().checked_sub(1);
    }

    fn remove_game(&mut self) {
        if let Some(i) = self.scope.take().filter(|i| *i < self.games.len()) {
            self.games.remove(i);
        }
    }

    fn is_used(&self) -> bool {
        let mut all = self.games.iter().map(|g| &g.choice).chain([&self.choice]);
        all.any(|c| c.source != SecondSource::Off)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Second,
    /// The usual source of the picture, in the settings.
    Source,
    /// One recording that starts at once.
    Once,
}

#[derive(Default)]
pub struct Second {
    pub draft: RefCell<Draft>,
    /// Pictures of the monitors by their identity.
    previews: RefCell<HashMap<String, Image>>,
    pub picking: Option<region::Picking>,
    /// What the drawn part is for, and the monitor it is on.
    pub picked_for: (Purpose, String),
}

/// What still has to be chosen before the settings can be saved.
pub fn missing(s: &SecondSettings) -> Option<&'static str> {
    let mut all = std::iter::once(&s.choice).chain(s.games.iter().map(|g| &g.choice));
    let open = all.find(|c| !c.is_complete())?;
    Some(match open.source {
        SecondSource::Window => tr!("Choose the program for the second screen first."),
        SecondSource::Region if !open.monitor.is_empty() => {
            tr!("Draw the part of the screen that is to be recorded first.")
        }
        _ => tr!("Choose the monitor for the second screen first."),
    })
}

/// The game is usually on the main one, so another is a better guess.
fn guess(displays: &[DisplayInfo]) -> Option<&DisplayInfo> {
    let other = displays.iter().find(|d| !d.primary);
    other.or_else(|| displays.first())
}

/// Identity of a monitor that the game is probably not on. `None` when there is only one.
pub fn other_monitor() -> Option<String> {
    let displays = list_displays();
    let other = displays.iter().find(|d| !d.primary)?;
    Some(other.id.clone())
}

fn monitor(d: &DisplayInfo) -> Monitor {
    Monitor {
        id: d.id.clone(),
        handle: d.handle,
        area: d.area(),
    }
}

/// The connected monitor that a saved identity means.
pub fn connected<'a>(displays: &'a [DisplayInfo], id: &str) -> Option<&'a DisplayInfo> {
    let monitors: Vec<Monitor> = displays.iter().map(monitor).collect();
    let found = same_monitor(&monitors, id)?;
    displays.iter().find(|d| d.id == found.id)
}

pub fn name(d: &DisplayInfo) -> String {
    let title = d.title.trim();
    if title.is_empty() {
        tr!("Monitor {number}", number = d.index + 1)
    } else {
        title.to_owned()
    }
}

fn detail(d: &DisplayInfo) -> String {
    let size = format!("{}×{}", d.width, d.height);
    if d.primary {
        tr!("{display}, main", display = size)
    } else {
        size
    }
}

pub fn region_text(r: Region) -> String {
    if r.width == 0 || r.height == 0 {
        return String::new();
    }
    tr!(
        "{size} pixels, {left} from the left and {top} from the top",
        size = format!("{}×{}", r.width, r.height),
        left = r.x,
        top = r.y
    )
}

/// Trials with the test picture must not show the real screens either.
fn source(d: &DisplayInfo, trial: bool) -> CaptureTarget {
    if trial {
        return CaptureTarget::SecondPattern;
    }
    CaptureTarget::Monitor {
        handle: d.handle,
        area: d.area(),
        part: None,
    }
}

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

pub fn pixels(png: &[u8]) -> Option<Pixels> {
    let picture = image::load_from_memory(png).ok()?.into_rgba8();
    let (w, h) = picture.dimensions();
    Some(Pixels::clone_from_slice(picture.as_raw(), w, h))
}

fn shared_pixels(picture: &Picture) -> Pixels {
    let mut data = picture.data.as_ref().clone();
    for p in data.as_chunks_mut::<4>().0 {
        if picture.format == PixelFormat::Bgrx {
            p.swap(0, 2);
        }
        p[3] = 255;
    }
    Pixels::clone_from_slice(&data, picture.width, picture.height)
}

impl Gui {
    pub(super) fn load_second(&self) {
        self.second.draft.replace(Draft::of(&self.settings.second));
        self.show_second();
    }

    fn change_second(&self, change: impl FnOnce(&mut Draft)) {
        change(&mut self.second.draft.borrow_mut());
        self.show_second();
        self.form_changed();
    }

    /// The part of the form about the second picture, as it is now.
    pub(super) fn show_second(&self) {
        let f = self.ui.global::<Form>();
        let draft = self.second.draft.borrow();
        let choice = draft.shown();
        let displays = list_displays();
        let place = SOURCES.iter().position(|s| *s == choice.source);
        f.set_second_source(place.unwrap_or(0) as i32);
        f.set_second_program(choice.program.as_str().into());
        f.set_second_region(region_text(choice.region).into());
        f.set_second_used(draft.is_used());
        let unsupported = SystemScreens.unsupported().is_some();
        f.set_second_unsupported(if unsupported {
            tr!("Under Wayland the system does not let the app record a second screen. It works in an X11 session.").into()
        } else {
            SharedString::default()
        });
        // The list resets the choice, so the choice comes after it.
        let (names, files) = self.scopes(&draft.games);
        f.set_second_scopes(model(names));
        f.set_second_scope_files(model(files));
        f.set_second_scope(draft.scope.map_or(0, |i| i as i32 + 1));

        let previews = self.second.previews.borrow();
        let chosen = connected(&displays, &choice.monitor);
        let mut items: Vec<MonitorItem> = displays
            .iter()
            .map(|d| MonitorItem {
                id: d.id.as_str().into(),
                name: name(d).into(),
                detail: detail(d).into(),
                picture: previews.get(&d.id).cloned().unwrap_or_default(),
                has_picture: previews.contains_key(&d.id),
                selected: chosen.is_some_and(|c| c.id == d.id),
                connected: true,
            })
            .collect();
        if chosen.is_none() && !choice.monitor.is_empty() {
            items.push(MonitorItem {
                id: choice.monitor.as_str().into(),
                name: tr!("The chosen monitor").into(),
                detail: tr!("Not connected").into(),
                selected: true,
                ..MonitorItem::default()
            });
        }
        // The same tiles stay, because one of them may have the focus.
        let old = f.get_second_monitors();
        let same = old.row_count() == items.len()
            && old.iter().zip(&items).all(|(old, new)| old.id == new.id);
        if same {
            for (i, item) in items.into_iter().enumerate() {
                old.set_row_data(i, item);
            }
        } else {
            f.set_second_monitors(model(items));
        }
        self.show_friends(choice.source, &choice.program);
        self.show_second_status(&self.status);
    }

    /// Names for the list and their programs. Programs of one game keep their names apart.
    fn scopes(&self, games: &[SecondGame]) -> (Vec<SharedString>, Vec<SharedString>) {
        let known: Vec<String> = games.iter().map(|g| self.name_of(&g.game)).collect();
        let mut names = vec![SharedString::from(tr!("Every game"))];
        let mut files = vec![SharedString::default()];
        for (game, name) in games.iter().zip(&known) {
            let alone = known.iter().filter(|n| *n == name).count() == 1;
            names.push(match alone {
                true => name.into(),
                false => slint::format!("{name} ({})", game.game),
            });
            files.push(game.game.as_str().into());
        }
        (names, files)
    }

    /// The engine has learned the name of a game.
    pub(super) fn name_second_scopes(&self) {
        let f = self.ui.global::<Form>();
        let (names, _) = self.scopes(&self.second.draft.borrow().games);
        let list = f.get_second_scopes();
        for (i, name) in names.into_iter().enumerate() {
            if list.row_data(i).is_some_and(|old| old != name) {
                list.set_row_data(i, name);
            }
        }
    }

    pub(super) fn show_second_status(&self, s: &EngineStatus) {
        let (text, missing) = text::second(&s.second);
        let app = self.ui.global::<App>();
        app.set_second(text.as_str().into());
        app.set_second_missing(missing);
        let f = self.ui.global::<Form>();
        f.set_second_problem(missing);
        // Off while something is chosen: there is no game yet.
        let waits = s.second == SecondStatus::Off && self.settings.second.is_used();
        f.set_second_status(if waits {
            let mut text = tr!("Waits for the recording of a game.").to_owned();
            if is_wayland() {
                text.push(' ');
                text.push_str(tr!(
                    "Your desktop will ask what to share. Choose the same there."
                ));
            }
            text.into()
        } else {
            text.into()
        });
    }

    /// Pictures of the monitors for the tiles. They stay in the memory of the window.
    fn take_previews(&self) {
        let wanted = self.second.draft.borrow().shown().source;
        if !matches!(wanted, SecondSource::Monitor | SecondSource::Region)
            || SystemScreens.unsupported().is_some()
            // The desktop would ask about every monitor.
            || is_wayland()
        {
            return;
        }
        let Ok(ffmpeg) = locate_ffmpeg(&self.settings) else {
            return;
        };
        let trial = self.settings.capture.target == TargetMode::TestPattern;
        std::thread::spawn(move || {
            for d in list_displays() {
                let target = source(&d, trial);
                let picture = preview(&ffmpeg, &target, duplicated(&target), PREVIEW);
                match picture.map(|data| pixels(&data)) {
                    Ok(Some(picture)) => post(move |g| {
                        let image = Image::from_rgba8(picture);
                        g.second.previews.borrow_mut().insert(d.id, image);
                        g.show_second();
                    }),
                    Ok(None) => {}
                    Err(e) => tracing::warn!(error = %e, "no preview of a monitor"),
                }
            }
        });
    }

    /// The screens of the user do not stay in the memory longer than the settings are open.
    pub(super) fn forget_previews(&self) {
        self.second.previews.borrow_mut().clear();
    }

    fn pick_source(&mut self, index: i32) {
        let Some(source) = usize::try_from(index).ok().and_then(|i| SOURCES.get(i)) else {
            return;
        };
        self.change_second(|draft| {
            let choice = draft.shown_mut();
            choice.source = *source;
            let monitor = matches!(source, SecondSource::Monitor | SecondSource::Region);
            if monitor && choice.monitor.is_empty() {
                choice.monitor = guess(&list_displays()).map_or(String::new(), |d| d.id.clone());
            }
        });
        self.take_previews();
    }

    fn pick_monitor(&mut self, id: &str) {
        self.change_second(|draft| {
            let choice = draft.shown_mut();
            if choice.monitor != id {
                // A place on another screen means nothing here.
                choice.region = Region::default();
                choice.monitor = id.into();
            }
        });
    }

    pub(super) fn record_program(&self, program: &str) {
        self.change_second(|draft| {
            let choice = draft.shown_mut();
            (choice.source, choice.program) = (SecondSource::Window, program.into());
        });
    }

    fn close_programs(&self) {
        self.ui.global::<Form>().set_programs_state("idle".into());
        self.ui.invoke_take_focus();
    }

    fn draw_region(&mut self) {
        let choice = self.second.draft.borrow().shown().clone();
        if choice.monitor.is_empty() {
            self.toast("error", tr!("This monitor is not connected."), None);
            return;
        }
        self.draw_on(Purpose::Second, &choice.monitor, choice.region);
    }

    /// The monitor in full size, to draw a rectangle on it. Empty `monitor` = the main one.
    pub(super) fn draw_on(&mut self, purpose: Purpose, monitor: &str, region: Region) {
        if self.second.picking.is_some() || self.ask_for_a_picture(purpose, region) {
            return;
        }
        let displays = list_displays();
        let main = || displays.iter().find(|d| d.primary && monitor.is_empty());
        let Some(display) = connected(&displays, monitor).or_else(main).cloned() else {
            self.toast("error", tr!("This monitor is not connected."), None);
            return;
        };
        let ffmpeg = match locate_ffmpeg(&self.settings) {
            Ok(f) => f,
            Err(e) => return self.problem(&text::translate(&e.to_string())),
        };
        let trial = self.settings.capture.target == TargetMode::TestPattern;
        if is_wayland() && !trial {
            return self.draw_on_shared(purpose, display, region);
        }
        // The own window would cover what the user wants to mark.
        let window = self.ui.window();
        let hidden =
            !self.hidden && region::overlaps(window.position(), window.size(), display.area());
        if hidden {
            window.set_minimized(true);
        }
        std::thread::spawn(move || {
            if hidden {
                std::thread::sleep(LEAVING);
            }
            let target = source(&display, trial);
            let picture = preview(&ffmpeg, &target, duplicated(&target), (0, 0));
            post(move |g| {
                let opened = match picture.map(|data| pixels(&data)) {
                    Ok(Some(p)) => region::open(&display, p, region, |t| g.paint_window(t)),
                    Ok(None) => Err("damaged picture".into()),
                    Err(e) => Err(e.to_string()),
                };
                g.picking_opened(opened, purpose, display.id, hidden);
            });
        });
    }

    pub(super) fn picking_opened(
        &mut self,
        opened: Result<region::Picking, String>,
        purpose: Purpose,
        monitor: String,
        hidden: bool,
    ) {
        match opened {
            Ok(mut picking) => {
                picking.hidden = hidden;
                self.second.picking = Some(picking);
                self.second.picked_for = (purpose, monitor);
            }
            Err(e) => {
                if hidden {
                    self.ui.window().set_minimized(false);
                }
                self.problem(&screen::why_not(&e));
            }
        }
    }

    /// Our window stays: it would not come back by itself.
    fn draw_on_shared(&self, purpose: Purpose, display: DisplayInfo, region: Region) {
        let config = self.config_path.clone();
        self.runtime.spawn(async move {
            let picture = look_at_monitor(&config, &display).await;
            let picture = picture.map(|p| shared_pixels(&p));
            post(move |g| {
                let monitor = display.id.clone();
                let opened = match picture {
                    Ok(p) => {
                        let mut display = display;
                        (display.width, display.height) = (p.width(), p.height());
                        region::open(&display, p, region, |t| g.paint_window(t))
                    }
                    Err(e) => Err(e.to_string()),
                };
                g.picking_opened(opened, purpose, monitor, false);
            });
        });
    }

    pub(super) fn region_picked(&mut self, picked: Picked) {
        let Some(picking) = self.second.picking.take() else {
            return;
        };
        let hidden = picking.hidden;
        drop(picking);
        let (purpose, monitor) = std::mem::take(&mut self.second.picked_for);
        // Back again it would cover what is recorded now.
        let records = purpose == Purpose::Once && picked != Picked::Nothing;
        if hidden && !records {
            self.ui.window().set_minimized(false);
        }
        self.region_drawn(purpose, monitor, picked);
        if !records {
            self.ui.invoke_take_focus();
        }
    }

    pub(super) fn second_drawn(&self, region: Region) {
        self.change_second(|draft| draft.shown_mut().region = region);
    }
}

pub fn connect(ui: &MainWindow) {
    let f = ui.global::<Form>();
    // Called while the section is being made.
    f.on_second_opened(|| {
        slint::Timer::single_shot(Duration::ZERO, || {
            with(|g| {
                g.show_second();
                g.take_previews();
            });
        });
    });
    f.on_pick_second_source(|i| with(|g| g.pick_source(i)));
    f.on_pick_second_monitor(|id| with(|g| g.pick_monitor(&id)));
    f.on_pick_second_program(|file| {
        with(|g| {
            g.change_second(|draft| draft.shown_mut().program = file.to_string());
            g.close_programs();
        });
    });
    f.on_pick_second_scope(|i| {
        with(|g| {
            g.second.draft.borrow_mut().scope = usize::try_from(i - 1).ok();
            g.show_second();
            g.take_previews();
        });
    });
    f.on_add_second_game(|file| {
        with(|g| {
            g.change_second(|draft| draft.add_game(&file));
            g.close_programs();
        });
    });
    f.on_remove_second_game(|| with(|g| g.change_second(Draft::remove_game)));
    f.on_draw_region(|| with(Gui::draw_region));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(index: u32, id: &str, primary: bool) -> DisplayInfo {
        DisplayInfo {
            index,
            name: String::new(),
            title: String::new(),
            id: id.into(),
            handle: u64::from(index) + 1,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            primary,
            ..DisplayInfo::default()
        }
    }

    #[test]
    fn a_game_has_its_own_choice_until_it_is_removed() {
        let mut draft = Draft::default();
        draft.shown_mut().source = SecondSource::Monitor;
        draft.shown_mut().monitor = "A#1".into();
        draft.add_game("Game.exe");
        assert_eq!(draft.shown().monitor, "A#1");
        draft.shown_mut().source = SecondSource::Off;
        assert_eq!(draft.choice.source, SecondSource::Monitor);
        assert!(draft.is_used());
        // The same game once more is not a second entry.
        draft.add_game("game.exe");
        assert_eq!((draft.games.len(), draft.scope), (1, Some(0)));
        draft.remove_game();
        assert_eq!((draft.games.len(), draft.scope), (0, None));
        draft.remove_game();
        assert_eq!(draft.shown().source, SecondSource::Monitor);
    }

    #[test]
    fn an_unfinished_choice_says_what_is_missing() {
        let mut s = SecondSettings::default();
        assert_eq!(missing(&s), None);
        s.choice.source = SecondSource::Window;
        assert!(missing(&s).unwrap().contains("program"));
        s.choice.program = "chat.exe".into();
        assert_eq!(missing(&s), None);
        s.choice.source = SecondSource::Region;
        assert!(missing(&s).unwrap().contains("monitor"));
        s.choice.monitor = "A#1".into();
        assert!(missing(&s).unwrap().contains("Draw"));
        s.choice = SecondChoice::default();
        let own = SecondChoice {
            source: SecondSource::Monitor,
            ..SecondChoice::default()
        };
        s.set_game("game.exe", Some(own));
        assert!(missing(&s).is_some());
    }

    #[test]
    fn the_first_guess_is_the_other_monitor() {
        let all = [display(0, "A#1", true), display(1, "B#2", false)];
        assert_eq!(guess(&all).unwrap().id, "B#2");
        assert_eq!(guess(&all[..1]).unwrap().id, "A#1");
        assert!(guess(&[]).is_none());
        assert_eq!(connected(&all, "B#9").unwrap().id, "B#2");
        assert!(connected(&all, "C#1").is_none());
        assert_eq!(name(&all[1]), "Monitor 2");
        assert_eq!(detail(&all[0]), "1920×1080, main");
    }

    #[test]
    fn a_trial_never_looks_at_the_screen() {
        let d = display(0, "A#1", true);
        assert_eq!(source(&d, true), CaptureTarget::SecondPattern);
        let real = source(&d, false);
        assert!(matches!(real, CaptureTarget::Monitor { handle: 1, .. }));
    }
}
