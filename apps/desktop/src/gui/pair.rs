//! A clip with two pictures in the player, in the editor and on its way to the clipboard.
use super::{Edit, Gui, Place, clipboard::What, lang::tr};
use medalcraft_core::{
    edit::{ClipEdit, Cut, Layout, MIN_LENGTH_MS},
    library::{ClipPatch, ClipRecord},
};
use slint::ComponentHandle;
use std::path::PathBuf;

/// What “Copy” takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copy {
    /// The file of this clip.
    One(String),
    /// Both files of the card.
    Both(String),
    /// One film of both.
    Film(String, Layout),
}

/// Whoever watches or edits one of the pictures copies that one. On a card none is shown, so
/// it means both.
pub fn copy(card: &ClipRecord, id: &str, viewed: bool) -> Copy {
    if card.second.is_some() && !viewed {
        Copy::Both(card.id.clone())
    } else {
        Copy::One(id.to_owned())
    }
}

/// What landed in the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    File,
    Game,
    Second,
    Both,
    Film,
}

impl Copied {
    /// Which file of the card it is.
    pub fn of(card: Option<&ClipRecord>, id: &str) -> Self {
        match card.filter(|c| c.second.is_some()) {
            None => Self::File,
            Some(card) if card.id == id => Self::Game,
            Some(_) => Self::Second,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::File => tr!("File copied. Paste it in a chat with Ctrl+V."),
            Self::Game => tr!("Copied the clip with the game. Paste it in a chat with Ctrl+V."),
            Self::Second => {
                tr!("Copied the clip with the second screen. Paste it in a chat with Ctrl+V.")
            }
            Self::Both => {
                tr!("Copied both files: the game and the second screen. Paste them with Ctrl+V.")
            }
            Self::Film => tr!("Copied one film with both screens. Paste it in a chat with Ctrl+V."),
        }
    }
}

fn size_used(megabytes: u32) -> String {
    match megabytes {
        0 => tr!("No size limit.").into(),
        mb => tr!("Size limit: {limit} MB.", limit = mb),
    }
}

pub fn layout(action: &str) -> Option<Layout> {
    Some(match action {
        "film-corner" => Layout::Corner,
        "film-side" => Layout::SideBySide,
        "film-stacked" => Layout::Stacked,
        "film-tall" => Layout::Tall,
        _ => return None,
    })
}

/// A time in one picture as a time in the other, in milliseconds. The second one begins
/// `offset_ms` after the game.
fn moved(ms: u64, offset_ms: u64, to_second: bool) -> u64 {
    if to_second {
        ms.saturating_sub(offset_ms)
    } else {
        ms + offset_ms
    }
}

/// `base` with the part, the cuts and the speed of `like`, which belongs to the other picture.
pub fn same_part(
    base: &ClipEdit,
    like: &ClipEdit,
    offset_ms: u64,
    to_second: bool,
    duration_ms: u64,
) -> ClipEdit {
    let end = moved(like.end_ms, offset_ms, to_second)
        .max(MIN_LENGTH_MS)
        .min(duration_ms);
    let there = |ms: u64| moved(ms, offset_ms, to_second);
    let start = there(like.start_ms);
    let cuts = like.cuts.iter().map(|c| Cut {
        start_ms: there(c.start_ms),
        end_ms: there(c.end_ms),
    });
    let splits = like.splits.iter().map(|s| there(*s));
    ClipEdit {
        start_ms: start.min(end.saturating_sub(MIN_LENGTH_MS)),
        end_ms: end,
        cuts: cuts.collect(),
        splits: splits.filter(|s| *s > 0).collect(),
        speed: like.speed,
        ..base.clone()
    }
    .clamped(duration_ms)
}

fn edit_of(c: &ClipRecord) -> ClipEdit {
    let edit = c.edit.clone();
    edit.unwrap_or_else(|| ClipEdit::whole(c.duration_ms))
        .clamped(c.duration_ms)
}

/// The files have the same part now, so it is likely that they should have it later too.
/// A difference of about one picture does not count.
pub fn in_step(card: &ClipRecord) -> bool {
    let Some(second) = &card.second else {
        return false;
    };
    let (game, other) = (edit_of(card), edit_of(second));
    let wanted = same_part(&other, &game, second.offset_ms(), true, second.duration_ms);
    let near = |a: u64, b: u64| a.abs_diff(b) <= 50;
    let alike = |(a, b): (&Cut, &Cut)| near(a.start_ms, b.start_ms) && near(a.end_ms, b.end_ms);
    near(wanted.start_ms, other.start_ms)
        && near(wanted.end_ms, other.end_ms)
        && wanted.speed == other.speed
        && wanted.cuts.len() == other.cuts.len()
        && wanted.cuts.iter().zip(&other.cuts).all(alike)
}

/// The other file of a pair.
pub struct Other {
    pub clip: ClipRecord,
    pub offset_ms: u64,
    /// It is the one with the second screen.
    pub is_second: bool,
}

impl Other {
    pub fn of(card: ClipRecord, id: &str) -> Option<Self> {
        let second = *card.second.clone()?;
        let offset_ms = second.offset_ms();
        let is_second = second.id != id;
        Some(Self {
            clip: if is_second { second } else { card },
            offset_ms,
            is_second,
        })
    }

    /// What changes in it when the files keep the same part: its edit and its draft. The rest
    /// of its own unfinished changes stays.
    fn follow(&self, live: &ClipEdit, saved: bool) -> Vec<ClipPatch> {
        let c = &self.clip;
        let fitted =
            |base: &ClipEdit| same_part(base, live, self.offset_ms, self.is_second, c.duration_ms);
        let old = edit_of(c);
        let now = if saved { fitted(&old) } else { old.clone() };
        let mut patches = Vec::new();
        if now != old {
            let edit = (!now.is_noop(c.duration_ms)).then(|| now.clone());
            patches.push(ClipPatch::Edit(edit));
        }
        let draft = match &c.draft {
            Some(draft) => Some(fitted(draft)),
            None => (!saved).then(|| fitted(&old)),
        };
        let draft = draft.filter(|d| *d != now);
        // A saved edit takes the draft away.
        let left = if patches.is_empty() { &c.draft } else { &None };
        if draft != *left {
            patches.push(ClipPatch::Draft(draft));
        }
        patches
    }
}

impl Gui {
    /// The clip of the library with this file, which may be its second picture.
    pub(super) fn card(&self, id: &str) -> Option<ClipRecord> {
        let status = self.latest();
        let mut all = status.clips.iter().chain(&status.trash);
        all.find(|c| c.file(id).is_some()).cloned()
    }

    /// The other picture at the same moment.
    pub(super) fn show_screen(&mut self, second: bool) {
        let place = self.place();
        let other = self.card(&place.clip);
        let Some(other) = other.and_then(|c| Other::of(c, &place.clip)) else {
            return;
        };
        if other.is_second != second {
            return; // it is on the screen already
        }
        let now = (self.viewer.position * 1000.0) as u64;
        let at = moved(now, other.offset_ms, other.is_second);
        let playing = self.viewer.is_playing();
        let editing = self.editing.is_some();
        if editing {
            self.follow_in(&other, false);
            self.save_draft();
            self.editing = None;
        }
        let id = other.clip.id;
        self.history[self.at] = Place::new(&place.view, &id);
        let shown = self.ui.global::<super::Player>().get_has_frame();
        if editing {
            let both = self.ui.global::<Edit>().get_both();
            self.open_editor(&id);
            self.ui.global::<Edit>().set_both(both);
        } else {
            self.open_player(&id);
        }
        // The old picture stays until the new one is ready, so nothing flashes.
        self.ui.global::<super::Player>().set_has_frame(shown);
        self.viewer.start_at(at as f64 / 1000.0, playing);
        self.show_position();
        self.hold_clip();
        self.refresh_open_clip();
    }

    /// Gives the other picture the part that is being edited; not `saved` means as a draft.
    fn follow_in(&mut self, other: &Other, saved: bool) {
        let wanted = self.ui.global::<Edit>().get_both();
        let Some(live) = self.live().filter(|_| wanted) else {
            return;
        };
        for patch in other.follow(&live, saved) {
            // The next view must find it before the engine answers.
            self.change_file(&other.clip.id, |c| match &patch {
                ClipPatch::Edit(edit) => {
                    (c.edit, c.draft, c.link, c.remote_id) = (edit.clone(), None, None, None);
                }
                ClipPatch::Draft(draft) => c.draft.clone_from(draft),
                _ => {}
            });
            self.patch(&other.clip.id, patch);
        }
    }

    /// After saving one of the pictures.
    pub(super) fn save_both(&mut self, id: &str) {
        if let Some(other) = self.card(id).and_then(|c| Other::of(c, id)) {
            self.follow_in(&other, true);
        }
    }

    pub(super) fn change_file(&mut self, id: &str, change: impl FnOnce(&mut ClipRecord)) {
        for card in &mut self.status.clips {
            if card.id == id {
                return change(card);
            }
            if let Some(second) = card.second.as_deref_mut().filter(|s| s.id == id) {
                return change(second);
            }
        }
    }

    /// `megabytes` is the limit that was used, for files that have one.
    pub(super) fn copied(&mut self, files: &[PathBuf], what: Copied, megabytes: Option<u32>) {
        let names: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
        if self.copy_from_window(What::Files(files))
            || self.clipboard(&names.join("\n"), |c| c.set().file_list(files))
        {
            let size = megabytes.map(size_used);
            let text = [Some(what.text().to_owned()), size];
            let text: Vec<String> = text.into_iter().flatten().collect();
            self.toast("ok", &text.join(" "), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::library::Pair;

    fn pair(offset_ms: u64) -> ClipRecord {
        let link = |second| {
            Some(Pair {
                id: "p".into(),
                second,
                offset_ms: if second { offset_ms } else { 0 },
            })
        };
        ClipRecord {
            id: "game".into(),
            duration_ms: 30_000,
            pair: link(false),
            second: Some(Box::new(ClipRecord {
                id: "second".into(),
                duration_ms: 30_000 - offset_ms,
                pair: link(true),
                ..ClipRecord::default()
            })),
            ..ClipRecord::default()
        }
    }

    #[test]
    fn what_is_on_the_screen_is_copied_and_a_card_copies_both() {
        let card = pair(0);
        assert_eq!(copy(&card, "game", true), Copy::One("game".into()));
        assert_eq!(copy(&card, "second", true), Copy::One("second".into()));
        assert_eq!(copy(&card, "game", false), Copy::Both("game".into()));
        assert_eq!(copy(&card, "second", false), Copy::Both("game".into()));
        // One file is missing: an ordinary clip.
        let alone = ClipRecord {
            second: None,
            ..card.clone()
        };
        assert_eq!(copy(&alone, "game", false), Copy::One("game".into()));

        assert_eq!(Copied::of(Some(&card), "game"), Copied::Game);
        assert_eq!(Copied::of(Some(&card), "second"), Copied::Second);
        assert_eq!(Copied::of(Some(&alone), "game"), Copied::File);
        assert_eq!(Copied::of(None, "x"), Copied::File);
        // The message says which one.
        assert!(Copied::Game.text().contains("the game"));
        assert!(Copied::Second.text().contains("the second screen"));
        assert!(Copied::Both.text().contains("both"));
        assert_eq!(size_used(20), "Size limit: 20 MB.");
        assert_eq!(size_used(0), "No size limit.");
    }

    #[test]
    fn the_same_part_in_both_pictures() {
        let game = ClipEdit {
            start_ms: 5_000,
            end_ms: 12_000,
            speed: 200,
            brightness: 130,
            ..ClipEdit::whole(30_000)
        };
        let own = ClipEdit {
            contrast: 90,
            ..ClipEdit::whole(28_000)
        };
        let second = same_part(&own, &game, 2_000, true, 28_000);
        assert_eq!((second.start_ms, second.end_ms), (3_000, 10_000));
        // The rest of the edit stays with its picture.
        assert_eq!((second.speed, second.contrast), (200, 90));
        assert_eq!(second.brightness, own.brightness);
        let back = same_part(&game, &second, 2_000, false, 30_000);
        assert_eq!(back, game);
        // A part from before the second picture began.
        let early = ClipEdit {
            end_ms: 1_000,
            ..ClipEdit::whole(30_000)
        };
        let second = same_part(&own, &early, 2_000, true, 28_000);
        assert_eq!((second.start_ms, second.end_ms), (0, MIN_LENGTH_MS));
    }

    #[test]
    fn the_other_file_follows_without_losing_its_own_changes() {
        let live = ClipEdit {
            start_ms: 10_000,
            ..ClipEdit::whole(30_000)
        };
        let own = ClipEdit {
            contrast: 90,
            ..ClipEdit::whole(30_000)
        };
        let follow = |draft: Option<ClipEdit>, saved| {
            let mut card = pair(0);
            card.second.as_mut().unwrap().draft = draft;
            Other::of(card, "game").unwrap().follow(&live, saved)
        };
        let part = |e: &ClipEdit| (e.start_ms, e.end_ms, e.contrast);
        match &follow(None, true)[..] {
            [ClipPatch::Edit(Some(e))] => assert_eq!(part(e), (10_000, 30_000, 100)),
            other => panic!("{other:?}"),
        }
        match &follow(None, false)[..] {
            [ClipPatch::Draft(Some(e))] => assert_eq!(part(e), (10_000, 30_000, 100)),
            other => panic!("{other:?}"),
        }
        match &follow(Some(own.clone()), true)[..] {
            [ClipPatch::Edit(Some(e)), ClipPatch::Draft(Some(d))] => {
                assert_eq!(part(e), (10_000, 30_000, 100));
                assert_eq!(part(d), (10_000, 30_000, 90));
            }
            other => panic!("{other:?}"),
        }
        // Nothing to change: nothing is written.
        let whole = ClipEdit::whole(30_000);
        let other = Other::of(pair(0), "game").unwrap();
        assert!(other.follow(&whole, true).is_empty() && other.follow(&whole, false).is_empty());
        assert!(!Other::of(pair(0), "second").unwrap().is_second);
    }

    #[test]
    fn files_trimmed_differently_stay_that_way() {
        for offset in [0, 1_500] {
            let mut card = pair(offset);
            assert!(in_step(&card), "{offset}");
            card.edit = Some(ClipEdit {
                start_ms: 4_000,
                ..ClipEdit::whole(30_000)
            });
            assert!(!in_step(&card));
            let second = card.second.as_mut().unwrap();
            let length = second.duration_ms;
            second.edit = Some(ClipEdit {
                start_ms: 4_000 - offset,
                ..ClipEdit::whole(length)
            });
            assert!(in_step(&card));
        }
        assert!(!in_step(&ClipRecord::default()));
    }

    #[test]
    fn every_layout_has_its_action() {
        for all in Layout::ALL {
            let found = ["film-corner", "film-side", "film-stacked", "film-tall"].map(layout);
            assert!(found.contains(&Some(all)));
        }
        assert_eq!(layout("copy-both"), None);
    }
}
