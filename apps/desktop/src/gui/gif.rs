//! A few seconds of a clip as a GIF: the choice in the dialog and what it covers.
use super::{Gif, Gui, MainWindow, lang::tr, text, with};
use medalcraft_core::edit::{ClipEdit, MIN_LENGTH_MS};
use medalcraft_engine::Command;
use slint::ComponentHandle;

const SECONDS: [u64; 3] = [3, 5, 10];
const LIMITS: [u32; 3] = [10, 25, 50];

fn chosen<T: Copy>(all: &[T], i: i32) -> T {
    let i = usize::try_from(i).unwrap_or(0);
    all.get(i).copied().unwrap_or(all[0])
}

/// The part from here on, in the time of the source. At the end of the clip it is the last
/// part. Tenths of a second are exact enough and make a readable name.
fn part(edit: &ClipEdit, at_ms: u64, seconds: u64) -> (u64, u64) {
    let length = (seconds as f64 * 1000.0 * edit.speed_factor()) as u64;
    let last = edit.end_ms.saturating_sub(length.max(MIN_LENGTH_MS));
    let start = at_ms.min(last).max(edit.start_ms).div_ceil(100) * 100;
    (start, (start + length).min(edit.end_ms))
}

impl Gui {
    pub(super) fn ask_about_gif(&mut self) {
        let id = self.editing_id().unwrap_or_else(|| self.place().clip);
        if self.viewer.info().is_some() {
            self.dialog("gif", vec![id], "", "");
        }
    }

    fn gif_part(&self) -> (u64, u64) {
        let edit = self.live().unwrap_or_else(|| self.viewer.edit.clone());
        let seconds = chosen(&SECONDS, self.ui.global::<Gif>().get_length());
        part(&edit, (self.viewer.position * 1000.0) as u64, seconds)
    }

    fn show_gif_part(&self) {
        let (start, end) = self.gif_part();
        let (from, speed) = (self.viewer.range().0, self.viewer.shown_speed());
        let shown = |ms: u64| text::clock(((ms as f64 / 1000.0 - from) / speed) as f32);
        let note = tr!(
            "From {start} to {end}. Choose the place on the timeline. A GIF has no sound.",
            start = shown(start),
            end = shown(end)
        );
        self.ui.global::<Gif>().set_note(note.into());
    }

    /// The dialog has been accepted.
    pub(super) fn copy_gif(&mut self, id: String) {
        let (start_ms, end_ms) = self.gif_part();
        if self.editing_id().as_ref() == Some(&id) {
            self.finish_edit("save");
        }
        let megabytes = chosen(&LIMITS, self.ui.global::<Gif>().get_limit());
        self.send(Command::PrepareGif {
            id,
            start_ms,
            end_ms,
            megabytes,
        });
        self.toast(
            "info",
            tr!("Preparing the GIF. It is copied by itself."),
            None,
        );
    }
}

pub fn connect(ui: &MainWindow) {
    ui.global::<Gif>().on_changed(|| {
        // The dialog is made while the caller still holds the application.
        slint::Timer::single_shot(std::time::Duration::ZERO, || with(|g| g.show_gif_part()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::edit::MAX_GIF_MS;

    #[test]
    fn a_part_stays_inside_the_clip() {
        let mut edit = ClipEdit {
            start_ms: 2_000,
            ..ClipEdit::whole(20_000)
        };
        assert_eq!(part(&edit, 5_040, 3), (5_100, 8_100));
        assert_eq!(part(&edit, 20_000, 5), (15_000, 20_000));
        assert_eq!(part(&edit, 0, 10), (2_000, 12_000));
        edit.speed = 200;
        assert_eq!(part(&edit, 4_000, 5), (4_000, 14_000));
        edit.end_ms = 4_000;
        assert_eq!(part(&edit, 3_000, 10), (2_000, 4_000));
        for speed in medalcraft_core::edit::SPEEDS {
            let e = ClipEdit {
                speed,
                ..ClipEdit::whole(90_000)
            };
            let (start_ms, end_ms) = part(&e, 0, 10);
            let e = ClipEdit {
                start_ms,
                end_ms,
                ..e
            };
            assert_eq!(e.output_ms(), MAX_GIF_MS);
        }
    }
}
