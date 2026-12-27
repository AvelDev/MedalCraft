//! Ways out of the library besides the clipboard and dragging: the sound alone, and the share
//! window of the system with the same files as for a drag.
use super::{App, Command, Gui, MainWindow, drag::Pull, lang::tr, save_as, tray, with};
use medalcraft_core::share::ShareWindow;
use slint::ComponentHandle;
use std::{path::PathBuf, rc::Rc, time::Duration};

pub fn sound_dialog(id: String, name: String) {
    let kind = (tr!("Sound"), "mp3");
    save_as(tr!("Save the sound"), kind, &name, |path| {
        Command::SaveSound { id, path }
    });
}

/// The window has its entries in the menus only when this is there.
pub fn share_window(ui: &MainWindow) -> Option<Rc<dyn ShareWindow>> {
    // It would come up in front of the person at the computer.
    let trial = std::env::var_os("MEDALCRAFT_TEST_CLIPBOARD").is_some();
    let window = medalcraft_platform::share::window().filter(|_| !trial);
    ui.global::<App>().set_can_share(window.is_some());
    window
}

impl Gui {
    pub(super) fn ask_to_share(&mut self, id: &str) {
        let card = self.card(id).filter(|_| self.sharing.is_some());
        if let Some(card) = card {
            self.pull = Pull::Share(card.title);
            self.send(Command::PrepareDrag(vec![card.id]));
        }
    }

    pub(super) fn share_files(&self, title: String, files: Vec<PathBuf>) {
        // Making them took a while, and the user closed the window.
        let (Some(sharing), false) = (self.sharing.clone(), self.hidden) else {
            return;
        };
        let ui = self.ui.as_weak();
        // Outside of `with`: the system may call back at once.
        slint::Timer::single_shot(Duration::ZERO, move || {
            let window = ui.upgrade().and_then(|ui| tray::native(ui.window()));
            let Some(window) = window else { return };
            if let Err(e) = sharing.show(window, &title, &files) {
                tracing::warn!(error = %e, "no share window");
                with(|g| g.toast("error", tr!("The share window did not open."), None));
            }
        });
    }
}
