//! Dragging clips out of the window into a chat, a browser or a folder. The files that go are
//! the same as when a clip is copied, so an edited one has to be made first.
use super::{ComponentHandle, Gui, Lib, MainWindow, lang::tr, with};
use medalcraft_engine::Command;
use std::{path::PathBuf, time::Duration};

/// Logical pixels: more than a hand moves during a click.
const FAR: f32 = 8.0;

/// One press of the button on a clip.
#[derive(Debug, Default, PartialEq, Eq)]
pub enum Pull {
    #[default]
    None,
    /// The files were asked for and the button is still down.
    Waiting,
    /// The button went up before the files were ready.
    TooLate,
    /// No drag: the files are for the share window, with this title.
    Share(String),
}

/// `tolerance` is what the system takes for a click, in physical pixels.
fn is_far((dx, dy): (f32, f32), tolerance: (i32, i32), scale: f32) -> bool {
    let limit = |system: i32| FAR.max(system as f32 / scale.max(0.1));
    dx.abs() > limit(tolerance.0) || dy.abs() > limit(tolerance.1)
}

impl Gui {
    /// The picture of a clip was moved this far with the button down. True when that is a drag,
    /// so that no click follows.
    fn pulled(&mut self, id: &str, by: (f32, f32)) -> bool {
        #[cfg(all(target_os = "windows", feature = "windows-native"))]
        let tolerance = medalcraft_platform::windows::drag::tolerance();
        #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
        let tolerance = (0, 0);
        if !is_far(by, tolerance, self.ui.window().scale_factor()) || !self.can_drag() {
            return false;
        }
        let ids = self.pulled_clips(id);
        if ids.is_empty() {
            return false;
        }
        self.pull = Pull::Waiting;
        self.send(Command::PrepareDrag(ids));
        true
    }

    /// All the selected ones when it is one of them.
    fn pulled_clips(&self, id: &str) -> Vec<String> {
        if self.selected.contains(id) {
            let shown = self.shown.iter().filter(|c| self.selected.contains(&c.id));
            return shown.map(|c| c.id.clone()).collect();
        }
        // The other picture of a clip goes along, whichever is on the screen.
        self.card(id).map(|c| c.id).into_iter().collect()
    }

    fn let_go(&mut self) {
        if self.pull == Pull::Waiting {
            self.pull = Pull::TooLate;
        }
    }

    pub(super) fn drag_takes_time(&mut self) {
        let text = match self.pull {
            Pull::Share(_) => tr!("Preparing the file. The share window opens by itself."),
            _ => tr!("Preparing the file. You can drag it in a moment."),
        };
        self.toast("info", text, None);
    }

    pub(super) fn drag_ready(&mut self, files: Vec<PathBuf>) {
        match std::mem::take(&mut self.pull) {
            Pull::Waiting => {
                let ui = self.ui.as_weak();
                // The drag has its own loop of messages, so nothing may be borrowed then.
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = ui.upgrade() {
                        carry(&ui, files);
                    }
                });
            }
            Pull::TooLate => self.toast("ok", tr!("The file is ready to be dragged."), None),
            Pull::Share(title) => self.share_files(title, files),
            Pull::None => {}
        }
    }

    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    fn can_drag(&mut self) -> bool {
        // Not from under the hand of the person at the computer.
        std::env::var_os("MEDALCRAFT_TEST_CLIPBOARD").is_none()
    }

    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    fn can_drag(&mut self) -> bool {
        self.window_clipboard().is_some()
    }

    #[cfg(not(any(
        all(target_os = "windows", feature = "windows-native"),
        all(target_os = "linux", feature = "linux-native")
    )))]
    fn can_drag(&mut self) -> bool {
        false
    }
}

#[cfg_attr(
    not(any(
        all(target_os = "windows", feature = "windows-native"),
        all(target_os = "linux", feature = "linux-native")
    )),
    allow(unused_variables)
)]
fn carry(ui: &MainWindow, files: Vec<PathBuf>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    let Ok(handle) = handle.window_handle() else {
        return;
    };
    tracing::debug!(files = files.len(), "drag");
    match handle.as_raw() {
        #[cfg(all(target_os = "windows", feature = "windows-native"))]
        RawWindowHandle::Win32(window) => {
            let done = medalcraft_platform::windows::drag::drag(window.hwnd.get(), &files);
            match done {
                Ok(taken) => tracing::debug!(taken, "drag ended"),
                Err(e) => tracing::warn!(error = %e, "no drag"),
            }
        }
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        RawWindowHandle::Wayland(window) => with(|g| {
            let clipboard = g.window_clipboard();
            // SAFETY: the surface of the main window, which is open now.
            let begun =
                clipboard.is_some_and(|c| unsafe { c.drag(window.surface.as_ptr(), files) });
            tracing::debug!(begun, "drag");
        }),
        _ => {}
    }
    // The end of the press went elsewhere: without this the card stays pressed.
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerExited);
}

pub fn connect(ui: &MainWindow) {
    let lib = ui.global::<Lib>();
    lib.on_pulled(|id, dx, dy| {
        let mut away = false;
        with(|g| away = g.pulled(&id, (dx, dy)));
        away
    });
    lib.on_let_go(|| with(Gui::let_go));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{App, ClipItem, ClipRow, Player, model, offscreen::Offscreen};
    use slint::platform::{
        PointerEventButton,
        WindowEvent::{PointerMoved, PointerPressed, PointerReleased},
    };
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_shaking_hand_is_not_a_drag() {
        for (by, tolerance, scale, far) in [
            ((0.0, 0.0), (4, 4), 1.0, false),
            ((8.0, -8.0), (4, 4), 1.0, false),
            ((8.5, 0.0), (4, 4), 1.0, true),
            ((0.0, -9.0), (4, 4), 1.0, true),
            // The system may want more, in its own pixels.
            ((12.0, 0.0), (30, 4), 2.0, false),
            ((16.0, 0.0), (30, 4), 2.0, true),
            ((0.0, 9.0), (30, 4), 2.0, true),
        ] {
            assert_eq!(is_far(by, tolerance, scale), far, "{by:?}");
        }
    }

    /// A card, a line of the list and the player: a click is a click, a drag is only a drag and
    /// is offered once, also when the button goes up over the same clip.
    #[test]
    fn a_drag_is_not_a_click() {
        let o = Offscreen::new(1280, 800);
        let (app, lib) = (o.ui.global::<App>(), o.ui.global::<Lib>());
        let heard: Rc<RefCell<Vec<String>>> = Rc::default();
        let note = |what: &'static str| {
            let heard = Rc::clone(&heard);
            move |id: &str| heard.borrow_mut().push(format!("{what} {id}"))
        };
        let (acted, pulled, ended) = (note("act"), note("pull"), note("end"));
        app.on_act(move |action, id| acted(&format!("{action} {id}")));
        lib.on_pulled(move |id, dx, dy| {
            let far = is_far((dx, dy), (4, 4), 1.0);
            if far {
                pulled(&id);
            }
            far
        });
        lib.on_let_go(move || ended(""));
        let toggled = note("toggle");
        o.ui.global::<Player>().on_toggle(move || toggled(""));
        let clip = |trashed| ClipItem {
            id: "a".into(),
            title: "A clip".into(),
            kind: "clip".into(),
            trashed,
            progress: -1.0,
            ..ClipItem::default()
        };
        let show = |trashed| {
            let cells = model(vec![clip(trashed)]);
            lib.set_rows(model(vec![ClipRow {
                headed: false,
                cells,
            }]));
            o.press_nothing();
        };
        let pull = |x: f32, y: f32, far: f32| {
            heard.borrow_mut().clear();
            let window = o.ui.window();
            let at = |by: f32| slint::LogicalPosition::new(x + by, y);
            let button = PointerEventButton::Left;
            window.dispatch_event(PointerMoved { position: at(0.0) });
            window.dispatch_event(PointerPressed {
                position: at(0.0),
                button,
            });
            for step in 1..=10 {
                let position = at(far * step as f32 / 10.0);
                window.dispatch_event(PointerMoved { position });
            }
            window.dispatch_event(PointerReleased {
                position: at(far),
                button,
            });
            o.press_nothing();
            let all = heard.borrow();
            let ends = all.iter().filter(|h| h.starts_with("end")).count();
            assert!(ends > 0, "the end of the press is told");
            let rest = all.iter().filter(|h| !h.starts_with("end"));
            rest.map(|h| h.trim().to_owned()).collect::<Vec<_>>()
        };
        lib.set_loading(false);
        lib.set_found(1);
        app.set_view("library".into());
        for as_list in [false, true] {
            lib.set_as_list(as_list);
            show(false);
            // The middle of the first picture or line.
            let (x, y) = if as_list {
                (560.0, 185.0)
            } else {
                (400.0, 230.0)
            };
            assert_eq!(pull(x, y, 0.0), ["act open a"], "list: {as_list}");
            assert_eq!(pull(x, y, 6.0), ["act open a"], "a shaking hand");
            assert_eq!(pull(x, y, 60.0), ["pull a"]);
            assert_eq!(pull(x, y, 0.0), ["act open a"], "and then as before");
            show(true);
            assert_eq!(pull(x, y, 60.0), ["act restore a"], "not from the trash");
        }
        o.ui.global::<Player>().set_clip(clip(false));
        app.set_view("clip".into());
        o.press_nothing();
        assert_eq!(pull(500.0, 300.0, 0.0), ["toggle"]);
        assert_eq!(pull(500.0, 300.0, 60.0), ["pull a"]);
    }
}
