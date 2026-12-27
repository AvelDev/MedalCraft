//! Clips saved with the voice: the download, the phrases and the test of the microphone in the
//! settings. Everything here is saved at once, without the bar for saving the form.
use super::{Form, Gui, MainWindow, Voice, VoicePhrase, lang::tr, length, model, post, text, with};
use medalcraft_core::{
    Error,
    config::VoiceSettings,
    length::Refused,
    memory,
    voice::{Phrase, words},
};
use medalcraft_engine::{Command, EngineEvent};
use medalcraft_runtime::voice as files;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// Bars of the meter: the last seconds of the sound.
const BARS: usize = 70;
/// How long a phrase that was heard is shown.
const FLASH: Duration = Duration::from_millis(1800);

/// Phrases with the words that the model does not know.
type Unknown = HashMap<String, Vec<String>>;

pub struct Listening {
    download: Option<CancellationToken>,
    /// A new phrase that is not in the settings yet.
    adding: Option<Phrase>,
    unknown: Unknown,
    levels: Rc<VecModel<f32>>,
    /// Of the phrase heard last, so that only its own time ends it.
    heard: Option<Instant>,
}

impl Default for Listening {
    fn default() -> Self {
        Self {
            download: None,
            adding: None,
            unknown: Unknown::new(),
            levels: Rc::new(VecModel::from(vec![0.0; BARS])),
            heard: None,
        }
    }
}

fn about((disk, memory): (u64, u64)) -> String {
    tr!(
        "Clip using your voice! Runs VOSK locally on your PC, requires {disk} MB of disk space and {memory} MB of RAM.",
        disk = disk,
        memory = memory
    )
}

/// The rows of the list, with a new phrase at the end.
fn rows(
    settings: &VoiceSettings,
    adding: Option<&Phrase>,
    unknown: &Unknown,
) -> ModelRc<VoicePhrase> {
    let row = |p: &Phrase| {
        let unknown = unknown.get(&p.text).filter(|words| !words.is_empty());
        let warning = unknown.map(|words| {
            tr!(
                "VOSK does not know: {words}. Say it differently.",
                words = words.join(", ")
            )
        });
        VoicePhrase {
            text: p.text.as_str().into(),
            seconds: i32::try_from(p.seconds).unwrap_or(i32::MAX),
            warning: warning.unwrap_or_default().into(),
        }
    };
    model(settings.phrases.iter().chain(adding).map(row).collect())
}

/// `None` when this text cannot be a phrase or is on the list already.
fn as_phrase(text: &str, others: impl IntoIterator<Item = String>) -> Option<String> {
    let text: String = text.trim().chars().take(Phrase::LONGEST).collect();
    let own = words(&text);
    let new = !own.is_empty() && others.into_iter().all(|other| words(&other) != own);
    new.then(|| text.trim().to_owned())
}

impl Gui {
    pub(super) fn show_voice(&self) {
        let v = self.ui.global::<Voice>();
        v.set_available(files::is_available());
        if !files::is_available() {
            return;
        }
        let (s, own) = (&self.settings.voice, &self.listening);
        v.set_about(about(files::needs(&self.config_path)).into());
        v.set_on(s.enabled);
        v.set_full(s.phrases.len() >= Phrase::MOST || own.adding.is_some());
        v.set_phrases(self.phrase_rows());
        if v.get_levels().row_count() != BARS {
            v.set_levels(ModelRc::from(Rc::clone(&own.levels)));
        }
        let microphone = self.settings.audio.microphone.trim();
        let mut known = self.microphones.iter();
        let name = known.find(|(id, _)| id == microphone);
        v.set_microphone(match name {
            Some((_, name)) => name.as_str().into(),
            None => tr!("microphone" => "Auto").into(),
        });
        if own.download.is_none() && v.get_state() != "failed" {
            let missing = s.enabled && !files::is_installed(&self.config_path);
            v.set_state(if missing { "missing" } else { "idle" }.into());
            if missing {
                v.set_note(tr!("VOSK is not on the disk any more.").into());
            }
        }
        self.check_words();
    }

    /// Nothing is wrong with a phrase whose language is just on its way.
    fn phrase_rows(&self) -> ModelRc<VoicePhrase> {
        let (own, none) = (&self.listening, Unknown::new());
        let unknown = if own.download.is_some() {
            &none
        } else {
            &own.unknown
        };
        rows(&self.settings.voice, own.adding.as_ref(), unknown)
    }

    /// Reads a file of the model, so not here.
    fn check_words(&self) {
        let phrases = &self.settings.voice.phrases;
        let known = |p: &Phrase| self.listening.unknown.contains_key(&p.text);
        if !self.settings.voice.enabled || phrases.iter().all(known) {
            return;
        }
        let (phrases, config) = (phrases.clone(), self.config_path.clone());
        std::thread::spawn(move || {
            let Ok(plan) = files::plan(&config, &phrases) else {
                return;
            };
            post(move |g| {
                let texts = phrases.into_iter().map(|p| p.text);
                g.listening.unknown = texts.zip(plan.unknown).collect();
                let v = g.ui.global::<Voice>();
                // A text being written would lose its field. It is shown again afterwards.
                let writing = v.get_editing() >= 0;
                if plan.polish_missing && g.settings.voice.enabled {
                    g.download_voice(true);
                }
                if !writing {
                    g.ui.global::<Voice>().set_phrases(g.phrase_rows());
                }
            });
        });
    }

    fn save_voice(&mut self, change: impl FnOnce(&mut VoiceSettings)) {
        self.save_at_once(|s| change(&mut s.voice));
        self.show_voice();
        // The memory follows the longest phrase.
        self.form_changed();
    }

    fn turn_voice(&mut self, on: bool) {
        if self.listening.download.is_some() {
            return;
        }
        self.ui.global::<Voice>().set_state("idle".into());
        if !on {
            self.stop_voice_test();
            return self.save_voice(|s| s.enabled = false);
        }
        // A download that failed begins again.
        self.listening.unknown.clear();
        if files::is_installed(&self.config_path) {
            return self.save_voice(|s| s.enabled = true);
        }
        // Off until it is there. The engine then starts with the new files.
        self.save_voice(|s| s.enabled = false);
        self.download_voice(false);
    }

    /// Polish comes by itself with the first phrase that needs it; the rest works meanwhile.
    fn download_voice(&mut self, polish: bool) {
        if self.listening.download.is_some() {
            return;
        }
        let v = self.ui.global::<Voice>();
        v.set_state("downloading".into());
        v.set_progress(0.0);
        v.set_note(tr!("Preparing…").into());
        let cancel = CancellationToken::new();
        self.listening.download = Some(cancel.clone());
        let config = self.config_path.clone();
        std::thread::spawn(move || {
            let last = Mutex::new(None::<Instant>);
            let progress = |done: u64, all: u64| {
                let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                let soon = last.is_some_and(|t| t.elapsed() < Duration::from_millis(150));
                if !soon || done == all {
                    *last = Some(Instant::now());
                    post(move |g| g.show_download(done, all));
                }
            };
            let result = files::install(&config, polish, &progress, &cancel);
            post(move |g| g.voice_downloaded(result));
        });
    }

    fn show_download(&self, done: u64, all: u64) {
        let v = self.ui.global::<Voice>();
        v.set_progress(done as f32 / all.max(1) as f32);
        let text = tr!(
            "Downloading: {done} of {all} MB",
            done = done.div_ceil(1_000_000),
            all = all.div_ceil(1_000_000)
        );
        v.set_note(text.into());
    }

    fn voice_downloaded(&mut self, result: medalcraft_core::Result<()>) {
        self.listening.download = None;
        let v = self.ui.global::<Voice>();
        let why = match result {
            Ok(()) => {
                v.set_state("idle".into());
                self.listening.unknown.clear();
                // The engine takes the new files only when it starts to listen anew.
                if self.settings.voice.enabled {
                    self.save_voice(|s| s.enabled = false);
                }
                return self.save_voice(|s| s.enabled = true);
            }
            Err(Error::Cancelled) => {
                v.set_state("idle".into());
                return self.show_voice();
            }
            Err(Error::Network(e)) => {
                tracing::warn!(error = %e, "speech recognition was not downloaded");
                tr!("The download failed. Check the connection and try again.").into()
            }
            Err(Error::Format(_)) => {
                tracing::warn!("another file came instead of speech recognition");
                tr!("The downloaded file is damaged. Try again.").into()
            }
            Err(e) => {
                tracing::warn!(error = %e, "speech recognition was not unpacked");
                tr!(
                    "Not downloaded: {why}",
                    why = text::translate(&e.to_string())
                )
            }
        };
        v.set_state("failed".into());
        v.set_note(why.into());
        self.show_voice();
    }

    fn add_phrase(&mut self) {
        self.listening.adding = Some(Phrase::new(""));
        self.show_voice();
        let place = self.settings.voice.phrases.len();
        self.ui.global::<Voice>().set_editing(place as i32);
    }

    fn write_phrase(&mut self, place: usize, text: &str) {
        self.ui.global::<Voice>().set_editing(-1);
        let phrases = &self.settings.voice.phrases;
        let others = phrases.iter().enumerate().filter(|(i, _)| *i != place);
        let text = as_phrase(text, others.map(|(_, p)| p.text.clone()));
        let old = place < phrases.len();
        match (text, self.listening.adding.take()) {
            (Some(text), _) if old => self.save_voice(|s| s.phrases[place].text = text),
            (Some(text), Some(new)) => {
                self.save_voice(|s| s.phrases.push(Phrase { text, ..new }));
            }
            _ => self.show_voice(),
        }
    }

    fn pick_phrase_length(&mut self, place: usize, seconds: u32) {
        if place >= self.settings.voice.phrases.len() {
            if let Some(new) = &mut self.listening.adding {
                new.seconds = seconds;
            }
            return self.show_voice();
        }
        let mut new = self.settings.clone();
        new.voice.phrases[place].seconds = seconds;
        if memory::is_too_much(&new, &self.settings, self.room()) {
            let longest = memory::longest(&new, self.room());
            return self.problem(&length::why(Refused::Memory { longest }));
        }
        memory::make_room(&mut new, &self.settings);
        self.save_at_once(|s| *s = new);
        self.show_voice();
        self.form_changed();
    }

    fn remove_phrase(&mut self, place: usize) {
        self.ui.global::<Voice>().set_editing(-1);
        if place < self.settings.voice.phrases.len() {
            self.save_voice(|s| drop(s.phrases.remove(place)));
        } else {
            self.listening.adding = None;
            self.show_voice();
        }
    }

    fn run_voice_test(&mut self) {
        let v = self.ui.global::<Voice>();
        if v.get_test() != "idle" {
            return self.stop_voice_test();
        }
        if self.engine.is_none() {
            return v.set_test_text(tr!("Recording unavailable").into());
        }
        v.set_test("starting".into());
        v.set_test_text(tr!("Preparing…").into());
        self.send(Command::TestVoice(true));
    }

    pub(super) fn stop_voice_test(&mut self) {
        let v = self.ui.global::<Voice>();
        if v.get_test() == "idle" {
            return;
        }
        self.send(Command::TestVoice(false));
        v.set_test("idle".into());
        v.set_heard(false);
        v.set_test_text("".into());
        for i in 0..BARS {
            self.listening.levels.set_row_data(i, 0.0);
        }
    }

    /// What the engine says during the test.
    pub(super) fn voice_event(&mut self, event: EngineEvent) {
        let v = self.ui.global::<Voice>();
        // Some of them can still be on their way.
        if v.get_test() == "idle" {
            return;
        }
        let away = self.hidden || self.place().view != "settings";
        if away || self.ui.global::<Form>().get_section() != "keys" {
            return self.stop_voice_test();
        }
        match event {
            EngineEvent::VoiceReady => {
                v.set_test("listening".into());
                v.set_test_text(tr!("Listening…").into());
            }
            EngineEvent::VoiceLevel(level) => {
                let levels = &self.listening.levels;
                for i in 1..BARS {
                    levels.set_row_data(i - 1, levels.row_data(i).unwrap_or_default());
                }
                levels.set_row_data(BARS - 1, level);
            }
            EngineEvent::VoiceHeard(place) => {
                let Some(phrase) = self.settings.voice.phrases.get(place) else {
                    return;
                };
                v.set_heard(true);
                v.set_test_text(tr!("Heard: “{phrase}”", phrase = phrase.text).into());
                let now = Instant::now();
                self.listening.heard = Some(now);
                slint::Timer::single_shot(FLASH, move || {
                    with(|g| {
                        let v = g.ui.global::<Voice>();
                        if g.listening.heard == Some(now) && v.get_test() != "idle" {
                            v.set_heard(false);
                            v.set_test_text(tr!("Listening…").into());
                        }
                    });
                });
            }
            EngineEvent::VoiceFailed(why) => {
                self.stop_voice_test();
                let text = tr!("The test did not start: {why}", why = text::translate(&why));
                self.ui.global::<Voice>().set_test_text(text.into());
            }
            _ => {}
        }
    }
}

pub fn connect(ui: &MainWindow) {
    let v = ui.global::<Voice>();
    let place = |i: i32| usize::try_from(i).unwrap_or(usize::MAX);
    v.on_turn(|on| with(|g| g.turn_voice(on)));
    v.on_cancel(|| {
        with(|g| {
            if let Some(download) = &g.listening.download {
                download.cancel();
            }
        });
    });
    v.on_add(|| with(Gui::add_phrase));
    v.on_write(move |i, text| with(|g| g.write_phrase(place(i), &text)));
    v.on_pick_length(move |i, seconds| {
        if let Ok(seconds) = u32::try_from(seconds) {
            with(|g| g.pick_phrase_length(place(i), seconds));
        }
    });
    v.on_remove(move |i| with(|g| g.remove_phrase(place(i))));
    v.on_run_test(|| with(Gui::run_voice_test));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{App, lang, offscreen::Offscreen};
    use medalcraft_core::look::{Look, Mode, Skin};
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    use std::cell::RefCell;

    #[test]
    fn a_text_becomes_a_phrase_only_once() {
        let of = |text: &str| as_phrase(text, ["Medal clip that".to_owned()]);
        assert_eq!(of("  Save this!  ").as_deref(), Some("Save this!"));
        assert_eq!(of(" medal, CLIP that "), None);
        assert_eq!(of("?!"), None);
        assert_eq!(of(&"a".repeat(200)).unwrap().len(), Phrase::LONGEST);
    }

    fn show(o: &Offscreen, on: bool, unknown: &Unknown) {
        let v = o.ui.global::<Voice>();
        let mut s = VoiceSettings::default();
        s.phrases[1].seconds = 47;
        if !unknown.is_empty() {
            s.phrases.push(Phrase::new("Medalcraft zapisz"));
        }
        v.set_about(about((125, 150)).into());
        v.set_on(on);
        v.set_phrases(rows(&s, None, unknown));
        v.set_levels(model(vec![0.0; BARS]));
        v.set_microphone(tr!("microphone" => "Auto").into());
        o.ui.global::<Form>().set_section("keys".into());
        o.ui.global::<App>().set_view("settings".into());
        o.press_nothing();
    }

    /// For people, see `offscreen`.
    #[test]
    fn the_card_looks_right() {
        for (code, light) in [("en", false), ("pl", false), ("pl", true)] {
            let draw = move || {
                let o = Offscreen::new(1280, 1900);
                lang::use_language(code);
                lang::show();
                let mode = if light { Mode::Light } else { Mode::Dark };
                let skin = Skin {
                    mode,
                    ..Skin::default()
                };
                let look = Look {
                    skin,
                    ..Look::default()
                };
                crate::gui::look::dress(&o.ui, &look);
                let v = o.ui.global::<Voice>();
                let picture = |what: &str| {
                    o.press_nothing();
                    let mode = if light { "light" } else { "dark" };
                    o.picture(&format!("voice-{what}-{code}-{mode}"));
                };
                show(&o, false, &Unknown::new());
                picture("off");
                v.set_state("downloading".into());
                v.set_progress(0.4);
                v.set_note(tr!("Downloading: {done} of {all} MB", done = 23, all = 57).into());
                picture("download");
                v.set_state("failed".into());
                v.set_note(tr!("The download failed. Check the connection and try again.").into());
                picture("failed");
                v.set_state("idle".into());
                let unknown = [("Medalcraft zapisz".into(), vec!["medalcraft".into()])];
                show(&o, true, &unknown.into());
                picture("on");
                v.set_editing(0);
                v.set_test("listening".into());
                let wave = |i: usize, by: f32| (i as f32 * by).sin().abs();
                let levels = (0..BARS).map(|i| wave(i, 0.7) * wave(i, 0.09));
                v.set_levels(model(levels.collect()));
                v.set_heard(true);
                v.set_test_text(tr!("Heard: “{phrase}”", phrase = "Medal clip that").into());
                picture("test");
            };
            std::thread::spawn(draw).join().unwrap();
        }
    }

    #[test]
    fn the_card_works_only_while_it_is_on() {
        let o = Offscreen::new(1280, 2200);
        let v = o.ui.global::<Voice>();
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let note = || {
            let log = Rc::clone(&log);
            move |text: String| log.borrow_mut().push(text)
        };
        let add = note();
        v.on_turn(move |on| add(format!("turn {on}")));
        let add = note();
        v.on_add(move || add("add".into()));
        let add = note();
        v.on_run_test(move || add("test".into()));
        let add = note();
        v.on_remove(move |i| add(format!("remove {i}")));
        let add = note();
        v.on_write(move |i, text| add(format!("write {i} {text}")));
        let show = |on: bool| {
            show(&o, on, &Unknown::new());
            let mut s = VoiceSettings::default();
            s.phrases.truncate(1);
            v.set_phrases(rows(&s, None, &Unknown::new()));
        };
        let click = |x: f32, y: f32| {
            // Without a picture after each of the many clicks.
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            for event in [
                WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button },
                WindowEvent::PointerReleased { position, button },
            ] {
                o.ui.window().dispatch_event(event);
            }
            // Out of the field.
            if v.get_editing() >= 0 {
                o.press_nothing();
                o.press(Key::Escape);
                v.set_editing(-1);
            }
        };
        show(false);
        // The page above the card can change, so the switch is looked for.
        let mut top = 100.0;
        while log.borrow().is_empty() {
            assert!(top < 2200.0, "no switch");
            top += 12.0;
            click(1150.0, top);
        }
        assert_eq!(*log.borrow(), ["turn true"]);
        log.borrow_mut().clear();
        let everywhere = || {
            for step in 2..36 {
                for x in [1150.0, 460.0, 513.0] {
                    click(x, top + 14.0 * step as f32);
                }
            }
            let mut done = std::mem::take(&mut *log.borrow_mut());
            done.sort();
            done.dedup();
            done
        };
        v.set_on(false);
        o.press_nothing();
        assert!(everywhere().is_empty());
        show(true);
        let all = ["add", "remove 0", "test", "write 0 Medal clip that"];
        assert_eq!(everywhere(), all);
    }
}
