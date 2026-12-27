//! Moments marked by the player or by the game, in the player and in the editor.
use super::{Gui, MainWindow, Marks, events::mark_name, lang::tr, model, with};
use medalcraft_core::{
    edit::{ClipEdit, MIN_LENGTH_MS},
    events::MarkKind,
    hotkey::HotkeyAction,
    library::{ClipPatch, ClipRecord, change_mark},
};
use medalcraft_engine::{Command, EngineStatus};
use slint::ComponentHandle;

/// Closer than this a mark counts as the current one, in seconds.
const NEAR: f64 = 0.3;
/// The key is pressed after something happened, so a clip shows mostly what was before.
const AFTER_MS: u64 = 5000;

/// The mark before or after a position. Playing goes on, so "before" skips the one that
/// was passed a moment ago.
fn neighbour(marks: &[f64], position: f64, direction: i32) -> Option<f64> {
    if direction < 0 {
        marks.iter().rev().find(|m| **m < position - 1.0).copied()
    } else {
        marks.iter().find(|m| **m > position + NEAR).copied()
    }
}

fn nearest(marks: &[f64], position: f64) -> Option<f64> {
    let far = |m: &f64| (m - position).abs();
    marks
        .iter()
        .copied()
        .min_by(|a, b| far(a).total_cmp(&far(b)))
}

pub(super) fn look(kind: MarkKind) -> &'static str {
    match kind {
        MarkKind::Hand => "hand",
        MarkKind::Kill => "kill",
        MarkKind::Death => "death",
        MarkKind::Round | MarkKind::Match => "end",
        MarkKind::Goal | MarkKind::Save => "goal",
    }
}

/// The same mark in every file of a clip, each with its own time: a new one, or the one that is
/// near. `at_ms` is the time of the game.
fn in_files(card: &ClipRecord, at_ms: u64, on: bool) -> Vec<(String, u64)> {
    let place = |c: &ClipRecord| {
        let at = at_ms.checked_sub(c.offset_ms())?;
        if on {
            return (c.duration_ms == 0 || at <= c.duration_ms).then_some(at);
        }
        let far = |m: &u64| m.abs_diff(at);
        let nearest = c.marks.iter().copied().min_by_key(far)?;
        (far(&nearest) <= (NEAR * 1000.0) as u64).then_some(nearest)
    };
    let files = card.files();
    files
        .filter_map(|c| Some((c.id.clone(), place(c)?)))
        .collect()
}

/// Start and end of a clip with this mark.
fn around(mark: f64, before_seconds: u32, duration_ms: u64) -> (u64, u64) {
    let at = ((mark.max(0.0) * 1000.0) as u64).min(duration_ms);
    let end = (at + AFTER_MS).min(duration_ms);
    let start = at.saturating_sub(u64::from(before_seconds) * 1000);
    (start.min(end.saturating_sub(MIN_LENGTH_MS)), end)
}

impl Gui {
    fn marks(&self) -> Vec<f64> {
        self.marked().into_iter().map(|m| m.0).collect()
    }

    fn marked(&self) -> Vec<(f64, MarkKind)> {
        let id = self.editing_id().unwrap_or_else(|| self.place().clip);
        let (from, to) = self.viewer.range();
        let clip = self.clip(&id);
        let marks = clip.iter().flat_map(|c| c.marked());
        let mut marks: Vec<_> = marks
            .map(|(m, kind)| (m as f64 / 1000.0, kind))
            .filter(|(m, _)| (from..=to).contains(m) && !self.viewer.is_hidden(*m))
            .collect();
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        marks
    }

    pub(super) fn show_marks(&self) {
        let m = self.ui.global::<Marks>();
        let marks = self.marked();
        // Before the places: a flag without a look would be one of the player.
        m.set_looks(model(marks.iter().map(|m| look(m.1).into()).collect()));
        m.set_names(model(marks.iter().map(|m| mark_name(m.1).into()).collect()));
        let shown = |mark: f64| self.viewer.shown(mark) as f32;
        m.set_at(model(marks.iter().map(|m| shown(m.0)).collect()));
        let before = self.settings.clips.clip_seconds;
        let place = tr!(
            "{time} before the nearest marker and 5 s after it",
            time = super::text::length(before)
        );
        m.set_around_tip(place.into());
    }

    pub(super) fn follow_marks(&self, s: &EngineStatus) {
        let m = self.ui.global::<Marks>();
        let count = s.recording.as_ref().map_or(0, |r| r.marks);
        m.set_count(i32::try_from(count).unwrap_or(i32::MAX));
        let key = s.key(HotkeyAction::AddMark).map(|k| k.keys.as_str());
        m.set_hotkey(key.unwrap_or_default().into());
    }

    /// False when there is no mark that way.
    pub(super) fn jump_to_mark(&mut self, direction: i32) -> bool {
        let to = neighbour(&self.marks(), self.viewer.position, direction);
        if let Some(to) = to {
            self.viewer.seek(to);
            self.show_position();
        }
        to.is_some()
    }

    /// A new mark at the moment on the screen, or none when there is one already.
    pub(super) fn toggle_mark(&mut self) {
        let id = self.editing_id().unwrap_or_else(|| self.place().clip);
        let Some(card) = self.card(&id) else { return };
        if self.viewer.info().is_none() || self.is_overwritten(&id) {
            return;
        }
        let now = self.viewer.position;
        let old = nearest(&self.marks(), now).filter(|m| (m - now).abs() <= NEAR);
        let at = (old.unwrap_or(now) * 1000.0).round() as u64;
        let offset = card.file(&id).map_or(0, ClipRecord::offset_ms);
        let on = old.is_none();
        for (id, at_ms) in in_files(&card, at + offset, on) {
            // Seen at once; the library follows.
            self.change_file(&id, |c| {
                (c.marks, c.mark_kinds) = change_mark(&c.marks, &c.mark_kinds, at_ms, on);
            });
            self.patch(&id, ClipPatch::Mark { at_ms, on });
        }
        self.show_marks();
    }

    fn clip_around_mark(&mut self) {
        let Some(mark) = nearest(&self.marks(), self.viewer.position) else {
            return;
        };
        let before = self.settings.clips.clip_seconds;
        if self.editing_id().is_some() {
            self.trim_around(|duration_ms| around(mark, before, duration_ms));
            return;
        }
        let Some(clip) = self.clip(&self.place().clip) else {
            return;
        };
        let mut edit = clip
            .edit
            .unwrap_or_else(|| ClipEdit::whole(clip.duration_ms));
        (edit.start_ms, edit.end_ms) = around(mark, before, clip.duration_ms);
        self.send(Command::SaveCopy {
            id: clip.id,
            edit: Box::new(edit),
        });
        self.toast("info", tr!("Saving the new clip in the background."), None);
    }
}

pub fn connect(ui: &MainWindow) {
    let m = ui.global::<Marks>();
    m.on_go(|t| with(|g| g.seek(f64::from(t))));
    m.on_jump(|direction| {
        with(|g| {
            g.jump_to_mark(direction);
        });
    });
    m.on_around(|| with(Gui::clip_around_mark));
    m.on_add(|| with(|g| g.send(Command::Press(HotkeyAction::AddMark))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_between_marks() {
        let marks = [10.0, 20.0, 60.0];
        assert_eq!(neighbour(&marks, 0.0, 1), Some(10.0));
        assert_eq!(neighbour(&marks, 10.0, 1), Some(20.0));
        assert_eq!(neighbour(&marks, 60.0, 1), None);
        assert_eq!(neighbour(&marks, 60.4, -1), Some(20.0));
        assert_eq!(neighbour(&marks, 10.0, -1), None);
        assert_eq!(nearest(&marks, 45.0), Some(60.0));
        assert_eq!(nearest(&[], 45.0), None);
    }

    #[test]
    fn both_pictures_get_the_mark() {
        let file = |id: &str, offset_ms, marks: &[u64]| ClipRecord {
            id: id.into(),
            duration_ms: 10_000,
            marks: marks.into(),
            pair: Some(medalcraft_core::library::Pair {
                id: "p".into(),
                second: offset_ms > 0,
                offset_ms,
            }),
            ..ClipRecord::default()
        };
        let card = ClipRecord {
            second: Some(Box::new(file("second", 2_000, &[3_001]))),
            ..file("game", 0, &[1_000, 5_000])
        };
        let places = |at, on| -> Vec<u64> {
            let files = in_files(&card, at, on);
            files.into_iter().map(|f| f.1).collect()
        };
        assert_eq!(places(4_000, true), [4_000, 2_000]);
        assert_eq!(places(5_000, false), [5_000, 3_001]);
        // Before the second picture begins, and after the game ends.
        assert_eq!(places(1_000, true), [1_000]);
        assert_eq!(places(1_000, false), [1_000]);
        assert_eq!(places(11_000, true), [9_000]);
    }

    #[test]
    fn a_clip_shows_mostly_what_was_before_the_mark() {
        assert_eq!(around(60.0, 30, 600_000), (30_000, 65_000));
        assert_eq!(around(10.0, 30, 12_000), (0, 12_000));
        assert_eq!(around(0.0, 30, 600_000), (0, 5000));
        assert_eq!(around(600.0, 30, 600_000), (570_000, 600_000));
    }
}
