//! User settings DTO and validation. Loading from disk/environment lives in the engine.
use crate::{Error, Result, hotkey::Hotkey, media::Codec};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub capture: CaptureSettings,
    pub replay: ReplaySettings,
    pub clips: ClipSettings,
    pub hotkeys: HotkeySettings,
    pub storage: StorageSettings,
    pub audio: AudioSettings,
    pub detection: DetectionSettings,
    pub cloud: CloudSettings,
    pub community: CommunitySettings,
    pub ffmpeg: FfmpegSettings,
    pub ui: UiSettings,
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
}

impl CodecChoice {
    pub fn codec(self) -> Codec {
        match self {
            Self::H264 => Codec::H264,
            Self::Hevc => Codec::Hevc,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureSettings {
    pub target: TargetMode,
    /// Monitor index for display capture.
    pub display: u32,
    pub fps: u32,
    /// Bounding box of the encoded picture; aspect ratio is preserved. 0 = native.
    pub width: u32,
    pub height: u32,
    pub codec: CodecChoice,
    pub encoder: EncoderChoice,
    pub allow_software_fallback: bool,
    pub bitrate: u32,
    pub keyframe_interval_seconds: u32,
    pub draw_cursor: bool,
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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReplaySettings {
    pub duration_seconds: u32,
    pub max_bytes: u64,
}

impl Default for ReplaySettings {
    fn default() -> Self {
        Self {
            duration_seconds: 120,
            max_bytes: 256 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipSettings {
    /// Empty = platform video directory + "MedalCraft".
    pub directory: PathBuf,
    /// Seconds saved by the hotkey; must fit in the replay buffer.
    pub clip_seconds: u32,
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
}

impl HotkeySettings {
    fn all(&self) -> impl Iterator<Item = &str> {
        [&self.recording, &self.screenshot, &self.mark]
            .into_iter()
            .map(|h| h.trim())
            .filter(|h| !h.is_empty())
    }
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            recording: "Shift+F8".into(),
            screenshot: "Ctrl+F8".into(),
            mark: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GameAudio {
    /// Per-process loopback of the detected game (Windows build >= 20348).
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
    pub bitrate: u32,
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
            bitrate: 160_000,
        }
    }
}

impl AudioSettings {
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
    /// The user has been told that closing the window does not end the application.
    pub tray_explained: bool,
    /// Sound after a clip is saved, and another one when it is not.
    pub save_sound: bool,
    /// 0..=100
    pub save_sound_volume: u8,
    /// Short messages above the game. Recordings leave them out.
    pub overlay: bool,
    pub overlay_place: OverlayPlace,
    /// Code of the language of the interface, see `LANGUAGES`. Any other text means English.
    pub language: String,
}

/// English first; it is the default and stands in for missing translations.
pub const LANGUAGES: [&str; 22] = [
    "en", "ar", "bg", "zh-Hant", "zh-Hans", "fil", "fr", "el", "es", "id", "ja", "ko", "nl", "de",
    "pl", "pt-BR", "ru", "ro", "th", "tr", "vi", "it",
];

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
            tray_explained: false,
            save_sound: true,
            save_sound_volume: 60,
            overlay: true,
            overlay_place: OverlayPlace::TopRight,
            language: LANGUAGES[0].into(),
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
    /// Reject values that would make the pipeline misbehave instead of clamping silently.
    /// A hotkey set for two actions. Not an error in the file: a new default may meet a
    /// hotkey that the user chose long ago, and then only the later action goes without.
    pub fn repeated_hotkey(&self) -> Option<Hotkey> {
        let mut taken = vec![Hotkey::parse(&self.clips.hotkey).ok()?];
        for hotkey in self.hotkeys.all().filter_map(|h| Hotkey::parse(h).ok()) {
            if taken.contains(&hotkey) {
                return Some(hotkey);
            }
            taken.push(hotkey);
        }
        None
    }

    pub fn validate(&self) -> Result<()> {
        if self.ui.save_sound_volume > 100 {
            return Err(Error::config("ui.save_sound_volume must be in 0..=100"));
        }
        let c = &self.capture;
        if !(1..=240).contains(&c.fps) {
            return Err(Error::config("capture.fps must be in 1..=240"));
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
        // An explicit `encoder = "software"` is allowed; the flag only governs automatic fallback.
        let r = &self.replay;
        if !(5..=3600).contains(&r.duration_seconds) {
            return Err(Error::config("replay.duration_seconds must be in 5..=3600"));
        }
        if r.max_bytes < 16 * 1024 * 1024 {
            return Err(Error::config("replay.max_bytes must be at least 16 MiB"));
        }
        let k = &self.clips;
        if k.clip_seconds == 0 || k.clip_seconds > r.duration_seconds {
            return Err(Error::config(
                "clips.clip_seconds must be in 1..=replay.duration_seconds",
            ));
        }
        let h = &self.hotkeys;
        for (key, text, optional) in [
            ("clips.hotkey", &k.hotkey, false),
            ("hotkeys.recording", &h.recording, true),
            ("hotkeys.screenshot", &h.screenshot, true),
            ("hotkeys.mark", &h.mark, true),
        ] {
            if !(optional && text.trim().is_empty()) {
                Hotkey::parse(text).map_err(|e| match e {
                    Error::InvalidConfig(m) => Error::config(format!("{key}: {m}")),
                    e => e,
                })?;
            }
        }
        if self.storage.limit_gb > 100_000 {
            return Err(Error::config("storage.limit_gb must be in 0..=100000"));
        }
        if !(1..=3650).contains(&self.storage.trash_days) {
            return Err(Error::config("storage.trash_days must be in 1..=3650"));
        }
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
    fn rejects_odd_resolution_and_oversized_clip() {
        let mut s = Settings::default();
        s.capture.width = 1921;
        assert!(matches!(s.validate(), Err(Error::InvalidConfig(_))));
        let mut s = Settings::default();
        s.clips.clip_seconds = 500;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        s.cloud.chunk_bytes = 1000;
        assert!(s.validate().is_err());
        let mut s = Settings::default();
        s.clips.hotkey = "Ctrl+Nope".into();
        assert!(s.validate().is_err());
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
}
