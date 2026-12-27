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
}

impl Ratio {
    pub fn parts(self) -> Option<(u32, u32)> {
        match self {
            Self::Original => None,
            Self::Vertical => Some((9, 16)),
            Self::Square => Some((1, 1)),
            Self::Portrait => Some((4, 5)),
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
    pub ratio: Ratio,
    /// Horizontal position of the crop: 0 = left edge, 100 = right edge.
    pub pan: u8,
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
}

impl Default for ClipEdit {
    fn default() -> Self {
        Self {
            start_ms: 0,
            end_ms: 0,
            ratio: Ratio::Original,
            pan: 50,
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
        *self == Self::whole(duration_ms)
    }

    /// The picture stays as it is in a clip of this length.
    pub fn keeps_picture(&self, duration_ms: u64) -> bool {
        let sound_only = Self {
            start_ms: self.start_ms,
            end_ms: self.end_ms,
            ratio: self.ratio,
            // The position means nothing without a crop.
            pan: if self.ratio == Ratio::Original {
                50
            } else {
                self.pan
            },
            brightness: self.brightness,
            contrast: self.contrast,
            saturation: self.saturation,
            texts: self.texts.clone(),
            layers: self.shown_layers().cloned().collect(),
            speed: self.speed,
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

    pub fn length_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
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
        self.pan = self.pan.min(100);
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
