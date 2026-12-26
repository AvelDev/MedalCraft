//! Screens shown before the application is ready for work: a missing FFmpeg and the steps
//! of the first start. The engine starts after the step with the folder, because it opens
//! the library in it, and after the shortcut, so that it does not take the key being typed.
use super::{
    Gui, MainWindow, Place, Welcome, lang::tr, post, settings::probe, settings_io, text, with,
};
use medalcraft_core::{
    config::{Settings, Trigger},
    hotkey::{HotkeyAction, HotkeyOwner},
};
use medalcraft_engine::{Command, EngineEvent, EngineStatus};
use medalcraft_runtime::{check_ffmpeg, locate_ffmpeg};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};

const STEPS: [&str; 5] = ["folder", "hotkey", "microphone", "encoder", "test"];
/// Length of the test clip in seconds.
const TEST: u32 = 5;

/// Nobody has used the application yet: there is neither a settings file nor a library.
/// Whoever kept the defaults has only the second one.
pub(super) fn is_first_run(config: &Path, clips: &Path) -> bool {
    !config.exists() && !clips.join(".medalcraft").exists()
}

/// Lets the user pick a file and checks it; the answer comes on the UI thread.
pub fn choose_ffmpeg(done: impl FnOnce(&mut Gui, Result<PathBuf, String>) + Send + 'static) {
    let task = async {
        let dialog = rfd::AsyncFileDialog::new().set_title(tr!("Choose FFmpeg"));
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
        let clips = settings_io::clip_directory(&self.settings);
        self.first_run = !self.hidden && is_first_run(&self.config_path, &clips);
        if let Err(e) = locate_ffmpeg(&self.settings) {
            tracing::error!(error = %e, "no FFmpeg");
            self.ask_for_ffmpeg("");
        } else if self.first_run {
            self.open_step(STEPS[0]);
            return;
        }
        self.start_engine();
    }

    // ---- FFmpeg -----------------------------------------------------------------------

    fn ask_for_ffmpeg(&mut self, answer: &str) {
        let reason = text::no_ffmpeg(&self.settings);
        self.ui.global::<Welcome>().set_reason(reason.into());
        self.open_step("ffmpeg");
        self.answer(answer);
    }

    fn retry_ffmpeg(&mut self) {
        if locate_ffmpeg(&self.settings).is_err() {
            self.ask_for_ffmpeg(tr!("Checked again. FFmpeg is still missing."));
        } else if self.first_run {
            self.open_step(STEPS[0]);
        } else if self.start_engine() {
            self.close_welcome();
        }
    }

    fn take_ffmpeg(&mut self, chosen: Result<PathBuf, String>) {
        match chosen {
            Ok(path) => {
                if self.keep(|s| s.ffmpeg.path = path) {
                    self.retry_ffmpeg();
                }
            }
            Err(e) => self.answer(&e),
        }
    }

    // ---- steps ------------------------------------------------------------------------

    fn answer(&self, text: &str) {
        self.ui.global::<Welcome>().set_answer(text.into());
    }

    fn step(&self) -> Option<usize> {
        let step = self.ui.global::<Welcome>().get_step();
        STEPS.iter().position(|s| *s == step.as_str())
    }

    /// The only place in the history, so that nothing leads around it.
    fn open_step(&mut self, step: &str) {
        let w = self.ui.global::<Welcome>();
        w.set_step(step.into());
        w.set_answer("".into());
        if let Some(at) = self.step() {
            self.show_step();
            // A running engine keeps its folder, see `next_step`.
            w.set_can_back(at > usize::from(self.engine.is_some()));
        }
        if self.place().view == "welcome" {
            self.ui.invoke_take_focus();
        } else {
            self.leave();
            self.history = vec![Place::new("welcome", "")];
            self.at = 0;
            self.enter();
        }
        match step {
            // Ready before the steps that show it.
            "hotkey" => self.find_encoder(),
            "test" => self.ui.global::<Welcome>().set_test("".into()),
            _ => {}
        }
    }

    pub(super) fn show_step(&self) {
        if let Some(at) = self.step() {
            let text = tr!("Step {step} of {all}", step = at + 1, all = STEPS.len());
            self.ui.global::<Welcome>().set_progress(text.into());
        }
    }

    /// Saves the choices made so far, so a closed window does not bring the steps back.
    fn keep(&mut self, change: impl FnOnce(&mut Settings)) -> bool {
        let mut updated = self.read_form();
        change(&mut updated);
        if let Some(hotkey) = updated.repeated_hotkey() {
            self.answer(&tr!(
                "The shortcut {hotkey} is already used for a recording or a screenshot. Choose another one.",
                hotkey = hotkey
            ));
            return false;
        }
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            self.answer(&tr!(
                "Not saved: {why}",
                why = text::translate(&e.to_string())
            ));
            return false;
        }
        self.settings = updated.clone();
        if self.engine.is_some() {
            self.send(Command::ReloadSettings(Box::new(updated)));
        }
        self.load_form();
        true
    }

    fn folder_works(&self) -> bool {
        let folder = settings_io::clip_directory(&self.read_form());
        let result = std::fs::create_dir_all(&folder);
        if let Err(e) = &result {
            self.answer(&tr!(
                "This folder cannot be written to: {folder}. {why}",
                folder = folder.display(),
                why = e
            ));
        }
        result.is_ok()
    }

    fn next_step(&mut self) {
        let Some(at) = self.step() else { return };
        if at == 0 && !self.folder_works() || !self.keep(|_| {}) {
            return;
        }
        match STEPS.get(at + 1) {
            Some(&"encoder") if !self.engine_runs() => {}
            Some(step) => self.open_step(step),
            None => self.finish(),
        }
    }

    fn previous_step(&mut self) {
        if let Some(at) = self.step().filter(|at| *at > 0) {
            self.stop_test();
            self.open_step(STEPS[at - 1]);
        }
    }

    fn engine_runs(&mut self) -> bool {
        if self.engine.is_none() && !self.start_engine() {
            let why = self.ui.global::<super::App>().get_message();
            self.open_step(STEPS[0]);
            self.answer(&why);
            return false;
        }
        true
    }

    fn skip_steps(&mut self) {
        if self.keep(|_| {}) && self.engine_runs() {
            self.finish();
        }
    }

    fn close_welcome(&mut self) {
        self.history = vec![Place::new("home", "")];
        self.at = 0;
        self.enter();
    }

    fn finish(&mut self) {
        self.stop_test();
        self.first_run = false;
        self.close_welcome();
        // The keys of the application may not be registered yet.
        let entries = self.settings.hotkey_entries().into_iter();
        let mut clips = entries.filter(|h| h.action == HotkeyAction::SaveClip);
        let hotkey = match self.status.hotkeys_by {
            HotkeyOwner::Application => {
                clips.find(|h| !h.keys.is_empty()).map(|h| (h.keys, h.hold))
            }
            _ => {
                let key = self.status.key(HotkeyAction::SaveClip);
                key.map(|k| (k.keys.clone(), k.held))
            }
        };
        let text = match (self.settings.detection.trigger, hotkey) {
            (Trigger::Manual, _) => tr!("Turn on recording in the top bar.").to_owned(),
            (_, Some((hotkey, true))) => tr!(
                "Start a game. Hold {hotkey} to save its last moments.",
                hotkey = hotkey
            ),
            (_, Some((hotkey, false))) => tr!(
                "Start a game. {hotkey} saves its last moments.",
                hotkey = hotkey
            ),
            (_, None) => tr!("Start a game. Save a clip in the top bar.").to_owned(),
        };
        self.toast("info", &text, None);
    }

    // ---- encoder ----------------------------------------------------------------------

    fn find_encoder(&mut self) {
        self.probed = true;
        self.ui.global::<Welcome>().set_encoder("busy".into());
        probe(self.settings.clone());
    }

    pub(super) fn show_encoder(&self) {
        let Some(report) = &self.probe else { return };
        let w = self.ui.global::<Welcome>();
        // In the order in which the engine takes them.
        let mut found = report.encoders.iter().map(|e| e.0);
        match found.find(|b| b.is_hardware()) {
            Some(backend) => {
                w.set_encoder_name(text::encoder(backend).into());
                w.set_encoder("found".into());
            }
            None => w.set_encoder("none".into()),
        }
    }

    fn use_processor(&mut self) {
        if self.keep(|s| s.capture.allow_software_fallback = true) {
            self.next_step();
        }
    }

    /// Otherwise every game would end in the same error.
    fn without_recording(&mut self) {
        if self.keep(|s| s.detection.trigger = Trigger::Manual) {
            self.finish();
        }
    }

    // ---- test clip --------------------------------------------------------------------

    fn start_test(&mut self) {
        self.answer("");
        let w = self.ui.global::<Welcome>();
        w.set_recorded(0.0);
        w.set_test("recording".into());
        self.send(Command::StartCapture);
    }

    fn save_test(&mut self) {
        self.ui.global::<Welcome>().set_test("saving".into());
        self.send(Command::SaveClip {
            seconds: Some(TEST),
        });
    }

    /// A game that runs already goes on being recorded.
    fn stop_test(&mut self) {
        let w = self.ui.global::<Welcome>();
        let started = !w.get_test().is_empty();
        w.set_test("".into());
        if started
            && self.status.game.is_none()
            && self.settings.detection.trigger != Trigger::Always
        {
            self.send(Command::StopCapture);
        }
    }

    fn testing(&self) -> Option<String> {
        let w = self.ui.global::<Welcome>();
        let test = w.get_test();
        (self.place().view == "welcome" && !test.is_empty()).then(|| test.into())
    }

    pub(super) fn follow_test(&self, s: &EngineStatus) {
        let w = self.ui.global::<Welcome>();
        w.set_hotkey_problem(text::hotkey_problem(s).unwrap_or_default().into());
        if self.testing().as_deref() == Some("recording") {
            let recorded = s.buffered.as_secs_f32() / TEST as f32;
            w.set_recorded(recorded.min(1.0));
            if s.is_capturing() && recorded >= 1.0 {
                w.set_test("ready".into());
            }
        }
    }

    pub(super) fn test_event(&mut self, event: &EngineEvent) {
        let Some(test) = self.testing().filter(|t| t != "done") else {
            return;
        };
        match event {
            // The shortcut works too, also before the button is there.
            EngineEvent::ClipSaved { clip, .. } => {
                self.stop_test();
                let w = self.ui.global::<Welcome>();
                w.set_test("done".into());
                w.set_test_clip(clip.id.as_str().into());
            }
            EngineEvent::SaveFailed(m) => {
                self.answer(&tr!("Clip not saved: {why}", why = text::translate(m)));
                if test == "saving" {
                    self.ui.global::<Welcome>().set_test("ready".into());
                }
            }
            EngineEvent::CaptureFailed(m) => {
                self.stop_test();
                self.answer(&tr!(
                    "Recording did not start: {why}",
                    why = text::translate(m)
                ));
            }
            _ => {}
        }
    }

    fn watch_test(&mut self) {
        let clip = self.ui.global::<Welcome>().get_test_clip();
        self.finish();
        if self.clip(&clip).is_some() {
            self.go(Place::new("clip", &clip));
        }
    }
}

pub fn connect(ui: &MainWindow) {
    let w = ui.global::<Welcome>();
    w.on_pick_ffmpeg(|| choose_ffmpeg(Gui::take_ffmpeg));
    w.on_retry_ffmpeg(|| with(Gui::retry_ffmpeg));
    w.on_finish(|| with(Gui::close_welcome));
    w.on_next(|| with(Gui::next_step));
    w.on_back(|| with(Gui::previous_step));
    w.on_skip_all(|| with(Gui::skip_steps));
    w.on_find_encoder(|| with(Gui::find_encoder));
    w.on_use_processor(|| with(Gui::use_processor));
    w.on_without_recording(|| with(Gui::without_recording));
    w.on_start_test(|| with(Gui::start_test));
    w.on_save_test(|| with(Gui::save_test));
    w.on_change_hotkey(|| with(|g| g.open_step("hotkey")));
    w.on_watch_test(|| with(Gui::watch_test));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newcomer_gets_the_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (config, clips) = (dir.path().join("config.toml"), dir.path().join("clips"));
        assert!(is_first_run(&config, &clips));
        // Films of the user in that folder mean nothing.
        std::fs::create_dir(&clips).unwrap();
        assert!(is_first_run(&config, &clips));
        std::fs::create_dir(clips.join(".medalcraft")).unwrap();
        assert!(!is_first_run(&config, &clips));
        std::fs::remove_dir(clips.join(".medalcraft")).unwrap();
        std::fs::write(&config, "").unwrap();
        assert!(!is_first_run(&config, &clips));
    }
}
