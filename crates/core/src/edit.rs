//! Non-destructive clip edits. The source file never changes; an edit is stored next to the
//! clip and applied when a finished file is rendered.
use crate::{
    Result,
    layers::{Corner, Layer},
    media::{Clip, Sound},
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

/// Shortest clip the editor produces.
pub const MIN_LENGTH_MS: u64 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ratio {
    #[default]
    Original,
    /// 9:16
    Vertical,
    /// 1:1
    Square,
    /// 4:5
    Portrait,
    /// 16:9
    Wide,
    /// 4:3
    Classic,
    /// `crop_width` and `crop_height`.
    Free,
}

impl Ratio {
    pub fn parts(self) -> Option<(u32, u32)> {
        match self {
            Self::Original | Self::Free => None,
            Self::Vertical => Some((9, 16)),
            Self::Square => Some((1, 1)),
            Self::Portrait => Some((4, 5)),
            Self::Wide => Some((16, 9)),
            Self::Classic => Some((4, 3)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextStyle {
    #[default]
    Shadow,
    Box,
    Outline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextOverlay {
    pub text: String,
    /// Centre of the text in percent of the finished picture.
    pub x: u8,
    pub y: u8,
    /// Font size in percent of the picture height.
    pub size: u8,
    /// 0xRRGGBB
    pub color: u32,
    pub style: TextStyle,
    pub start_ms: u64,
    pub end_ms: u64,
}

impl Default for TextOverlay {
    fn default() -> Self {
        Self {
            text: String::new(),
            x: 50,
            y: 50,
            size: 9,
            color: 0xff_ff_ff,
            style: TextStyle::Shadow,
            start_ms: 0,
            end_ms: 0,
        }
    }
}

/// Another volume in a part of one track.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumePart {
    pub sound: Sound,
    pub start_ms: u64,
    pub end_ms: u64,
    /// Percent of the volume of the track.
    pub volume: u16,
}

/// A part taken out of the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// A piece of the time line between two splits or edges of cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start_ms: u64,
    pub end_ms: u64,
    pub removed: bool,
}

/// Nothing is split closer than this to another place.
pub const MIN_PIECE_MS: u64 = 100;
/// The sound goes down and up again this long before and after a cut: a sudden change clicks.
pub const JOIN_MS: u64 = 5;
/// The smallest side of a free crop, in percent of the picture.
pub const MIN_CROP: u8 = 10;

/// The volume changes this long before and after a part: a sudden change clicks.
pub const FADE_MS: u64 = 20;
pub const MAX_VOLUME: u16 = 150;
/// Percent. FFmpeg gets the sound right for these, see `medalcraft_capture::edit`.
pub const SPEEDS: [u16; 5] = [25, 50, 100, 150, 200];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramVolume {
    pub volume: u16,
    pub muted: bool,
}

impl Default for ProgramVolume {
    fn default() -> Self {
        Self {
            volume: 100,
            muted: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipEdit {
    pub start_ms: u64,
    pub end_ms: u64,
    /// Parts between the start and the end that are taken out: in order and never one over
    /// another.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// Places where the time line is split. They change nothing in the finished file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub splits: Vec<u64>,
    pub ratio: Ratio,
    /// Horizontal position of the crop: 0 = left edge, 100 = right edge.
    pub pan: u8,
    /// Vertical position of the crop: 0 = top, 100 = bottom.
    pub pan_y: u8,
    /// Sides of a free crop in percent of the picture.
    pub crop_width: u8,
    pub crop_height: u8,
    /// Percent, 100 = unchanged.
    pub brightness: u16,
    pub contrast: u16,
    pub saturation: u16,
    pub texts: Vec<TextOverlay>,
    /// The camera and an own picture, under the texts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    pub game_volume: u16,
    pub mic_volume: u16,
    pub game_muted: bool,
    pub mic_muted: bool,
    pub voice_volume: u16,
    pub voice_muted: bool,
    /// Volumes of `Sound::Program(n)`; those that are not here are unchanged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<ProgramVolume>,
    /// Only this track is heard, whatever is muted.
    pub solo: Option<Sound>,
    /// Heard together with `solo`: all browsers, for example.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub solo_too: Vec<Sound>,
    /// A later part wins where two of one track overlap.
    pub volume_parts: Vec<VolumePart>,
    /// The new file keeps the tracks apart instead of one mix.
    pub separate_tracks: bool,
    /// Largest size of the finished file; 0 = any.
    pub max_megabytes: u32,
    /// Percent, 100 = unchanged. Every other time in an edit is a time in the source.
    pub speed: u16,
    /// Largest number of lines (the shorter side) of the finished picture; 0 = as in the clip.
    #[serde(skip_serializing_if = "is_zero")]
    pub max_lines: u32,
    /// Largest number of pictures in a second; 0 = as in the clip.
    #[serde(skip_serializing_if = "is_zero")]
    pub max_fps: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Default for ClipEdit {
    fn default() -> Self {
        Self {
            start_ms: 0,
            end_ms: 0,
            cuts: Vec::new(),
            splits: Vec::new(),
            ratio: Ratio::Original,
            pan: 50,
            pan_y: 50,
            crop_width: 100,
            crop_height: 100,
            brightness: 100,
            contrast: 100,
            saturation: 100,
            texts: Vec::new(),
            layers: Vec::new(),
            game_volume: 100,
            mic_volume: 100,
            game_muted: false,
            mic_muted: false,
            voice_volume: 100,
            voice_muted: false,
            programs: Vec::new(),
            solo: None,
            solo_too: Vec::new(),
            volume_parts: Vec::new(),
            separate_tracks: false,
            max_megabytes: 0,
            speed: 100,
            max_lines: 0,
            max_fps: 0,
        }
    }
}

impl ClipEdit {
    pub fn whole(duration_ms: u64) -> Self {
        Self {
            end_ms: duration_ms,
            ..Self::default()
        }
    }

    /// This edit with everything that is heard taken from another one, apart from the changes
    /// in parts of the clip.
    pub fn with_sound_of(&self, other: &Self) -> Self {
        Self {
            game_volume: other.game_volume,
            voice_volume: other.voice_volume,
            mic_volume: other.mic_volume,
            game_muted: other.game_muted,
            voice_muted: other.voice_muted,
            mic_muted: other.mic_muted,
            programs: other.programs.clone(),
            solo: other.solo,
            solo_too: other.solo_too.clone(),
            ..self.clone()
        }
    }

    /// Does nothing to a clip of this length.
    pub fn is_noop(&self, duration_ms: u64) -> bool {
        let mut edit = self.clone();
        edit.splits.clear();
        edit == Self::whole(duration_ms)
    }

    /// Apart from its sound the finished file only has less of the clip: every picture that is
    /// left is as it was.
    pub fn only_shortens(&self, duration_ms: u64) -> bool {
        let long = Self {
            start_ms: 0,
            end_ms: duration_ms,
            cuts: Vec::new(),
            ..self.clone()
        };
        long.keeps_picture(duration_ms)
    }

    /// The picture stays as it is in a clip of this length.
    pub fn keeps_picture(&self, duration_ms: u64) -> bool {
        let sound_only = Self {
            start_ms: self.start_ms,
            end_ms: self.end_ms,
            cuts: self.cuts.clone(),
            ratio: self.ratio,
            brightness: self.brightness,
            contrast: self.contrast,
            saturation: self.saturation,
            texts: self.texts.clone(),
            layers: self.shown_layers().cloned().collect(),
            speed: self.speed,
            max_lines: self.max_lines,
            max_fps: self.max_fps,
            // The place and the size mean nothing without a crop of their own.
            ..Self::default()
        };
        sound_only.is_noop(duration_ms)
    }

    pub fn shown_layers(&self) -> impl Iterator<Item = &Layer> {
        self.layers.iter().filter(|l| !l.hidden)
    }

    /// Nothing was changed in the clip but what it got when it was recorded.
    pub fn has_only_layers(&self, duration_ms: u64) -> bool {
        let rest = Self {
            layers: Vec::new(),
            texts: self
                .texts
                .iter()
                .filter(|t| t.start_ms > 0 || t.end_ms < self.end_ms)
                .cloned()
                .collect(),
            ..self.clone()
        };
        rest.is_noop(duration_ms)
    }

    fn program(&self, n: u8) -> ProgramVolume {
        self.programs
            .get(usize::from(n))
            .copied()
            .unwrap_or_default()
    }

    /// Without unchanged ones at the end, so that an edit that does nothing is equal to none.
    fn set_program(&mut self, n: u8, change: impl FnOnce(&mut ProgramVolume)) {
        let n = usize::from(n);
        if self.programs.len() <= n {
            self.programs.resize(n + 1, ProgramVolume::default());
        }
        change(&mut self.programs[n]);
        while self.programs.last() == Some(&ProgramVolume::default()) {
            self.programs.pop();
        }
    }

    pub fn volume(&self, sound: Sound) -> u16 {
        match sound {
            Sound::Game => self.game_volume,
            Sound::Voice => self.voice_volume,
            Sound::Microphone => self.mic_volume,
            Sound::Program(n) => self.program(n).volume,
        }
    }

    pub fn set_volume(&mut self, sound: Sound, volume: u16) {
        match sound {
            Sound::Game => self.game_volume = volume,
            Sound::Voice => self.voice_volume = volume,
            Sound::Microphone => self.mic_volume = volume,
            Sound::Program(n) => self.set_program(n, |p| p.volume = volume),
        }
    }

    pub fn muted(&self, sound: Sound) -> bool {
        match sound {
            Sound::Game => self.game_muted,
            Sound::Voice => self.voice_muted,
            Sound::Microphone => self.mic_muted,
            Sound::Program(n) => self.program(n).muted,
        }
    }

    pub fn set_muted(&mut self, sound: Sound, muted: bool) {
        match sound {
            Sound::Game => self.game_muted = muted,
            Sound::Voice => self.voice_muted = muted,
            Sound::Microphone => self.mic_muted = muted,
            Sound::Program(n) => self.set_program(n, |p| p.muted = muted),
        }
    }

    /// The tracks that are heard alone; none = no such choice.
    pub fn alone(&self) -> impl Iterator<Item = Sound> {
        self.solo
            .into_iter()
            .flat_map(|s| std::iter::once(s).chain(self.solo_too.iter().copied()))
    }

    /// Nothing turns it off.
    pub fn hear_only(&mut self, sounds: &[Sound]) {
        self.solo = sounds.first().copied();
        self.solo_too = sounds.get(1..).unwrap_or_default().to_vec();
    }

    /// Volume of a whole track, 1.0 = unchanged; 0.0 when it is not heard.
    pub fn gain(&self, sound: Sound) -> f32 {
        let heard = match self.solo {
            Some(_) => self.alone().any(|only| only == sound),
            None => !self.muted(sound),
        };
        if heard {
            f32::from(self.volume(sound)) / 100.0
        } else {
            0.0
        }
    }

    pub fn parts_of(&self, sound: Sound) -> impl Iterator<Item = &VolumePart> {
        self.volume_parts.iter().filter(move |p| p.sound == sound)
    }

    /// From the start to the end, together with what is cut out.
    pub fn span_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    /// What is left of the clip, in its own time.
    pub fn length_ms(&self) -> u64 {
        self.kept().iter().map(|(start, end)| end - start).sum()
    }

    /// The parts that stay, in order.
    pub fn kept(&self) -> Vec<(u64, u64)> {
        let mut kept = Vec::with_capacity(self.cuts.len() + 1);
        let mut from = self.start_ms;
        for cut in &self.cuts {
            let start = cut.start_ms.min(self.end_ms);
            if start > from {
                kept.push((from, start));
            }
            from = from.max(cut.end_ms);
        }
        if self.end_ms > from {
            kept.push((from, self.end_ms));
        }
        kept
    }

    /// The same edit without cuts at its edges: it starts and ends with something that stays.
    pub fn tight(mut self) -> Self {
        let kept = self.kept();
        if let (Some(first), Some(last)) = (kept.first(), kept.last()) {
            (self.start_ms, self.end_ms) = (first.0, last.1);
            let (start, end) = (self.start_ms, self.end_ms);
            self.cuts.retain(|c| c.end_ms > start && c.start_ms < end);
        }
        self
    }

    /// Whether this moment is cut out of the middle.
    pub fn is_cut(&self, ms: u64) -> bool {
        self.cuts
            .iter()
            .any(|c| (c.start_ms..c.end_ms).contains(&ms))
    }

    /// A time of the clip in the finished file. What is cut out is where it is joined.
    pub fn output_at(&self, ms: f64) -> f64 {
        let past = |(start, end): (u64, u64)| (ms.min(end as f64) - start as f64).max(0.0);
        let length: f64 = self.kept().into_iter().map(past).sum();
        length / self.speed_factor()
    }

    /// The other way round; the end is the end of the last part.
    pub fn source_at(&self, ms: f64) -> f64 {
        source_time(&self.kept(), ms * self.speed_factor())
    }

    /// The pieces between the start and the end, as the time line shows them.
    pub fn pieces(&self) -> Vec<Piece> {
        let edges = self.cuts.iter().flat_map(|c| [c.start_ms, c.end_ms]);
        let mut places: Vec<u64> = edges
            .chain(self.splits.iter().copied())
            .filter(|at| *at > self.start_ms && *at < self.end_ms)
            .chain([self.start_ms, self.end_ms])
            .collect();
        places.sort_unstable();
        places.dedup();
        let piece = |p: &[u64]| Piece {
            start_ms: p[0],
            end_ms: p[1],
            removed: self.is_cut(p[0]),
        };
        places.windows(2).map(piece).collect()
    }

    fn piece_at(&self, ms: u64) -> Option<Piece> {
        let mut pieces = self.pieces().into_iter();
        pieces.find(|p| (p.start_ms..p.end_ms).contains(&ms))
    }

    /// False when there is an edge already or the place is cut out.
    pub fn split(&mut self, ms: u64) -> bool {
        let far = |p: &Piece| ms >= p.start_ms + MIN_PIECE_MS && ms + MIN_PIECE_MS <= p.end_ms;
        let can = self.piece_at(ms).is_some_and(|p| !p.removed && far(&p));
        if can {
            self.splits.push(ms);
            self.splits.sort_unstable();
        }
        can
    }

    /// Takes the piece with this moment out. False when nothing would be left of the clip.
    pub fn cut_out(&mut self, ms: u64) -> bool {
        let Some(piece) = self.piece_at(ms).filter(|p| !p.removed) else {
            return false;
        };
        if self.length_ms() < piece.end_ms - piece.start_ms + MIN_LENGTH_MS {
            return false;
        }
        self.cuts.push(Cut {
            start_ms: piece.start_ms,
            end_ms: piece.end_ms,
        });
        self.cuts.sort_unstable_by_key(|c| c.start_ms);
        // Its edges can be moved now, and a split would stay behind.
        self.splits
            .retain(|s| *s != piece.start_ms && *s != piece.end_ms);
        true
    }

    /// Moves the start or the end of a cut, as far as its neighbours, the edges of the clip and
    /// the shortest clip allow. A cut without length goes away with `clamped`.
    pub fn move_cut(&mut self, i: usize, start: bool, ms: u64) {
        let Some(cut) = self.cuts.get(i).copied() else {
            return;
        };
        // What the other parts leave for this one.
        let spare = (self.length_ms() + cut.end_ms - cut.start_ms).saturating_sub(MIN_LENGTH_MS);
        if start {
            let before = i
                .checked_sub(1)
                .map_or(self.start_ms, |b| self.cuts[b].end_ms);
            let least = before.max(cut.end_ms.saturating_sub(spare));
            self.cuts[i].start_ms = ms.max(least).min(cut.end_ms);
        } else {
            let after = self.cuts.get(i + 1).map_or(self.end_ms, |a| a.start_ms);
            let most = after.min(cut.start_ms + spare);
            self.cuts[i].end_ms = ms.min(most).max(cut.start_ms);
        }
    }

    /// Puts the piece with this moment back, as a piece of its own.
    pub fn bring_back(&mut self, ms: u64) -> bool {
        let found = |c: &Cut| (c.start_ms..c.end_ms).contains(&ms);
        let Some(i) = self.cuts.iter().position(found) else {
            return false;
        };
        let cut = self.cuts.remove(i);
        for at in [cut.start_ms, cut.end_ms] {
            if at > self.start_ms
                && at < self.end_ms
                && self.piece_at(at).is_some_and(|p| !p.removed)
            {
                self.splits.push(at);
            }
        }
        self.splits.sort_unstable();
        self.splits.dedup();
        true
    }

    /// Length of the finished file, which a changed speed makes shorter or longer.
    pub fn output_ms(&self) -> u64 {
        self.length_ms() * 100 / u64::from(self.speed.max(1))
    }

    /// 1.0 = unchanged.
    pub fn speed_factor(&self) -> f64 {
        f64::from(self.speed.max(1)) / 100.0
    }

    /// Force values read from disk or the UI into the range valid for this clip.
    pub fn clamped(mut self, duration_ms: u64) -> Self {
        if self.end_ms == 0 || self.end_ms > duration_ms {
            self.end_ms = duration_ms;
        }
        let min = MIN_LENGTH_MS.min(duration_ms);
        self.start_ms = self.start_ms.min(self.end_ms.saturating_sub(min));
        self.end_ms = self.end_ms.max(self.start_ms + min);
        for cut in &mut self.cuts {
            cut.end_ms = cut.end_ms.min(duration_ms);
        }
        self.cuts.sort_unstable_by_key(|c| c.start_ms);
        let mut free = 0;
        self.cuts.retain_mut(|c| {
            c.start_ms = c.start_ms.max(free);
            let some = c.start_ms < c.end_ms;
            free = if some { c.end_ms } else { free };
            some
        });
        while self.length_ms() < min && !self.cuts.is_empty() {
            self.cuts.pop();
        }
        self.splits.sort_unstable();
        self.splits.dedup();
        let cuts = std::mem::take(&mut self.cuts);
        let on_cut = |ms: u64| cuts.iter().any(|c| (c.start_ms..=c.end_ms).contains(&ms));
        self.splits.retain(|s| *s < duration_ms && !on_cut(*s));
        self.cuts = cuts;
        self.pan = self.pan.min(100);
        self.pan_y = self.pan_y.min(100);
        self.crop_width = self.crop_width.clamp(MIN_CROP, 100);
        self.crop_height = self.crop_height.clamp(MIN_CROP, 100);
        self.brightness = self.brightness.clamp(50, 150);
        self.contrast = self.contrast.clamp(50, 150);
        self.saturation = self.saturation.min(200);
        let far = |s: &u16| s.abs_diff(self.speed);
        self.speed = SPEEDS.into_iter().min_by_key(far).unwrap_or(100);
        for sound in Sound::ALL {
            self.set_volume(sound, self.volume(sound).min(MAX_VOLUME));
        }
        for n in 0..self.programs.len().min(255) as u8 {
            self.set_program(n, |p| p.volume = p.volume.min(MAX_VOLUME));
        }
        self.volume_parts.retain_mut(|p| {
            p.end_ms = p.end_ms.min(duration_ms);
            p.volume = p.volume.min(MAX_VOLUME);
            p.start_ms < p.end_ms
        });
        for l in &mut self.layers {
            l.place = l.place.clamped();
        }
        for t in &mut self.texts {
            t.x = t.x.min(100);
            t.y = t.y.min(100);
            t.size = t.size.clamp(3, 20);
            t.color &= 0xff_ff_ff;
            if t.end_ms == 0 || t.end_ms > duration_ms {
                t.end_ms = duration_ms;
            }
            t.start_ms = t.start_ms.min(t.end_ms);
        }
        self
    }
}

/// Volume of a track at `ms` of the clip because of its parts; 1.0 = unchanged.
/// The exported file uses the same formula, see `medalcraft_capture::edit`.
pub fn part_gain<'a>(parts: impl Iterator<Item = &'a VolumePart>, ms: f64) -> f64 {
    let fade = FADE_MS as f64;
    parts.fold(1.0, |gain, p| {
        let inside = (ms - p.start_ms as f64).min(p.end_ms as f64 - ms);
        let weight = (1.0 + inside / fade).clamp(0.0, 1.0);
        gain + (f64::from(p.volume) / 100.0 - gain) * weight
    })
}

/// The volume near the joins of what is left; 0.0 in the parts that are cut out. The exported
/// file uses the same formula.
pub fn join_gain(cuts: &[Cut], ms: f64) -> f64 {
    let fade = JOIN_MS as f64;
    cuts.iter().fold(1.0, |gain, c| {
        let outside = (c.start_ms as f64 - ms).max(ms - c.end_ms as f64);
        gain * (outside / fade).clamp(0.0, 1.0)
    })
}

/// The place in the clip after `ms` of its parts have been played.
pub fn source_time(kept: &[(u64, u64)], ms: f64) -> f64 {
    let mut left = ms.max(0.0);
    for (i, (start, end)) in kept.iter().enumerate() {
        let length = (end - start) as f64;
        // A join belongs to the part after it.
        if left < length || i + 1 == kept.len() {
            return *start as f64 + left.min(length);
        }
        left -= length;
    }
    0.0
}

/// Longest GIF, in its own time.
pub const MAX_GIF_MS: u64 = 10_000;

/// How the two pictures of a clip share one film.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    /// The second one small in a corner of the game, see `Inset`.
    #[default]
    Corner,
    SideBySide,
    /// The game above the second one.
    Stacked,
    /// The same in 9:16, for a phone: the second one whole, and the game cut to the rest.
    Tall,
}

impl Layout {
    pub const ALL: [Self; 4] = [Self::Corner, Self::SideBySide, Self::Stacked, Self::Tall];
}

/// The second picture in `Layout::Corner`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Inset {
    pub corner: Corner,
    /// The most of the width of the film, in percent.
    pub size: u8,
}

impl Default for Inset {
    fn default() -> Self {
        Self {
            corner: Corner::BottomRight,
            size: 30,
        }
    }
}

impl Inset {
    pub const SIZES: std::ops::RangeInclusive<u8> = 15..=60;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// How two pictures become one film, from the settings of the second one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FilmSettings {
    /// What the shortest way to a film makes.
    pub layout: Layout,
    #[serde(skip_serializing_if = "Inset::is_default")]
    pub inset: Inset,
}

impl FilmSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One film of two files. The edit of the game decides about the time and the sound; the look
/// of each picture comes from its own edit.
#[derive(Clone, Debug)]
pub struct Composition {
    pub game: (PathBuf, ClipEdit),
    pub second: (PathBuf, ClipEdit),
    /// How much later than the game the second file begins.
    pub offset_ms: u64,
    pub layout: Layout,
    pub inset: Inset,
    /// Largest size of the film; 0 = any.
    pub max_megabytes: u32,
}

/// Fraction in 0.0..=1.0.
pub type RenderProgress = Arc<dyn Fn(f32) + Send + Sync>;

/// Renders an edited clip into a new file. The destination appears only when complete.
#[async_trait]
pub trait ClipEditor: Send + Sync {
    async fn render(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip>;

    async fn compose(
        &self,
        parts: Composition,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip>;

    /// Only the sound of what `render` makes, as one mix in an MP3.
    async fn sound(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()>;

    /// The whole clip again in at most `megabytes`, to take the place of its file: the same
    /// length and the same tracks. The result has been read back to its end and compared with
    /// the source. Works at a low priority.
    async fn shrink(
        &self,
        source: PathBuf,
        megabytes: u32,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()>;

    /// Like `render`, for a file that is to take the place of its source: the result has been
    /// read back to its end, and its length and tracks are what they should be.
    async fn remake(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip>;

    /// Saves one picture as PNG, as it looks in the finished clip. `at_ms` is a time in the
    /// source.
    async fn frame(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        at_ms: u64,
        destination: PathBuf,
    ) -> Result<()>;

    /// Renders a part of at most `MAX_GIF_MS` as an animated GIF of at most
    /// `edit.max_megabytes`.
    async fn gif(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_to_the_clip() {
        let e = ClipEdit {
            start_ms: 9_900,
            end_ms: 50_000,
            pan: 200,
            brightness: 900,
            ..ClipEdit::default()
        }
        .clamped(10_000);
        assert_eq!((e.start_ms, e.end_ms), (9_500, 10_000));
        assert_eq!((e.pan, e.brightness), (100, 150));
        let odd = |speed| {
            ClipEdit {
                speed,
                ..ClipEdit::default()
            }
            .clamped(200)
            .speed
        };
        assert_eq!([0, 60, 101, 900].map(odd), [25, 50, 100, 200]);
        let short = ClipEdit::default().clamped(200);
        assert_eq!((short.start_ms, short.end_ms), (0, 200));
    }

    #[test]
    fn noop_only_without_changes() {
        assert!(ClipEdit::whole(5_000).is_noop(5_000));
        let mut e = ClipEdit::whole(5_000);
        e.mic_muted = true;
        assert!(!e.is_noop(5_000) && e.keeps_picture(5_000));
        e.speed = 25;
        assert!(!e.keeps_picture(5_000) && e.output_ms() == 20_000);
        e.speed = 100;
        e.start_ms = 10;
        assert!(!e.keeps_picture(5_000));
    }

    #[test]
    fn an_edit_of_an_older_version_still_works() {
        let old = r#"{"start_ms":100,"end_ms":900,"game_volume":40,"mic_muted":true}"#;
        let e: ClipEdit = serde_json::from_str(old).unwrap();
        assert_eq!(Sound::ALL.map(|s| e.gain(s)), [0.4, 1.0, 0.0]);
        assert!(e.volume_parts.is_empty() && !e.separate_tracks);
        assert_eq!((e.speed, e.output_ms()), (100, 800));
        assert_eq!((e.pan_y, e.crop_width, e.cuts.len()), (50, 100, 0));
    }

    fn cut(start_ms: u64, end_ms: u64) -> Cut {
        Cut { start_ms, end_ms }
    }

    #[test]
    fn a_piece_goes_out_and_comes_back() {
        let mut e = ClipEdit::whole(10_000);
        assert!(e.split(4_000) && e.split(6_000));
        assert!(
            !e.split(4_050) && !e.split(0) && !e.split(9_950),
            "too close"
        );
        assert!(e.is_noop(10_000), "a split changes nothing");
        assert!(e.cut_out(5_000) && !e.cut_out(5_000) && !e.split(5_000));
        assert_eq!((&e.cuts[..], e.splits.len()), (&[cut(4_000, 6_000)][..], 0));
        assert_eq!(e.kept(), [(0, 4_000), (6_000, 10_000)]);
        assert_eq!(
            (e.length_ms(), e.span_ms(), e.output_ms()),
            (8_000, 10_000, 8_000)
        );
        assert!(!e.keeps_picture(10_000) && e.only_shortens(10_000));
        let removed: Vec<bool> = e.pieces().iter().map(|p| p.removed).collect();
        assert_eq!(removed, [false, true, false]);
        // The edge moved back a little: no small piece stays behind.
        e.cuts[0].start_ms = 4_500;
        assert_eq!(e.clone().clamped(10_000), e);
        assert!(e.bring_back(5_000) && !e.bring_back(5_000));
        assert_eq!((e.cuts.len(), &e.splits[..]), (0, &[4_500, 6_000][..]));
        // The edges stop at the neighbours and leave half a second.
        let mut edge = ClipEdit {
            cuts: vec![cut(2_000, 3_000), cut(5_000, 6_000)],
            ..ClipEdit::whole(10_000)
        };
        edge.move_cut(0, false, 9_000);
        edge.move_cut(1, true, 0);
        assert_eq!(edge.cuts, [cut(2_000, 5_000), cut(5_000, 6_000)]);
        edge.move_cut(1, false, 20_000);
        edge.move_cut(0, true, 0);
        assert_eq!(edge.cuts, [cut(500, 5_000), cut(5_000, 10_000)]);
        edge.move_cut(1, false, 0);
        assert_eq!(edge.clamped(10_000).cuts, [cut(500, 5_000)]);
        // Something has to be left.
        assert!(e.cut_out(0) && e.cut_out(5_000) && !e.cut_out(9_000));
        assert_eq!(e.clone().tight(), {
            let mut only = ClipEdit::whole(10_000);
            only.start_ms = 6_000;
            only
        });
    }

    #[test]
    fn times_go_through_the_cuts_and_back() {
        let e = ClipEdit {
            start_ms: 1_000,
            cuts: vec![cut(2_000, 3_000), cut(5_000, 5_500)],
            speed: 200,
            ..ClipEdit::whole(8_000)
        };
        let pairs = [
            (1_000, 0),
            (1_500, 250),
            (3_000, 500),
            (4_000, 1_000),
            (8_000, 2_750),
        ];
        for (source, output) in pairs {
            let (source, output) = (f64::from(source), f64::from(output));
            assert_eq!(e.output_at(source), output);
            assert_eq!(e.source_at(output), source);
        }
        assert_eq!(e.output_at(2_700.0), 500.0, "cut out: where it is joined");
        assert_eq!(
            (e.source_at(9_999.0), e.source_at(-5.0)),
            (8_000.0, 1_000.0)
        );
        assert!(e.is_cut(2_000) && !e.is_cut(3_000));
        assert_eq!(join_gain(&e.cuts, 2_500.0), 0.0);
        assert_eq!(
            (join_gain(&e.cuts, 1_997.5), join_gain(&e.cuts, 4_000.0)),
            (0.5, 1.0)
        );
    }

    #[test]
    fn bad_cuts_from_a_file_are_put_in_order() {
        let e = ClipEdit {
            cuts: vec![
                cut(5_000, 90_000),
                cut(1_000, 3_000),
                cut(2_000, 4_000),
                cut(7, 7),
            ],
            splits: vec![9_500, 500, 500, 2_500, 70_000],
            ..ClipEdit::whole(10_000)
        }
        .clamped(10_000);
        assert_eq!(
            e.cuts,
            [cut(1_000, 3_000), cut(3_000, 4_000), cut(5_000, 10_000)]
        );
        assert_eq!(e.splits, [500]);
        assert_eq!(e.kept(), [(0, 1_000), (4_000, 5_000)]);
        // Nothing left: the clip is not lost.
        let all = ClipEdit {
            cuts: vec![cut(0, 9_900)],
            ..ClipEdit::whole(10_000)
        };
        assert_eq!(all.clamped(10_000).length_ms(), 10_000);
        let text = serde_json::to_string(&ClipEdit::whole(5)).unwrap();
        assert!(
            !text.contains("cuts") && !text.contains("max_lines"),
            "{text}"
        );
    }

    #[test]
    fn one_track_alone() {
        let mut e = ClipEdit::whole(5_000);
        e.solo = Some(Sound::Voice);
        e.voice_muted = true;
        assert_eq!(Sound::ALL.map(|s| e.gain(s)), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn programs_have_volumes_of_their_own() {
        let mut e = ClipEdit::whole(5_000);
        let (edge, chrome) = (Sound::Program(0), Sound::Program(3));
        e.set_volume(chrome, 900);
        e.set_muted(edge, true);
        let mut e = e.clamped(5_000);
        assert_eq!((e.gain(edge), e.gain(chrome)), (0.0, 1.5));
        assert_eq!((e.gain(Sound::Program(9)), e.gain(Sound::Game)), (1.0, 1.0));
        let kept: ClipEdit = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(kept, e);
        e.hear_only(&[edge, chrome]);
        assert_eq!(
            (e.gain(edge), e.gain(chrome), e.gain(Sound::Game)),
            (1.0, 1.5, 0.0)
        );
        e.hear_only(&[]);
        e.set_volume(chrome, 100);
        assert!(!e.is_noop(5_000));
        e.set_muted(edge, false);
        assert!(e.is_noop(5_000), "{e:?}");
    }

    #[test]
    fn a_part_changes_the_volume_without_a_jump() {
        let part = |start_ms, end_ms, volume| VolumePart {
            sound: Sound::Game,
            start_ms,
            end_ms,
            volume,
        };
        let parts = [part(1_000, 2_000, 0), part(2_000, 3_000, 50)];
        let at = |ms: f64| part_gain(parts.iter(), ms);
        for (ms, gain) in [
            (900.0, 1.0),
            (990.0, 0.5),
            (1_000.0, 0.0),
            (1_970.0, 0.0),
            (2_000.0, 0.5),
        ] {
            assert!((at(ms) - gain).abs() < 1e-9, "{ms}: {}", at(ms));
        }
        assert_eq!((at(3_000.0), at(3_020.0)), (0.5, 1.0));
        let jump =
            (9_000..31_000).map(|i| (at(f64::from(i) / 10.0) - at(f64::from(i + 1) / 10.0)).abs());
        assert!(jump.fold(0.0, f64::max) < 0.006);

        let mut e = ClipEdit::whole(2_500);
        e.volume_parts = vec![part(2_400, 9_000, 900), part(3_000, 9_000, 0)];
        let e = e.clamped(2_500);
        assert_eq!(e.volume_parts, [part(2_400, 2_500, 150)]);
    }
}
