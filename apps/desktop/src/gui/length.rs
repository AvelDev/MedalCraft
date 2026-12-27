//! Length of a clip: what the settings say about it and about the memory that it takes, and
//! the menu with other lengths next to the save button.
use super::{App, Form, Gui, MenuItem, lang::tr, model, text};
use crate::form;
use medalcraft_core::{
    config::Settings,
    length::{self, OFFERED, Refused},
    memory::{self, LONGEST_CLIP, Room, SHORTEST_CLIP, Short},
};
use medalcraft_engine::storage;
use slint::{ComponentHandle, Model};

/// Why these settings cannot be used, when it is about the length of a clip.
pub fn refused(new: &Settings, old: &Settings, room: impl Into<Room>) -> Option<String> {
    Some(why(length::check(new, old, room).err()?))
}

/// The same for every place that asks `medalcraft_core::length`.
pub fn why(refused: Refused) -> String {
    match refused {
        Refused::Range => tr!(
            "Enter a length from {from} to {to}. For more, use a long recording.",
            from = text::length(SHORTEST_CLIP),
            to = text::length(LONGEST_CLIP)
        ),
        Refused::Memory { longest } => tr!(
            "This computer has too little memory and disk space for that. With this quality of the picture, up to {time} fits. For more, use a long recording.",
            time = text::length(longest)
        ),
    }
}

/// What the last moments take, and whether it is a warning.
fn note(new: &Settings, room: impl Into<Room>) -> (String, bool) {
    let room = room.into();
    let b = memory::budget(new, room);
    let (time, size) = (text::length(b.seconds), text::human_size(b.usual));
    let mut note = if b.on_disk > 0 {
        tr!(
            "The last {time} take about {size} of memory and {disk} on the disk while recording.",
            time = time,
            size = size,
            disk = text::human_size(b.on_disk)
        )
    } else if b.seconds > new.clips.clip_seconds {
        // Another number than the length of the clip needs an explanation.
        tr!(
            "The app keeps the last {time} in memory for longer clips, about {size} while recording.",
            time = time,
            size = size
        )
    } else {
        tr!(
            "The last {time} take about {size} of memory while recording.",
            time = time,
            size = size
        )
    };
    let short = b.short.map(|why| match why {
        Short::OwnLimit => tr!("More does not fit in the limit from the settings file."),
        Short::Memory if b.on_disk > 0 => tr!("More does not fit on the disk."),
        Short::Memory => tr!("More does not fit in the memory of this computer."),
    });
    let much = memory::is_much(b.usual, room.memory);
    let much_text =
        much.then(|| tr!("That is a lot for this computer: a game may need this memory."));
    for more in short.into_iter().chain(much_text) {
        note.push(' ');
        note.push_str(more);
    }
    (note, much || short.is_some())
}

/// Lengths for one clip, all of which the memory reaches.
fn menu(settings: &Settings) -> Vec<MenuItem> {
    let reach = settings.reach_seconds();
    let usual = settings.clips.clip_seconds;
    let mut lengths: Vec<u32> = OFFERED.into_iter().filter(|s| *s < reach).collect();
    lengths.extend([usual, reach]);
    lengths.sort_unstable();
    lengths.dedup();
    let entry = |seconds: &u32| MenuItem {
        id: seconds.to_string().into(),
        text: tr!("Save the last {time}", time = text::length(*seconds)).into(),
        checked: *seconds == usual,
        danger: false,
        hidden: false,
    };
    lengths.iter().map(entry).collect()
}

impl Gui {
    /// What the last moments may take on this computer.
    pub(super) fn room(&self) -> Room {
        storage::room(&self.latest().usage, self.memory, &self.settings.storage)
    }

    /// Names of the lengths, without touching the choices.
    pub(super) fn show_lengths(&self) {
        let f = self.ui.global::<Form>();
        let lengths = OFFERED.iter().map(|s| text::length(*s).into());
        f.set_clips(model(lengths.collect()));
        f.set_last_stop(length::last_stop() as f32);
        let kept = self.settings.replay.duration_seconds;
        let own = (!form::KEPT.contains(&kept)).then_some(kept);
        let kept = form::KEPT.into_iter().chain(own).map(|s| match s {
            0 => tr!("As long as the clip").into(),
            s => text::length(s).into(),
        });
        f.set_kept_model(model(kept.collect()));
    }

    /// Follows the form at once, also while a length is being written.
    pub(super) fn follow_lengths(&self) {
        let f = self.ui.global::<Form>();
        let new = self.read_form();
        let seconds = new.clips.clip_seconds;
        let offered = OFFERED.iter().position(|s| *s == seconds);
        f.set_clip(offered.map_or(-1, |i| i as i32));
        let refused = refused(&new, &self.settings, self.room());
        f.set_clip_error(refused.unwrap_or_default().into());
        if seconds == form::NO_LENGTH {
            f.set_memory_note("".into());
            return;
        }
        f.set_clip_length(i32::try_from(seconds).unwrap_or(i32::MAX));
        f.set_clip_text(text::length(seconds).into());
        f.set_clip_stop(length::stop_of(seconds) as f32);
        let (note, warns) = note(&new, self.room());
        f.set_memory_note(note.into());
        f.set_memory_warns(warns);
    }

    /// From a button or the slider; it waits for saving like the rest of the form.
    pub(super) fn choose_length(&self, seconds: u32) {
        let f = self.ui.global::<Form>();
        let (minutes, seconds) = length::texts(seconds);
        f.set_clip_minutes(minutes.into());
        f.set_clip_seconds(seconds.into());
        self.form_changed();
    }

    pub(super) fn step_length(&self, longer: bool) {
        // With nonsense in the fields it goes on from the last good length.
        let now = u32::try_from(self.ui.global::<Form>().get_clip_length()).unwrap_or(0);
        self.choose_length(length::next(now, longer));
    }

    /// Only after a change, because a new list would close the open menu.
    pub(super) fn show_save_menu(&self, settings: &Settings) {
        let app = self.ui.global::<App>();
        let items = menu(settings);
        if !app.get_save_lengths().iter().eq(items.iter().cloned()) {
            app.set_save_lengths(model(items));
        }
    }
}

/// The choice as it looks with a length, for pictures.
#[cfg(test)]
pub(super) fn show(ui: &super::MainWindow, seconds: u32, kept: u32) {
    let mut s = Settings::default();
    (s.clips.clip_seconds, s.replay.duration_seconds) = (seconds, kept);
    let form = ui.global::<Form>();
    let names = OFFERED.iter().map(|s| text::length(*s).into());
    form.set_clips(model(names.collect()));
    let offered = OFFERED.iter().position(|s| *s == seconds);
    form.set_clip(offered.map_or(-1, |i| i as i32));
    let (minutes, rest) = length::texts(seconds);
    form.set_clip_minutes(minutes.into());
    form.set_clip_seconds(rest.into());
    form.set_clip_text(text::length(seconds).into());
    form.set_last_stop(length::last_stop() as f32);
    form.set_clip_stop(length::stop_of(seconds) as f32);
    let (note, warns) = note(&s, Some(8 << 30));
    form.set_memory_note(note.into());
    form.set_memory_warns(warns);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{lang, offscreen::Offscreen};
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};

    const GB: u64 = 1 << 30;

    fn clip(seconds: u32, kept: u32) -> Settings {
        let mut s = Settings::default();
        s.clips.clip_seconds = seconds;
        s.replay.duration_seconds = kept;
        s
    }

    #[test]
    fn tells_how_much_memory_a_length_takes() {
        lang::use_language("en");
        let (usual, warns) = note(&clip(30, 120), Some(32 * GB));
        assert_eq!(
            (&*usual, warns),
            (
                "The app keeps the last 2 min in memory for longer clips, about 268 MB while recording.",
                false
            )
        );
        let (much, warns) = note(&clip(600, 0), Some(8 * GB));
        assert!(
            warns && much.contains("The last 10 min") && much.contains("a lot"),
            "{much}"
        );
        let mut limited = clip(90, 0);
        limited.replay.max_bytes = 64 << 20;
        let (text, warns) = note(&limited, Some(32 * GB));
        assert!(
            warns && text.contains("The last 29 s") && text.contains("settings file"),
            "{text}"
        );

        let room = Room {
            memory: Some(16 * GB),
            disk: 200 * GB,
        };
        let (hour, warns) = note(&clip(3600, 0), room);
        assert!(!warns, "{hour}");
        assert!(hour.contains("The last 60 min") && hour.contains("on the disk"));
        assert_eq!(refused(&clip(3600, 0), &clip(30, 120), room), None);

        let no = refused(&clip(1200, 0), &clip(30, 120), Some(4 * GB)).unwrap();
        assert!(no.contains("up to 7 min"), "{no}");
        assert_eq!(refused(&clip(1200, 0), &clip(30, 120), Some(32 * GB)), None);
        let nonsense = refused(&clip(form::NO_LENGTH, 120), &clip(30, 120), None);
        assert_eq!(
            nonsense.unwrap(),
            "Enter a length from 1 s to 60 min. For more, use a long recording."
        );
    }

    #[test]
    fn the_menu_offers_what_the_memory_reaches() {
        lang::use_language("en");
        let of = |s: &Settings| -> Vec<(String, bool)> {
            let items = menu(s).into_iter();
            items.map(|i| (i.text.to_string(), i.checked)).collect()
        };
        let saves = |time: &str, usual| (format!("Save the last {time}"), usual);
        assert_eq!(
            of(&clip(45, 90)),
            [
                saves("15 s", false),
                saves("30 s", false),
                saves("45 s", true),
                saves("1 min", false),
                saves("1 min 30 s", false)
            ]
        );
        assert_eq!(of(&clip(7, 0)), [saves("7 s", true)]);
    }

    #[test]
    fn the_choice_of_a_length_looks_right() {
        for code in ["en", "pl", "de", "ja", "ar"] {
            let draw = move || {
                let o = Offscreen::new(1100, 1500);
                lang::use_language(code);
                lang::show();
                let form = o.ui.global::<Form>();
                form.set_kept_model(model(vec![
                    tr!("As long as the clip").into(),
                    text::length(120).into(),
                ]));
                form.set_kept(1);
                let app = o.ui.global::<App>();
                app.set_view("settings".into());
                app.set_capturing(true);
                app.set_save_key("F8".into());
                app.set_save_text(tr!("Save clip").into());
                show(&o.ui, 90, 0);
                form.set_section("record".into());
                o.press_nothing();
                o.picture(&format!("length-record-{code}"));
                form.set_more(true);
                show(&o.ui, 600, 0);
                form.set_clip_minutes("75".into());
                form.set_clip(-1);
                form.set_clip_error(why(Refused::Range).into());
                o.press_nothing();
                o.picture(&format!("length-wrong-{code}"));
            };
            std::thread::spawn(draw).join().unwrap();
        }
    }

    /// A short press does nothing then, so the sentence must not promise it.
    #[test]
    fn the_sentence_tells_to_hold_the_keys() {
        let o = Offscreen::new(1100, 1500);
        let form = o.ui.global::<Form>();
        crate::gui::hotkeys::show(&o.ui, &Settings::default());
        show(&o.ui, 30, 0);
        // The choice between pressing and holding itself is not in this section.
        form.set_section("record".into());
        o.ui.global::<App>().set_view("settings".into());
        let drawn = |hold| {
            let mut row = form.get_hotkeys().row_data(0).unwrap();
            row.hold = hold;
            form.get_hotkeys().set_row_data(0, row);
            o.press_nothing();
            o.draw().as_bytes().to_vec()
        };
        let pressed = drawn(false);
        assert!(drawn(true) != pressed);
        assert!(drawn(false) == pressed);
    }

    /// The fields, the slider and the buttons work with the keyboard alone.
    #[test]
    fn a_length_is_chosen_with_the_keyboard() {
        let o = Offscreen::new(1100, 1500);
        let form = o.ui.global::<Form>();
        show(&o.ui, 30, 0);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, ui) = (Rc::clone(&seen), o.ui.as_weak());
        form.on_changed(move || {
            let ui = ui.unwrap();
            let f = ui.global::<Form>();
            let texts = (f.get_clip_minutes(), f.get_clip_seconds());
            let length = length::written(&texts.0, &texts.1, 30);
            log.borrow_mut().push(format!("written {length:?}"));
        });
        let log = Rc::clone(&seen);
        form.on_pick_length(move |i| log.borrow_mut().push(format!("picked {i}")));
        let log = Rc::clone(&seen);
        form.on_slide_length(move |v| {
            let seconds = length::at(v as u32);
            log.borrow_mut().push(format!("slid to {seconds}"));
        });
        let log = Rc::clone(&seen);
        form.on_step_length(move |longer| log.borrow_mut().push(format!("longer {longer}")));
        form.set_section("record".into());
        o.ui.global::<App>().set_view("settings".into());
        o.press_nothing();
        for _ in 0..80 {
            o.press("4");
            if !seen.borrow().is_empty() {
                break;
            }
            o.press(Key::Tab);
        }
        o.press(Key::Tab);
        o.press("9");
        // And back, through the rest of it.
        for key in [Key::Backtab, Key::Backtab, Key::Space, Key::Backtab] {
            o.press(key);
        }
        for key in [Key::RightArrow, Key::Backtab, Key::Space] {
            o.press(key);
        }
        for key in [Key::Backtab, Key::Space] {
            o.press(key);
        }
        let wanted = [
            "written Some(270)",
            "written Some(249)",
            "longer true",
            "slid to 35",
            "longer false",
            "picked 5",
        ];
        assert_eq!(*seen.borrow(), wanted);
    }

    #[test]
    fn the_menu_next_to_the_button_saves_another_length() {
        let o = Offscreen::new(960, 620);
        lang::use_language("de");
        lang::show();
        let app = o.ui.global::<App>();
        app.set_capturing(true);
        app.set_game("Counter-Strike 2: Global Offensive".into());
        app.set_recording(true);
        app.set_recording_time("1:07:05".into());
        app.set_save_key("Ctrl+Shift+F8".into());
        app.set_save_text(tr!("Save clip").into());
        app.set_save_lengths(model(menu(&clip(45, 600))));
        let saved = Rc::new(RefCell::new(None));
        let to = Rc::clone(&saved);
        app.on_save_last(move |s| *to.borrow_mut() = Some(s.to_string()));
        o.press_nothing();
        for _ in 0..40 {
            o.press(Key::Tab);
            o.press(Key::Space);
            o.picture("length-menu");
            o.press(Key::DownArrow);
            o.press(Key::Return);
            if saved.borrow().is_some() {
                break;
            }
        }
        assert_eq!(
            saved.borrow().as_deref(),
            Some("30"),
            "the first two entries"
        );
    }
}
