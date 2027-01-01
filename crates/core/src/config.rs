//! User settings DTO and validation. Loading from disk/environment lives in the engine.
use crate::{
    Error, Result,
    edit::{FilmSettings, Inset},
    events::{AutoClip, EventGame},
    hotkey::{Chord, Hotkey, HotkeyAction, Shortcut},
    layers::LayerSettings,
    live::LiveSettings,
    look::Look,
    media::Codec,
    memory::{FAR, LEAST},
    programs::Category,
    voice::{self, Phrase},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub capture: CaptureSettings,
    /// Older versions refuse unknown keys, so it stays out of the file until it is used.
    #[serde(skip_serializing_if = "SecondSettings::is_default")]
    pub second: SecondSettings,
    /// Also out of the file until it is used.
    #[serde(skip_serializing_if = "LayerSettings::is_default")]
    pub layers: LayerSettings,
    pub replay: ReplaySettings,
    pub clips: ClipSettings,
    pub hotkeys: HotkeySettings,
    /// Also out of the file until it is used.
    #[serde(skip_serializing_if = "VoiceSettings::is_default")]
    pub voice: VoiceSettings,
    /// Also out of the file until it is used.
    #[serde(skip_serializing_if = "LiveSettings::is_default")]
    pub live: LiveSettings,
    #[serde(skip_serializing_if = "EventSettings::is_default")]
    pub events: EventSettings,
    pub storage: StorageSettings,
    /// Also out of the file until it is used.
    #[serde(skip_serializing_if = "SizeSettings::is_default")]
    pub sizes: SizeSettings,
    pub audio: AudioSettings,
    pub detection: DetectionSettings,
    pub cloud: CloudSettings,
    pub community: CommunitySettings,
    pub ffmpeg: FfmpegSettings,
    pub ui: UiSettings,
    /// Out of the file until something is changed.
    #[serde(skip_serializing_if = "Look::is_default")]
    pub look: Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetMode {
    /// Whole monitor selected by `display`.
    #[serde(rename = "monitor")]
    Display,
    /// Window of the detected game; falls back to the display when none is running.
    /// "display" was the default of 0.1.0-alpha.1 and stands in every file it saved, although
    /// nobody chose it. Without a game both do the same.
    #[serde(alias = "display")]
    GameWindow,
    /// The part of a monitor from `part`, whatever is on it.
    Region,
    /// Synthetic picture and tones: diagnostics without capture permissions or devices.
    TestPattern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EncoderChoice {
    /// First hardware encoder that passes a real runtime probe.
    AutoHardware,
    Nvenc,
    Amf,
    Qsv,
    Vaapi,
    MediaFoundation,
    /// CPU encoder; only honoured with `allow_software_fallback` or chosen explicitly.
    Software,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CodecChoice {
    H264,
    Hevc,
    Av1,
}

impl CodecChoice {
    pub fn codec(self) -> Codec {
        match self {
            Self::H264 => Codec::H264,
            Self::Hevc => Codec::Hevc,
            Self::Av1 => Codec::Av1,
        }
    }
}

/// For new fields: older versions refuse unknown keys, so they stay out of the file.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// How long the shutter of a camera would be open for every picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Blend {
    #[default]
    Off,
    /// Half of the time, as in films.
    Light,
    /// All the time.
    Strong,
}

impl Blend {
    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    /// The part of the time between two pictures.
    pub fn shutter(self) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Light => 0.5,
            Self::Strong => 1.0,
        }
    }
}

/// The highest number of pictures in a second. Encoders that are slower offer less.
pub const MAX_FPS: u32 = 540;
/// Above it only a fast encoder keeps up, so the choice waits for a test of it.
pub const USUAL_FPS: u32 = 240;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureSettings {
    pub target: TargetMode,
    /// Monitor index for display capture.
    pub display: u32,
    pub fps: u32,
    /// Size of the encoded picture, see `video::picture_size`; its shape is that of the source.
    /// 0 = native.
    pub width: u32,
    pub height: u32,
    pub codec: CodecChoice,
    pub encoder: EncoderChoice,
    pub allow_software_fallback: bool,
    pub bitrate: u32,
    pub keyframe_interval_seconds: u32,
    pub draw_cursor: bool,
    /// Motion blur out of more pictures than the clip has.
    #[serde(skip_serializing_if = "is_default")]
    pub blend: Blend,
    /// Bright colours of a monitor in HDR stay in the clip.
    #[serde(skip_serializing_if = "is_default")]
    pub hdr: bool,
    /// For `TargetMode::Region`.
    #[serde(skip_serializing_if = "ScreenPart::is_default")]
    pub part: ScreenPart,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            target: TargetMode::GameWindow,
            display: 0,
            fps: 60,
            width: 1920,
            height: 1080,
            codec: CodecChoice::H264,
            encoder: EncoderChoice::AutoHardware,
            allow_software_fallback: false,
            bitrate: 16_000_000,
            keyframe_interval_seconds: 2,
            draw_cursor: true,
            blend: Blend::Off,
            hdr: false,
            part: ScreenPart::default(),
        }
    }
}

/// What is recorded next to the game, as a second picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecondSource {
    #[default]
    Off,
    /// A whole monitor.
    Monitor,
    /// The window of one program, and never anything else in its place.
    Window,
    /// A part of a monitor.
    Region,
}

/// A rectangle in the pixels of its monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    /// Encoders do not take smaller pictures.
    pub const MIN_SIDE: u32 = 160;

    /// The part of it that lies on a monitor of this size, with even sides.
    pub fn within(self, (width, height): (u32, u32)) -> Option<Self> {
        let (x, y) = (self.x.min(width), self.y.min(height));
        let fitted = Self {
            x,
            y,
            width: self.width.min(width - x) & !1,
            height: self.height.min(height - y) & !1,
        };
        (fitted.width >= Self::MIN_SIDE && fitted.height >= Self::MIN_SIDE).then_some(fitted)
    }
}

/// A part of the monitor that is recorded as the main picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScreenPart {
    /// See `video::Monitor::id`. Empty = the main one, or the one shared through the desktop.
    pub monitor: String,
    pub region: Region,
}

impl ScreenPart {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_complete(&self) -> bool {
        self.region.width.min(self.region.height) >= Region::MIN_SIDE
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecondChoice {
    pub source: SecondSource,
    /// Identity of the monitor that stays after a restart, see `video::Monitor::id`.
    pub monitor: String,
    /// File name of the program.
    pub program: String,
    pub region: Region,
}

impl SecondChoice {
    /// Everything that its source needs has been chosen.
    pub fn is_complete(&self) -> bool {
        match self.source {
            SecondSource::Off => true,
            SecondSource::Monitor => !self.monitor.is_empty(),
            SecondSource::Window => !self.program.trim().is_empty(),
            SecondSource::Region => {
                let small = self.region.width.min(self.region.height) < Region::MIN_SIDE;
                !self.monitor.is_empty() && !small
            }
        }
    }
}

/// A game with its own choice of the second picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecondGame {
    /// File name of the game.
    pub game: String,
    pub choice: SecondChoice,
}

/// What the main hotkey saves while two pictures are recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SaveScreens {
    #[default]
    Both,
    Game,
    Second,
}

/// The second picture: another monitor, a program or a part of the screen, recorded together
/// with the game into a file of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecondSettings {
    pub save: SaveScreens,
    pub fps: u32,
    /// Bounding box, like in `CaptureSettings`.
    pub width: u32,
    pub height: u32,
    pub bitrate: u32,
    /// The most memory for the last moments of the second picture; `AUTO_BYTES` = as much as
    /// they need.
    pub max_bytes: u64,
    pub choice: SecondChoice,
    /// One film of both pictures. Tables stay at the end of the file.
    #[serde(skip_serializing_if = "FilmSettings::is_default")]
    pub film: FilmSettings,
    pub games: Vec<SecondGame>,
}

impl Default for SecondSettings {
    fn default() -> Self {
        Self {
            save: SaveScreens::Both,
            fps: 30,
            width: 1920,
            height: 1080,
            bitrate: 6_000_000,
            max_bytes: Self::AUTO_BYTES,
            choice: SecondChoice::default(),
            film: FilmSettings::default(),
            games: Vec::new(),
        }
    }
}

impl SecondSettings {
    /// See `ReplaySettings::AUTO_BYTES`.
    pub const AUTO_BYTES: u64 = 128 * 1024 * 1024;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// What is recorded next to this game, or without one.
    pub fn choice_for(&self, game: Option<&str>) -> &SecondChoice {
        let own = game.and_then(|file| {
            let mut games = self.games.iter();
            games.find(|g| plain_name(&g.game) == plain_name(file))
        });
        own.map_or(&self.choice, |g| &g.choice)
    }

    /// Whether a second picture may ever be recorded.
    pub fn is_used(&self) -> bool {
        let all = self.games.iter().map(|g| &g.choice).chain([&self.choice]);
        all.into_iter().any(|c| c.source != SecondSource::Off)
    }

    /// `None` takes the exception of the game away.
    pub fn set_game(&mut self, file: &str, choice: Option<SecondChoice>) {
        self.games
            .retain(|g| plain_name(&g.game) != plain_name(file));
        if let Some(choice) = choice {
            self.games.push(SecondGame {
                game: file.trim().to_owned(),
                choice,
            });
        }
    }

    fn validate(&self) -> Result<()> {
        if !(1..=120).contains(&self.fps) {
            return Err(Error::config("second.fps must be in 1..=120"));
        }
        for (name, v) in [("width", self.width), ("height", self.height)] {
            if !(64..=8192).contains(&v) || !v.is_multiple_of(2) {
                return Err(Error::config(format!(
                    "second.{name} must be an even value in 64..=8192"
                )));
            }
        }
        if !(500_000..=100_000_000).contains(&self.bitrate) {
            return Err(Error::config("second.bitrate must be in 0.5..=100 Mbit/s"));
        }
        if self.max_bytes < 16 * 1024 * 1024 {
            return Err(Error::config("second.max_bytes must be at least 16 MiB"));
        }
        if !Inset::SIZES.contains(&self.film.inset.size) {
            return Err(Error::config("second.film.inset.size must be in 15..=60"));
        }
        for choice in self.games.iter().map(|g| &g.choice).chain([&self.choice]) {
            if !choice.is_complete() {
                return Err(Error::config(
                    "second: the monitor, the program or the region is not chosen",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReplaySettings {
    /// Keep at least this much; a longer clip extends it by itself. 0 = as long as the clip.
    pub duration_seconds: u32,
    pub max_bytes: u64,
}

impl ReplaySettings {
    /// As much as the length needs, see `memory::budget`. It used to be a real limit, and every
    /// settings file has it, so it stands for "nobody chose a limit".
    pub const AUTO_BYTES: u64 = 256 * 1024 * 1024;
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            duration_seconds: 120,
            max_bytes: Self::AUTO_BYTES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipSettings {
    /// Empty = platform video directory + "MedalCraft".
    pub directory: PathBuf,
    /// Seconds saved by `hotkey`, the button and everything else without a length of its own.
    /// The memory for them follows, see `Settings::reach_seconds`.
    pub clip_seconds: u32,
    /// Empty = none.
    pub hotkey: String,
    /// Mix all audio tracks into one when exporting (tracks stay separate in the buffer).
    pub mix_audio_on_export: bool,
}

impl Default for ClipSettings {
    fn default() -> Self {
        Self {
            directory: PathBuf::new(),
            clip_seconds: 30,
            hotkey: "F8".into(),
            mix_audio_on_export: false,
        }
    }
}

/// Space for clips. Nothing is deleted unless `auto_delete` is on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageSettings {
    /// Limit for the clips in the library, in GiB; 0 = none.
    pub limit_gb: u32,
    /// Move the oldest clips over the limit to the trash and empty the trash after
    /// `trash_days`.
    pub auto_delete: bool,
    pub trash_days: u32,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            limit_gb: 0,
            auto_delete: false,
            trash_days: 30,
        }
    }
}

/// Offered limits for the size of a file in MB (a million bytes). Any other from
/// `SIZE_RANGE` can be typed.
pub const SIZES: [u32; 4] = [10, 20, 25, 50];
/// Below 1 MB no clip fits; 4000 MB is more than any chat takes.
pub const SIZE_RANGE: std::ops::RangeInclusive<u32> = 1..=4000;

/// How large the files may be that leave the library, and the new clips in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SizeSettings {
    /// Limit in MB of every copied file, used without a question; 0 = no limit. Without it
    /// the program asks every time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_mb: Option<u32>,
    /// What was chosen last time, so that the question begins with it; 0 = no limit.
    pub last_mb: u32,
    /// New clips are made smaller to this many MB; 0 = they stay as they were recorded.
    pub shrink_mb: u32,
    /// Do it also while a game runs. Otherwise the clips wait until it ends.
    pub shrink_during_games: bool,
}

impl SizeSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<()> {
        for (key, mb) in [
            ("copy_mb", self.copy_mb.unwrap_or(0)),
            ("last_mb", self.last_mb),
            ("shrink_mb", self.shrink_mb),
        ] {
            if mb != 0 && !SIZE_RANGE.contains(&mb) {
                return Err(Error::config(format!("sizes.{key} must be in 0..=4000")));
            }
        }
        Ok(())
    }
}

/// Clips saved with the voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceSettings {
    /// Listen while something is recorded.
    pub enabled: bool,
    pub phrases: Vec<Phrase>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            phrases: ["Medal clip that", "Medal clip it", "Medal clip at"]
                .map(Phrase::new)
                .into(),
        }
    }
}

impl VoiceSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Seconds of the longest clip that can be asked for.
    fn longest(&self) -> u32 {
        let phrases = self.phrases.iter().filter(|_| self.enabled);
        phrases.map(|p| p.seconds).max().unwrap_or(0)
    }

    fn validate(&self) -> Result<()> {
        if self.phrases.len() > Phrase::MOST {
            return Err(Error::config("voice.phrases: at most 20 of them"));
        }
        for phrase in &self.phrases {
            if phrase.text.chars().count() > Phrase::LONGEST || phrase.text.trim().is_empty() {
                return Err(Error::config(
                    "voice.phrases: a text must have 1..=80 letters",
                ));
            }
            if !voice::is_length(phrase.seconds) {
                return Err(Error::config("voice.phrases: seconds must be in 1..=3600"));
            }
        }
        Ok(())
    }
}

/// What games say about themselves: names and marks of clips, and clips saved by themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EventSettings {
    /// Clips saved by themselves in 24 hours; then it waits.
    pub daily_limit: u32,
    pub cs2: EventChoice,
    pub dota2: EventChoice,
    pub league: EventChoice,
    pub osu: EventChoice,
    pub rocket_league: EventChoice,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EventChoice {
    pub enabled: bool,
    /// After what a clip is saved by itself.
    pub clips: Vec<AutoClip>,
}

impl Default for EventSettings {
    fn default() -> Self {
        let off = EventChoice::default;
        Self {
            daily_limit: 50,
            cs2: off(),
            dota2: off(),
            league: off(),
            osu: off(),
            rocket_league: off(),
        }
    }
}

impl EventSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn of(&self, game: EventGame) -> &EventChoice {
        match game {
            EventGame::Cs2 => &self.cs2,
            EventGame::Dota2 => &self.dota2,
            EventGame::League => &self.league,
            EventGame::Osu => &self.osu,
            EventGame::RocketLeague => &self.rocket_league,
        }
    }

    pub fn of_mut(&mut self, game: EventGame) -> &mut EventChoice {
        match game {
            EventGame::Cs2 => &mut self.cs2,
            EventGame::Dota2 => &mut self.dota2,
            EventGame::League => &mut self.league,
            EventGame::Osu => &mut self.osu,
            EventGame::RocketLeague => &mut self.rocket_league,
        }
    }

    pub fn on(&self) -> impl Iterator<Item = EventGame> {
        EventGame::ALL.into_iter().filter(|g| self.of(*g).enabled)
    }

    fn validate(&self) -> Result<()> {
        if !(1..=1000).contains(&self.daily_limit) {
            return Err(Error::config("events.daily_limit must be in 1..=1000"));
        }
        Ok(())
    }
}

/// Further global hotkeys next to `clips.hotkey`; empty = none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeySettings {
    /// Starts and finishes a long recording.
    pub recording: String,
    /// Saves a picture of the game.
    pub screenshot: String,
    /// Marks a moment of a long recording.
    pub mark: String,
    /// Saves only the game, also when a second picture is recorded.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub game_only: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub second_only: String,
    /// Shows and closes the quick settings above the game.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub overlay: String,
    /// Starts and ends the live stream.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub live: String,
    /// Actions whose keys, `clips.hotkey` included, have to be held for `hold_ms`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hold: Vec<HotkeyAction>,
    #[serde(skip_serializing_if = "is_usual_hold")]
    pub hold_ms: u32,
    /// Further hotkeys of any action. The last field: TOML wants tables after values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<HotkeyEntry>,
}

/// One hotkey: the keys and what they do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyEntry {
    pub action: HotkeyAction,
    /// Empty = none, or the desktop chooses them.
    #[serde(default)]
    pub keys: String,
    /// The keys have to be held for `hold_ms`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
    /// Length of the clip that it saves; without it `clips.clip_seconds`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u32>,
}

const USUAL_HOLD: u32 = 500;
/// Shorter is hard to tell from a press; nobody holds a key longer in the middle of a game.
pub const HOLD_RANGE: std::ops::RangeInclusive<u32> = 300..=2000;

fn is_usual_hold(ms: &u32) -> bool {
    *ms == USUAL_HOLD
}

impl HotkeySettings {
    /// How long the keys of a held hotkey have to be down.
    pub fn hold_time(&self) -> Duration {
        Duration::from_millis(self.hold_ms.into())
    }
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            recording: "Shift+F8".into(),
            screenshot: "Ctrl+F8".into(),
            mark: String::new(),
            game_only: String::new(),
            second_only: String::new(),
            overlay: String::new(),
            live: String::new(),
            hold: Vec::new(),
            hold_ms: USUAL_HOLD,
            more: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameAudio {
    /// Per-process loopback of the detected game (Windows 10 2004 or newer).
    Application,
    /// Loopback of the default output device.
    System,
    Off,
}

/// What happens to the sound of the programs for talking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VoiceAudio {
    /// Separate where they were always recorded, with the whole system. "Only the game" has
    /// never recorded a conversation, so it does not start to by itself.
    #[default]
    Auto,
    Separate,
    /// In the track of the game, as far as the whole system is recorded there. For computers
    /// where a mixer program plays everything once more and a separate track has an echo.
    Together,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioSettings {
    pub separate_tracks: bool,
    pub include_process_children: bool,
    pub game_audio: GameAudio,
    pub voice_audio: VoiceAudio,
    /// File names of the programs for talking; the case and ".exe" do not matter.
    pub voice_programs: Vec<String>,
    /// "off", "default" or a device identifier reported by the backend.
    pub microphone: String,
    /// Only for the microphone.
    pub noise_reduction: bool,
    /// The voice in the middle also when the microphone has two channels.
    #[serde(skip_serializing_if = "is_default")]
    pub microphone_mono: bool,
    /// Loud moments of the mixed sound are turned down instead of being cut off.
    #[serde(skip_serializing_if = "is_default")]
    pub limiter: bool,
    pub bitrate: u32,
    /// Out of the file until it is used, because older versions refuse unknown keys.
    #[serde(skip_serializing_if = "ProgramAudio::is_default")]
    pub programs: ProgramAudio,
}

/// What happens with the sound of a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProgramRule {
    /// Its own track.
    #[default]
    Separate,
    /// One track with all the others that have this rule.
    Together,
    /// Not recorded.
    Off,
}

/// Tracks for programs. Works only when the sound of the whole computer is recorded, so it
/// never adds anything that was not recorded before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProgramAudio {
    pub separate: bool,
    pub music: ProgramRule,
    pub browsers: ProgramRule,
    pub others: ProgramRule,
    /// Programs with a rule of their own, by file name.
    pub own: BTreeMap<String, ProgramRule>,
}

impl Default for ProgramAudio {
    fn default() -> Self {
        Self {
            separate: true,
            music: ProgramRule::Separate,
            browsers: ProgramRule::Separate,
            others: ProgramRule::Separate,
            own: BTreeMap::new(),
        }
    }
}

impl ProgramAudio {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `None`: as its kind.
    pub fn set_own(&mut self, file: &str, rule: Option<ProgramRule>) {
        self.own.retain(|f, _| plain_name(f) != plain_name(file));
        if let Some(rule) = rule {
            self.own.insert(file.trim().to_owned(), rule);
        }
    }
}

/// Where the sound of a program goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundPlace {
    Own,
    Shared,
    Nowhere,
}

/// Everything that decides about the track of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramSounds {
    pub voice: VoiceAudio,
    pub voice_programs: Vec<String>,
    pub rules: ProgramAudio,
}

impl ProgramSounds {
    pub fn is_voice(&self, file: &str) -> bool {
        let name = plain_name(file);
        self.voice_programs.iter().any(|p| plain_name(p) == name)
    }

    pub fn place(&self, category: Category, file: &str) -> SoundPlace {
        let by_rule = |rule| match rule {
            ProgramRule::Separate => SoundPlace::Own,
            ProgramRule::Together => SoundPlace::Shared,
            ProgramRule::Off => SoundPlace::Nowhere,
        };
        let name = plain_name(file);
        let own = self.rules.own.iter().find(|(f, _)| plain_name(f) == name);
        if let Some((_, rule)) = own {
            return by_rule(*rule);
        }
        match category {
            Category::Game => SoundPlace::Own,
            Category::Voice => match self.voice {
                VoiceAudio::Off => SoundPlace::Nowhere,
                _ => SoundPlace::Own,
            },
            Category::Music => by_rule(self.rules.music),
            Category::Browser => by_rule(self.rules.browsers),
            Category::Other => by_rule(self.rules.others),
        }
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            separate_tracks: true,
            include_process_children: true,
            game_audio: GameAudio::System,
            voice_audio: VoiceAudio::Auto,
            voice_programs: ["Discord.exe", "DiscordPTB.exe", "DiscordCanary.exe"]
                .map(Into::into)
                .into(),
            microphone: "off".into(),
            noise_reduction: false,
            microphone_mono: false,
            limiter: false,
            bitrate: 160_000,
            programs: ProgramAudio::default(),
        }
    }
}

impl AudioSettings {
    /// The programs are to have their own tracks. Whoever chose only the game, or no sound of
    /// it, never gets the other programs. The conversation together with the game was chosen by
    /// people with a mixer program, where any separate track would have an echo.
    pub fn programs_apart(&self) -> bool {
        self.game_audio == GameAudio::System
            && self.voice_audio != VoiceAudio::Together
            && self.programs.separate
    }

    pub fn program_sounds(&self) -> ProgramSounds {
        ProgramSounds {
            voice: self.voice_audio,
            voice_programs: self.voice_programs.clone(),
            rules: self.programs.clone(),
        }
    }

    /// The conversation gets its own track.
    pub fn voice_enabled(&self) -> bool {
        let wanted = match self.voice_audio {
            VoiceAudio::Auto => self.game_audio == GameAudio::System,
            VoiceAudio::Separate => true,
            VoiceAudio::Together | VoiceAudio::Off => false,
        };
        wanted && self.voice_programs.iter().any(|p| !p.trim().is_empty())
    }

    pub fn add_voice_program(&mut self, file: &str) {
        self.forget_voice_program(file);
        self.voice_programs.push(file.trim().to_owned());
    }

    pub fn forget_voice_program(&mut self, file: &str) {
        self.voice_programs
            .retain(|f| plain_name(f) != plain_name(file));
    }

    pub fn microphone_enabled(&self) -> bool {
        !self.microphone.trim().is_empty() && !self.microphone.eq_ignore_ascii_case("off")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trigger {
    /// Buffer only while a detected game runs.
    Games,
    /// Buffer from startup until stopped.
    Always,
    /// Only explicit start/stop commands.
    Manual,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DetectionSettings {
    pub trigger: Trigger,
    pub poll_interval_ms: u64,
    /// Executable names treated as games (case-insensitive, e.g. "mygame.exe").
    pub extra_games: Vec<String>,
    /// Executable names never treated as games.
    pub ignored: Vec<String>,
    /// Programs the user was asked about and has not answered yet. They are not recorded.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unsure: Vec<String>,
}

impl DetectionSettings {
    /// Remember the question; false when it was asked before.
    pub fn ask(&mut self, file: &str) -> bool {
        let lists = [&self.extra_games, &self.ignored, &self.unsure];
        if lists.into_iter().flatten().any(|f| same_program(f, file)) {
            return false;
        }
        self.unsure.push(file.trim().to_owned());
        true
    }

    /// Case does not matter, and a program is on one list at most.
    pub fn add_game(&mut self, file: &str) {
        self.forget(file);
        self.extra_games.push(file.trim().to_owned());
    }

    pub fn ignore(&mut self, file: &str) {
        self.forget(file);
        self.ignored.push(file.trim().to_owned());
    }

    /// Leaves the program to the automatic detection.
    pub fn forget(&mut self, file: &str) {
        for list in [&mut self.extra_games, &mut self.ignored, &mut self.unsure] {
            list.retain(|f| !same_program(f, file));
        }
    }

    pub fn ignores(&self, file: &str) -> bool {
        self.ignored.iter().any(|f| same_program(f, file))
    }
}

/// Name of a program for comparisons: "Discord.exe" and "discord" are the same.
pub fn plain_name(file: &str) -> String {
    let name = file.trim().to_lowercase();
    name.strip_suffix(".exe").map(Into::into).unwrap_or(name)
}

fn same_program(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl Default for DetectionSettings {
    fn default() -> Self {
        Self {
            trigger: Trigger::Games,
            poll_interval_ms: 2000,
            extra_games: Vec::new(),
            ignored: Vec::new(),
            unsure: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CloudSettings {
    pub enabled: bool,
    pub provider: String,
    pub chunk_bytes: u64,
    pub max_parallel_uploads: u32,
    /// Public desktop OAuth client id; usually supplied via MEDALCRAFT_GOOGLE_CLIENT_ID.
    pub client_id: String,
    /// Drive folder name created on first upload.
    pub folder_name: String,
}

impl Default for CloudSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "google-drive".into(),
            chunk_bytes: 8 * 1024 * 1024,
            max_parallel_uploads: 1,
            client_id: String::new(),
            folder_name: "MedalCraft".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FfmpegSettings {
    /// Explicit ffmpeg binary; empty = MEDALCRAFT_FFMPEG, the program folder or PATH.
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloseAction {
    /// Keep recording with an icon in the notification area.
    Tray,
    Quit,
}

/// The icon in the notification area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrayIcon {
    /// In the accent, like the icon of the program.
    #[default]
    Color,
    /// White or dark, whichever is seen on the taskbar.
    Mono,
}

/// What saving in the editor does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EditorSave {
    /// Another clip; the original stays.
    New,
    /// The edited version takes the place of the original, which goes to the trash.
    Overwrite,
}

/// Where on the screen of the game its messages appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayPlace {
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiSettings {
    /// Show the planned community screens filled with sample data.
    pub community_preview: bool,
    pub on_close: CloseAction,
    #[serde(skip_serializing_if = "is_default")]
    pub tray_icon: TrayIcon,
    /// The user has been told that closing the window does not end the application.
    pub tray_explained: bool,
    /// Sound after a clip is saved, and another one when it is not.
    pub save_sound: bool,
    /// 0..=100
    pub save_sound_volume: u8,
    /// Short messages above the game. Recordings leave them out.
    pub overlay: bool,
    pub overlay_place: OverlayPlace,
    /// Messages and quick settings also above games with a protection system.
    #[serde(skip_serializing_if = "is_default")]
    pub above_protected: bool,
    pub editor_save: EditorSave,
    /// Ask before an original is overwritten.
    pub confirm_overwrite: bool,
    /// Code of the language of the interface, see `LANGUAGES`. Any other text means English.
    pub language: String,
    /// The part of the screen that was recorded last on its own, offered again.
    #[serde(skip_serializing_if = "ScreenPart::is_default")]
    pub last_part: ScreenPart,
}

/// English first; it is the default and stands in for missing translations.
pub const LANGUAGES: [&str; 22] = [
    "en", "ar", "bg", "zh-Hant", "zh-Hans", "fil", "fr", "el", "es", "id", "ja", "ko", "nl", "de",
    "pl", "pt-BR", "ru", "ro", "th", "tr", "vi", "it",
];

/// The language of the interface for a language of the system, as in `pl-PL` or `zh_TW.UTF-8`.
pub fn language_for(locale: &str) -> Option<&'static str> {
    let locale = locale.split(['.', '@']).next()?.trim().replace('_', "-");
    let mut parts = locale.split('-');
    let code = match parts.next()?.to_ascii_lowercase().as_str() {
        "zh" => {
            let traditional = ["hant", "tw", "hk", "mo"];
            let mut parts = parts.map(str::to_ascii_lowercase);
            let written = parts.find(|p| p == "hans" || traditional.contains(&p.as_str()));
            match written {
                Some(p) if p != "hans" => "zh-Hant",
                _ => "zh-Hans",
            }
        }
        "pt" => "pt-BR",
        // Older codes of the same languages.
        "tl" => "fil",
        "in" => "id",
        code => LANGUAGES.iter().find(|l| **l == code)?,
    };
    Some(code)
}

impl UiSettings {
    /// Place of the language in `LANGUAGES`.
    pub fn language_index(&self) -> usize {
        let wanted = self.language.trim();
        let mut known = LANGUAGES.iter();
        known
            .position(|c| c.eq_ignore_ascii_case(wanted))
            .unwrap_or(0)
    }
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            community_preview: true,
            on_close: CloseAction::Tray,
            tray_icon: TrayIcon::Color,
            tray_explained: false,
            save_sound: true,
            save_sound_volume: 60,
            overlay: true,
            overlay_place: OverlayPlace::TopRight,
            above_protected: false,
            editor_save: EditorSave::New,
            confirm_overwrite: true,
            language: LANGUAGES[0].into(),
            last_part: ScreenPart::default(),
        }
    }
}

const CHUNK_ALIGNMENT: u64 = 256 * 1024;

/// Server with the accounts. Both empty = no community and no connections.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommunitySettings {
    /// Address of the Appwrite API, such as `https://example.com/v1`.
    pub server: String,
    pub project: String,
    /// Friends see that the user is online and the name of the game. Belongs to the account
    /// signed in now, so it goes off with it.
    pub status: bool,
}

impl CommunitySettings {
    pub fn is_set(&self) -> bool {
        !self.server.is_empty()
    }

    pub fn same_server(&self, other: &Self) -> bool {
        (&self.server, &self.project) == (&other.server, &other.project)
    }

    fn validate(&self) -> Result<()> {
        if self.server.is_empty() && self.project.is_empty() {
            return Ok(());
        }
        if self.server.is_empty() || self.project.is_empty() {
            return Err(Error::config(
                "community.server and community.project go together",
            ));
        }
        let known = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        if self.project.len() > 36 || !self.project.chars().all(known) {
            return Err(Error::config("community.project is not a project ID"));
        }
        let (open, rest) = match self.server.split_once("://") {
            Some(("https", rest)) => (false, rest),
            Some(("http", rest)) => (true, rest),
            _ => return Err(Error::config("community.server needs https://")),
        };
        let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = place.split_once(':').unwrap_or((place, "443"));
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
        if host.is_empty()
            || !host.chars().all(plain)
            || port.parse::<u16>().is_err()
            || !path.chars().all(|c| known(c) || c == '/')
            || self.server.ends_with('/')
        {
            return Err(Error::config("community.server is not an address"));
        }
        // The session would travel readable for everybody on the way.
        if open && !["localhost", "127.0.0.1"].contains(&host) {
            return Err(Error::config("community.server needs https://"));
        }
        Ok(())
    }
}

impl Settings {
    /// Choices that older versions offered and the window has no controls for any more go back
    /// to the only thing it does now; otherwise nobody could change them.
    pub fn drop_retired(&mut self) {
        self.replay.duration_seconds = 0;
        self.second.save = SaveScreens::Both;
    }

    /// How far back a clip can reach. Never less than the few seconds of the first test clip.
    pub fn reach_seconds(&self) -> u32 {
        let longest = self.replay.duration_seconds.max(self.longest_clip());
        longest.max(self.voice.longest()).max(LEAST)
    }

    /// Of all the hotkeys. One without keys counts too: a desktop may give it some.
    pub fn longest_clip(&self) -> u32 {
        let more = self.hotkeys.more.iter();
        more.filter(|h| h.action.saves_moments())
            .filter_map(|h| h.seconds)
            .fold(self.clips.clip_seconds, u32::max)
    }

    /// The hotkey of each action, in the order of `HotkeyAction::ALL`, and then the further
    /// ones. Those without keys are there too.
    pub fn hotkey_entries(&self) -> Vec<HotkeyEntry> {
        let h = &self.hotkeys;
        let main = |action| {
            let keys = match action {
                HotkeyAction::SaveClip => &self.clips.hotkey,
                HotkeyAction::ToggleRecording => &h.recording,
                HotkeyAction::TakeScreenshot => &h.screenshot,
                HotkeyAction::AddMark => &h.mark,
                HotkeyAction::SaveGame => &h.game_only,
                HotkeyAction::SaveSecond => &h.second_only,
                HotkeyAction::Overlay => &h.overlay,
                HotkeyAction::ToggleLive => &h.live,
            };
            HotkeyEntry {
                action,
                keys: keys.trim().to_owned(),
                hold: h.hold.contains(&action),
                seconds: None,
            }
        };
        let main = HotkeyAction::ALL.into_iter().map(main);
        main.chain(h.more.iter().cloned()).collect()
    }

    /// The hotkeys by their keys, and the ones whose keys were already taken by those before
    /// them. Not an error in the file: a new default may meet a hotkey that the user chose
    /// long ago, and then only the later action goes without.
    pub fn chords(&self) -> (Vec<Chord>, Vec<(HotkeyAction, Hotkey)>) {
        let (mut chords, mut repeated) = (Vec::<Chord>::new(), Vec::new());
        for entry in self.hotkey_entries() {
            // An unreadable one was already rejected by the validation.
            let keys = Hotkey::parse(&entry.keys).ok();
            let same = |c: &Chord| keys.is_some() && c.keys == keys;
            let place = chords.iter().position(same).unwrap_or_else(|| {
                chords.push(Chord {
                    keys,
                    ..Chord::default()
                });
                chords.len() - 1
            });
            let part = if entry.hold {
                &mut chords[place].held
            } else {
                &mut chords[place].tap
            };
            match keys {
                Some(keys) if part.is_some() => repeated.push((entry.action, keys)),
                _ => {
                    *part = Some(Shortcut {
                        action: entry.action,
                        seconds: entry.seconds.filter(|_| entry.action.saves_moments()),
                    });
                }
            }
        }
        (chords, repeated)
    }

    /// Keys set twice for the same way of pressing them.
    pub fn repeated_hotkey(&self) -> Option<Hotkey> {
        self.chords().1.first().map(|(_, keys)| *keys)
    }

    /// Reject values that would make the pipeline misbehave instead of clamping silently.
    pub fn validate(&self) -> Result<()> {
        if self.ui.save_sound_volume > 100 {
            return Err(Error::config("ui.save_sound_volume must be in 0..=100"));
        }
        let c = &self.capture;
        if !(1..=MAX_FPS).contains(&c.fps) {
            return Err(Error::config("capture.fps must be in 1..=540"));
        }
        for (name, v) in [("width", c.width), ("height", c.height)] {
            if v != 0 && (!(64..=8192).contains(&v) || !v.is_multiple_of(2)) {
                return Err(Error::config(format!(
                    "capture.{name} must be 0 (native) or an even value in 64..=8192"
                )));
            }
        }
        if (c.width == 0) != (c.height == 0) {
            return Err(Error::config(
                "capture.width and capture.height must both be 0 or both be set",
            ));
        }
        if !(500_000..=200_000_000).contains(&c.bitrate) {
            return Err(Error::config("capture.bitrate must be in 0.5..=200 Mbit/s"));
        }
        if !(1..=10).contains(&c.keyframe_interval_seconds) {
            return Err(Error::config(
                "capture.keyframe_interval_seconds must be in 1..=10",
            ));
        }
        if c.target == TargetMode::Region && !c.part.is_complete() {
            return Err(Error::config(
                "capture.part: the part of the screen is not chosen",
            ));
        }
        self.second.validate()?;
        self.layers.validate()?;
        // An explicit `encoder = "software"` is allowed; the flag only governs automatic fallback.
        let r = &self.replay;
        if r.duration_seconds != 0 && !(LEAST..=FAR).contains(&r.duration_seconds) {
            return Err(Error::config(
                "replay.duration_seconds must be 0 (as the clip) or in 5..=3600",
            ));
        }
        if r.max_bytes < 16 * 1024 * 1024 {
            return Err(Error::config("replay.max_bytes must be at least 16 MiB"));
        }
        let k = &self.clips;
        if !(1..=FAR).contains(&k.clip_seconds) {
            return Err(Error::config("clips.clip_seconds must be in 1..=3600"));
        }
        let h = &self.hotkeys;
        let main = [
            ("clips.hotkey", &k.hotkey),
            ("hotkeys.recording", &h.recording),
            ("hotkeys.screenshot", &h.screenshot),
            ("hotkeys.mark", &h.mark),
            ("hotkeys.game_only", &h.game_only),
            ("hotkeys.second_only", &h.second_only),
            ("hotkeys.overlay", &h.overlay),
            ("hotkeys.live", &h.live),
        ];
        let more = h.more.iter().map(|m| ("hotkeys.more", &m.keys));
        for (key, text) in main.into_iter().chain(more) {
            if !text.trim().is_empty() {
                Hotkey::parse(text).map_err(|e| match e {
                    Error::InvalidConfig(m) => Error::config(format!("{key}: {m}")),
                    e => e,
                })?;
            }
        }
        if !HOLD_RANGE.contains(&h.hold_ms) {
            return Err(Error::config("hotkeys.hold_ms must be in 300..=2000"));
        }
        let mut lengths = h.more.iter().filter_map(|m| m.seconds);
        if lengths.any(|s| !(1..=FAR).contains(&s)) {
            return Err(Error::config("hotkeys.more: seconds must be in 1..=3600"));
        }
        if self.storage.limit_gb > 100_000 {
            return Err(Error::config("storage.limit_gb must be in 0..=100000"));
        }
        if !(1..=3650).contains(&self.storage.trash_days) {
            return Err(Error::config("storage.trash_days must be in 1..=3650"));
        }
        self.sizes.validate()?;
        self.voice.validate()?;
        self.live.validate()?;
        self.events.validate()?;
        let a = &self.audio;
        if !(32_000..=512_000).contains(&a.bitrate) {
            return Err(Error::config("audio.bitrate must be in 32..=512 kbit/s"));
        }
        if !a.separate_tracks {
            return Err(Error::config(
                "audio.separate_tracks=false is not supported; use clips.mix_audio_on_export",
            ));
        }
        let d = &self.detection;
        if !(250..=60_000).contains(&d.poll_interval_ms) {
            return Err(Error::config(
                "detection.poll_interval_ms must be in 250..=60000",
            ));
        }
        let cl = &self.cloud;
        if cl.chunk_bytes == 0 || !cl.chunk_bytes.is_multiple_of(CHUNK_ALIGNMENT) {
            return Err(Error::config(
                "cloud.chunk_bytes must be a positive multiple of 256 KiB",
            ));
        }
        if cl.max_parallel_uploads == 0 || cl.max_parallel_uploads > 4 {
            return Err(Error::config("cloud.max_parallel_uploads must be in 1..=4"));
        }
        if cl.provider != "google-drive" {
            return Err(Error::config(
                "cloud.provider supports only \"google-drive\"",
            ));
        }
        self.community.validate()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_on_one_list_at_most() {
        let mut d = DetectionSettings {
            ignored: vec!["Old.exe".into(), "Żuk.exe".into()],
            ..DetectionSettings::default()
        };
        d.add_game("żuk.EXE");
        assert_eq!((d.extra_games.len(), d.ignored.len()), (1, 1));
        assert!(d.ignores(" old.exe "));
        d.ignore("Żuk.exe");
        d.ignore("Żuk.exe");
        assert_eq!(d.ignored, ["Old.exe", "Żuk.exe"]);
        assert!(d.extra_games.is_empty());
        d.forget("OLD.EXE");
        assert_eq!(d.ignored, ["Żuk.exe"]);
    }

    #[test]
    fn defaults_are_valid() {
        Settings::default().validate().unwrap();
    }

    #[test]
    fn an_unknown_language_is_english() {
        let index = |language: &str| {
            let ui = UiSettings {
                language: language.into(),
                ..UiSettings::default()
            };
            LANGUAGES[ui.language_index()]
        };
        assert_eq!(LANGUAGES[UiSettings::default().language_index()], "en");
        assert_eq!(index("pl"), "pl");
        assert_eq!(index(" PT-br "), "pt-BR");
        assert_eq!((index("xx"), index("")), ("en", "en"));
    }

    #[test]
    fn languages_of_the_system_have_one_of_the_interface() {
        for (locale, code) in [
            ("pl-PL", "pl"),
            ("pl_PL.UTF-8", "pl"),
            ("en-GB", "en"),
            ("de_AT@euro", "de"),
            ("pt-PT", "pt-BR"),
            ("zh-CN", "zh-Hans"),
            ("zh", "zh-Hans"),
            ("zh_TW.UTF-8", "zh-Hant"),
            ("zh-Hant-HK", "zh-Hant"),
            ("zh-Hans-HK", "zh-Hans"),
            ("fil-PH", "fil"),
            ("tl-PH", "fil"),
        ] {
            assert_eq!(language_for(locale), Some(code), "{locale}");
        }
        for locale in ["C", "C.UTF-8", "POSIX", "", "cs-CZ"] {
            assert_eq!(language_for(locale), None, "{locale}");
        }
        for code in LANGUAGES {
            assert_eq!(language_for(code), Some(code));
        }
    }

    #[test]
    fn rejects_odd_resolution_and_oversized_clip() {
        let mut s = Settings::default();
        s.capture.width = 1921;
        assert!(matches!(s.validate(), Err(Error::InvalidConfig(_))));
        let mut s = Settings::default();
        s.clips.clip_seconds = 3601;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        s.cloud.chunk_bytes = 1000;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        s.clips.hotkey = "Ctrl+Nope".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn the_voice_is_off_and_out_of_the_file_until_it_is_used() {
        let mut s = Settings::default();
        assert!(!s.voice.enabled && s.voice.phrases.len() == 3);
        assert!(!toml::to_string(&s).unwrap().contains("voice]"));
        s.voice.phrases[1].seconds = 600;
        assert_eq!(s.reach_seconds(), 120, "nobody listens");
        s.voice.enabled = true;
        assert_eq!(s.reach_seconds(), 600);
        s.validate().unwrap();
        let text = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s, "{text}");
        let read: Settings =
            toml::from_str("[voice]\nenabled = true\nphrases = [{ text = \"Clip\" }]").unwrap();
        assert_eq!(read.voice.phrases, [Phrase::new("Clip")]);
        assert!(toml::from_str::<Settings>("[voice]\nlanguage = \"pl\"").is_err());
        for (text, seconds) in [("", 30), (" ", 30), ("Clip", 0), ("Clip", 3601)] {
            let text = text.into();
            s.voice.phrases = vec![Phrase { text, seconds }];
            assert!(s.validate().is_err(), "{:?}", s.voice.phrases);
        }
        s.voice.phrases.clear();
        s.validate().unwrap();
        s.voice.phrases = vec![Phrase::new("Clip"); 21];
        assert!(s.validate().is_err());
    }

    #[test]
    fn games_are_not_listened_to_until_they_are_turned_on() {
        let mut s = Settings::default();
        assert_eq!(s.events.on().count(), 0);
        assert!(!toml::to_string(&s).unwrap().contains("events"));
        s.events.of_mut(EventGame::Cs2).enabled = true;
        s.events.cs2.clips = vec![AutoClip::Ace, AutoClip::FourKills];
        s.validate().unwrap();
        let text = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s, "{text}");
        let read = "[events.rocket_league]\nenabled = true\nclips = [\"goal\"]";
        let read: Settings = toml::from_str(read).unwrap();
        assert_eq!(
            read.events.on().collect::<Vec<_>>(),
            [EventGame::RocketLeague]
        );
        assert_eq!(read.events.daily_limit, 50);
        s.events.daily_limit = 0;
        assert!(s.validate().is_err());
    }

    #[test]
    fn the_memory_reaches_as_far_as_the_clip_and_keeps_a_longer_choice() {
        // Files of older versions, also with unusual values.
        let read = |text: &str| -> Settings {
            let s: Settings = toml::from_str(text).unwrap();
            s.validate().unwrap();
            assert_eq!(
                toml::from_str::<Settings>(&toml::to_string(&s).unwrap()).unwrap(),
                s
            );
            s
        };
        let s = read(
            "[replay]\nduration_seconds = 3600\nmax_bytes = 99999999\n[clips]\nclip_seconds = 47\n",
        );
        assert_eq!((s.reach_seconds(), s.replay.max_bytes), (3600, 99_999_999));
        let mut s = read("[replay]\nduration_seconds = 120\n");
        s.clips.clip_seconds = 300;
        s.validate().unwrap();
        assert_eq!(s.reach_seconds(), 300);
        s.clips.clip_seconds = 20;
        assert_eq!(
            s.reach_seconds(),
            120,
            "the choice of the user is still there"
        );
        s.replay.duration_seconds = 0;
        s.validate().unwrap();
        assert_eq!(s.reach_seconds(), 20);
        s.clips.clip_seconds = 1;
        assert_eq!(s.reach_seconds(), 5);
        s.replay.duration_seconds = 4;
        assert!(s.validate().is_err());
    }

    #[test]
    fn retired_choices_go_back_to_what_the_window_does() {
        let mut s = Settings::default();
        s.replay.duration_seconds = 1200;
        s.replay.max_bytes = 99_999_999;
        s.second.save = SaveScreens::Game;
        s.clips.clip_seconds = 45;
        s.drop_retired();
        s.validate().unwrap();
        assert_eq!((s.reach_seconds(), s.second.save), (45, SaveScreens::Both));
        assert_eq!(s.replay.max_bytes, 99_999_999, "a limit written by hand");
    }

    #[test]
    fn hotkeys_may_be_empty_and_repeated_ones_are_found() {
        let mut s = Settings::default();
        s.hotkeys.recording = " ".into();
        s.validate().unwrap();
        assert_eq!(s.repeated_hotkey(), None);
        s.hotkeys.recording = "f8".into();
        s.validate().unwrap();
        assert_eq!(s.repeated_hotkey(), Some(Hotkey::parse("F8").unwrap()));
        s.hotkeys.recording = String::new();
        s.hotkeys.mark = "F8".into();
        assert_eq!(s.repeated_hotkey(), Some(Hotkey::parse("F8").unwrap()));
        s.hotkeys.recording = "F".into();
        assert!(s.validate().is_err());

        // Off, and out of the file, until the user chooses it.
        let mut s: Settings = toml::from_str("").unwrap();
        assert!(s.hotkeys.overlay.is_empty());
        assert!(!toml::to_string(&s.hotkeys).unwrap().contains("overlay"));
        s.hotkeys.overlay = "F8".into();
        assert!(s.repeated_hotkey().is_some());
        // The main one may be empty as well.
        s.clips.hotkey = String::new();
        s.validate().unwrap();
        assert_eq!(s.repeated_hotkey(), None);
        s.hotkeys.overlay = "Alt+O".into();
        s.validate().unwrap();
        let text = toml::to_string(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
    }

    #[test]
    fn hotkeys_are_pressed_until_holding_is_chosen() {
        let old = "[clips]\nhotkey = \"F9\"\n[hotkeys]\nrecording = \"\"\n";
        let mut s: Settings = toml::from_str(old).unwrap();
        s.validate().unwrap();
        let held = |s: &Settings| -> Vec<HotkeyAction> {
            let entries = s.hotkey_entries().into_iter();
            entries.filter(|e| e.hold).map(|e| e.action).collect()
        };
        assert!(held(&s).is_empty());
        // Nothing new in the file, so an older version can still read it.
        let file = toml::to_string(&s).unwrap();
        assert!(!file.contains("hold") && !file.contains("more"));

        let text = "[hotkeys]\nhold = [\"save-clip\", \"add-mark\"]\n";
        s = toml::from_str(text).unwrap();
        assert_eq!(s.hotkeys.hold_time(), Duration::from_millis(500));
        assert_eq!(held(&s), [HotkeyAction::SaveClip, HotkeyAction::AddMark]);
        s.hotkeys.hold_ms = 1500;
        s.validate().unwrap();
        let read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        for ms in [0, 299, 2001] {
            s.hotkeys.hold_ms = ms;
            assert!(s.validate().is_err(), "{ms}");
        }
    }

    #[test]
    fn one_action_has_many_hotkeys_and_one_chord_two_jobs() {
        let text = r#"
            [clips]
            hotkey = "F8"
            [hotkeys]
            recording = "Shift+F8"
            screenshot = ""
            [[hotkeys.more]]
            action = "save-clip"
            keys = "f8"
            hold = true
            seconds = 180
            [[hotkeys.more]]
            action = "take-screenshot"
            keys = "Alt+F2"
            [[hotkeys.more]]
            action = "save-clip"
        "#;
        let mut s: Settings = toml::from_str(text).unwrap();
        s.validate().unwrap();
        let read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        let clip = |seconds| {
            Some(Shortcut {
                action: HotkeyAction::SaveClip,
                seconds,
            })
        };
        let (chords, repeated) = s.chords();
        assert!(repeated.is_empty() && s.repeated_hotkey().is_none());
        let with_keys = || chords.iter().filter(|c| c.keys.is_some());
        assert_eq!(with_keys().count(), 3, "one chord for F8: {chords:?}");
        let f8 = with_keys().next().unwrap();
        assert_eq!((f8.tap, f8.held), (clip(None), clip(Some(180))));
        // The memory has what the longest one saves, whichever it is.
        s.replay.duration_seconds = 0;
        assert_eq!(s.reach_seconds(), 180);
        s.clips.clip_seconds = 240;
        assert_eq!(s.reach_seconds(), 240);

        // The same keys in the same way: the first one has them.
        s.hotkeys.more[1].keys = "Shift+F8".into();
        let twice = Hotkey::parse("Shift+F8").unwrap();
        assert_eq!(s.repeated_hotkey(), Some(twice));
        assert_eq!(s.chords().1, [(HotkeyAction::TakeScreenshot, twice)]);
        s.hotkeys.more[1].hold = true;
        assert_eq!(s.repeated_hotkey(), None);

        for seconds in [0, 3601] {
            s.hotkeys.more[0].seconds = Some(seconds);
            assert!(s.validate().is_err(), "{seconds}");
        }
        s.hotkeys.more[0].seconds = None;
        s.hotkeys.more[0].keys = "Ctrl+Nope".into();
        let why = s.validate().unwrap_err().to_string();
        assert!(why.contains("hotkeys.more"), "{why}");
        let wrong = "action = \"save-clip\"\nkey = \"F8\"";
        assert!(toml::from_str::<HotkeyEntry>(wrong).is_err());
    }

    #[test]
    fn the_second_picture_is_off_and_out_of_the_file_until_it_is_chosen() {
        let s: Settings = toml::from_str("").unwrap();
        assert!(!s.second.is_used());
        let text = toml::to_string(&s).unwrap();
        assert!(!text.contains("[second") && !text.contains("game_only"));

        let monitor = SecondChoice {
            source: SecondSource::Monitor,
            monitor: "id".into(),
            ..SecondChoice::default()
        };
        let mut s = s;
        s.second.choice = monitor.clone();
        s.second
            .set_game("Hades.exe", Some(SecondChoice::default()));
        s.hotkeys.second_only = "Alt+F8".into();
        s.validate().unwrap();
        assert_eq!(s.second.choice_for(None), &monitor);
        assert_eq!(s.second.choice_for(Some("other.exe")), &monitor);
        let own = s.second.choice_for(Some("hades"));
        assert_eq!(own.source, SecondSource::Off);
        let read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        s.second.set_game("HADES.EXE", None);
        assert!(s.second.games.is_empty());
        s.second.choice.monitor.clear();
        assert!(s.validate().is_err(), "nothing would be recorded");
    }

    #[test]
    fn files_of_older_versions_ask_about_the_size_and_leave_new_clips_alone() {
        let old = "[storage]\nlimit_gb = 50\n";
        let s: Settings = toml::from_str(old).unwrap();
        assert_eq!(s.sizes.copy_mb, None);
        assert_eq!((s.sizes.last_mb, s.sizes.shrink_mb), (0, 0));
        assert!(!s.sizes.shrink_during_games);
        // Older versions refuse a key they do not know.
        assert!(!toml::to_string(&s).unwrap().contains("sizes"));

        // "No limit" can be remembered too; it is not the same as asking.
        for copy_mb in [None, Some(0), Some(20), Some(4000)] {
            let mut s = s.clone();
            s.sizes.copy_mb = copy_mb;
            s.sizes.last_mb = 33;
            s.validate().unwrap();
            let read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
            assert_eq!(read, s);
        }
        for key in ["copy_mb", "last_mb", "shrink_mb"] {
            let s: Settings = toml::from_str(&format!("[sizes]\n{key} = 4001\n")).unwrap();
            let e = s.validate().unwrap_err().to_string();
            assert!(e.contains(key), "{e}");
        }
    }

    #[test]
    fn a_region_stays_on_its_monitor() {
        let region = Region {
            x: 1800,
            y: 100,
            width: 501,
            height: 301,
        };
        let on = |size| region.within(size).map(|r| (r.x, r.width, r.height));
        assert_eq!(on((2560, 1440)), Some((1800, 500, 300)));
        assert_eq!(on((2000, 1440)), Some((1800, 200, 300)));
        assert_eq!(on((1920, 1080)), None, "too narrow to record");
        assert_eq!(on((1280, 720)), None);
    }

    #[test]
    fn the_game_is_recorded_unless_the_monitor_was_chosen() {
        let target = |text: &str| toml::from_str::<Settings>(text).unwrap().capture.target;
        assert_eq!(target(""), TargetMode::GameWindow);
        assert_eq!(
            target("[capture]\ntarget = \"display\""),
            TargetMode::GameWindow
        );
        let mut s = Settings::default();
        s.capture.target = TargetMode::Display;
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("target = \"monitor\""));
        assert_eq!(target(&text), TargetMode::Display);
    }

    #[test]
    fn a_part_of_the_screen_has_to_be_chosen() {
        let mut s = Settings::default();
        let text = toml::to_string(&s).unwrap();
        assert!(!text.contains("part"), "old files stay as they are");
        s.capture.target = TargetMode::Region;
        assert!(s.validate().is_err());
        s.capture.part = ScreenPart {
            monitor: "DELL#1".into(),
            region: Region {
                x: 10,
                y: 20,
                width: 640,
                height: 480,
            },
        };
        s.ui.last_part = s.capture.part.clone();
        s.validate().unwrap();
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("target = \"region\""));
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
    }

    #[test]
    fn native_resolution_requires_both_zero() {
        let mut s = Settings::default();
        s.capture.width = 0;
        assert!(s.validate().is_err());
        s.capture.height = 0;
        s.validate().unwrap();
    }

    #[test]
    fn the_address_of_the_community_is_safe() {
        let valid = |server: &str, project: &str| {
            let community = CommunitySettings {
                server: server.into(),
                project: project.into(),
                status: false,
            };
            let s = Settings {
                community,
                ..Settings::default()
            };
            s.validate().is_ok()
        };
        for good in [
            "https://fra.cloud.appwrite.io/v1",
            "https://example.com",
            "https://example.com:8443/a/v1",
            "http://localhost:8090/v1",
            "http://127.0.0.1:8090/v1",
        ] {
            assert!(valid(good, "medalcraft"), "{good}");
        }
        for bad in [
            "http://example.com/v1",
            "http://localhost.example.com/v1",
            "http://localhost@example.com/v1",
            "https://user:password@example.com/v1",
            "https://example.com/v1?x=1",
            "https://example.com/v1#x",
            "https://example.com/v1/",
            "https://exa mple.com",
            "https://",
            "file:///c:/x",
            "example.com",
        ] {
            assert!(!valid(bad, "medalcraft"), "{bad}");
        }
        assert!(valid("", ""));
        assert!(!valid("", "medalcraft"));
        assert!(!valid("https://example.com/v1", ""));
        assert!(!valid("https://example.com/v1", "a/b"));
    }

    #[test]
    fn microphone_flag() {
        let mut a = AudioSettings::default();
        assert!(!a.microphone_enabled());
        a.microphone = "default".into();
        assert!(a.microphone_enabled());
    }

    #[test]
    fn a_conversation_is_recorded_only_where_it_already_was() {
        let old = |text: &str| toml::from_str::<Settings>(text).unwrap().audio;
        assert!(old("").voice_enabled());
        assert!(!old("[audio]\ngame_audio = \"application\"").voice_enabled());
        assert!(!old("[audio]\ngame_audio = \"off\"").voice_enabled());
        assert!(old("[audio]\ngame_audio = \"off\"\nvoice_audio = \"separate\"").voice_enabled());
        assert!(!old("[audio]\nvoice_programs = []").voice_enabled());
        assert!(
            old("")
                .voice_programs
                .contains(&"DiscordPTB.exe".to_owned())
        );
    }

    #[test]
    fn a_program_is_asked_about_once() {
        let old = "[detection]\nextra_games = [\"a.exe\"]\nignored = [\"b.exe\"]";
        let mut s: Settings = toml::from_str(old).unwrap();
        // Older versions refuse unknown keys, so an empty list stays out of the file.
        assert!(!toml::to_string(&s).unwrap().contains("unsure"));
        assert!(!s.detection.ask("A.EXE") && !s.detection.ask("b.exe"));
        assert!(s.detection.ask("c.exe") && !s.detection.ask("C.exe"));
        let mut read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        read.detection.ignore("C.EXE");
        assert!(read.detection.unsure.is_empty() && !read.detection.ask("c.exe"));
    }

    #[test]
    fn programs_get_tracks_only_where_everything_was_recorded() {
        let old: Settings = toml::from_str("[audio]\ngame_audio = \"system\"").unwrap();
        assert!(old.audio.programs_apart());
        let with = |text: &str| {
            let s: Settings = toml::from_str(&format!("[audio]\n{text}")).unwrap();
            s.audio.programs_apart()
        };
        assert!(!with("game_audio = \"application\""));
        assert!(!with("game_audio = \"off\""));
        assert!(!with("voice_audio = \"together\""));
        assert!(with("voice_audio = \"off\""));
        assert!(!with("[audio.programs]\nseparate = false"));
        // An older version refuses keys it does not know.
        let text = toml::to_string(&Settings::default()).unwrap();
        assert!(!text.contains("[audio.programs]"), "{text}");

        let mut s = Settings::default();
        s.audio.programs.music = ProgramRule::Off;
        s.audio.programs.others = ProgramRule::Together;
        s.audio
            .programs
            .set_own("Spotify.exe", Some(ProgramRule::Separate));
        s.audio
            .programs
            .set_own("spotify", Some(ProgramRule::Together));
        assert_eq!(s.audio.programs.own.len(), 1);
        let read: Settings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(read, s);
        let sounds = read.audio.program_sounds();
        for (category, file, place) in [
            (Category::Music, "Spotify.EXE", SoundPlace::Shared),
            (Category::Music, "vlc.exe", SoundPlace::Nowhere),
            (Category::Browser, "chrome.exe", SoundPlace::Own),
            (Category::Other, "x.exe", SoundPlace::Shared),
            (Category::Game, "x.exe", SoundPlace::Own),
            (Category::Voice, "Discord.exe", SoundPlace::Own),
        ] {
            assert_eq!(sounds.place(category, file), place, "{file}");
        }
        assert!(sounds.is_voice("discord") && !sounds.is_voice("chrome.exe"));
    }
}
