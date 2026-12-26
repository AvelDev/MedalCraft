//! Length of a clip: what the settings say about it and about the memory that it takes, and
//! the menu with other lengths next to the save button.
use super::{App, Form, Gui, MenuItem, lang::tr, model, text};
use crate::form;
use medalcraft_core::{
    config::Settings,
    memory::{self, LONGEST_CLIP, SHORTEST_CLIP, Short},
};
use slint::{ComponentHandle, Model};

/// Why a length written by hand cannot be used.
pub fn wrong() -> String {
    tr!(
        "Enter a length from {from} to {to}. For more, use a long recording.",
        from = text::length(SHORTEST_CLIP),
        to = text::length(LONGEST_CLIP)
    )
}

/// `Some` when the computer has too little memory for the change.
pub fn too_much(new: &Settings, old: &Settings, memory: Option<u64>) -> Option<String> {
    memory::is_too_much(new, old, memory).then(|| {
        let longest = memory::longest(new, memory).min(LONGEST_CLIP);
        tr!(
            "This computer has too little memory for that. With this quality of the picture, up to {time} fits. For more, use a long recording.",
            time = text::length(longest)
        )
    })
}

/// What the last moments take, and whether it is a warning.
fn note(new: &Settings, memory: Option<u64>) -> (String, bool) {
    let b = memory::budget(new, memory);
    let mut note = tr!(
        "The last {time} take about {size} of memory while recording.",
        time = text::length(b.seconds),
        size = text::human_size(b.usual)
    );
    let short = b.short.map(|why| match why {
        Short::OwnLimit => tr!("More does not fit in the limit from the settings file."),
        Short::Memory => tr!("More does not fit in the memory of this computer."),
    });
    let much = memory::is_much(b.usual, memory);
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
    let mut lengths: Vec<u32> = form::CLIPS.into_iter().filter(|s| *s < reach).collect();
    lengths.extend([usual, reach]);
    lengths.sort_unstable();
    lengths.dedup();
    let entry = |seconds: &u32| MenuItem {
        id: seconds.to_string().into(),
        text: tr!("Save the last {time}", time = text::length(*seconds)).into(),
        checked: *seconds == usual,
        danger: false,
    };
    lengths.iter().map(entry).collect()
}

impl Gui {
    /// Names of the lengths, without touching the choices.
    pub(super) fn show_lengths(&self) {
        let f = self.ui.global::<Form>();
        let lengths = form::CLIPS.iter().map(|s| text::length(*s));
        let own = tr!("Custom").to_owned();
        f.set_clips(model(lengths.chain([own]).map(Into::into).collect()));
        let kept = self.settings.replay.duration_seconds;
        let own = (!form::KEPT.contains(&kept)).then_some(kept);
        let kept = form::KEPT.into_iter().chain(own).map(|s| match s {
            0 => tr!("As long as the clip").into(),
            s => text::length(s).into(),
        });
        f.set_kept_model(model(kept.collect()));
        let held = self.settings.hotkeys.hold_ms;
        let own = (!form::HOLD_TIMES.contains(&held)).then_some(held);
        let held = form::HOLD_TIMES.into_iter().chain(own);
        f.set_hold_times(model(held.map(|ms| text::hold_time(ms).into()).collect()));
    }

    /// Follows the form at once, also while a length is being written.
    pub(super) fn follow_lengths(&self) {
        let f = self.ui.global::<Form>();
        // The fields begin with the length that was chosen before them.
        let chosen = usize::try_from(f.get_clip()).ok();
        if let Some(seconds) = chosen.and_then(|i| form::CLIPS.get(i)) {
            let (minutes, seconds) = form::length_texts(*seconds);
            f.set_clip_minutes(minutes.into());
            f.set_clip_seconds(seconds.into());
        }
        let new = self.read_form();
        if new.clips.clip_seconds == form::NO_LENGTH {
            f.set_clip_error(wrong().into());
            f.set_memory_note("".into());
            return;
        }
        f.set_clip_error("".into());
        let (note, warns) = match too_much(&new, &self.settings, self.memory) {
            Some(text) => (text, true),
            None => note(&new, self.memory),
        };
        f.set_memory_note(note.into());
        f.set_memory_warns(warns);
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
                "The last 2 min take about 268 MB of memory while recording.",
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

        let no = too_much(&clip(1200, 0), &clip(30, 120), Some(4 * GB)).unwrap();
        assert!(no.contains("up to 7 min"), "{no}");
        assert_eq!(
            too_much(&clip(1200, 0), &clip(30, 120), Some(32 * GB)),
            None
        );
        assert_eq!(
            wrong(),
            "Enter a length from 5 s to 20 min. For more, use a long recording."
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
    fn a_length_is_written_with_the_keyboard_and_looks_right() {
        for code in ["en", "pl", "de", "ja", "ar"] {
            let draw = move || {
                let o = Offscreen::new(1100, 1400);
                lang::use_language(code);
                lang::show();
                let form = o.ui.global::<Form>();
                let names = form::CLIPS.iter().map(|s| text::length(*s).into());
                form.set_clips(model(names.chain([tr!("Custom").into()]).collect()));
                form.set_kept_model(model(vec![
                    tr!("As long as the clip").into(),
                    text::length(120).into(),
                ]));
                form.set_kept(1);
                form.set_clip(form::CLIPS.len() as i32);
                form.set_clip_minutes("1".into());
                form.set_clip_seconds("30".into());
                let show = |s: &Settings| {
                    let (text, warns) = note(s, Some(8 * GB));
                    o.ui.global::<Form>().set_memory_note(text.into());
                    o.ui.global::<Form>().set_memory_warns(warns);
                };
                show(&clip(90, 120));
                form.set_section("keys".into());
                let app = o.ui.global::<App>();
                app.set_view("settings".into());
                app.set_capturing(true);
                app.set_hotkey("F8".into());
                app.set_save_text(tr!("Save clip").into());
                app.set_save_lengths(model(menu(&clip(90, 120))));
                o.press_nothing();
                o.picture(&format!("length-{code}"));

                show(&clip(600, 0));
                form.set_clip_minutes("25".into());
                form.set_clip_error(wrong().into());
                o.press_nothing();
                o.picture(&format!("length-wrong-{code}"));
            };
            std::thread::spawn(draw).join().unwrap();
        }

        // Tab goes through the fields; every key asks for a new check.
        let o = Offscreen::new(1100, 1400);
        let form = o.ui.global::<Form>();
        form.set_clips(model(vec!["15 s".into(), "Custom".into()]));
        form.set_clip(1);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, ui) = (Rc::clone(&seen), o.ui.as_weak());
        form.on_changed(move || {
            let ui = ui.unwrap();
            let f = ui.global::<Form>();
            let texts = (f.get_clip_minutes(), f.get_clip_seconds());
            log.borrow_mut()
                .push(form::own_length(&texts.0, &texts.1, 30));
        });
        form.set_section("keys".into());
        o.ui.global::<App>().set_view("settings".into());
        o.press_nothing();
        for _ in 0..80 {
            o.press("4");
            if !seen.borrow().is_empty() {
                break;
            }
            o.press(Key::Tab);
        }
        assert_eq!(form.get_clip_minutes(), "4");
        o.press(Key::Tab);
        o.press("9");
        assert_eq!(form.get_clip_seconds(), "9");
        assert_eq!(*seen.borrow(), [Some(240), Some(249)]);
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
        app.set_hotkey("Ctrl+Shift+F8".into());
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
