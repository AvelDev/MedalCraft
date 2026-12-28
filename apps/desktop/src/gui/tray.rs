//! Life without a window: the icon in the notification area, hiding and coming back.
use super::{App, Gui, MainWindow, Place, Tray, lang::tr, settings_io, text, with};
use medalcraft_core::{config::CloseAction, library::ClipRecord};
use medalcraft_engine::{Command, EngineStatus};
use medalcraft_platform::tray;
use slint::{CloseRequestResponse, ComponentHandle, Image, SharedString};
use std::time::{Duration, Instant};

/// Longer texts would be cut by Windows without a sign of it.
const MAX_TIP: usize = 120;
const REPEAT: Duration = Duration::from_secs(300);

/// (state, text) of the icon.
fn describe(s: &EngineStatus) -> (&'static str, String) {
    let (kind, mut text) = text::state(s);
    let kind = match kind {
        "rec" | "saving" => "rec",
        "error" => "error",
        _ => "idle",
    };
    let alone = s.recording.as_ref().is_some_and(|r| r.screen);
    if let (true, Some(game), false) = (s.is_capturing(), &s.game, alone) {
        text = format!("{text}, {game}");
    }
    if s.recording.is_some() && !alone {
        text = tr!("{state}, long recording in progress", state = text);
    }
    if let Some(live) = &s.live {
        let time = text::minutes(live.seconds);
        text = format!("{}, {time}. {text}", tr!("Live"));
    }
    if let (Some(problem), "idle") = (text::hotkey_problem(s), kind) {
        return tip("error", &problem);
    }
    tip(kind, &text)
}

fn tip(kind: &'static str, text: &str) -> (&'static str, String) {
    let mut tip = format!("MedalCraft: {text}");
    if tip.chars().count() > MAX_TIP {
        tip = tip.chars().take(MAX_TIP - 1).collect::<String>() + "…";
    }
    (kind, tip)
}

/// Missing support leaves the application without an icon, so closing its window ends it.
pub fn create() -> Option<Tray> {
    let tray = Tray::new()
        .inspect_err(|e| tracing::warn!(error = %e, "no notification area icon"))
        .ok()?;
    tray.on_open(|| with(Gui::show_window));
    tray.on_save_clip(|| with(|g| g.send(Command::SaveClip { seconds: None })));
    tray.on_toggle_capture(|| with(Gui::toggle_capture));
    tray.on_toggle_recording(|| with(Gui::toggle_recording));
    tray.on_record_screen(|i| with(|g| g.record_screen_at(i)));
    tray.on_take_screenshot(|| with(|g| g.send(Command::TakeScreenshot)));
    tray.on_default_look(|| with(Gui::default_look));
    tray.on_finish(|| with(Gui::quit));
    Some(tray)
}

/// The taskbar may start later than the application. Without it the window must show up.
pub fn expect_icon(tries: u32) {
    slint::Timer::single_shot(Duration::from_secs(2), move || {
        with(|g| match tries {
            _ if !g.hidden || tray::icon_present() => {}
            0 => {
                tracing::warn!("no notification area; showing the window");
                g.show_window();
            }
            _ => expect_icon(tries - 1),
        });
    });
}

#[cfg(windows)]
pub fn native(window: &slint::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
pub fn native(_: &slint::Window) -> Option<isize> {
    None
}

pub fn to_front(window: &slint::Window) {
    #[cfg(windows)]
    if let Some(hwnd) = native(window) {
        tray::bring_to_front(hwnd);
    }
    #[cfg(not(windows))]
    let _ = window;
}

pub fn sharpen_icon(window: &slint::Window) {
    #[cfg(windows)]
    if let Some(hwnd) = native(window) {
        tray::sharpen_icon(hwnd);
    }
    #[cfg(not(windows))]
    let _ = window;
}

pub fn connect(ui: &MainWindow) {
    ui.window().on_close_requested(|| {
        with(Gui::close_requested);
        CloseRequestResponse::KeepWindowShown // hidden by `Gui` when it should be
    });
}

impl Gui {
    pub(super) fn show_in_tray(&self, s: &EngineStatus) {
        if let Some(tray) = &self.tray {
            let (kind, text) = describe(s);
            tray.set_state(kind.into());
            tray.set_text(text.into());
            tray.set_capturing(s.is_capturing());
            tray.set_recording(s.recording.is_some());
        }
    }

    pub(super) fn tray_ready(&self) {
        if let Some(tray) = &self.tray {
            tray.set_engine_ready(true);
        }
    }

    pub(super) fn tray_problem(&self, text: &str) {
        if let Some(tray) = &self.tray {
            let (kind, text) = tip("error", text);
            tray.set_state(kind.into());
            tray.set_text(text.into());
            tray.set_engine_ready(false);
        }
    }

    /// Without a window only where an icon is sure to come.
    pub(super) fn starts_hidden(&mut self) -> bool {
        self.hidden = cfg!(windows) && self.tray.is_some();
        if self.hidden {
            self.ticker.stop();
        }
        self.hidden
    }

    fn close_requested(&mut self) {
        // Without the engine there is nothing to go on with.
        if self.settings.ui.on_close == CloseAction::Quit || self.engine.is_none() {
            self.quit();
        } else if !tray::icon_present() {
            tracing::warn!("no notification area; closing the window ends the application");
            self.quit();
        } else if self.settings.ui.tray_explained || self.asks_about_tray() {
            self.close_to_tray();
        } else {
            self.ui.window().set_minimized(false);
            self.dialog("tray", Vec::new(), "", "");
        }
    }

    fn asks_about_tray(&self) -> bool {
        self.ui.global::<App>().get_dialog() == "tray"
    }

    pub(super) fn close_to_tray(&mut self) {
        if !self.settings.ui.tray_explained {
            self.settings.ui.tray_explained = true;
            if let Err(e) = settings_io::save(&self.config_path, &self.settings) {
                tracing::warn!(error = %e, "settings not saved");
            }
        }
        self.hide_window();
    }

    /// Stands in for a toast while there is no window.
    pub(super) fn notify(&mut self, kind: &str, text: &str, clip: Option<&ClipRecord>) {
        if kind != "error" && self.is_quiet() {
            return;
        }
        // A recording that cannot start is tried again and again.
        let repeated = self
            .notified
            .as_ref()
            .is_some_and(|(last, at, _)| last == text && at.elapsed() < REPEAT);
        if kind == "info" || repeated {
            return;
        }
        let id = clip.map(|c| c.id.clone()).unwrap_or_default();
        self.notified = Some((text.into(), Instant::now(), id));
        tray::notify("MedalCraft", text, kind == "error");
    }

    pub(super) fn open_notified(&mut self) {
        self.show_window();
        if let Some((_, _, clip)) = self.notified.take()
            && self.clip(&clip).is_some()
        {
            self.go(Place::new("clip", &clip));
        }
    }

    /// Releases the player and stops everything that only serves the view.
    fn hide_window(&mut self) {
        self.hidden = true;
        self.leave();
        self.keep_full_screen();
        self.reset_stage();
        self.ui
            .global::<super::Player>()
            .set_frame(Image::default());
        self.ui.global::<App>().set_dialog(SharedString::default());
        // A focused text field would keep its cursor blinking.
        self.ui.invoke_take_focus();
        self.ticker.stop();
        self.season.stand();
        if let Err(e) = self.ui.hide() {
            tracing::warn!(error = %e, "window not hidden");
        }
        self.refresh_status();
        tracing::debug!("window hidden");
    }

    pub(super) fn show_window(&mut self) {
        if std::mem::take(&mut self.hidden) {
            if let Some(status) = self.unseen.take() {
                self.apply_status(status);
            }
            self.refresh_library(); // the day may have changed
            self.enter();
            self.viewer.hold();
            self.ticker.restart();
            if let Err(e) = self.ui.show() {
                tracing::warn!(error = %e, "window not shown");
            }
            self.refresh_status();
            tracing::debug!("window shown");
            if let Some(text) = self.unsaved.take() {
                self.push_toast("error", &text, None, true);
                self.offer_retry(text);
            }
            self.offer_report();
        }
        self.ui.window().set_minimized(false);
        to_front(self.ui.window());
    }

    pub(super) fn quit(&mut self) {
        if self.asks_about_live() {
            return;
        }
        self.quit_now();
    }

    pub(super) fn quit_now(&mut self) {
        let _ = self.ui.hide();
        let _ = slint::quit_event_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::hotkey::HotkeyAction;
    use medalcraft_engine::EngineState;

    #[test]
    fn icon_tells_what_the_recorder_does() {
        let mut s = EngineStatus {
            game: Some("Hades II".into()),
            ..EngineStatus::default()
        };
        assert_eq!(
            describe(&s),
            ("idle", "MedalCraft: Waiting for a game".into())
        );
        s.state = Some(EngineState::Saving);
        assert_eq!(
            describe(&s),
            ("rec", "MedalCraft: Saving the clip, Hades II".into())
        );
        s.state = Some(EngineState::Capturing);
        s.recording = Some(medalcraft_engine::RecordingStatus {
            screen: true,
            ..Default::default()
        });
        assert_eq!(
            describe(&s),
            ("rec", "MedalCraft: Recording the screen".into())
        );
        s.recording = None;
        s.state = Some(EngineState::Faulted("x".repeat(300)));
        let (kind, text) = describe(&s);
        assert_eq!((kind, text.chars().count()), ("error", MAX_TIP));
        assert!(text.ends_with('…'));
        s.state = None;
        let e = "backend failure: hotkey Shift+F8 is taken: x";
        s.hotkey_problems = vec![(HotkeyAction::ToggleRecording, e.into())];
        let text = "MedalCraft: The shortcut Shift+F8 is used by another program.";
        assert_eq!(describe(&s), ("error", text.into()));
        s.hotkey_error = Some("busy".into());
        assert_eq!(
            describe(&s),
            (
                "error",
                "MedalCraft: The shortcut does not work: busy".into()
            )
        );
    }
}
