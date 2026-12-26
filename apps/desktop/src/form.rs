//! Mapping between `Settings` and the settings form (indices of combo boxes etc.).
//! Pure code so it is unit-tested without building the GUI.
use medalcraft_core::config::{
    AudioSettings, CloseAction, CodecChoice, EncoderChoice, GameAudio, OverlayPlace, ProgramRule,
    SIZE_RANGE, SIZES, SaveScreens, ScreenPart, SecondChoice, SecondGame, Settings, TargetMode,
    Trigger, VoiceAudio,
};
use medalcraft_core::hotkey::HotkeyAction;
use medalcraft_core::memory::{self, LONGEST_CLIP, SHORTEST_CLIP};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormValues {
    pub trigger: i32,
    pub target: i32,
    pub display: i32,
    /// Changed through `gui::screen`, which knows the monitors.
    pub part: ScreenPart,
    pub fps: i32,
    pub resolution: i32,
    pub bitrate_mbps: i32,
    pub encoder: i32,
    pub codec: i32,
    pub allow_software: bool,
    pub draw_cursor: bool,
    /// Place in `KEPT`; the one after them is the file's value.
    pub kept: i32,
    /// Place in `CLIPS`; the one after them means the two texts.
    pub clip: i32,
    pub clip_minutes: String,
    pub clip_seconds: String,
    pub hotkey: String,
    pub recording_hotkey: String,
    pub screenshot_hotkey: String,
    pub mark_hotkey: String,
    pub game_only_hotkey: String,
    pub second_only_hotkey: String,
    pub overlay_hotkey: String,
    /// Those from `HOLDS` that have to be held.
    pub hold: Vec<HotkeyAction>,
    /// Place in `HOLD_TIMES`; the one after them is the file's value.
    pub hold_time: i32,
    pub second_save: i32,
    pub second_fps: i32,
    pub second_resolution: i32,
    pub second_bitrate_mbps: i32,
    /// Changed through `gui::second`, which knows the monitors.
    pub second_choice: SecondChoice,
    pub second_games: Vec<SecondGame>,
    /// Of copied files: 0 ask, 1 no limit, the offered sizes, then `copy_own`.
    pub copy_size: i32,
    pub copy_own: String,
    /// Of new clips: 0 as they are, the offered sizes, then `shrink_own`.
    pub shrink_size: i32,
    pub shrink_own: String,
    pub shrink_in_games: bool,
    pub limit: i32,
    pub auto_delete: bool,
    pub trash_days: i32,
    pub game_audio: i32,
    /// 0 own track, 1 with the game, 2 left out
    pub voice: i32,
    pub programs_apart: bool,
    /// Places in `RULES`
    pub music: i32,
    pub browsers: i32,
    pub other_programs: i32,
    pub microphone: i32,
    pub noise_reduction: bool,
    pub mix_audio: bool,
    pub directory: String,
    pub ffmpeg: String,
    pub cloud_enabled: bool,
    pub client_id: String,
    pub server: String,
    pub project: String,
    pub community_preview: bool,
    pub on_close: i32,
    pub save_sound: bool,
    pub save_sound_volume: i32,
    pub overlay: bool,
    pub overlay_place: i32,
}

/// Bounding boxes offered in the UI; index 5 = custom values from the file.
pub const RESOLUTIONS: [(u32, u32); 5] = [
    (0, 0),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];
/// The same for the second picture; the index after the last one keeps the file's value.
pub const SECOND_RESOLUTIONS: [(u32, u32); 4] =
    [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)];
const SAVED_SCREENS: [SaveScreens; 3] = [SaveScreens::Both, SaveScreens::Game, SaveScreens::Second];
/// Limits for clips in GiB and days in the trash; the index after the last one keeps a
/// value from the file.
pub const LIMITS: [u32; 8] = [0, 10, 20, 50, 100, 200, 500, 1000];
pub const TRASH_DAYS: [u32; 5] = [1, 7, 14, 30, 90];
/// Offered lengths of a clip, in seconds.
pub const CLIPS: [u32; 6] = [15, 30, 60, 120, 300, 600];
/// Actions whose keys can be pressed or held in the form.
pub const HOLDS: [HotkeyAction; 7] = [
    HotkeyAction::SaveClip,
    HotkeyAction::ToggleRecording,
    HotkeyAction::TakeScreenshot,
    HotkeyAction::AddMark,
    HotkeyAction::SaveGame,
    HotkeyAction::SaveSecond,
    HotkeyAction::Overlay,
];
/// Offered times to hold a key, in milliseconds.
pub const HOLD_TIMES: [u32; 6] = [300, 500, 750, 1000, 1500, 2000];

/// The least that is kept in the memory, 0 = as long as the clip.
pub const KEPT: [u32; 6] = [0, 60, 120, 300, 600, 1200];
const CUSTOM_RESOLUTION: i32 = 5;
/// In the order of the picker, row by row.
const OVERLAY_PLACES: [OverlayPlace; 6] = [
    OverlayPlace::TopLeft,
    OverlayPlace::Top,
    OverlayPlace::TopRight,
    OverlayPlace::BottomLeft,
    OverlayPlace::Bottom,
    OverlayPlace::BottomRight,
];
/// In the order of the names in the window.
const CODECS: [CodecChoice; 3] = [CodecChoice::H264, CodecChoice::Hevc, CodecChoice::Av1];
const CLOSE_ACTIONS: [CloseAction; 2] = [CloseAction::Tray, CloseAction::Quit];

/// Only what the capture tries on this system. The window translates the first and the last.
#[cfg(windows)]
pub const ENCODERS: &[(EncoderChoice, &str)] = &[
    (EncoderChoice::AutoHardware, "Automatic"),
    (EncoderChoice::Nvenc, "NVIDIA NVENC"),
    (EncoderChoice::Amf, "AMD AMF"),
    (EncoderChoice::Qsv, "Intel Quick Sync"),
    (EncoderChoice::MediaFoundation, "Media Foundation"),
    (EncoderChoice::Software, "Processor (x264/x265)"),
];
#[cfg(not(windows))]
pub const ENCODERS: &[(EncoderChoice, &str)] = &[
    (EncoderChoice::AutoHardware, "Automatic"),
    (EncoderChoice::Nvenc, "NVIDIA NVENC"),
    (EncoderChoice::Vaapi, "VAAPI (AMD, Intel)"),
    (EncoderChoice::Qsv, "Intel Quick Sync"),
    (EncoderChoice::Software, "Processor (x264/x265)"),
];

fn index_of<T: PartialEq>(items: &[T], value: &T) -> i32 {
    items.iter().position(|v| v == value).unwrap_or(0) as i32
}

/// Place of an offered value, or the one after them for another value.
fn offered(items: &[u32], value: u32) -> i32 {
    items
        .iter()
        .position(|v| *v == value)
        .unwrap_or(items.len()) as i32
}

/// Refused when the settings are saved.
const NO_SIZE: u32 = u32::MAX;

/// A size in megabytes written by hand.
pub fn own_size(text: &str) -> Option<u32> {
    let size = text.trim().parse().ok()?;
    SIZE_RANGE.contains(&size).then_some(size)
}

/// Place of a size among: no limit, the offered ones, another one with its text.
pub fn size_place(megabytes: u32) -> (i32, String) {
    if megabytes == 0 {
        return (0, String::new());
    }
    match SIZES.iter().position(|s| *s == megabytes) {
        Some(i) => (i as i32 + 1, String::new()),
        None => (SIZES.len() as i32 + 1, megabytes.to_string()),
    }
}

/// The other way round; `None` when the text is not a size.
pub fn size_at(index: i32, own: &str) -> Option<u32> {
    match usize::try_from(index).unwrap_or(0) {
        0 => Some(0),
        i => SIZES.get(i - 1).copied().or_else(|| own_size(own)),
    }
}

/// Refused when the settings are saved.
pub const NO_LENGTH: u32 = u32::MAX;

/// Minutes and seconds for the two fields.
pub fn length_texts(seconds: u32) -> (String, String) {
    ((seconds / 60).to_string(), (seconds % 60).to_string())
}

/// A length written by hand, where one of the fields may stay empty. An unusual value that is
/// already in the settings, `now`, stays correct.
pub fn own_length(minutes: &str, seconds: &str, now: u32) -> Option<u32> {
    let (minutes, seconds) = (minutes.trim(), seconds.trim());
    if minutes.is_empty() && seconds.is_empty() {
        return None;
    }
    let number = |text: &str| match text {
        "" => Some(0),
        _ if text.bytes().all(|b| b.is_ascii_digit()) => text.parse::<u32>().ok(),
        _ => None,
    };
    let all = number(minutes)?
        .checked_mul(60)?
        .checked_add(number(seconds)?)?;
    ((SHORTEST_CLIP..=LONGEST_CLIP).contains(&all) || all == now).then_some(all)
}

/// What the settings do about the conversation. The one that decides by itself has no place
/// in the form, so it is shown as what it decides.
fn voice(s: &AudioSettings) -> i32 {
    match (s.voice_audio, s.game_audio) {
        (VoiceAudio::Separate, _) | (VoiceAudio::Auto, GameAudio::System) => 0,
        (VoiceAudio::Together, GameAudio::System) => 1,
        _ => 2,
    }
}

/// What can happen with the sound of a program, as in the lists of the settings.
pub const RULES: [ProgramRule; 3] = [
    ProgramRule::Separate,
    ProgramRule::Together,
    ProgramRule::Off,
];

fn clamp_i32(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

pub fn from_settings(
    s: &Settings,
    microphones: &[(String, String)],
    displays: usize,
) -> FormValues {
    let c = &s.capture;
    let resolution = RESOLUTIONS
        .iter()
        .position(|r| *r == (c.width, c.height))
        .map_or(CUSTOM_RESOLUTION, |i| i as i32);
    let mic = s.audio.microphone.trim();
    let microphone = if !s.audio.microphone_enabled() {
        0
    } else if mic == "default" {
        1
    } else {
        microphones
            .iter()
            .position(|(id, name)| id == mic || name == mic)
            .map_or(1, |i| i as i32 + 2)
    };
    let (copy_size, copy_own) = s.sizes.copy_mb.map_or((-1, String::new()), size_place);
    let (shrink_size, shrink_own) = size_place(s.sizes.shrink_mb);
    let (clip_minutes, clip_seconds) = length_texts(s.clips.clip_seconds);
    FormValues {
        trigger: index_of(
            &[Trigger::Games, Trigger::Always, Trigger::Manual],
            &s.detection.trigger,
        ),
        target: index_of(
            &[
                TargetMode::Display,
                TargetMode::GameWindow,
                TargetMode::Region,
                TargetMode::TestPattern,
            ],
            &c.target,
        ),
        part: c.part.clone(),
        display: clamp_i32(c.display).min(displays.saturating_sub(1) as i32),
        fps: clamp_i32(c.fps),
        resolution,
        bitrate_mbps: clamp_i32(c.bitrate.div_ceil(1_000_000)),
        encoder: ENCODERS
            .iter()
            .position(|(e, _)| *e == c.encoder)
            .unwrap_or(0) as i32,
        codec: index_of(&CODECS, &c.codec),
        allow_software: c.allow_software_fallback,
        draw_cursor: c.draw_cursor,
        kept: offered(&KEPT, s.replay.duration_seconds),
        clip: offered(&CLIPS, s.clips.clip_seconds),
        clip_minutes,
        clip_seconds,
        hotkey: s.clips.hotkey.clone(),
        recording_hotkey: s.hotkeys.recording.clone(),
        screenshot_hotkey: s.hotkeys.screenshot.clone(),
        mark_hotkey: s.hotkeys.mark.clone(),
        game_only_hotkey: s.hotkeys.game_only.clone(),
        second_only_hotkey: s.hotkeys.second_only.clone(),
        overlay_hotkey: s.hotkeys.overlay.clone(),
        hold: HOLDS
            .into_iter()
            .filter(|a| s.hotkeys.hold.contains(a))
            .collect(),
        hold_time: offered(&HOLD_TIMES, s.hotkeys.hold_ms),
        second_save: index_of(&SAVED_SCREENS, &s.second.save),
        second_fps: clamp_i32(s.second.fps),
        second_resolution: SECOND_RESOLUTIONS
            .iter()
            .position(|r| *r == (s.second.width, s.second.height))
            .unwrap_or(SECOND_RESOLUTIONS.len()) as i32,
        second_bitrate_mbps: clamp_i32(s.second.bitrate.div_ceil(1_000_000)),
        second_choice: s.second.choice.clone(),
        second_games: s.second.games.clone(),
        copy_size: copy_size + 1,
        copy_own,
        shrink_size,
        shrink_own,
        shrink_in_games: s.sizes.shrink_during_games,
        limit: offered(&LIMITS, s.storage.limit_gb),
        auto_delete: s.storage.auto_delete,
        trash_days: offered(&TRASH_DAYS, s.storage.trash_days),
        game_audio: index_of(
            &[GameAudio::System, GameAudio::Application, GameAudio::Off],
            &s.audio.game_audio,
        ),
        voice: voice(&s.audio),
        programs_apart: s.audio.programs.separate,
        music: index_of(&RULES, &s.audio.programs.music),
        browsers: index_of(&RULES, &s.audio.programs.browsers),
        other_programs: index_of(&RULES, &s.audio.programs.others),
        microphone,
        noise_reduction: s.audio.noise_reduction,
        mix_audio: s.clips.mix_audio_on_export,
        directory: s.clips.directory.display().to_string(),
        ffmpeg: s.ffmpeg.path.display().to_string(),
        cloud_enabled: s.cloud.enabled,
        client_id: s.cloud.client_id.clone(),
        server: s.community.server.clone(),
        project: s.community.project.clone(),
        community_preview: s.ui.community_preview,
        on_close: index_of(&CLOSE_ACTIONS, &s.ui.on_close),
        save_sound: s.ui.save_sound,
        save_sound_volume: s.ui.save_sound_volume.into(),
        overlay: s.ui.overlay,
        overlay_place: index_of(&OVERLAY_PLACES, &s.ui.overlay_place),
    }
}

fn pick<T: Copy>(items: &[T], index: i32, fallback: T) -> T {
    usize::try_from(index)
        .ok()
        .and_then(|i| items.get(i).copied())
        .unwrap_or(fallback)
}

fn to_u32(v: i32) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

/// Apply form values on top of `base` (keeps settings the form does not show).
pub fn to_settings(base: &Settings, f: &FormValues, microphones: &[(String, String)]) -> Settings {
    let mut s = base.clone();
    s.detection.trigger = pick(
        &[Trigger::Games, Trigger::Always, Trigger::Manual],
        f.trigger,
        Trigger::Games,
    );
    s.capture.target = pick(
        &[
            TargetMode::Display,
            TargetMode::GameWindow,
            TargetMode::Region,
            TargetMode::TestPattern,
        ],
        f.target,
        TargetMode::GameWindow,
    );
    s.capture.display = to_u32(f.display);
    s.capture.part = f.part.clone();
    s.capture.fps = to_u32(f.fps);
    if let Some((w, h)) = usize::try_from(f.resolution)
        .ok()
        .and_then(|i| RESOLUTIONS.get(i))
    {
        s.capture.width = *w;
        s.capture.height = *h;
    }
    // The form shows whole megabits; the file may have more exact ones.
    if to_u32(f.bitrate_mbps) != s.capture.bitrate.div_ceil(1_000_000) {
        s.capture.bitrate = to_u32(f.bitrate_mbps).saturating_mul(1_000_000);
    }
    s.capture.encoder = pick(ENCODERS, f.encoder, (EncoderChoice::AutoHardware, "")).0;
    s.capture.codec = pick(&CODECS, f.codec, CodecChoice::H264);
    s.capture.allow_software_fallback = f.allow_software;
    s.capture.draw_cursor = f.draw_cursor;
    s.replay.duration_seconds = pick(&KEPT, f.kept, s.replay.duration_seconds);
    s.clips.clip_seconds = usize::try_from(f.clip)
        .ok()
        .and_then(|i| CLIPS.get(i).copied())
        .or_else(|| own_length(&f.clip_minutes, &f.clip_seconds, s.clips.clip_seconds))
        .unwrap_or(NO_LENGTH);
    s.clips.hotkey = f.hotkey.trim().to_owned();
    s.hotkeys.recording = f.recording_hotkey.trim().to_owned();
    s.hotkeys.screenshot = f.screenshot_hotkey.trim().to_owned();
    s.hotkeys.mark = f.mark_hotkey.trim().to_owned();
    s.hotkeys.game_only = f.game_only_hotkey.trim().to_owned();
    s.hotkeys.second_only = f.second_only_hotkey.trim().to_owned();
    s.hotkeys.overlay = f.overlay_hotkey.trim().to_owned();
    s.hotkeys.hold.retain(|a| !HOLDS.contains(a));
    s.hotkeys.hold.extend(&f.hold);
    s.hotkeys.hold_ms = pick(&HOLD_TIMES, f.hold_time, s.hotkeys.hold_ms);
    s.second.save = pick(&SAVED_SCREENS, f.second_save, SaveScreens::Both);
    s.second.fps = to_u32(f.second_fps);
    (s.second.width, s.second.height) = pick(
        &SECOND_RESOLUTIONS,
        f.second_resolution,
        (s.second.width, s.second.height),
    );
    if to_u32(f.second_bitrate_mbps) != s.second.bitrate.div_ceil(1_000_000) {
        s.second.bitrate = to_u32(f.second_bitrate_mbps).saturating_mul(1_000_000);
    }
    s.second.choice = f.second_choice.clone();
    s.second.games.clone_from(&f.second_games);
    s.sizes.copy_mb =
        (f.copy_size > 0).then(|| size_at(f.copy_size - 1, &f.copy_own).unwrap_or(NO_SIZE));
    s.sizes.shrink_mb = size_at(f.shrink_size, &f.shrink_own).unwrap_or(NO_SIZE);
    s.sizes.shrink_during_games = f.shrink_in_games;
    s.storage.limit_gb = pick(&LIMITS, f.limit, s.storage.limit_gb);
    s.storage.auto_delete = f.auto_delete;
    s.storage.trash_days = pick(&TRASH_DAYS, f.trash_days, s.storage.trash_days);
    s.audio.game_audio = pick(
        &[GameAudio::System, GameAudio::Application, GameAudio::Off],
        f.game_audio,
        GameAudio::System,
    );
    if voice(&s.audio) != f.voice {
        s.audio.voice_audio = pick(
            &[VoiceAudio::Separate, VoiceAudio::Together, VoiceAudio::Off],
            f.voice,
            VoiceAudio::Auto,
        );
    }
    let programs = &mut s.audio.programs;
    programs.separate = f.programs_apart;
    programs.music = pick(&RULES, f.music, programs.music);
    programs.browsers = pick(&RULES, f.browsers, programs.browsers);
    programs.others = pick(&RULES, f.other_programs, programs.others);
    s.audio.microphone = match f.microphone {
        0 => "off".into(),
        1 => "default".into(),
        n => usize::try_from(n - 2)
            .ok()
            .and_then(|i| microphones.get(i))
            .map_or_else(|| "default".into(), |(id, _)| id.clone()),
    };
    s.audio.noise_reduction = f.noise_reduction;
    s.clips.mix_audio_on_export = f.mix_audio;
    s.clips.directory = PathBuf::from(f.directory.trim());
    s.ffmpeg.path = PathBuf::from(f.ffmpeg.trim());
    s.cloud.enabled = f.cloud_enabled;
    s.cloud.client_id = f.client_id.trim().to_owned();
    s.community.server = f.server.trim().trim_end_matches('/').to_owned();
    s.community.project = f.project.trim().to_owned();
    s.ui.community_preview = f.community_preview;
    s.ui.on_close = pick(&CLOSE_ACTIONS, f.on_close, CloseAction::Tray);
    s.ui.save_sound = f.save_sound;
    s.ui.save_sound_volume = f.save_sound_volume.clamp(0, 100) as u8;
    s.ui.overlay = f.overlay;
    s.ui.overlay_place = pick(&OVERLAY_PLACES, f.overlay_place, OverlayPlace::TopRight);
    memory::make_room(&mut s, base);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::config::SecondSource;

    fn mics() -> Vec<(String, String)> {
        vec![
            ("{id-1}".into(), "USB Mic".into()),
            ("{id-2}".into(), "Headset".into()),
        ]
    }

    #[test]
    fn round_trips_defaults() {
        let s = Settings::default();
        let f = from_settings(&s, &mics(), 2);
        assert_eq!(f.resolution, 2);
        assert_eq!(f.bitrate_mbps, 16);
        assert_eq!(f.microphone, 0);
        assert_eq!(to_settings(&s, &f, &mics()), s);
    }

    #[test]
    fn maps_choices_both_ways() {
        let mut s = Settings::default();
        s.detection.trigger = Trigger::Manual;
        s.capture.target = TargetMode::Display;
        s.capture.encoder = EncoderChoice::Software;
        s.capture.codec = CodecChoice::Av1;
        s.capture.width = 0;
        s.capture.height = 0;
        s.audio.game_audio = GameAudio::Off;
        s.audio.microphone = "{id-2}".into();
        s.audio.noise_reduction = true;
        s.audio.voice_audio = VoiceAudio::Separate;
        s.audio.programs.separate = false;
        s.audio.programs.music = ProgramRule::Off;
        s.audio.programs.browsers = ProgramRule::Together;
        s.community.server = "https://example.com/v1".into();
        s.community.project = "medalcraft".into();
        s.ui.community_preview = false;
        s.ffmpeg.path = "C:/narzędzia/ffmpeg.exe".into();
        s.ui.on_close = CloseAction::Quit;
        s.ui.save_sound = false;
        s.ui.save_sound_volume = 35;
        s.ui.overlay = false;
        s.ui.overlay_place = OverlayPlace::Bottom;
        s.hotkeys.recording = String::new();
        s.hotkeys.screenshot = "Alt+F2".into();
        s.hotkeys.mark = "Alt+F3".into();
        s.hotkeys.game_only = "Alt+F4".into();
        s.hotkeys.second_only = "Alt+F5".into();
        s.hotkeys.overlay = "Alt+F6".into();
        s.hotkeys.hold = vec![HotkeyAction::SaveClip, HotkeyAction::SaveSecond];
        s.hotkeys.hold_ms = 1500;
        s.second.save = SaveScreens::Second;
        s.second.fps = 60;
        (s.second.width, s.second.height) = (1280, 720);
        s.second.bitrate = 9_000_000;
        s.second.choice.source = SecondSource::Monitor;
        s.second.choice.monitor = "ABC1234#1".into();
        s.second.set_game("gra.exe", Some(SecondChoice::default()));
        s.sizes.copy_mb = Some(20);
        s.sizes.shrink_mb = 33;
        s.sizes.shrink_during_games = true;
        s.storage.limit_gb = 50;
        s.storage.auto_delete = true;
        s.storage.trash_days = 7;
        let f = from_settings(&s, &mics(), 1);
        let software = ENCODERS.len() as i32 - 1;
        assert_eq!(
            (f.trigger, f.target, f.encoder, f.codec),
            (2, 0, software, 2)
        );
        assert_eq!((f.resolution, f.game_audio, f.microphone), (0, 2, 3));
        let back = to_settings(&Settings::default(), &f, &mics());
        assert_eq!(back, s);
        for (place, target) in [(2, TargetMode::Region), (3, TargetMode::TestPattern)] {
            s.capture.target = target;
            s.capture.part.monitor = "ABC1234#1".into();
            s.capture.part.region.width = 640;
            let f = from_settings(&s, &mics(), 1);
            assert_eq!(f.target, place);
            assert_eq!(to_settings(&Settings::default(), &f, &mics()), s);
        }
    }

    #[test]
    fn sizes_of_files_are_offered_or_written_by_hand() {
        let mut s = Settings::default();
        let shown = |s: &Settings| {
            let f = from_settings(s, &[], 1);
            assert_eq!(&to_settings(s, &f, &[]), s);
            (f.copy_size, f.copy_own, f.shrink_size, f.shrink_own)
        };
        let of = |copy, own: &str, shrink, other: &str| (copy, own.into(), shrink, other.into());
        assert_eq!(
            shown(&s),
            of(0, "", 0, ""),
            "ask, and leave new clips alone"
        );
        for (size, place) in [(0, 0), (10, 1), (20, 2), (25, 3), (50, 4)] {
            (s.sizes.copy_mb, s.sizes.shrink_mb) = (Some(size), size);
            assert_eq!(shown(&s), of(place + 1, "", place, ""));
        }
        (s.sizes.copy_mb, s.sizes.shrink_mb) = (Some(8), 100);
        assert_eq!(shown(&s), of(6, "8", 5, "100"));

        // Back to the question; the last choice of the dialog is not lost.
        s.sizes.last_mb = 8;
        let mut f = from_settings(&s, &[], 1);
        f.copy_size = 0;
        let back = to_settings(&s, &f, &[]);
        assert_eq!((back.sizes.copy_mb, back.sizes.last_mb), (None, 8));

        for wrong in ["", "0", "-3", "2.5", "10 MB", "4001", "99999999999"] {
            assert_eq!(own_size(wrong), None, "{wrong}");
            f.copy_size = 6;
            f.copy_own = wrong.into();
            assert!(to_settings(&s, &f, &[]).sizes.validate().is_err());
        }
        assert_eq!((own_size(" 1 "), own_size("4000")), (Some(1), Some(4000)));
    }

    #[test]
    fn a_length_is_offered_or_written_by_hand() {
        let mut s = Settings::default();
        let f = from_settings(&s, &[], 1);
        assert_eq!((f.clip, f.kept), (1, 2), "30 seconds of the 2 minutes");
        // Whatever is in the file stays, also when it is more than the form allows.
        for (clip, kept) in [(47, 90), (1, 0), (3600, 3600), (90, 7)] {
            (s.clips.clip_seconds, s.replay.duration_seconds) = (clip, kept);
            s.replay.max_bytes = 20 << 20;
            s.capture.bitrate = 15_500_000;
            s.second.choice.source = SecondSource::Monitor;
            s.second.max_bytes = 20 << 20;
            s.second.bitrate = 5_500_000;
            let f = from_settings(&s, &[], 1);
            assert_eq!(f.clip, CLIPS.len() as i32);
            assert_eq!(to_settings(&s, &f, &[]), s);
        }
        let mut f = from_settings(&s, &[], 1);
        let mut write = |minutes: &str, seconds: &str| {
            (f.clip_minutes, f.clip_seconds) = (minutes.into(), seconds.into());
            to_settings(&s, &f, &[])
        };
        let long = write("3", "20");
        assert_eq!(long.clips.clip_seconds, 200);
        assert_eq!(long.replay.duration_seconds, 7, "the other choice is kept");
        assert_ne!(long.replay.max_bytes, 20 << 20, "the limit gave way");
        assert_eq!(write("0", "20").replay.max_bytes, 20 << 20);
        assert!(write("", "").validate().is_err(), "nothing takes its place");

        let of = |minutes, seconds| own_length(minutes, seconds, 30);
        assert_eq!(of("2", ""), Some(120));
        assert_eq!((of("", "45"), of(" 0 ", "90")), (Some(45), Some(90)));
        assert_eq!((of("0", "5"), of("20", "0")), (Some(5), Some(1200)));
        for (minutes, seconds) in [
            ("", ""),
            ("0", "4"),
            ("20", "1"),
            ("-1", "90"),
            ("+1", "0"),
            ("1.5", ""),
            ("1", "x"),
            ("99999999999", "0"),
            ("4294967295", "0"),
        ] {
            assert_eq!(of(minutes, seconds), None, "{minutes}:{seconds}");
        }
    }

    #[test]
    fn the_conversation_stays_as_the_form_shows_it() {
        let mut s = Settings::default();
        let mut f = from_settings(&s, &[], 1);
        assert_eq!(f.voice, 0);
        f.game_audio = 1;
        let both = to_settings(&s, &f, &[]);
        assert_eq!(both.audio.voice_audio, VoiceAudio::Separate);
        f.voice = 2;
        let game = to_settings(&s, &f, &[]);
        assert_eq!(game.audio.voice_audio, VoiceAudio::Auto);
        assert!(!game.audio.voice_enabled());
        s.audio.voice_audio = VoiceAudio::Together;
        assert_eq!(from_settings(&s, &[], 1).voice, 1);
    }

    #[test]
    fn custom_resolution_is_preserved() {
        let mut s = Settings::default();
        s.capture.width = 1600;
        s.capture.height = 900;
        (s.second.width, s.second.height) = (1600, 900);
        s.storage.limit_gb = 75;
        s.storage.trash_days = 3;
        let f = from_settings(&s, &[], 1);
        assert_eq!(f.resolution, 5);
        let back = to_settings(&s, &f, &[]);
        assert_eq!((back.capture.width, back.capture.height), (1600, 900));
        assert_eq!(back.storage, s.storage);
        assert_eq!(back.second, s.second);
    }

    #[test]
    fn unknown_microphone_falls_back_to_default() {
        let mut s = Settings::default();
        s.audio.microphone = "{gone}".into();
        assert_eq!(from_settings(&s, &mics(), 1).microphone, 1);
    }
}
