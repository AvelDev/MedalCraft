//! Clip editor: the Slint globals hold the live values, this module turns them into a
//! `ClipEdit`, keeps the undo history and stores the result.
use super::{Edit, Gui, MainWindow, TextItem, model, player, text, with};
use medalcraft_capture::edit as media;
use medalcraft_core::{
    edit::{ClipEdit, MIN_LENGTH_MS, Ratio, TextOverlay, TextStyle},
    library::{ClipPatch, ClipRecord},
};
use medalcraft_engine::Command;
use slint::{Color, ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer};
use std::sync::Arc;

const MAX_HISTORY: usize = 100;
/// Pictures on the timeline and their height in pixels.
const STRIP: (u32, u32) = (20, 72);
const WAVE: (u32, u32) = (1600, 64);
const WAVE_COLORS: [u32; 2] = [0x9b_7b_f0, 0x5f_c9_a4];

pub struct Editing {
    id: String,
    duration_ms: u64,
    /// Last saved state; leaving with anything else keeps a draft.
    saved: ClipEdit,
    had_draft: bool,
    history: Vec<ClipEdit>,
    at: usize,
    tool: String,
    /// Work for the timeline stops when the editor closes.
    open: Arc<()>,
}

impl Editing {
    fn new(c: &ClipRecord) -> Self {
        let whole = || ClipEdit::whole(c.duration_ms);
        let saved = c.edit.clone().unwrap_or_else(whole).clamped(c.duration_ms);
        let current = c
            .draft
            .clone()
            .map_or_else(|| saved.clone(), |d| d.clamped(c.duration_ms));
        Self {
            id: c.id.clone(),
            duration_ms: c.duration_ms,
            saved,
            had_draft: c.draft.is_some(),
            history: vec![current],
            at: 0,
            tool: "trim".into(),
            open: Arc::default(),
        }
    }

    fn current(&self) -> &ClipEdit {
        &self.history[self.at]
    }

    fn commit(&mut self, edit: ClipEdit) -> bool {
        if edit == *self.current() {
            return false;
        }
        self.history.truncate(self.at + 1);
        self.history.push(edit);
        if self.history.len() > MAX_HISTORY {
            self.history.remove(0);
        }
        self.at = self.history.len() - 1;
        true
    }

    fn travel(&mut self, by: isize) -> bool {
        match self.at.checked_add_signed(by) {
            Some(i) if i < self.history.len() => {
                self.at = i;
                true
            }
            _ => false,
        }
    }
}

fn ms(seconds: f32) -> u64 {
    (f64::from(seconds.max(0.0)) * 1000.0).round() as u64
}

fn seconds(ms: u64) -> f32 {
    (ms as f64 / 1000.0) as f32
}

fn percent<T: TryFrom<i32> + Default>(v: f32) -> T {
    T::try_from(v.round() as i32).unwrap_or_default()
}

const RATIOS: [Ratio; 4] = [
    Ratio::Original,
    Ratio::Vertical,
    Ratio::Square,
    Ratio::Portrait,
];
const STYLES: [TextStyle; 3] = [TextStyle::Shadow, TextStyle::Box, TextStyle::Outline];

fn choice<T: Copy>(all: &[T], i: i32) -> T {
    usize::try_from(i)
        .ok()
        .and_then(|i| all.get(i).copied())
        .unwrap_or(all[0])
}

fn index<T: PartialEq>(all: &[T], v: &T) -> i32 {
    all.iter().position(|a| a == v).unwrap_or(0) as i32
}

fn read(e: &Edit, duration_ms: u64) -> ClipEdit {
    ClipEdit {
        start_ms: ms(e.get_start()),
        end_ms: ms(e.get_end()),
        ratio: choice(&RATIOS, e.get_ratio()),
        pan: percent(e.get_pan()),
        brightness: percent(e.get_brightness()),
        contrast: percent(e.get_contrast()),
        saturation: percent(e.get_saturation()),
        texts: e
            .get_texts()
            .iter()
            .map(|t| TextOverlay {
                text: t.text.to_string(),
                x: percent(t.x),
                y: percent(t.y),
                size: percent(t.size),
                color: t.color.as_argb_encoded() & 0xff_ff_ff,
                style: choice(&STYLES, t.style),
                start_ms: ms(t.start),
                end_ms: ms(t.end),
            })
            .collect(),
        game_volume: percent(e.get_game_volume()),
        mic_volume: percent(e.get_mic_volume()),
        game_muted: e.get_game_muted(),
        mic_muted: e.get_mic_muted(),
    }
    .clamped(duration_ms)
}

fn write(e: &Edit, v: &ClipEdit) {
    e.set_start(seconds(v.start_ms));
    e.set_end(seconds(v.end_ms));
    e.set_ratio(index(&RATIOS, &v.ratio));
    e.set_pan(v.pan.into());
    e.set_brightness(v.brightness.into());
    e.set_contrast(v.contrast.into());
    e.set_saturation(v.saturation.into());
    e.set_game_volume(v.game_volume.into());
    e.set_mic_volume(v.mic_volume.into());
    e.set_game_muted(v.game_muted);
    e.set_mic_muted(v.mic_muted);
    let texts: Vec<TextItem> = v
        .texts
        .iter()
        .map(|t| TextItem {
            text: t.text.as_str().into(),
            x: t.x.into(),
            y: t.y.into(),
            size: t.size.into(),
            color: Color::from_argb_encoded(0xff00_0000 | t.color),
            style: index(&STYLES, &t.style),
            start: seconds(t.start_ms),
            end: seconds(t.end_ms),
        })
        .collect();
    if e.get_selected() >= texts.len() as i32 {
        e.set_selected(-1);
    }
    e.set_texts(model(texts));
}

impl Gui {
    pub(super) fn open_editor(&mut self, id: &str) {
        let Some(c) = self.clip(id) else { return };
        self.reset_stage();
        let editing = Editing::new(&c);
        let e = self.ui.global::<Edit>();
        e.set_clip_id(id.into());
        e.set_title(c.title.as_str().into());
        e.set_duration(seconds(c.duration_ms).max(0.1));
        e.set_audio_tracks(c.audio_tracks as i32);
        e.set_strip(Image::default());
        e.set_wave_game(Image::default());
        e.set_wave_mic(Image::default());
        e.set_tool("trim".into());
        e.set_selected(-1);
        write(&e, editing.current());
        e.set_open(true);
        self.viewer
            .load(&c.path, editing.current().clone(), false, false);
        self.editing = Some(editing);
        self.show_edit_state();
    }

    /// The file has been read: true length, picture shape, timeline pictures.
    pub(super) fn start_editing(&mut self) {
        let (Some(editing), Some(info), Some(ffmpeg)) =
            (&mut self.editing, self.viewer.info(), self.viewer.ffmpeg())
        else {
            return;
        };
        let e = self.ui.global::<Edit>();
        if editing.duration_ms != info.duration_ms {
            // Clips that ended at the old length end at the new one.
            let old = editing.duration_ms;
            let fix = |v: &mut ClipEdit| {
                if v.end_ms >= old {
                    v.end_ms = info.duration_ms;
                }
                *v = v.clone().clamped(info.duration_ms);
            };
            fix(&mut editing.saved);
            editing.history.iter_mut().for_each(fix);
            editing.duration_ms = info.duration_ms;
            e.set_duration(seconds(info.duration_ms).max(0.1));
            write(&e, editing.current());
        }
        e.set_source_aspect(info.width as f32 / info.height.max(1) as f32);
        e.set_audio_tracks(info.audio_tracks as i32);
        let (id, info, ffmpeg) = (editing.id.clone(), info.clone(), ffmpeg.clone());
        let open = Arc::downgrade(&editing.open);
        let Some(path) = self.clip(&id).map(|c| c.path) else {
            return;
        };
        std::thread::spawn(move || {
            let show = |id: &str, set: Box<dyn FnOnce(&Edit) + Send>| {
                let id = id.to_owned();
                super::post(move |g| {
                    if g.editing.as_ref().is_some_and(|e| e.id == id) {
                        set(&g.ui.global::<Edit>());
                    }
                });
            };
            let strip =
                media::filmstrip(&ffmpeg, &path, &info, STRIP.0, STRIP.1, |data, (w, h)| {
                    let picture = player::Picture::clone_from_slice(data, w, h);
                    show(
                        &id,
                        Box::new(move |e| e.set_strip(Image::from_rgb8(picture))),
                    );
                    open.strong_count() > 0
                });
            if let Err(e) = strip {
                tracing::warn!(error = %e, "no timeline pictures");
            }
            for track in 0..info.audio_tracks.min(2) {
                if open.strong_count() == 0 {
                    return;
                }
                let color = WAVE_COLORS[track as usize];
                match media::waveform(&ffmpeg, &path, track, color, WAVE) {
                    Ok(data) => {
                        let picture = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                            &data, WAVE.0, WAVE.1,
                        );
                        show(
                            &id,
                            Box::new(move |e| {
                                let image = Image::from_rgba8(picture);
                                if track == 0 {
                                    e.set_wave_game(image);
                                } else {
                                    e.set_wave_mic(image);
                                }
                            }),
                        );
                    }
                    Err(e) => tracing::warn!(error = %e, "no waveform"),
                }
            }
        });
    }

    fn live(&self) -> Option<ClipEdit> {
        let editing = self.editing.as_ref()?;
        Some(read(&self.ui.global::<Edit>(), editing.duration_ms))
    }

    /// Timer: bring the preview up to date with the controls.
    pub(super) fn follow_edit(&mut self) {
        let Some(live) = self.live() else { return };
        let tool = self.ui.global::<Edit>().get_tool();
        self.viewer.set_edit(player::for_tool(&live, &tool));
        self.show_edit_state();
    }

    fn show_edit_state(&self) {
        let (Some(editing), Some(live)) = (&self.editing, self.live()) else {
            return;
        };
        let e = self.ui.global::<Edit>();
        e.set_dirty(live != editing.saved);
        e.set_can_undo(editing.at > 0);
        e.set_can_redo(editing.at + 1 < editing.history.len());
        e.set_summary(
            format!(
                "Zostaje {} z {}",
                text::clock(seconds(live.length_ms())),
                text::clock(seconds(editing.duration_ms))
            )
            .into(),
        );
    }

    fn commit_edit(&mut self) {
        let Some(live) = self.live() else { return };
        let changed = self
            .editing
            .as_mut()
            .is_some_and(|editing| editing.commit(live));
        if changed {
            self.replay_edit();
        }
    }

    /// Running playback uses the old picture filters: start it again in place.
    fn replay_edit(&mut self) {
        self.follow_edit();
        if self.viewer.is_playing() {
            self.viewer.play();
        }
        self.show_position();
    }

    fn set_live(&mut self, change: impl FnOnce(&Edit)) {
        change(&self.ui.global::<Edit>());
        self.commit_edit();
    }

    pub(super) fn travel_edits(&mut self, by: isize) {
        // A change still being made counts as a step of its own.
        self.commit_edit();
        if let Some(editing) = &mut self.editing
            && editing.travel(by)
        {
            write(&self.ui.global::<Edit>(), editing.current());
            self.replay_edit();
        }
    }

    /// Trim start or end at the playhead.
    pub(super) fn mark(&mut self, start: bool) {
        let at = self.viewer.position as f32;
        let min = seconds(MIN_LENGTH_MS);
        self.set_live(|e| {
            if start {
                e.set_start(at.min(e.get_end() - min).max(0.0));
            } else {
                e.set_end(at.max(e.get_start() + min).min(e.get_duration()));
            }
        });
    }

    fn add_text(&mut self) {
        let at = self.viewer.position as f32;
        self.viewer.pause();
        self.set_live(|e| {
            let (from, to) = (e.get_start(), e.get_end());
            let start = if at >= to - 0.5 { from } else { at.max(from) };
            let mut texts: Vec<TextItem> = e.get_texts().iter().collect();
            texts.push(TextItem {
                text: "Twój tekst".into(),
                x: 50.0,
                y: 50.0,
                size: 9.0,
                color: Color::from_rgb_u8(255, 255, 255),
                style: 0,
                start,
                end: (start + 3.0).min(to),
            });
            let last = texts.len() as i32 - 1;
            e.set_texts(model(texts));
            e.set_selected(last);
        });
    }

    pub(super) fn remove_text(&mut self) {
        self.set_live(|e| {
            let Ok(i) = usize::try_from(e.get_selected()) else {
                return;
            };
            let mut texts: Vec<TextItem> = e.get_texts().iter().collect();
            if i < texts.len() {
                texts.remove(i);
            }
            e.set_selected(-1);
            e.set_texts(model(texts));
        });
    }

    fn stored(&self, edit: &ClipEdit) -> Option<ClipEdit> {
        let editing = self.editing.as_ref()?;
        (!edit.is_noop(editing.duration_ms)).then(|| edit.clone())
    }

    /// save | copy | share
    pub(super) fn finish_edit(&mut self, how: &str) {
        self.commit_edit();
        let Some(live) = self.live() else { return };
        let Some(id) = self.editing.as_ref().map(|e| e.id.clone()) else {
            return;
        };
        if how == "copy" {
            self.viewer.pause();
            self.show_position();
            self.send(Command::SaveCopy {
                id,
                edit: Box::new(live),
            });
            self.toast("info", "Zapisuję nowy klip w tle.", None);
            return;
        }
        let edit = self.stored(&live);
        let changed = self.editing.as_ref().is_some_and(|e| e.saved != live);
        if changed {
            self.patch(&id, ClipPatch::Edit(edit.clone()));
            if let Some(editing) = &mut self.editing {
                editing.saved = live;
                editing.had_draft = false;
            }
            // `share` below must already see the edit.
            if let Some(c) = self.status.clips.iter_mut().find(|c| c.id == id) {
                (c.edit, c.draft, c.link, c.remote_id) = (edit, None, None, None);
            }
            self.show_edit_state();
        }
        if how == "share" {
            self.share(&id);
        } else if changed {
            self.toast("ok", "Zapisano. Oryginał zostaje bez zmian.", None);
        }
    }

    pub(super) fn keep_draft(&mut self) {
        let (Some(live), Some(editing)) = (self.live(), &self.editing) else {
            return;
        };
        let draft = (live != editing.saved).then_some(live);
        if draft.is_none() && !editing.had_draft {
            return;
        }
        let id = editing.id.clone();
        let kept = draft.is_some();
        // Reopening before the engine answers must find the same state.
        if let Some(c) = self.status.clips.iter_mut().find(|c| c.id == id) {
            if c.draft == draft {
                return;
            }
            c.draft.clone_from(&draft);
        } else {
            return;
        }
        self.patch(&id, ClipPatch::Draft(draft));
        if kept {
            self.toast("info", "Zmiany czekają w szkicach.", None);
        }
    }
}

pub fn connect(ui: &MainWindow) {
    let e = ui.global::<Edit>();
    e.on_touch(|| with(Gui::follow_edit));
    e.on_commit(|| with(Gui::commit_edit));
    e.on_tool_changed(|| {
        with(|g| {
            let e = g.ui.global::<Edit>();
            let tool = e.get_tool().to_string();
            if tool == "text" && e.get_selected() < 0 && e.get_texts().row_count() > 0 {
                e.set_selected(0);
            }
            if let Some(editing) = &mut g.editing
                && editing.tool != tool
            {
                editing.tool = tool;
                g.replay_edit();
            }
        });
    });
    e.on_undo(|| with(|g| g.travel_edits(-1)));
    e.on_redo(|| with(|g| g.travel_edits(1)));
    e.on_last(|n| {
        with(|g| {
            g.set_live(|e| {
                e.set_end(e.get_duration());
                e.set_start((e.get_duration() - n as f32).max(0.0));
            });
            let start = f64::from(g.ui.global::<Edit>().get_start());
            g.seek(start);
        });
    });
    e.on_whole(|| {
        with(|g| {
            g.set_live(|e| {
                e.set_start(0.0);
                e.set_end(e.get_duration());
            });
        });
    });
    e.on_set_start_here(|| with(|g| g.mark(true)));
    e.on_set_end_here(|| with(|g| g.mark(false)));
    e.on_preset(|i| {
        let (b, c, s) = match i {
            1 => (102.0, 115.0, 135.0),
            2 => (104.0, 92.0, 80.0),
            3 => (118.0, 104.0, 108.0),
            4 => (102.0, 112.0, 0.0),
            _ => (100.0, 100.0, 100.0),
        };
        with(|g| {
            g.set_live(|e| {
                e.set_brightness(b);
                e.set_contrast(c);
                e.set_saturation(s);
            });
        });
    });
    e.on_add_text(|| with(Gui::add_text));
    e.on_remove_text(|| with(Gui::remove_text));
    e.on_finish(|how| {
        with(|g| {
            // A new clip leaves the open one as it was.
            g.finish_edit(&how);
            if how != "copy" {
                g.refresh_library();
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> ClipRecord {
        ClipRecord {
            id: "a".into(),
            duration_ms: 10_000,
            ..ClipRecord::default()
        }
    }

    #[test]
    fn a_draft_opens_as_unsaved_changes() {
        let mut c = record();
        c.draft = Some(ClipEdit {
            start_ms: 2000,
            ..ClipEdit::whole(10_000)
        });
        let e = Editing::new(&c);
        assert_eq!(e.saved, ClipEdit::whole(10_000));
        assert_eq!(e.current().start_ms, 2000);
    }

    #[test]
    fn undo_history_branches() {
        let mut e = Editing::new(&record());
        let with_start = |start_ms| ClipEdit {
            start_ms,
            ..ClipEdit::whole(10_000)
        };
        assert!(e.commit(with_start(1000)));
        assert!(!e.commit(with_start(1000)));
        assert!(e.commit(with_start(2000)));
        assert!(e.travel(-1) && e.travel(-1) && !e.travel(-1));
        assert_eq!(e.current().start_ms, 0);
        assert!(e.commit(with_start(3000)));
        assert!(!e.travel(1));
        assert_eq!(e.history.len(), 2);
    }
}
