//! Screens shown before the application is ready for work: a missing FFmpeg.
use super::{Gui, MainWindow, Place, Welcome, post, settings_io, text, with};
use medalcraft_runtime::{check_ffmpeg, locate_ffmpeg};
use slint::ComponentHandle;
use std::path::PathBuf;

/// Lets the user pick a file and checks it; the answer comes on the UI thread.
pub fn choose_ffmpeg(done: impl FnOnce(&mut Gui, Result<PathBuf, String>) + Send + 'static) {
    let task = async {
        let dialog = rfd::AsyncFileDialog::new().set_title("Wskaż FFmpeg");
        let dialog = if cfg!(windows) {
            dialog.add_filter("FFmpeg", &["exe"])
        } else {
            dialog
        };
        let Some(file) = dialog.pick_file().await else {
            return;
        };
        let path = file.path().to_path_buf();
        std::thread::spawn(move || {
            let checked = check_ffmpeg(&path).map_err(|e| text::translate(&e.to_string()));
            post(move |g| done(g, checked.map(|()| path)));
        });
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

impl Gui {
    /// Starts the engine, or a screen with what has to be done before that.
    pub(super) fn start(&mut self) {
        if let Err(e) = locate_ffmpeg(&self.settings) {
            tracing::error!(error = %e, "no FFmpeg");
            self.ask_for_ffmpeg("");
        }
        self.start_engine();
    }

    fn ask_for_ffmpeg(&mut self, answer: &str) {
        let w = self.ui.global::<Welcome>();
        w.set_step("ffmpeg".into());
        w.set_reason(text::no_ffmpeg(&self.settings).into());
        w.set_answer(answer.into());
        self.open_welcome();
    }

    /// The only place in the history, so that nothing leads around it.
    fn open_welcome(&mut self) {
        if self.place().view != "welcome" {
            self.leave();
            self.history = vec![Place::new("welcome", "")];
            self.at = 0;
            self.enter();
        }
    }

    fn close_welcome(&mut self) {
        self.history = vec![Place::new("home", "")];
        self.at = 0;
        self.enter();
    }

    fn retry_ffmpeg(&mut self) {
        if locate_ffmpeg(&self.settings).is_err() {
            self.ask_for_ffmpeg("Sprawdzono jeszcze raz. FFmpeg nadal nie ma.");
        } else if self.start_engine() {
            self.close_welcome();
        }
    }

    fn take_ffmpeg(&mut self, chosen: Result<PathBuf, String>) {
        let mut updated = self.settings.clone();
        let saved = chosen.and_then(|path| {
            updated.ffmpeg.path = path;
            settings_io::save(&self.config_path, &updated)
                .map_err(|e| format!("Nie zapisano: {}", text::translate(&e.to_string())))
        });
        match saved {
            Ok(()) => {
                self.settings = updated;
                self.load_form();
                self.retry_ffmpeg();
            }
            Err(e) => self.ui.global::<Welcome>().set_answer(e.into()),
        }
    }
}

pub fn connect(ui: &MainWindow) {
    let w = ui.global::<Welcome>();
    w.on_pick_ffmpeg(|| choose_ffmpeg(Gui::take_ffmpeg));
    w.on_retry_ffmpeg(|| with(Gui::retry_ffmpeg));
    w.on_finish(|| with(Gui::close_welcome));
}
