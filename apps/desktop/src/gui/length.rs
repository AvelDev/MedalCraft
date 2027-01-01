//! Length of a clip: what the settings say about it and about the memory that it takes.
use super::{Form, Gui, lang::tr, text};
use crate::form;
use medalcraft_core::{
    config::Settings,
    length::{self, Refused},
    memory::{self, LONGEST_CLIP, Room, SHORTEST_CLIP, Short},
};
use medalcraft_engine::storage;
use slint::ComponentHandle;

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

impl Gui {
    /// What the last moments may take on this computer.
    pub(super) fn room(&self) -> Room {
        storage::room(&self.latest().usage, self.memory, &self.settings.storage)
    }

    /// Follows the form at once.
    pub(super) fn follow_lengths(&self) {
        let f = self.ui.global::<Form>();
        let new = self.read_form();
        let seconds = new.clips.clip_seconds;
        let refused = refused(&new, &self.settings, self.room());
        f.set_clip_error(refused.unwrap_or_default().into());
        if seconds == form::NO_LENGTH {
            f.set_memory_note("".into());
            return;
        }
        f.set_clip_length(i32::try_from(seconds).unwrap_or(i32::MAX));
        let (note, warns) = note(&new, self.room());
        f.set_memory_note(note.into());
        f.set_memory_warns(warns);
    }

    /// From the row of the main shortcut; it waits for saving like the rest of the form.
    pub(super) fn choose_length(&self, seconds: u32) {
        let f = self.ui.global::<Form>();
        let (minutes, seconds) = length::texts(seconds);
        f.set_clip_minutes(minutes.into());
        f.set_clip_seconds(seconds.into());
        self.form_changed();
    }
}

/// The choice as it looks with a length, for pictures.
#[cfg(test)]
pub(super) fn show(ui: &super::MainWindow, seconds: u32, kept: u32) {
    let mut s = Settings::default();
    (s.clips.clip_seconds, s.replay.duration_seconds) = (seconds, kept);
    let form = ui.global::<Form>();
    let (minutes, rest) = length::texts(seconds);
    form.set_clip_minutes(minutes.into());
    form.set_clip_seconds(rest.into());
    form.set_clip_length(seconds as i32);
    let (note, warns) = note(&s, Some(8 << 30));
    form.set_memory_note(note.into());
    form.set_memory_warns(warns);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{App, hotkeys, lang, offscreen::Offscreen};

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

    /// The length is chosen on the page of the shortcuts, so what it takes is told there.
    #[test]
    fn the_page_of_the_shortcuts_tells_what_a_length_takes() {
        lang::use_language("en");
        let o = Offscreen::new(1100, 900);
        let form = o.ui.global::<Form>();
        hotkeys::show(&o.ui, &Settings::default());
        form.set_section("keys".into());
        o.ui.global::<App>().set_view("settings".into());
        let drawn = |name: &str| {
            o.press_nothing();
            o.picture(name);
            o.draw().as_bytes().to_vec()
        };
        show(&o.ui, 30, 0);
        let usual = drawn("length-usual");
        show(&o.ui, 3600, 0);
        assert!(form.get_memory_warns());
        let much = drawn("length-much");
        assert!(much != usual);
        form.set_clip_error(why(Refused::Memory { longest: 600 }).into());
        assert!(drawn("length-wrong") != much);
    }
}
