//! The quick settings above the game: a window of its own over the monitor of the game,
//! clear in the middle. It changes the same settings as the settings page and saves them the
//! same way, so the engine and the main window follow at once.
use super::{
    Gui, Icons, Quick, QuickPanel, T, lang, model, second, settings_io, sound::Sound, text, tr,
    tray, with,
};
use crate::form;
use medalcraft_core::{
    config::{GameAudio, SecondChoice, SecondGame, SecondSource, Settings, VoiceAudio, plain_name},
    hotkey::HotkeyAction,
    length::OFFERED,
    memory,
    video::Screens,
};
use medalcraft_engine::{Command, EngineStatus, WorkingKey, policy};
use medalcraft_platform::{
    panel::{self, Behind},
    screens::SystemScreens,
};
use slint::{
    CloseRequestResponse, ComponentHandle, PhysicalPosition, PhysicalSize, SharedString, Timer,
    TimerMode,
};
use std::time::Duration;

const RATES: [u32; 3] = [30, 60, 120];
/// A new bitrate restarts the recording, so a slider moved with the keys waits for the last one.
const SETTLED: Duration = Duration::from_millis(700);
const NOTE_TIME: Duration = Duration::from_secs(8);
const WATCH: Duration = Duration::from_millis(150);
/// The window exists only after a turn of the event loop or two.
const TRIES: u32 = 50;

/// What the switches of the panel bring back when they are switched on again.
#[derive(Default)]
pub struct Remembered {
    microphone: String,
    second: SecondChoice,
}

#[derive(Default)]
pub struct Panel {
    open: Option<Opened>,
    remembered: Remembered,
}

struct Opened {
    ui: QuickPanel,
    behind: Behind,
    /// The panel had the keyboard, so losing it means that the player went elsewhere.
    was_front: bool,
    /// The slider was moved and the change waits.
    waiting: bool,
    settle: Timer,
    note: Timer,
    _watch: Timer,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.ui.hide();
    }
}

/// The offered values with the one in use.
fn with_own(offered: &[u32], own: u32) -> Vec<u32> {
    let mut all = offered.to_vec();
    if !all.contains(&own) {
        all.push(own);
        all.sort_unstable();
    }
    all
}

fn place(list: &[u32], value: u32) -> i32 {
    list.iter().position(|v| *v == value).unwrap_or(0) as i32
}

/// The state of the controls.
#[derive(Clone, Debug, Default, PartialEq)]
struct Values {
    length: i32,
    resolution: i32,
    rate: i32,
    bitrate: i32,
    sound: i32,
    voice: bool,
    microphone: bool,
    second: bool,
    save_sound: bool,
}

/// What else decides about a change.
struct Around<'a> {
    /// Program of the running game
    game: Option<&'a str>,
    remembered: &'a Remembered,
    /// Another monitor than the main one, for a second screen that was never chosen
    other_monitor: Option<String>,
    /// The system can keep the conversation out of the track of the game.
    voice_apart: bool,
}

fn values(s: &Settings, game: Option<&str>) -> Values {
    let f = form::from_settings(s, &[], usize::MAX);
    let clip = s.clips.clip_seconds;
    Values {
        length: place(&with_own(&OFFERED, clip), clip),
        resolution: f.resolution,
        rate: place(&with_own(&RATES, s.capture.fps), s.capture.fps),
        bitrate: f.bitrate_mbps,
        sound: f.game_audio,
        voice: f.voice != 2,
        microphone: s.audio.microphone_enabled(),
        second: s.second.choice_for(game).source != SecondSource::Off,
        save_sound: s.ui.save_sound,
    }
}

/// The second screen as it was before it was switched off, or the best guess about it.
fn second_again(now: &SecondChoice, around: &Around) -> Option<SecondChoice> {
    let before = &around.remembered.second;
    if before.source != SecondSource::Off && before.is_complete() {
        return Some(before.clone());
    }
    let of = |source| SecondChoice {
        source,
        ..now.clone()
    };
    // What was chosen once stays in the file, only without the source.
    let order = if now.monitor.is_empty() {
        [
            SecondSource::Window,
            SecondSource::Region,
            SecondSource::Monitor,
        ]
    } else {
        [
            SecondSource::Region,
            SecondSource::Monitor,
            SecondSource::Window,
        ]
    };
    let known = order.map(of).into_iter().find(SecondChoice::is_complete);
    known.or_else(|| {
        Some(SecondChoice {
            source: SecondSource::Monitor,
            monitor: around.other_monitor.clone()?,
            ..SecondChoice::default()
        })
    })
}

/// The settings after the player changed one control. The others keep their exact values from
/// the file, also those that the panel does not show exactly.
fn changed(old: &Settings, what: &str, v: &Values, around: &Around) -> Settings {
    let mut s = old.clone();
    let at = |list: &[u32], i: i32| usize::try_from(i).ok().and_then(|i| list.get(i).copied());
    match what {
        "length" => {
            let list = with_own(&OFFERED, old.clips.clip_seconds);
            s.clips.clip_seconds = at(&list, v.length).unwrap_or(old.clips.clip_seconds);
        }
        "resolution" => {
            let chosen = usize::try_from(v.resolution).ok();
            if let Some(size) = chosen.and_then(|i| form::RESOLUTIONS.get(i)) {
                (s.capture.width, s.capture.height) = *size;
            }
        }
        "rate" => {
            let list = with_own(&RATES, old.capture.fps);
            s.capture.fps = at(&list, v.rate).unwrap_or(old.capture.fps);
        }
        "bitrate" => s.capture.bitrate = v.bitrate.clamp(2, 80) as u32 * 1_000_000,
        "sound" => {
            s.audio.game_audio = match v.sound {
                0 => GameAudio::System,
                1 => GameAudio::Application,
                _ => GameAudio::Off,
            };
            // As on the settings page: the whole system comes with the conversation.
            if v.sound == 0 && old.audio.game_audio != GameAudio::System && !v.voice {
                s.audio.voice_audio = VoiceAudio::Separate;
            }
        }
        "voice" => {
            s.audio.voice_audio = match v.voice {
                false => VoiceAudio::Off,
                true if v.sound == 0 && !around.voice_apart => VoiceAudio::Together,
                true => VoiceAudio::Separate,
            };
        }
        "microphone" => {
            let before = around.remembered.microphone.as_str();
            s.audio.microphone = match (v.microphone, before) {
                (false, _) => "off",
                (true, "") => "default",
                (true, before) => before,
            }
            .into();
        }
        "second" => {
            let now = old.second.choice_for(around.game).clone();
            let new = if v.second {
                second_again(&now, around)
            } else {
                Some(SecondChoice {
                    source: SecondSource::Off,
                    ..now
                })
            };
            let own = around.game.and_then(|file| {
                let same = |g: &&mut SecondGame| plain_name(&g.game) == plain_name(file);
                s.second.games.iter_mut().find(same)
            });
            if let Some(new) = new {
                match own {
                    Some(game) => game.choice = new,
                    None => s.second.choice = new,
                }
            }
        }
        "save-sound" => s.ui.save_sound = v.save_sound,
        _ => {}
    }
    memory::make_room(&mut s, old);
    s
}

/// What is in the memory now, and how much of the wanted length that is.
fn buffer(s: &EngineStatus) -> (String, f32) {
    if !s.is_capturing() {
        return (String::new(), 0.0);
    }
    let reach = u64::from(s.settings.reach_seconds());
    let now = s.buffered.as_secs().min(reach);
    let text = format!("{} / {}", text::minutes(now), text::minutes(reach));
    (text, now as f32 / reach.max(1) as f32)
}

fn show_state(q: &Quick, s: &EngineStatus) {
    let (kind, state) = text::state(s);
    q.set_state_kind(kind.into());
    q.set_state_text(state.into());
    q.set_game(s.game.clone().unwrap_or_default().into());
    let (text, part) = buffer(s);
    q.set_buffer_text(text.into());
    q.set_buffer_fraction(part);
    q.set_capturing(s.is_capturing());
    q.set_recording(s.recording.is_some());
    let time = s.recording.as_ref().map(|r| text::minutes(r.seconds));
    q.set_recording_time(time.unwrap_or_default().into());
    let shown = |key: Option<&WorkingKey>| -> SharedString {
        key.map(|k| k.keys.as_str()).unwrap_or_default().into()
    };
    let key = |action| shown(s.key(action));
    q.set_save_key(shown(s.save_key()));
    q.set_recording_key(key(HotkeyAction::ToggleRecording));
    q.set_screenshot_key(key(HotkeyAction::TakeScreenshot));
    q.set_own_key(key(HotkeyAction::Overlay));
}

fn show_values(q: &Quick, s: &Settings, game: Option<&str>) {
    let lengths = with_own(&OFFERED, s.clips.clip_seconds);
    let lengths = lengths.iter().map(|l| text::length(*l).into());
    q.set_lengths(model(lengths.collect()));
    let rates = with_own(&RATES, s.capture.fps);
    q.set_rates(model(rates.iter().map(|r| r.to_string().into()).collect()));
    let v = values(s, game);
    let mut names: Vec<SharedString> = vec![tr!("Native").into()];
    names.extend(["720p", "1080p", "1440p", "4K"].map(SharedString::from));
    if v.resolution as usize >= names.len() {
        names.push(tr!("Custom").into());
    }
    q.set_resolutions(model(names));
    // The lists reset the choices, so the choices come after them.
    q.set_length(v.length);
    q.set_resolution(v.resolution);
    q.set_rate(v.rate);
    q.set_bitrate(v.bitrate as f32);
    q.set_sound(v.sound);
    q.set_voice(v.voice);
    q.set_microphone(v.microphone);
    q.set_second(v.second);
    q.set_save_sound(v.save_sound);
}

fn read_values(q: &Quick) -> Values {
    Values {
        length: q.get_length(),
        resolution: q.get_resolution(),
        rate: q.get_rate(),
        bitrate: q.get_bitrate().round() as i32,
        sound: q.get_sound(),
        voice: q.get_voice(),
        microphone: q.get_microphone(),
        second: q.get_second(),
        save_sound: q.get_save_sound(),
    }
}

/// Later: the window must not go in the middle of its own callback.
fn close_soon() {
    Timer::single_shot(Duration::ZERO, || with(|g| g.close_panel(true)));
}

fn act(what: &str) {
    match what {
        "save" => with(|g| g.send(Command::SaveClip { seconds: None })),
        "recording" => with(Gui::toggle_recording),
        "screenshot" => with(|g| g.send(Command::TakeScreenshot)),
        _ => Timer::single_shot(Duration::ZERO, || {
            with(|g| {
                g.close_panel(false);
                g.show_window();
            });
        }),
    }
}

/// Asks the system for the place above the game as soon as there is a window.
fn dress_soon(tries: u32) {
    Timer::single_shot(Duration::from_millis(10), move || {
        with(|g| {
            let Some(open) = &g.panel.open else { return };
            let window = tray::native(open.ui.window());
            if cfg!(windows) && window.is_none() && tries > 0 {
                return dress_soon(tries - 1);
            }
            match panel::dress(window.unwrap_or_default(), open.behind.area) {
                Ok(()) => open.ui.set_shown(true),
                Err(e) => {
                    tracing::warn!(error = %e, "no quick settings above the game");
                    g.close_panel(true);
                    g.problem(tr!(
                        "This system cannot show the quick settings over the game."
                    ));
                }
            }
        });
    });
}

impl Gui {
    pub(super) fn toggle_panel(&mut self) {
        if self.panel.open.is_some() {
            return self.close_panel(true);
        }
        if self.is_quiet() {
            self.signal_sound(Sound::Failed);
            let text = tr!("Quick settings do not open above a protected game.");
            return self.notice("info", text, "");
        }
        match self.open_panel(Behind::now()) {
            Ok(open) => {
                self.panel.open = Some(open);
                dress_soon(TRIES);
                tracing::debug!("quick settings shown");
            }
            Err(e) => tracing::warn!(error = %e, "no quick settings"),
        }
    }

    fn open_panel(&self, behind: Behind) -> Result<Opened, slint::PlatformError> {
        let ui = QuickPanel::new()?;
        self.paint_window(&ui.global::<T>());
        self.paint_icons(&ui.global::<Icons>());
        // A new component starts in the language of the system.
        lang::show();
        ui.set_moves(panel::moves());
        ui.set_solid(!panel::see_through());
        let q = ui.global::<Quick>();
        q.set_ready(self.engine.is_some());
        show_state(&q, self.latest());
        self.show_quick_values(&q);
        q.on_close(close_soon);
        q.on_act(|what| act(&what));
        q.on_change(|what| with(|g| g.quick_change(&what)));
        ui.window().on_close_requested(|| {
            close_soon();
            CloseRequestResponse::KeepWindowShown
        });
        if let Some(a) = behind.area {
            let cover = move |ui: &QuickPanel| {
                ui.window().set_position(PhysicalPosition::new(a.x, a.y));
                ui.window().set_size(PhysicalSize::new(a.width, a.height));
            };
            cover(&ui);
            // Moving to a monitor with another scale changes the size, so once more after it.
            for ms in [60, 250] {
                let weak = ui.as_weak();
                Timer::single_shot(Duration::from_millis(ms), move || {
                    if let Some(ui) = weak.upgrade() {
                        cover(&ui);
                    }
                });
            }
        } else if panel::see_through() {
            ui.window().set_fullscreen(true);
        }
        ui.show()?;
        let watch = Timer::default();
        watch.start(TimerMode::Repeated, WATCH, || with(Gui::watch_panel));
        Ok(Opened {
            ui,
            behind,
            was_front: false,
            waiting: false,
            settle: Timer::default(),
            note: Timer::default(),
            _watch: watch,
        })
    }

    /// Another window came to the front: the panel would only be in its way.
    fn watch_panel(&mut self) {
        let Some(open) = &mut self.panel.open else {
            return;
        };
        let Some(window) = tray::native(open.ui.window()) else {
            return;
        };
        match panel::is_front(window) {
            Some(true) => open.was_front = true,
            Some(false) if open.was_front => Timer::single_shot(Duration::ZERO, || {
                with(|g| g.close_panel(false));
            }),
            _ => {}
        }
    }

    /// `back`: the game gets the keyboard, unless the player has already gone elsewhere.
    pub(super) fn close_panel(&mut self, back: bool) {
        if self.panel.open.as_ref().is_some_and(|o| o.waiting) {
            self.quick_change_now("bitrate");
        }
        let Some(open) = self.panel.open.take() else {
            return;
        };
        if back {
            // Before the window goes: only the one in front may give the front away.
            open.behind.focus();
        }
        tracing::debug!(back, "quick settings closed");
    }

    /// Follows the engine while it is open.
    pub(super) fn show_in_panel(&self, s: &EngineStatus) {
        if let Some(open) = &self.panel.open {
            show_state(&open.ui.global::<Quick>(), s);
        }
    }

    /// False without a panel, so somebody else has to tell the player.
    pub(super) fn tell_in_panel(&self, text: &str, bad: bool) -> bool {
        let Some(open) = &self.panel.open else {
            return false;
        };
        let q = open.ui.global::<Quick>();
        q.set_note(text.into());
        q.set_note_bad(bad);
        let weak = open.ui.as_weak();
        open.note.start(TimerMode::SingleShot, NOTE_TIME, move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Quick>().set_note("".into());
            }
        });
        true
    }

    fn around(&self) -> Around<'_> {
        let supported = SystemScreens.unsupported().is_none();
        Around {
            game: self.latest().game_file.as_deref(),
            remembered: &self.panel.remembered,
            other_monitor: supported.then(second::other_monitor).flatten(),
            voice_apart: self.probe.as_ref().is_none_or(|p| p.voice_apart),
        }
    }

    fn show_quick_values(&self, q: &Quick) {
        let around = self.around();
        show_values(q, &self.settings, around.game);
        let now = self.settings.second.choice_for(around.game);
        let supported = SystemScreens.unsupported().is_none();
        q.set_second_ready(supported && (q.get_second() || second_again(now, &around).is_some()));
    }

    fn quick_change(&mut self, what: &str) {
        if what != "bitrate" {
            return self.quick_change_now(what);
        }
        if let Some(open) = &mut self.panel.open {
            open.waiting = true;
            open.settle.start(TimerMode::SingleShot, SETTLED, || {
                with(|g| g.quick_change_now("bitrate"));
            });
        }
    }

    fn quick_change_now(&mut self, what: &str) {
        let Some(open) = &mut self.panel.open else {
            return;
        };
        if what == "bitrate" {
            open.waiting = false;
            open.settle.stop();
        }
        let waiting = open.waiting;
        let ui = open.ui.clone_strong();
        let q = ui.global::<Quick>();
        let new = changed(&self.settings, what, &read_values(&q), &self.around());
        let (text, bad) = match self.keep_quick(what, new) {
            Ok(text) => (text, false),
            Err(text) => (text, true),
        };
        self.tell_in_panel(&text, bad);
        // Also after a failure: the controls show what is really set.
        let moved = q.get_bitrate();
        self.show_quick_values(&q);
        if waiting {
            q.set_bitrate(moved);
        }
    }

    /// The same way as the settings page: checked, written to the file, given to the engine.
    fn keep_quick(&mut self, what: &str, new: Settings) -> Result<String, String> {
        if new == self.settings {
            return Ok(String::new());
        }
        if let Some(text) = super::length::refused(&new, &self.settings, self.room()) {
            return Err(text);
        }
        let failed = |e: medalcraft_core::Error| {
            tr!("Not saved: {why}", why = text::translate(&e.to_string()))
        };
        new.validate().map_err(failed)?;
        settings_io::save(&self.config_path, &new).map_err(failed)?;
        let old = std::mem::replace(&mut self.settings, new.clone());
        if what == "microphone" && old.audio.microphone_enabled() {
            self.panel.remembered.microphone = old.audio.microphone.clone();
        }
        if what == "second" {
            let before = old.second.choice_for(self.latest().game_file.as_deref());
            if before.source != SecondSource::Off {
                self.panel.remembered.second = before.clone();
            }
        }
        let restarts = self.latest().is_capturing() && policy::capture_changed(&old, &new);
        self.send(Command::ReloadSettings(Box::new(new)));
        self.follow_quick(&old);
        Ok(if restarts {
            tr!("Saved. The recording starts again and the buffer fills from the beginning.")
        } else {
            tr!("Settings saved.")
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{look, offscreen};
    use medalcraft_core::{
        config::Region,
        look::{Mode, Skin},
    };
    use medalcraft_engine::EngineState;
    use slint::platform::{
        Key, PointerEventButton, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor},
        update_timers_and_animations,
    };
    use std::{cell::RefCell, path::Path, rc::Rc};

    fn around<'a>(remembered: &'a Remembered, game: Option<&'a str>) -> Around<'a> {
        Around {
            game,
            remembered,
            other_monitor: Some("SECOND".into()),
            voice_apart: true,
        }
    }

    /// One control moved from where the settings put it.
    fn moved(s: &Settings, what: &str, a: &Around, change: impl FnOnce(&mut Values)) -> Settings {
        let mut v = values(s, a.game);
        change(&mut v);
        let new = changed(s, what, &v, a);
        new.validate().unwrap();
        new
    }

    struct Drawn {
        window: Rc<MinimalSoftwareWindow>,
        ui: QuickPanel,
        /// What the controls and the clicks asked for
        asked: Rc<RefCell<Vec<String>>>,
    }

    impl Drawn {
        fn new(width: u32, height: u32, skin: &Skin, solid: bool) -> Self {
            let window = offscreen::bare(width, height);
            let ui = QuickPanel::new().unwrap();
            lang::show();
            ui.show().unwrap();
            window.set_size(PhysicalSize::new(width, height));
            look::paint(&ui.global::<T>(), skin, false);
            ui.set_moves(false);
            ui.set_solid(solid);
            ui.set_shown(true);
            let q = ui.global::<Quick>();
            let mut status = EngineStatus {
                state: Some(EngineState::Capturing),
                game: Some("Green Valley".into()),
                buffered: Duration::from_secs(72),
                ..EngineStatus::default()
            };
            let key = |(action, keys): (HotkeyAction, &str)| WorkingKey {
                keys: keys.into(),
                shortcut: action.into(),
                held: false,
            };
            status.keys = [
                (HotkeyAction::SaveClip, "F8"),
                (HotkeyAction::ToggleRecording, "Shift+F8"),
                (HotkeyAction::TakeScreenshot, "Ctrl+F8"),
                (HotkeyAction::Overlay, "Alt+F10"),
            ]
            .map(key)
            .to_vec();
            show_state(&q, &status);
            show_values(&q, &Settings::default(), None);
            let asked = Rc::new(RefCell::new(Vec::new()));
            let log = asked.clone();
            q.on_close(move || log.borrow_mut().push("close".into()));
            let log = asked.clone();
            q.on_act(move |what| log.borrow_mut().push(what.into()));
            let log = asked.clone();
            q.on_change(move |what| log.borrow_mut().push(what.into()));
            let me = Self { window, ui, asked };
            me.settle();
            me
        }

        fn settle(&self) {
            for _ in 0..3 {
                update_timers_and_animations();
                self.draw();
            }
        }

        fn draw(&self) -> Vec<PremultipliedRgbaColor> {
            let size = self.window.size();
            let clear = PremultipliedRgbaColor::default();
            let mut pixels = vec![clear; (size.width * size.height) as usize];
            self.window.request_redraw();
            self.window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, size.width as usize);
            });
            pixels
        }

        fn click(&self, x: f32, y: f32) -> Vec<String> {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            for event in [
                WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button },
                WindowEvent::PointerReleased { position, button },
            ] {
                self.ui.window().dispatch_event(event);
            }
            self.settle();
            self.asked.take()
        }

        fn press(&self, key: Key) -> Vec<String> {
            let text = SharedString::from(key);
            self.ui
                .window()
                .dispatch_event(WindowEvent::KeyPressed { text });
            self.settle();
            self.asked.take()
        }

        /// For people: over a game, in the folder from `MEDALCRAFT_TEST_PICTURES`.
        fn picture(&self, name: &str, game: &str, bright: bool) {
            let Some(folder) = std::env::var_os("MEDALCRAFT_TEST_PICTURES") else {
                return;
            };
            let size = self.window.size();
            let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/demo");
            let filter = image::imageops::FilterType::Triangle;
            let mut picture = image::open(demo.join(game))
                .unwrap()
                .resize_to_fill(size.width, size.height, filter)
                .into_rgb8();
            for (below, above) in picture.pixels_mut().zip(self.draw()) {
                if bright {
                    below.0 = below.0.map(|v| 175 + v / 4);
                }
                let clear = 255 - u32::from(above.alpha);
                let mix = |b: u8, a: u8| (u32::from(b) * clear / 255 + u32::from(a)).min(255) as u8;
                let [r, g, b] = below.0;
                below.0 = [mix(r, above.red), mix(g, above.green), mix(b, above.blue)];
            }
            let file = Path::new(&folder).join(format!("{name}.png"));
            picture.save(file).unwrap();
        }
    }

    #[test]
    fn the_game_is_seen_in_the_middle_and_a_click_there_goes_back_to_it() {
        let drawn = Drawn::new(1280, 720, &Skin::default(), false);
        let pixels = drawn.draw();
        let alpha = |x: usize, y: usize| pixels[y * 1280 + x].alpha;
        for (x, y) in [(640, 360), (20, 360), (300, 200), (800, 500), (2, 2)] {
            assert_eq!(alpha(x, y), 0, "{x}, {y}");
        }
        // The panels let the game through a little.
        for (x, y) in [(1244, 90), (640, 24), (640, 694)] {
            assert!(
                (200..250).contains(&alpha(x, y)),
                "{x}, {y}: {}",
                alpha(x, y)
            );
        }
        assert_eq!(drawn.click(640.0, 360.0), ["close"]);
        // Beside the controls, but on a panel
        assert!(drawn.click(960.0, 90.0).is_empty());
        assert!(drawn.click(640.0, 21.0).is_empty());
        assert_eq!(drawn.press(Key::Escape), ["close"]);
    }

    #[test]
    fn keys_reach_the_controls_and_esc_still_closes() {
        let drawn = Drawn::new(1920, 1080, &Skin::default(), false);
        let mut all = Vec::new();
        for _ in 0..24 {
            all.extend(drawn.press(Key::Tab));
            // A list opens and closes again.
            let q = drawn.ui.global::<Quick>();
            let before = read_values(&q);
            all.extend(drawn.press(Key::Return));
            if read_values(&q) == before {
                drawn.press(Key::Escape);
            }
        }
        for one in [
            "save-sound",
            "second",
            "voice",
            "microphone",
            "save",
            "open",
        ] {
            assert!(all.iter().any(|a| a == one), "{one}: {all:?}");
        }
        assert_eq!(drawn.press(Key::Escape), ["close"]);
    }

    fn larger() -> Skin {
        Skin {
            text_size: 140,
            ..Skin::default()
        }
    }

    #[test]
    fn pictures_full_hd() {
        lang::use_language("pl");
        let drawn = Drawn::new(1920, 1080, &Skin::default(), false);
        drawn.picture("panel-1920x1080-dark", "wie-02.jpg", false);
        drawn.picture("panel-1920x1080-light", "rdz-08.jpg", true);
        look::paint(&drawn.ui.global::<T>(), &larger(), false);
        drawn.settle();
        let q = drawn.ui.global::<Quick>();
        q.set_recording(true);
        q.set_recording_time("12:04".into());
        drawn.settle();
        drawn.picture("panel-1920x1080-text140-dark", "wie-02.jpg", false);
        drawn.picture("panel-1920x1080-text140-light", "rdz-08.jpg", true);
    }

    #[test]
    fn pictures_small() {
        lang::use_language("pl");
        let drawn = Drawn::new(1280, 720, &Skin::default(), false);
        drawn.picture("panel-1280x720-dark", "wie-02.jpg", false);
        drawn.picture("panel-1280x720-light", "rdz-08.jpg", true);
        let q = drawn.ui.global::<Quick>();
        q.set_note("Clip saved: Green Valley, 0:30".into());
        look::paint(&drawn.ui.global::<T>(), &larger(), false);
        drawn.settle();
        drawn.picture("panel-1280x720-text140-dark", "wie-02.jpg", false);
        drawn.picture("panel-1280x720-text140-light", "rdz-08.jpg", true);
    }

    #[test]
    fn pictures_with_long_words() {
        lang::use_language("de");
        let drawn = Drawn::new(1280, 720, &Skin::default(), false);
        drawn.picture("panel-1280x720-de", "wie-02.jpg", false);
        look::paint(&drawn.ui.global::<T>(), &larger(), false);
        drawn.settle();
        drawn.picture("panel-1280x720-text140-de", "wie-02.jpg", false);
    }

    #[test]
    fn pictures_of_the_light_look() {
        let light = Skin {
            mode: Mode::Light,
            ..Skin::default()
        };
        let drawn = Drawn::new(1280, 720, &light, false);
        drawn.picture("panel-1280x720-light-theme", "wie-02.jpg", false);
    }

    #[test]
    fn where_nothing_shows_through_the_window_is_solid() {
        let drawn = Drawn::new(420, 780, &Skin::default(), true);
        assert!(drawn.draw().iter().all(|p| p.alpha == 255));
        assert_eq!(drawn.press(Key::Escape), ["close"]);
        drawn.picture("panel-wayland-window", "wie-02.jpg", false);
    }

    #[test]
    fn a_control_changes_only_its_own_setting() {
        let nothing = Remembered::default();
        let a = around(&nothing, None);
        let mut s = Settings::default();
        // Values that the panel does not offer or does not show exactly
        s.capture.bitrate = 16_500_000;
        s.capture.fps = 144;
        s.clips.clip_seconds = 45;
        (s.capture.width, s.capture.height) = (1600, 900);
        for what in ["length", "resolution", "rate", "sound", "save-sound"] {
            assert_eq!(moved(&s, what, &a, |_| {}), s, "{what}");
        }
        let v = values(&s, None);
        assert_eq!((v.rate, v.resolution), (3, 5));

        let longer = moved(&s, "length", &a, |v| v.length += 1);
        assert_eq!(longer.clips.clip_seconds, 60);
        assert_eq!(longer.capture, s.capture);
        let slower = moved(&s, "rate", &a, |v| v.rate = 1).capture;
        assert_eq!((slower.fps, slower.bitrate), (60, 16_500_000));
        let small = moved(&s, "resolution", &a, |v| v.resolution = 1).capture;
        assert_eq!((small.width, small.height), (1280, 720));
        let better = moved(&s, "bitrate", &a, |v| v.bitrate = 30);
        assert_eq!(better.capture.bitrate, 30_000_000);
        let silent = moved(&s, "save-sound", &a, |v| v.save_sound = !v.save_sound);
        assert_ne!(silent.ui.save_sound, s.ui.save_sound);
    }

    #[test]
    fn tells_which_changes_empty_the_buffer() {
        let nothing = Remembered::default();
        let a = around(&nothing, None);
        let s = Settings::default();
        let restarts = |what: &str, change: fn(&mut Values)| {
            policy::capture_changed(&s, &moved(&s, what, &a, change))
        };
        assert!(!restarts("length", |v| v.length = 0));
        assert!(!restarts("save-sound", |v| v.save_sound = !v.save_sound));
        assert!(restarts("rate", |v| v.rate = 0));
        assert!(restarts("resolution", |v| v.resolution = 1));
        assert!(restarts("bitrate", |v| v.bitrate = 40));
        assert!(restarts("microphone", |v| v.microphone = !v.microphone));
        assert!(restarts("second", |v| v.second = true));
    }

    #[test]
    fn sounds_go_off_and_come_back_as_they_were() {
        let mut remembered = Remembered::default();
        let mut s = Settings::default();
        s.audio.microphone = "{studyjny}".into();
        let a = around(&remembered, None);
        let off = moved(&s, "microphone", &a, |v| v.microphone = false);
        assert!(!off.audio.microphone_enabled());
        let on = moved(&off, "microphone", &a, |v| v.microphone = true);
        assert_eq!(on.audio.microphone, "default");
        remembered.microphone = "{studyjny}".into();
        let mut a = around(&remembered, None);
        assert_eq!(moved(&off, "microphone", &a, |v| v.microphone = true), s);

        let mut mute = moved(&s, "sound", &a, |v| v.sound = 2);
        assert_eq!(mute.audio.game_audio, GameAudio::Off);
        mute.audio.voice_audio = VoiceAudio::Off;
        let all = moved(&mute, "sound", &a, |v| v.sound = 0);
        assert_eq!(all.audio.voice_audio, VoiceAudio::Separate);
        let silent = moved(&all, "voice", &a, |v| v.voice = false);
        assert!(!values(&silent, None).voice);
        a.voice_apart = false;
        let with_game = moved(&silent, "voice", &a, |v| v.voice = true);
        assert_eq!(with_game.audio.voice_audio, VoiceAudio::Together);
    }

    #[test]
    fn the_second_screen_comes_back_as_it_was() {
        let mut remembered = Remembered::default();
        let s = Settings::default();
        let on = |s: &Settings, a: &Around| moved(s, "second", a, |v| v.second = true);
        let off = |s: &Settings, a: &Around| moved(s, "second", a, |v| v.second = false);
        // Never chosen: the other monitor, and nothing where there is only one.
        let guessed = on(&s, &around(&remembered, None)).second.choice;
        assert_eq!(guessed.source, SecondSource::Monitor);
        assert_eq!(guessed.monitor, "SECOND");
        let mut alone = around(&remembered, None);
        alone.other_monitor = None;
        assert_eq!(on(&s, &alone), s);

        // Switched off, its choices stay in the file and are enough after a restart.
        let mut region = s.clone();
        region.second.choice = SecondChoice {
            source: SecondSource::Region,
            monitor: "ABC".into(),
            region: Region {
                x: 0,
                y: 0,
                width: 640,
                height: 480,
            },
            ..SecondChoice::default()
        };
        let without = off(&region, &around(&remembered, None));
        assert!(!without.second.is_used());
        assert_eq!(on(&without, &around(&remembered, None)), region);

        // A game with its own choice changes only that one.
        let own = SecondChoice {
            source: SecondSource::Window,
            program: "Discord.exe".into(),
            ..SecondChoice::default()
        };
        region.second.set_game("game.exe", Some(own.clone()));
        let without = off(&region, &around(&remembered, Some("Game.exe")));
        assert_eq!(without.second.choice, region.second.choice);
        assert_eq!(without.second.games[0].choice.source, SecondSource::Off);
        remembered.second = own;
        assert_eq!(on(&without, &around(&remembered, Some("game.exe"))), region);
    }
}
