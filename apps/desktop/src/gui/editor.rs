//! Clip editor: the Slint globals hold the live values, this module turns them into a
//! `ClipEdit`, keeps the undo history and stores the result.
use super::{
    AudioLane, CheckItem, Edit, Gui, MainWindow, TextItem, VolumeItem, lang, lang::tr, model, pair,
    player, text, with,
};
use medalcraft_capture::edit as media;
use medalcraft_core::{
    edit::{ClipEdit, MIN_LENGTH_MS, Ratio, SPEEDS, TextOverlay, TextStyle, VolumePart},
    library::{ClipPatch, ClipRecord},
    media::Sound,
};
use medalcraft_engine::Command;
use slint::{Color, ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// A change that nothing follows for this long is kept as the draft.
const SETTLE: Duration = Duration::from_secs(1);
const MAX_HISTORY: usize = 100;
/// Pictures on the timeline and their height in pixels.
const STRIP: (u32, u32) = (20, 72);
const WAVE: (u32, u32) = (1600, 64);
const WAVE_COLORS: [u32; 3] = [0x9b_7b_f0, 0x6f_a8_f5, 0x5f_c9_a4];
/// Seconds that change around the playhead when nothing is marked.
const PART: f32 = 2.0;

pub struct Editing {
    id: String,
    duration_ms: u64,
    /// Last saved state; leaving with anything else keeps a draft.
    saved: ClipEdit,
    /// What the library keeps as the draft.
    draft: Option<ClipEdit>,
    /// The latest change and when it was made.
    fresh: Option<(ClipEdit, Instant)>,
    /// The draft was changed since the editor opened.
    drafted: bool,
    history: Vec<ClipEdit>,
    at: usize,
    tool: String,
    /// The library knows what the tracks are.
    known: bool,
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
            draft: c.draft.clone(),
            fresh: None,
            drafted: false,
            history: vec![current],
            at: 0,
            tool: "trim".into(),
            known: !c.sounds.is_empty(),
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

    /// What has to become the draft.
    fn unsaved(&self, live: ClipEdit) -> Option<ClipEdit> {
        (live != self.saved).then_some(live)
    }

    /// Whether the draft is out of date and the changes have stopped for a moment.
    fn settled(&mut self, live: ClipEdit) -> bool {
        match &self.fresh {
            Some((last, since)) if *last == live => {
                since.elapsed() >= SETTLE && self.unsaved(live) != self.draft
            }
            _ => {
                self.fresh = Some((live, Instant::now()));
                false
            }
        }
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

fn sound(i: i32) -> Option<Sound> {
    Sound::ALL.get(usize::try_from(i).ok()?).copied()
}

/// Names of the tracks for the user. A single track of an unknown file is just the sound.
fn lanes(sounds: &[Sound], named: bool) -> Vec<AudioLane> {
    let lane = |s: &Sound| AudioLane {
        sound: index(&Sound::ALL, s),
        name: match sounds.len() {
            1 if !named => tr!("Audio"),
            _ => text::sound(*s),
        }
        .into(),
        volume: 100.0,
        muted: false,
        wave: Image::default(),
    };
    sounds.iter().map(lane).collect()
}

/// `base` holds what the controls do not show: the volume of a track that is not there.
fn read(e: &Edit, base: &ClipEdit, duration_ms: u64) -> ClipEdit {
    let mut edit = ClipEdit {
        start_ms: ms(e.get_start()),
        end_ms: ms(e.get_end()),
        ratio: choice(&RATIOS, e.get_ratio()),
        pan: percent(e.get_pan()),
        brightness: percent(e.get_brightness()),
        contrast: percent(e.get_contrast()),
        saturation: percent(e.get_saturation()),
        speed: choice(&SPEEDS, e.get_speed()),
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
        solo: sound(e.get_solo()),
        volume_parts: e
            .get_parts()
            .iter()
            .filter_map(|p| {
                Some(VolumePart {
                    sound: sound(p.sound)?,
                    start_ms: ms(p.start),
                    end_ms: ms(p.end),
                    volume: percent(p.volume),
                })
            })
            .collect(),
        ..base.clone()
    };
    for lane in e.get_lanes().iter() {
        if let Some(sound) = sound(lane.sound) {
            edit.set_volume(sound, percent(lane.volume));
            edit.set_muted(sound, lane.muted);
        }
    }
    edit.clamped(duration_ms)
}

fn write(e: &Edit, v: &ClipEdit) {
    e.set_start(seconds(v.start_ms));
    e.set_end(seconds(v.end_ms));
    e.set_ratio(index(&RATIOS, &v.ratio));
    e.set_pan(v.pan.into());
    e.set_brightness(v.brightness.into());
    e.set_contrast(v.contrast.into());
    e.set_saturation(v.saturation.into());
    e.set_speed(index(&SPEEDS, &v.speed));
    let rows = e.get_lanes();
    for (i, mut lane) in rows.iter().enumerate() {
        if let Some(sound) = sound(lane.sound) {
            (lane.volume, lane.muted) = (v.volume(sound).into(), v.muted(sound));
            rows.set_row_data(i, lane);
        }
    }
    e.set_solo(v.solo.map_or(-1, |s| index(&Sound::ALL, &s)));
    let parts: Vec<VolumeItem> = v
        .volume_parts
        .iter()
        .map(|p| VolumeItem {
            sound: index(&Sound::ALL, &p.sound),
            start: seconds(p.start_ms),
            end: seconds(p.end_ms),
            volume: p.volume.into(),
        })
        .collect();
    if e.get_part() >= parts.len() as i32 {
        e.set_part(-1);
    }
    e.set_parts(model(parts));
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
        let title = self.card(id).map_or(c.title, |card| card.title);
        e.set_title(title.as_str().into());
        e.set_duration(seconds(c.duration_ms).max(0.1));
        let known = !c.sounds.is_empty();
        let sounds = if known {
            c.sounds.clone()
        } else {
            Sound::unnamed(c.audio_tracks as usize)
        };
        e.set_lanes(model(lanes(&sounds, known)));
        e.set_no_voice(false);
        e.set_lane(0);
        e.set_part(-1);
        e.set_pick_start(0.0);
        e.set_pick_end(0.0);
        e.set_strip(Image::default());
        e.set_tool("trim".into());
        e.set_selected(-1);
        write(&e, editing.current());
        e.set_open(true);
        e.set_both(self.card(id).is_some_and(|card| pair::in_step(&card)));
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
        let known = info.named || editing.known;
        e.set_lanes(model(lanes(&info.sounds, known)));
        e.set_lane(0);
        write(&e, editing.current());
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
            for (track, sound) in info.sounds.iter().copied().enumerate() {
                if open.strong_count() == 0 {
                    return;
                }
                let color = WAVE_COLORS[index(&Sound::ALL, &sound) as usize];
                match media::waveform(&ffmpeg, &path, track as u32, color, WAVE) {
                    // A long recording has a place for the conversation even without one.
                    Ok(data) if sound == Sound::Voice && media::is_silent(&data, WAVE) => {
                        super::post({
                            let id = id.clone();
                            move |g| g.hide_voice(&id)
                        });
                    }
                    Ok(data) => {
                        let picture = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                            &data, WAVE.0, WAVE.1,
                        );
                        show(
                            &id,
                            Box::new(move |e| {
                                let image = Image::from_rgba8(picture);
                                let rows = e.get_lanes();
                                let wanted = index(&Sound::ALL, &sound);
                                if let Some(i) = rows.iter().position(|l| l.sound == wanted)
                                    && let Some(mut lane) = rows.row_data(i)
                                {
                                    lane.wave = image;
                                    rows.set_row_data(i, lane);
                                }
                            }),
                        );
                    }
                    Err(e) => tracing::warn!(error = %e, "no waveform"),
                }
            }
        });
    }

    /// An empty lane would look like a mistake. One that the user changed stays.
    fn hide_voice(&self, id: &str) {
        let Some(live) = self
            .live()
            .filter(|_| self.editing.as_ref().is_some_and(|e| e.id == id))
        else {
            return;
        };
        let plain = ClipEdit::default();
        if live.voice_volume != plain.voice_volume
            || live.voice_muted
            || live.solo == Some(Sound::Voice)
            || live.parts_of(Sound::Voice).next().is_some()
        {
            return;
        }
        let e = self.ui.global::<Edit>();
        let voice = index(&Sound::ALL, &Sound::Voice);
        let rest: Vec<AudioLane> = e.get_lanes().iter().filter(|l| l.sound != voice).collect();
        e.set_lanes(model(rest));
        e.set_lane(0);
        e.set_no_voice(true);
    }

    pub(super) fn editing_id(&self) -> Option<String> {
        self.editing.as_ref().map(|e| e.id.clone())
    }

    pub(super) fn live(&self) -> Option<ClipEdit> {
        let editing = self.editing.as_ref()?;
        let e = self.ui.global::<Edit>();
        Some(read(&e, editing.current(), editing.duration_ms))
    }

    /// Timer: bring the preview up to date with the controls.
    pub(super) fn follow_edit(&mut self) {
        let Some(live) = self.live() else { return };
        let tool = self.ui.global::<Edit>().get_tool();
        self.viewer.set_edit(player::for_tool(&live, &tool));
        self.show_edit_state();
    }

    pub(super) fn show_edit_state(&self) {
        let (Some(editing), Some(live)) = (&self.editing, self.live()) else {
            return;
        };
        let e = self.ui.global::<Edit>();
        e.set_point(lang::point().into());
        e.set_dirty(live != editing.saved || self.parts_differ());
        e.set_can_undo(editing.at > 0);
        e.set_can_redo(editing.at + 1 < editing.history.len());
        let mut summary = tr!(
            "Keeping {part} of {all}",
            part = text::clock(seconds(live.length_ms())),
            all = text::clock(seconds(editing.duration_ms))
        );
        if live.speed != 100 {
            let after = text::clock(seconds(live.output_ms()));
            summary = tr!(
                "{summary}, after the speed change {time}",
                summary = summary,
                time = after
            );
        }
        e.set_summary(summary.into());
    }

    /// The other picture is to have the same part, but does not have it yet.
    fn parts_differ(&self) -> bool {
        if !self.ui.global::<Edit>().get_both()
            || !self.ui.global::<super::Player>().get_clip().paired
        {
            return false;
        }
        let id = self.editing.as_ref().map(|e| e.id.as_str());
        let card = id.and_then(|id| self.card(id));
        card.is_some_and(|card| !pair::in_step(&card))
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

    /// Trim to a place that depends on the length of the clip.
    pub(super) fn trim_around(&mut self, place: impl FnOnce(u64) -> (u64, u64)) {
        let Some(duration_ms) = self.editing.as_ref().map(|e| e.duration_ms) else {
            return;
        };
        let (start, end) = place(duration_ms);
        self.set_live(|e| {
            e.set_start(seconds(start));
            e.set_end(seconds(end));
        });
        self.seek(start as f64 / 1000.0);
    }

    fn add_text(&mut self) {
        let at = self.viewer.position as f32;
        self.viewer.pause();
        self.set_live(|e| {
            let (from, to) = (e.get_start(), e.get_end());
            let start = if at >= to - 0.5 { from } else { at.max(from) };
            let mut texts: Vec<TextItem> = e.get_texts().iter().collect();
            texts.push(TextItem {
                text: tr!("sample" => "Your text").into(),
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

    fn remove_text(&mut self) {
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

    /// Another volume in the marked place, or in the next seconds.
    fn add_part(&mut self, volume: f32) {
        let at = self.viewer.position as f32;
        self.set_live(|e| {
            let Some(lane) = e.get_lanes().iter().nth(e.get_lane().max(0) as usize) else {
                return;
            };
            let (mut start, mut end) = (e.get_pick_start(), e.get_pick_end());
            if end - start < 0.05 {
                start = at.min(e.get_duration() - 0.1).max(0.0);
                end = (start + PART).min(e.get_duration());
            }
            let mut parts: Vec<VolumeItem> = e.get_parts().iter().collect();
            parts.push(VolumeItem {
                sound: lane.sound,
                start,
                end,
                volume,
            });
            let last = parts.len() as i32 - 1;
            e.set_parts(model(parts));
            e.set_part(last);
            e.set_pick_end(e.get_pick_start());
        });
    }

    fn remove_part(&mut self) {
        self.set_live(|e| {
            let Ok(i) = usize::try_from(e.get_part()) else {
                return;
            };
            let mut parts: Vec<VolumeItem> = e.get_parts().iter().collect();
            if i < parts.len() {
                parts.remove(i);
            }
            e.set_part(-1);
            e.set_parts(model(parts));
        });
    }

    /// Delete: whatever is selected in the open tool.
    pub(super) fn remove_selected(&mut self) {
        if self.ui.global::<Edit>().get_tool() == "sound" {
            self.remove_part();
        } else {
            self.remove_text();
        }
    }

    /// A new clip: which of its tracks, whether they stay apart, and how large it may be.
    fn ask_about_tracks(&mut self) {
        let Some(live) = self.live() else { return };
        let e = self.ui.global::<Edit>();
        let lanes = e.get_lanes();
        let outputs = lanes.iter().map(|l| CheckItem {
            on: sound(l.sound).is_some_and(|s| live.gain(s) > 0.0),
            name: l.name,
        });
        let outputs: Vec<CheckItem> = outputs.collect();
        e.set_outputs(model(if outputs.len() > 1 {
            outputs
        } else {
            Vec::new()
        }));
        e.set_separate(false);
        self.dialog("copy-sound", Vec::new(), "", "");
    }

    pub(super) fn save_copy(&mut self) {
        let (Some(mut edit), Some(editing)) = (self.live(), &self.editing) else {
            return;
        };
        let e = self.ui.global::<Edit>();
        if e.get_lanes().row_count() > 1 {
            edit.solo = None;
            for (lane, output) in e.get_lanes().iter().zip(e.get_outputs().iter()) {
                let Some(sound) = sound(lane.sound) else {
                    continue;
                };
                edit.set_muted(sound, !output.on);
                if output.on && edit.volume(sound) == 0 {
                    edit.set_volume(sound, 100);
                }
            }
            edit.separate_tracks = e.get_separate();
        }
        let Some(megabytes) = self.chosen_size() else {
            return;
        };
        edit.max_megabytes = megabytes;
        let id = editing.id.clone();
        self.send(Command::SaveCopy {
            id,
            edit: Box::new(edit),
        });
        self.toast("info", tr!("Saving the new clip in the background."), None);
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
            self.choose_new_size();
            self.ask_about_tracks();
            return;
        }
        let edit = self.stored(&live);
        let changed = self.editing.as_ref().is_some_and(|e| e.saved != live);
        let apart = self.parts_differ();
        if changed {
            self.patch(&id, ClipPatch::Edit(edit.clone()));
            if let Some(editing) = &mut self.editing {
                editing.saved = live;
                (editing.draft, editing.drafted) = (None, false);
            }
            // `share` below must already see the edit.
            self.change_file(&id, |c| {
                (c.edit, c.draft, c.link, c.remote_id) = (edit, None, None, None);
            });
        }
        if changed || apart {
            self.save_both(&id);
            self.show_edit_state();
        }
        if how == "share" {
            self.share_file(&id);
        } else if changed || apart {
            self.toast("ok", tr!("Saved. The original stays unchanged."), None);
        }
    }

    /// Timer: the end of the program or of the system must not take the work with it.
    pub(super) fn save_draft_soon(&mut self) {
        let Some(live) = self.live() else { return };
        if self.editing.as_mut().is_some_and(|e| e.settled(live)) {
            self.save_draft();
        }
    }

    pub(super) fn keep_draft(&mut self) {
        self.save_draft();
        let kept = |e: &Editing| e.drafted && e.draft.is_some();
        if self.editing.as_ref().is_some_and(kept) {
            self.toast("info", tr!("The changes wait in the drafts."), None);
        }
    }

    pub(super) fn save_draft(&mut self) {
        let Some(live) = self.live() else { return };
        let Some(editing) = &mut self.editing else {
            return;
        };
        let draft = editing.unsaved(live);
        if draft == editing.draft {
            return;
        }
        editing.draft.clone_from(&draft);
        editing.drafted = true;
        let id = editing.id.clone();
        // Reopening before the engine answers must find the same state.
        self.change_file(&id, |c| c.draft.clone_from(&draft));
        self.patch(&id, ClipPatch::Draft(draft));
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
    e.on_add_part(|volume| with(|g| g.add_part(volume)));
    e.on_remove_part(|| with(Gui::remove_part));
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
    fn a_change_becomes_a_draft_after_a_moment() {
        let mut e = Editing::new(&record());
        let (whole, change) = (
            e.saved.clone(),
            ClipEdit {
                start_ms: 1000,
                ..ClipEdit::whole(10_000)
            },
        );
        let wait = |e: &mut Editing| {
            let at = &mut e.fresh.as_mut().unwrap().1;
            *at = at.checked_sub(SETTLE).unwrap();
        };
        assert!(!e.settled(whole.clone()));
        wait(&mut e);
        assert!(!e.settled(whole.clone()), "nothing to keep");
        assert!(!e.settled(change.clone()), "still being made");
        wait(&mut e);
        assert!(e.settled(change.clone()));
        e.draft = Some(change.clone());
        assert!(!e.settled(change), "kept already");
        assert!(!e.settled(whole.clone()));
        wait(&mut e);
        assert!(e.settled(whole), "undone: no draft any more");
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
