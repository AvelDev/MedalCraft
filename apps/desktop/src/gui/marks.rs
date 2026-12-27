//! Moments marked by the player or by the game, in the player and in the editor.
use super::{Gui, MainWindow, Marks, events::mark_name, lang::tr, model, with};
use medalcraft_core::{
    edit::{ClipEdit, MIN_LENGTH_MS},
    events::MarkKind,
    hotkey::HotkeyAction,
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
            .filter(|(m, _)| (from..=to).contains(m))
            .collect();
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        marks
    }

    pub(super) fn show_marks(&self) {
        let m = self.ui.global::<Marks>();
        let (from, speed) = (self.viewer.range().0, self.viewer.shown_speed());
        let shown = |mark: f64| ((mark - from) / speed) as f32;
        let marks = self.marked();
        // Before the places: a flag without a look would be one of the player.
        m.set_looks(model(marks.iter().map(|m| look(m.1).into()).collect()));
        m.set_names(model(marks.iter().map(|m| mark_name(m.1).into()).collect()));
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
    fn a_clip_shows_mostly_what_was_before_the_mark() {
        assert_eq!(around(60.0, 30, 600_000), (30_000, 65_000));
        assert_eq!(around(10.0, 30, 12_000), (0, 12_000));
        assert_eq!(around(0.0, 30, 600_000), (0, 5000));
        assert_eq!(around(600.0, 30, 600_000), (570_000, 600_000));
    }
}
