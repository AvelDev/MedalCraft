//! Copies of clips and new clips that have to stay below a size: the choice in the dialogs
//! and what it does to the picture. The work itself is in `medalcraft_capture::edit::fit`.
use super::{Fit, Gui, MainWindow, text, with};
use medalcraft_capture::edit::{MediaInfo, fit};
use medalcraft_core::edit::ClipEdit;
use medalcraft_engine::Command;
use slint::ComponentHandle;

const LIMITS: [u32; 4] = [0, 10, 25, 50];

/// What the dialog says, and whether the clip is too long for the limit.
fn note(edit: &ClipEdit, info: Option<&MediaInfo>, bytes: u64, tracks: usize) -> (String, bool) {
    let limit = edit.max_megabytes;
    if limit == 0 {
        return ("Najlepsza jakość, plik może być duży.".into(), false);
    }
    let small = bytes <= fit::limit_bytes(limit);
    if small && info.is_some_and(|i| edit.keeps_picture(i.duration_ms)) {
        return (
            "Ten klip mieści się w limicie bez utraty jakości.".into(),
            false,
        );
    }
    let longest = fit::longest_ms(limit, tracks);
    if edit.output_ms() > longest {
        return (
            format!(
                "Ten klip trwa {}. Przy {limit} MB obraz będzie wyraźny najwyżej przez {}. \
                 Przytnij klip albo wybierz większy limit.",
                text::duration(edit.output_ms()),
                text::minutes(longest / 1000)
            ),
            true,
        );
    }
    let picture = info.and_then(|i| fit::plan(edit, i, tracks)).map(|p| {
        let fps = p.fps.map_or(String::new(), |f| format!(", {f:.0} kl./s"));
        format!(" Obraz: {}×{}{fps}.", p.size.0, p.size.1)
    });
    let picture = picture.unwrap_or_default();
    (format!("Plik nie przekroczy {limit} MB.{picture}"), false)
}

impl Gui {
    pub(super) fn limit(&self) -> u32 {
        let chosen = usize::try_from(self.ui.global::<Fit>().get_limit()).unwrap_or(0);
        LIMITS.get(chosen).copied().unwrap_or(0)
    }

    pub(super) fn ask_about_size(&mut self, id: &str) {
        if self.clip(id).is_none() {
            return;
        }
        self.ui.global::<Fit>().set_limit(1);
        self.dialog("fit", vec![id.into()], "", "");
    }

    fn show_limit(&self, tracks: i32) {
        let opened = self.editing_id().unwrap_or_else(|| self.place().clip);
        let id = self.subject.first().cloned().unwrap_or(opened.clone());
        let Some(clip) = self.clip(&id) else { return };
        let info = self.viewer.info().filter(|_| id == opened);
        let edit = self.live().filter(|_| id == opened).or(clip.edit);
        let mut edit = edit
            .unwrap_or_else(|| ClipEdit::whole(clip.duration_ms))
            .clamped(clip.duration_ms);
        edit.max_megabytes = self.limit();
        let tracks = usize::try_from(tracks)
            .unwrap_or(1)
            .min(clip.audio_tracks as usize);
        let (text, too_long) = note(&edit, info, clip.size_bytes, tracks);
        let fit = self.ui.global::<Fit>();
        fit.set_note(text.into());
        fit.set_too_long(too_long);
    }

    /// The dialog has been accepted.
    pub(super) fn copy_limited(&mut self, id: String) {
        if self.editing_id().as_ref() == Some(&id) {
            self.finish_edit("save");
        }
        let megabytes = self.limit();
        self.toast("info", "Przygotowuję plik. Skopiuje się sam.", None);
        self.send(if megabytes == 0 {
            Command::PrepareFile(id)
        } else {
            Command::PrepareLimited { id, megabytes }
        });
    }
}

pub fn connect(ui: &MainWindow) {
    ui.global::<Fit>().on_changed(|tracks| {
        // The dialog is made while the caller still holds the application.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            with(|g| g.show_limit(tracks));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_the_limit_means() {
        let info = MediaInfo {
            duration_ms: 600_000,
            width: 1920,
            height: 1080,
            fps: 60.0,
            ..MediaInfo::default()
        };
        let says = |seconds: u64, max_megabytes, bytes| {
            let edit = ClipEdit {
                max_megabytes,
                ..ClipEdit::whole(seconds * 1000)
            };
            note(&edit, Some(&info), bytes, 1)
        };
        assert!(!says(600, 0, 1 << 30).1);
        let (text, too_long) = says(600, 10, 1 << 30);
        assert!(too_long && text.contains("10:00") && text.contains("Przytnij"));
        let (text, too_long) = says(30, 10, 1 << 30);
        assert!(!too_long && text.contains("1280×720"), "{text}");
        assert!(says(600, 10, 9_000_000).0.contains("bez utraty"));
    }
}
