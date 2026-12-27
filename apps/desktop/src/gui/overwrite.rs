//! "Overwrite the original" in the editor: the choice next to the save button, the question,
//! and the time in which the file belongs to the engine.
use super::pair::{Other, same_part};
use super::*;
use medalcraft_core::{config::EditorSave, edit::ClipEdit, library::offset_after};

/// The files that change, with what is done to them. An error is for the user.
fn plan(
    card: &ClipRecord,
    id: &str,
    live: &ClipEdit,
    both: bool,
) -> Result<Vec<(String, ClipEdit)>, String> {
    let mut files = vec![(id.to_owned(), live.clone())];
    let Some(other) = Other::of(card.clone(), id) else {
        return Ok(files);
    };
    let length = card.file(id).map_or(0, |c| c.duration_ms);
    let moves =
        live.start_ms > 0 || live.end_ms < length || live.speed != 100 || !live.cuts.is_empty();
    let (clip, offset_ms) = (&other.clip, other.offset_ms);
    if both && moves {
        let own = clip.draft.as_ref().or(clip.edit.as_ref()).cloned();
        let own = own.unwrap_or_else(|| ClipEdit::whole(clip.duration_ms));
        let edit = same_part(&own, live, offset_ms, other.is_second, clip.duration_ms);
        files.push((clip.id.clone(), edit));
    }
    let of_other = files.get(1).map(|(_, e)| e);
    let (game, second) = if other.is_second {
        (Some(live), of_other)
    } else {
        (of_other, Some(live))
    };
    match offset_after(offset_ms, game, second) {
        Some(_) => Ok(files),
        None => Err(tr!(
            "The two screens would no longer match. Turn on “The same start, end and speed on both screens” or save a new clip."
        )
        .into()),
    }
}

impl Gui {
    /// The button and Ctrl+S do what was chosen next to them.
    pub(super) fn save_chosen(&mut self) {
        match self.settings.ui.editor_save {
            EditorSave::New => self.finish_edit("copy"),
            EditorSave::Overwrite => self.ask_to_overwrite(),
        }
    }

    pub(super) fn choose_save(&mut self, overwrite: bool) {
        self.save_ui(|ui| {
            ui.editor_save = if overwrite {
                EditorSave::Overwrite
            } else {
                EditorSave::New
            }
        });
        self.show_edit_state();
    }

    fn ask_to_overwrite(&mut self) {
        self.commit_edit();
        let Some((id, files)) = self.planned() else {
            return;
        };
        if !self.settings.ui.confirm_overwrite {
            self.overwrite();
            return;
        }
        let mut text = vec![match files {
            1 => tr!("The edited version takes the place of this clip."),
            _ => tr!(
                "The edited versions take the place of both files of this clip: the game and the second screen."
            ),
        }];
        // With the clean-up on, the trash is not forever.
        text.push(if self.settings.storage.auto_delete {
            tr!(
                "The old version goes to the trash. You can restore it until the clean-up removes it or you empty the trash."
            )
        } else {
            tr!("The old version goes to the trash. You can restore it until you empty the trash.")
        });
        self.ui.global::<App>().set_dialog_mute(false);
        self.dialog("overwrite", vec![id], "", &text.join(" "));
    }

    /// The open clip and how many files change; `None` when there is nothing to do.
    fn planned(&mut self) -> Option<(String, usize)> {
        let (id, live) = (self.editing_id()?, self.live()?);
        let card = self.card(&id)?;
        if live.is_noop(card.file(&id)?.duration_ms) {
            // At most an older edit is taken back; the file is what it should be.
            self.finish_edit("save");
            return None;
        }
        let both = self.ui.global::<Edit>().get_both();
        match plan(&card, &id, &live, both) {
            Ok(files) => Some((id, files.len())),
            Err(why) => {
                self.problem(&why);
                None
            }
        }
    }

    pub(super) fn overwrite(&mut self) {
        let (Some(id), Some(live)) = (self.editing_id(), self.live()) else {
            return;
        };
        let Some(card) = self.card(&id).filter(|_| self.engine.is_some()) else {
            return;
        };
        let both = self.ui.global::<Edit>().get_both();
        let files = match plan(&card, &id, &live, both) {
            Ok(files) => files,
            Err(why) => return self.problem(&why),
        };
        // After an error the editor opens with the same changes.
        self.save_draft();
        // Windows does not move a file that a decoder still reads.
        self.viewer.close();
        self.editing = None;
        self.overwriting
            .extend(files.iter().map(|(id, _)| id.clone()));
        self.send(Command::Overwrite(files));
        self.enter();
    }

    /// The file of this clip is being exchanged, so nothing here may open it.
    pub(super) fn is_overwritten(&self, id: &str) -> bool {
        let card = self.card(id);
        let mut ids = self.overwriting.iter();
        ids.any(|o| o == id || card.as_ref().is_some_and(|c| c.file(o).is_some()))
    }

    pub(super) fn overwritten(&mut self, ids: &[String], clips: &[ClipRecord]) {
        self.overwriting.retain(|id| !ids.contains(id));
        for (old, new) in ids.iter().zip(clips) {
            // The status with the new files may come later than this message.
            let mut unseen = self.unseen.take();
            let status = unseen.as_mut().into_iter().chain([&mut self.status]);
            for card in status.flat_map(|s| s.clips.iter_mut()) {
                if card.id == *old {
                    let second = card.second.take();
                    *card = ClipRecord {
                        second,
                        ..new.clone()
                    };
                } else if let Some(second) = card.second.as_deref_mut()
                    && second.id == *old
                {
                    second.clone_from(new);
                }
            }
            self.unseen = unseen;
            for place in self.history.iter_mut().filter(|p| p.clip == *old) {
                place.clip.clone_from(&new.id);
            }
            if let Some(picture) = &new.thumbnail {
                self.thumbnails.forget(picture);
                for cells in self.rows.iter().chain(&self.recent) {
                    cells.picture_ready(picture);
                }
            }
        }
        let new = clips.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        self.open_again(&new);
        let text = tr!("The original is overwritten. The old version is in the trash.");
        self.toast("ok", text, None);
        self.notice("ok", text, new.first().map_or("", String::as_str));
        self.refresh_library();
    }

    pub(super) fn not_overwritten(&mut self, ids: &[String], why: Option<&str>) {
        self.overwriting.retain(|id| !ids.contains(id));
        self.open_again(ids);
        match why {
            Some(why) => {
                let why = text::translate(why);
                self.problem(&tr!("The original was not changed: {why}", why = why));
            }
            None => self.toast(
                "info",
                tr!("Cancelled. The original was not changed."),
                None,
            ),
        }
    }

    /// The view that waited for one of these files.
    fn open_again(&mut self, ids: &[String]) {
        let place = self.place();
        let waited = matches!(place.view.as_str(), "clip" | "editor")
            && self
                .card(&place.clip)
                .is_some_and(|c| ids.iter().any(|id| c.file(id).is_some()));
        // A hidden window opens it when it comes back.
        if waited && !self.hidden {
            self.enter();
        }
    }

    pub(super) fn show_overwriting(&self) {
        let place = self.place();
        let works = !place.clip.is_empty() && self.is_overwritten(&place.clip);
        self.ui
            .global::<crate::gui::Player>()
            .set_overwriting(works);
    }

    /// What the button does now, and whether there is anything to do.
    pub(super) fn show_save(&self, live: &ClipEdit, duration_ms: u64, dirty: bool) {
        let e = self.ui.global::<Edit>();
        let overwrites = self.settings.ui.editor_save == EditorSave::Overwrite;
        e.set_overwrites(overwrites);
        e.set_can_save(!overwrites || dirty || !live.is_noop(duration_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::offscreen::Offscreen;
    use medalcraft_core::library::Pair;

    fn pair(offset_ms: u64) -> ClipRecord {
        let of = |id: &str, second, duration_ms| ClipRecord {
            id: id.into(),
            duration_ms,
            pair: Some(Pair {
                id: "p".into(),
                second,
                offset_ms: if second { offset_ms } else { 0 },
            }),
            ..ClipRecord::default()
        };
        ClipRecord {
            second: Some(Box::new(of("second", true, 30_000 - offset_ms))),
            ..of("game", false, 30_000)
        }
    }

    fn part(start_ms: u64, end_ms: u64, speed: u16) -> ClipEdit {
        ClipEdit {
            start_ms,
            end_ms,
            speed,
            ..ClipEdit::default()
        }
    }

    /// With the keyboard alone: the button does what the menu next to it says.
    #[test]
    fn the_way_of_saving_is_next_to_the_button() {
        let o = Offscreen::new(960, 620);
        lang::use_language("en");
        lang::show();
        o.ui.global::<App>().set_view("editor".into());
        let edit = o.ui.global::<Edit>();
        edit.set_open(true);
        let chosen = Rc::new(RefCell::new(None));
        let (to, ui) = (Rc::clone(&chosen), o.ui.as_weak());
        edit.on_choose_save(move |overwrite| {
            *to.borrow_mut() = Some(overwrite);
            ui.unwrap().global::<Edit>().set_overwrites(overwrite);
        });
        let done = Rc::new(RefCell::new(Vec::new()));
        let to = Rc::clone(&done);
        edit.on_finish(move |how| to.borrow_mut().push(how.to_string()));
        for _ in 0..60 {
            o.press(Key::Tab);
            o.press(Key::Space);
            if done.borrow().last().is_some_and(|how| how == "chosen") {
                break;
            }
        }
        o.press(Key::Tab);
        o.press(Key::Space);
        o.press(Key::DownArrow);
        o.press(Key::Return);
        assert_eq!(*chosen.borrow(), Some(true));
        assert!(edit.get_overwrites());
        // The focus is on the arrow again.
        o.press(Key::Backtab);
        o.press(Key::Space);
        assert_eq!(*done.borrow(), ["chosen", "chosen"]);
        // For people: open once more, in longer words.
        o.press(Key::Tab);
        o.press(Key::Space);
        for code in ["en", "pl", "de"] {
            lang::use_language(code);
            lang::show();
            o.picture(&format!("editor-save-menu-{code}"));
        }
    }

    #[test]
    fn both_files_change_only_when_they_have_to() {
        lang::use_language("en");
        let ids = |files: Vec<(String, ClipEdit)>| -> Vec<(String, u64, u64)> {
            let of = |(id, e): (String, ClipEdit)| (id, e.start_ms, e.end_ms);
            files.into_iter().map(of).collect()
        };
        let game = |a, b| ("game".to_owned(), a, b);
        let second = |a, b| ("second".to_owned(), a, b);
        let card = pair(2_000);
        let cut = part(5_000, 20_000, 100);
        let both = plan(&card, "game", &cut, true).unwrap();
        assert_eq!(ids(both), [game(5_000, 20_000), second(3_000, 18_000)]);
        let both = plan(&card, "second", &cut, true).unwrap();
        assert_eq!(ids(both), [second(5_000, 20_000), game(7_000, 22_000)]);
        // Colours of one picture say nothing about the other.
        let colours = ClipEdit {
            contrast: 120,
            ..ClipEdit::whole(30_000)
        };
        let one = plan(&card, "game", &colours, true).unwrap();
        assert_eq!(ids(one), [game(0, 30_000)]);

        // Alone only as long as the pictures can still be shown together.
        let one = plan(&card, "game", &part(1_000, 20_000, 100), false).unwrap();
        assert_eq!(ids(one), [game(1_000, 20_000)]);
        for alone in [cut, part(0, 30_000, 200)] {
            let why = plan(&card, "game", &alone, false).unwrap_err();
            assert!(why.contains("no longer match"), "{why}");
        }
        // An ordinary clip has nothing to match.
        let clip = ClipRecord {
            second: None,
            pair: None,
            ..card
        };
        assert!(plan(&clip, "game", &part(9_000, 20_000, 200), false).is_ok());
    }
}
