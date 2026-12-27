//! The largest size of files that leave the library and of new clips made from an edit: the
//! choice in the dialogs and what it does to the picture. The work itself is in
//! `medalcraft_capture::edit::fit`.
use super::{Fit, Gui, MainWindow, lang::tr, pair::Copy, text, with};
use crate::form;
use medalcraft_capture::edit::{MediaInfo, fit, output_fps, output_size};
use medalcraft_core::{edit::ClipEdit, library::ClipRecord};
use medalcraft_engine::Command;
use slint::ComponentHandle;

/// What the open dialog is about.
#[derive(Default)]
pub struct Copying {
    /// `None` = a new clip, not a copy.
    what: Option<Copy>,
    /// The choice is for this one time.
    once: bool,
    /// The clip that is too long for the chosen size.
    pub long: Option<String>,
}

/// One file under a limit.
struct File<'a> {
    edit: ClipEdit,
    /// Of the source
    duration_ms: u64,
    info: Option<&'a MediaInfo>,
    /// `None` when the file is always made anew.
    bytes: Option<u64>,
    /// Of sound
    tracks: usize,
}

fn picture_text((width, height): (u32, u32), fps: Option<f32>) -> String {
    let fps = fps.map_or(String::new(), |f| format!(", {f:.0} {}", tr!("fps")));
    tr!("Picture: {size}.", size = format!("{width}×{height}{fps}"))
}

/// What the limit means for the file, and whether the clip is too long for it.
fn note(file: &File, limit: u32) -> (String, bool) {
    if limit == 0 {
        if let Some(info) = file.info
            && file.edit.max_lines + file.edit.max_fps > 0
        {
            let (size, fps) = (output_size(&file.edit, info), output_fps(&file.edit, info));
            return (picture_text(size, Some(fps)), false);
        }
        return (tr!("Best quality, the file may be large.").into(), false);
    }
    let edit = ClipEdit {
        max_megabytes: limit,
        ..file.edit.clone()
    };
    let small = file.bytes.is_some_and(|b| b <= fit::limit_bytes(limit));
    if small && edit.keeps_picture(file.duration_ms) {
        return (
            tr!("This clip fits in the limit without a loss of quality.").into(),
            false,
        );
    }
    let longest = fit::longest_ms(limit, file.tracks);
    if edit.output_ms() > longest {
        return (
            tr!(
                "This clip lasts {length}. With {limit} MB the picture is clear for up to {longest}. Trim the clip or choose a larger limit.",
                length = text::duration(edit.output_ms()),
                limit = limit,
                longest = text::minutes(longest / 1000)
            ),
            true,
        );
    }
    let plan = file.info.and_then(|i| fit::plan(&edit, i, file.tracks));
    let picture = plan.map(|p| {
        let less = (edit.max_fps > 0).then(|| file.info.map(|i| output_fps(&edit, i)));
        format!(" {}", picture_text(p.size, p.fps.or(less.flatten())))
    });
    let picture = picture.unwrap_or_default();
    let text = tr!("The file stays below {limit} MB.", limit = limit);
    (text + &picture, false)
}

/// For two files, the game first. The number is the one that is too long.
fn note_of_both(files: &[File; 2], limit: u32) -> (String, Option<usize>) {
    let notes = files.each_ref().map(|f| note(f, limit));
    match notes {
        // Both have nearly the same length.
        [(text, true), (_, true)] => (text, Some(0)),
        [(text, true), _] => (tr!("The game: {note}", note = text), Some(0)),
        [_, (text, true)] => (tr!("The second screen: {note}", note = text), Some(1)),
        [(text, _), _] if limit == 0 => (text, None),
        _ => {
            let text = tr!(
                "Each of the two files stays below {limit} MB.",
                limit = limit
            );
            (text, None)
        }
    }
}

impl Gui {
    /// `None` when the text of another size is not a size.
    pub(super) fn chosen_size(&self) -> Option<u32> {
        let fit = self.ui.global::<Fit>();
        form::size_at(fit.get_limit(), &fit.get_own())
    }

    fn offer(&mut self, copying: Copying, megabytes: u32) {
        let fit = self.ui.global::<Fit>();
        let (index, own) = form::size_place(megabytes);
        fit.set_limit(index);
        fit.set_own(own.into());
        fit.set_remember(false);
        fit.set_can_remember(!copying.once);
        self.copying = copying;
    }

    /// The size of a new clip made from an edit.
    pub(super) fn choose_new_size(&mut self) {
        self.offer(Copying::default(), 0);
    }

    /// Copies with the remembered size, or asks for one.
    pub(super) fn copy(&mut self, what: Copy) {
        match self.settings.sizes.copy_mb {
            None => self.ask_about_size(what, false, self.settings.sizes.last_mb),
            // The dialog explains it and offers to trim the clip.
            Some(mb) if self.judge(&what, mb).1.is_some() => self.ask_about_size(what, true, mb),
            Some(mb) => self.copy_within(&what, mb),
        }
    }

    /// Another size for one time.
    pub(super) fn copy_once(&mut self, what: Copy) {
        self.ask_about_size(what, true, self.settings.sizes.last_mb);
    }

    fn ask_about_size(&mut self, what: Copy, once: bool, megabytes: u32) {
        let (Copy::One(id) | Copy::Both(id) | Copy::Film(id, _)) = &what;
        if self.clip(id).is_none() {
            return;
        }
        let copying = Copying {
            what: Some(what),
            once,
            long: None,
        };
        self.offer(copying, megabytes);
        self.dialog("fit", Vec::new(), "", "");
    }

    fn file<'a>(&'a self, clip: &ClipRecord, tracks: usize) -> File<'a> {
        let opened = self.editing_id().unwrap_or_else(|| self.place().clip) == clip.id;
        let live = self.live().filter(|_| opened);
        let edit = live
            .or_else(|| clip.edit.clone())
            .unwrap_or_else(|| ClipEdit::whole(clip.duration_ms));
        File {
            edit: edit.clamped(clip.duration_ms),
            duration_ms: clip.duration_ms,
            info: self.viewer.info().filter(|_| opened),
            bytes: Some(clip.size_bytes),
            tracks: tracks.min(clip.audio_tracks as usize),
        }
    }

    /// What the dialog says, and the clip that is too long for the limit.
    fn judge(&self, what: &Copy, megabytes: u32) -> (String, Option<String>) {
        let (Copy::One(id) | Copy::Both(id) | Copy::Film(id, _)) = what;
        let clip = match what {
            Copy::One(_) => self.clip(id),
            _ => self.card(id),
        };
        let Some(clip) = clip else {
            return (String::new(), None);
        };
        let file = self.file(&clip, 1);
        if let (Copy::Both(_), Some(second)) = (what, &clip.second) {
            let files = [file, self.file(second, 1)];
            let (text, long) = note_of_both(&files, megabytes);
            let id = long.map(|i| if i == 0 { &clip.id } else { &second.id });
            return (text, id.cloned());
        }
        let (text, long) = match what {
            Copy::Film(..) => {
                // As long as the game, and its picture has another size.
                let film = File {
                    bytes: None,
                    info: None,
                    tracks: 1,
                    ..file
                };
                note(&film, megabytes)
            }
            _ => note(&file, megabytes),
        };
        (text, long.then_some(clip.id))
    }

    fn show_limit(&mut self, tracks: i32) {
        let size = self.chosen_size();
        let (note, long) = match (size, &self.copying.what) {
            (None, _) => (String::new(), None),
            (Some(mb), Some(what)) => self.judge(what, mb),
            (Some(mb), None) => {
                let clip = self.editing_id().and_then(|id| self.clip(&id));
                clip.map_or((String::new(), None), |clip| {
                    let tracks = usize::try_from(tracks).unwrap_or(1);
                    let mut file = self.file(&clip, tracks);
                    file.edit = self.with_picture(file.edit);
                    let (text, long) = note(&file, mb);
                    (text, long.then_some(clip.id))
                })
            }
        };
        let error = size.is_none().then(text::wrong_size);
        let fit = self.ui.global::<Fit>();
        fit.set_error(error.unwrap_or_default().into());
        fit.set_note(note.into());
        fit.set_too_long(long.is_some());
        self.copying.long = long;
    }

    /// The dialog has been accepted.
    pub(super) fn accept_size(&mut self) {
        let Some(what) = self.copying.what.take() else {
            return;
        };
        let Some(megabytes) = self.chosen_size() else {
            return;
        };
        let remember = !self.copying.once && self.ui.global::<Fit>().get_remember();
        // Enter can be faster than the note under the choice.
        if self.judge(&what, megabytes).1.is_some() {
            self.ask_about_size(what, self.copying.once, megabytes);
            return;
        }
        if let Copy::One(id) = &what
            && self.editing_id().as_ref() == Some(id)
        {
            self.finish_edit("save");
        }
        self.save_sizes(|s| {
            s.last_mb = megabytes;
            if remember {
                s.copy_mb = Some(megabytes);
            }
        });
        self.copy_within(&what, megabytes);
    }

    /// `megabytes`: 0 = any size.
    fn copy_within(&mut self, what: &Copy, megabytes: u32) {
        let made = |c: &ClipRecord| {
            let large = megabytes > 0 && c.size_bytes > fit::limit_bytes(megabytes);
            large || c.edit.is_some()
        };
        let (command, text) = match what.clone() {
            Copy::One(id) => {
                let text = tr!("Preparing the file. It is copied by itself.");
                let text = self.clip(&id).is_some_and(|c| made(&c)).then_some(text);
                let command = match megabytes {
                    0 => Command::PrepareFile(id),
                    _ => Command::PrepareLimited { id, megabytes },
                };
                (command, text)
            }
            Copy::Both(id) => {
                let text = tr!("Preparing the files. They are copied by themselves.");
                let any = self.card(&id).is_some_and(|c| c.files().any(made));
                (Command::PrepareBoth { id, megabytes }, any.then_some(text))
            }
            Copy::Film(id, layout) => {
                let command = Command::PrepareFilm {
                    id,
                    layout,
                    megabytes,
                };
                let text = tr!("Preparing the film. It is copied by itself.");
                (command, Some(text))
            }
        };
        if let Some(text) = text {
            self.toast("info", text, None);
        }
        self.send(command);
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
    use crate::gui::{App, Form, Gif, Lib, offscreen::Offscreen};
    use slint::{ModelRc, SharedString, VecModel, platform::Key};
    use std::{cell::Cell, rc::Rc};

    fn file(info: Option<&MediaInfo>, seconds: u64, bytes: u64) -> File<'_> {
        File {
            edit: ClipEdit::whole(seconds * 1000),
            duration_ms: seconds * 1000,
            info,
            bytes: Some(bytes),
            tracks: 1,
        }
    }

    #[test]
    fn says_what_the_limit_means() {
        let info = MediaInfo {
            duration_ms: 600_000,
            width: 1920,
            height: 1080,
            fps: 60.0,
            ..MediaInfo::default()
        };
        let says = |seconds, limit, bytes| note(&file(Some(&info), seconds, bytes), limit);
        assert!(!says(600, 0, 1 << 30).1);
        let (text, too_long) = says(600, 10, 1 << 30);
        assert!(too_long && text.contains("10:00") && text.contains("Trim"));
        let (text, too_long) = says(30, 10, 1 << 30);
        assert!(!too_long && text.contains("1280×720"), "{text}");
        assert!(says(600, 10, 9_000_000).0.contains("without a loss"));
        // On a card nothing is known about the picture, and a small file is still small.
        assert_eq!(
            note(&file(None, 600, 9_000_000), 10),
            says(600, 10, 9_000_000)
        );
        // A film is always made anew.
        let film = File {
            bytes: None,
            ..file(None, 600, 0)
        };
        assert!(note(&film, 10).1);
        // An edit of a small file changes its picture.
        let mut edited = file(None, 600, 9_000_000);
        edited.edit.brightness = 120;
        assert!(note(&edited, 10).1);
    }

    #[test]
    fn a_pair_says_which_file_is_too_long() {
        let small = || file(None, 600, 9_000_000);
        let large = || file(None, 600, 1 << 30);
        let short = || file(None, 20, 1 << 30);
        let (text, long) = note_of_both(&[large(), small()], 10);
        assert!(text.starts_with("The game: ") && long == Some(0), "{text}");
        let (text, long) = note_of_both(&[short(), large()], 10);
        assert!(text.starts_with("The second screen: ") && long == Some(1));
        let (text, long) = note_of_both(&[large(), large()], 10);
        assert!(text.starts_with("This clip") && long == Some(0));
        let (text, long) = note_of_both(&[short(), small()], 10);
        assert!(text.contains("Each") && text.contains("10 MB") && long.is_none());
        assert!(note_of_both(&[large(), large()], 0).1.is_none());
    }

    /// The window alone, with what `Gui` would answer.
    fn opened(dialog: &str) -> (Offscreen, Rc<Cell<u32>>) {
        let o = Offscreen::new(1280, 800);
        let app = o.ui.global::<App>();
        app.set_view("library".into());
        let accepted = Rc::new(Cell::new(0));
        let count = Rc::clone(&accepted);
        app.on_dialog_accept(move || count.set(count.get() + 1));
        let weak = o.ui.as_weak();
        o.ui.global::<Fit>().on_changed(move |_| {
            let ui = weak.unwrap();
            let fit = ui.global::<Fit>();
            let size = form::size_at(fit.get_limit(), &fit.get_own());
            let error = size.is_none().then(text::wrong_size);
            fit.set_error(error.unwrap_or_default().into());
        });
        app.set_dialog(dialog.into());
        o.press_nothing();
        (o, accepted)
    }

    #[test]
    fn a_size_is_chosen_with_a_few_keys() {
        let (o, accepted) = opened("fit");
        let fit = o.ui.global::<Fit>();
        fit.set_can_remember(true);
        fit.set_note("The file stays below 20 MB. Picture: 1920×1080, 60 fps.".into());
        o.press(Key::Return);
        assert_eq!((accepted.get(), fit.get_limit()), (1, 0), "the last choice");
        o.press(Key::RightArrow);
        o.press(Key::RightArrow);
        assert_eq!(fit.get_limit(), 2);
        o.picture("copy-20");
        o.press(Key::Return);
        assert_eq!(accepted.get(), 2);
        o.press(Key::LeftArrow);
        assert_eq!(fit.get_limit(), 1);

        // Another size: the field takes the keys at once and a wrong one is not accepted.
        for _ in 0..4 {
            o.press(Key::RightArrow);
        }
        assert_eq!(fit.get_limit(), 5);
        assert!(!fit.get_error().is_empty());
        o.press(Key::Return);
        assert_eq!(accepted.get(), 2);
        o.picture("copy-other-wrong");
        o.press("3");
        o.press("5");
        assert_eq!(
            (fit.get_own().as_str(), fit.get_error().as_str()),
            ("35", "")
        );
        o.press(Key::Return);
        assert_eq!(accepted.get(), 3);

        // Too long: nothing to accept, only to trim.
        fit.set_too_long(true);
        o.press(Key::Return);
        assert_eq!(accepted.get(), 3);
        o.press(Key::Escape);
        assert_eq!(o.ui.global::<App>().get_dialog(), "");
    }

    #[test]
    fn the_checkbox_is_reached_with_tab() {
        let (o, accepted) = opened("fit");
        let fit = o.ui.global::<Fit>();
        fit.set_can_remember(true);
        o.press_nothing();
        for _ in 0..7 {
            o.press(Key::Tab);
        }
        o.press(Key::Space);
        assert!(fit.get_remember());
        o.picture("copy-remember");
        assert_eq!(accepted.get(), 0);
    }

    #[test]
    fn a_gif_has_the_same_sizes_but_always_a_limit() {
        let (o, accepted) = opened("gif");
        let gif = o.ui.global::<Gif>();
        gif.set_note("From 0:03 to 0:08.".into());
        assert_eq!(gif.get_limit(), 1);
        o.press(Key::Return);
        assert_eq!(accepted.get(), 1);
        o.picture("gif");
    }

    #[test]
    fn cards_and_settings_have_room_for_the_new_texts() {
        // Pictures for people; here only that nothing breaks while they are drawn.
        for code in ["en", "pl", "de"] {
            let draw = move || {
                let o = Offscreen::new(1280, 1400);
                crate::gui::lang::use_language(code);
                crate::gui::lang::show();
                let item = |id: &str, status: &str, text: &str, part: f32| crate::gui::ClipItem {
                    id: id.into(),
                    title: format!("Clip {id}").into(),
                    game: "Hades".into(),
                    when: "14:05".into(),
                    duration: "0:30".into(),
                    kind: "clip".into(),
                    size: "123 MB".into(),
                    status: status.into(),
                    status_text: text.into(),
                    progress: -1.0,
                    shrinks: status == "smaller",
                    smaller: part,
                    primary: tr!("Copy file").into(),
                    ..Default::default()
                };
                let working = tr!("Shrinking {percent}%", percent = 45);
                let cells = vec![
                    item("a", "smaller", tr!("Waiting to shrink"), -1.0),
                    item("b", "smaller", &working, 0.45),
                    item("c", "disk", tr!("On the disk"), -1.0),
                ];
                let row = crate::gui::ClipRow {
                    headed: false,
                    cells: ModelRc::new(VecModel::from(cells)),
                };
                let lib = o.ui.global::<Lib>();
                lib.set_rows(ModelRc::new(VecModel::from(vec![row])));
                lib.set_loading(false);
                lib.set_found(3);
                lib.set_count_all(3);
                o.ui.global::<App>().set_view("library".into());
                o.press_nothing();
                o.picture(&format!("cards-{code}"));

                let form = o.ui.global::<Form>();
                form.set_section("storage".into());
                form.set_copy_size(6);
                form.set_copy_own("35".into());
                form.set_shrink_size(3);
                o.ui.global::<App>().set_view("settings".into());
                o.press_nothing();
                o.picture(&format!("settings-{code}"));

                let fit = o.ui.global::<Fit>();
                fit.set_can_remember(true);
                fit.set_remember(true);
                fit.set_limit(2);
                fit.set_note(tr!("The file stays below {limit} MB.", limit = 20).into());
                o.ui.global::<App>().set_dialog(SharedString::from("fit"));
                o.press_nothing();
                o.picture(&format!("dialog-{code}"));
            };
            std::thread::spawn(draw).join().unwrap();
        }
    }
}
