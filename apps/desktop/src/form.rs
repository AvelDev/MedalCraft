//! Mapping between `Settings` and the settings form (indices of combo boxes etc.).
//! Pure code so it is unit-tested without building the GUI.
use medalcraft_core::config::{
    AudioSettings, CloseAction, CodecChoice, EncoderChoice, GameAudio, OverlayPlace, Settings,
    TargetMode, Trigger, VoiceAudio,
};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormValues {
    pub trigger: i32,
    pub target: i32,
    pub display: i32,
    pub fps: i32,
    pub resolution: i32,
    pub bitrate_mbps: i32,
    pub encoder: i32,
    pub codec: i32,
    pub allow_software: bool,
    pub draw_cursor: bool,
    pub replay_seconds: i32,
    pub clip_seconds: i32,
    pub hotkey: String,
    pub recording_hotkey: String,
    pub screenshot_hotkey: String,
    pub mark_hotkey: String,
    pub limit: i32,
    pub auto_delete: bool,
    pub trash_days: i32,
    pub game_audio: i32,
    /// 0 own track, 1 with the game, 2 left out
    pub voice: i32,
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
/// Limits for clips in GiB and days in the trash; the index after the last one keeps a
/// value from the file.
pub const LIMITS: [u32; 8] = [0, 10, 20, 50, 100, 200, 500, 1000];
pub const TRASH_DAYS: [u32; 5] = [1, 7, 14, 30, 90];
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
const CLOSE_ACTIONS: [CloseAction; 2] = [CloseAction::Tray, CloseAction::Quit];

/// Only what the capture tries on this system.
#[cfg(windows)]
pub const ENCODERS: &[(EncoderChoice, &str)] = &[
    (EncoderChoice::AutoHardware, "Automatyczny"),
    (EncoderChoice::Nvenc, "NVIDIA NVENC"),
    (EncoderChoice::Amf, "AMD AMF"),
    (EncoderChoice::Qsv, "Intel Quick Sync"),
    (EncoderChoice::MediaFoundation, "Media Foundation"),
    (EncoderChoice::Software, "Procesor (x264/x265)"),
];
#[cfg(not(windows))]
pub const ENCODERS: &[(EncoderChoice, &str)] = &[
    (EncoderChoice::AutoHardware, "Automatyczny"),
    (EncoderChoice::Nvenc, "NVIDIA NVENC"),
    (EncoderChoice::Vaapi, "VAAPI (AMD, Intel)"),
    (EncoderChoice::Qsv, "Intel Quick Sync"),
    (EncoderChoice::Software, "Procesor (x264/x265)"),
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

/// What the settings do about the conversation. The one that decides by itself has no place
/// in the form, so it is shown as what it decides.
fn voice(s: &AudioSettings) -> i32 {
    match (s.voice_audio, s.game_audio) {
        (VoiceAudio::Separate, _) | (VoiceAudio::Auto, GameAudio::System) => 0,
        (VoiceAudio::Together, GameAudio::System) => 1,
        _ => 2,
    }
}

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
    FormValues {
        trigger: index_of(
            &[Trigger::Games, Trigger::Always, Trigger::Manual],
            &s.detection.trigger,
        ),
        target: index_of(
            &[
                TargetMode::Display,
                TargetMode::GameWindow,
                TargetMode::TestPattern,
            ],
            &c.target,
        ),
        display: clamp_i32(c.display).min(displays.saturating_sub(1) as i32),
        fps: clamp_i32(c.fps),
        resolution,
        bitrate_mbps: clamp_i32(c.bitrate.div_ceil(1_000_000)),
        encoder: ENCODERS
            .iter()
            .position(|(e, _)| *e == c.encoder)
            .unwrap_or(0) as i32,
        codec: index_of(&[CodecChoice::H264, CodecChoice::Hevc], &c.codec),
        allow_software: c.allow_software_fallback,
        draw_cursor: c.draw_cursor,
        replay_seconds: clamp_i32(s.replay.duration_seconds),
        clip_seconds: clamp_i32(s.clips.clip_seconds),
        hotkey: s.clips.hotkey.clone(),
        recording_hotkey: s.hotkeys.recording.clone(),
        screenshot_hotkey: s.hotkeys.screenshot.clone(),
        mark_hotkey: s.hotkeys.mark.clone(),
        limit: offered(&LIMITS, s.storage.limit_gb),
        auto_delete: s.storage.auto_delete,
        trash_days: offered(&TRASH_DAYS, s.storage.trash_days),
        game_audio: index_of(
            &[GameAudio::System, GameAudio::Application, GameAudio::Off],
            &s.audio.game_audio,
        ),
        voice: voice(&s.audio),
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
            TargetMode::TestPattern,
        ],
        f.target,
        TargetMode::Display,
    );
    s.capture.display = to_u32(f.display);
    s.capture.fps = to_u32(f.fps);
    if let Some((w, h)) = usize::try_from(f.resolution)
        .ok()
        .and_then(|i| RESOLUTIONS.get(i))
    {
        s.capture.width = *w;
        s.capture.height = *h;
    }
    s.capture.bitrate = to_u32(f.bitrate_mbps).saturating_mul(1_000_000);
    s.capture.encoder = pick(ENCODERS, f.encoder, (EncoderChoice::AutoHardware, "")).0;
    s.capture.codec = pick(
        &[CodecChoice::H264, CodecChoice::Hevc],
        f.codec,
        CodecChoice::H264,
    );
    s.capture.allow_software_fallback = f.allow_software;
    s.capture.draw_cursor = f.draw_cursor;
    s.replay.duration_seconds = to_u32(f.replay_seconds);
    s.clips.clip_seconds = to_u32(f.clip_seconds);
    s.clips.hotkey = f.hotkey.trim().to_owned();
    s.hotkeys.recording = f.recording_hotkey.trim().to_owned();
    s.hotkeys.screenshot = f.screenshot_hotkey.trim().to_owned();
    s.hotkeys.mark = f.mark_hotkey.trim().to_owned();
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
    s
}

#[cfg(test)]
mod tests {
    use super::*;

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
        s.capture.target = TargetMode::GameWindow;
        s.capture.encoder = EncoderChoice::Software;
        s.capture.codec = CodecChoice::Hevc;
        s.capture.width = 0;
        s.capture.height = 0;
        s.audio.game_audio = GameAudio::Off;
        s.audio.microphone = "{id-2}".into();
        s.audio.noise_reduction = true;
        s.audio.voice_audio = VoiceAudio::Separate;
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
        s.storage.limit_gb = 50;
        s.storage.auto_delete = true;
        s.storage.trash_days = 7;
        let f = from_settings(&s, &mics(), 1);
        let software = ENCODERS.len() as i32 - 1;
        assert_eq!(
            (f.trigger, f.target, f.encoder, f.codec),
            (2, 1, software, 1)
        );
        assert_eq!((f.resolution, f.game_audio, f.microphone), (0, 2, 3));
        let back = to_settings(&Settings::default(), &f, &mics());
        assert_eq!(back, s);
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
        s.storage.limit_gb = 75;
        s.storage.trash_days = 3;
        let f = from_settings(&s, &[], 1);
        assert_eq!(f.resolution, 5);
        let back = to_settings(&s, &f, &[]);
        assert_eq!((back.capture.width, back.capture.height), (1600, 900));
        assert_eq!(back.storage, s.storage);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn polish_plurals() {
        use crate::gui::clips_label;
        assert_eq!(clips_label(1), "1 klip");
        assert_eq!(clips_label(3), "3 klipy");
        assert_eq!(clips_label(5), "5 klipów");
        assert_eq!(clips_label(12), "12 klipów");
        assert_eq!(clips_label(22), "22 klipy");
    }

    #[test]
    fn unknown_microphone_falls_back_to_default() {
        let mut s = Settings::default();
        s.audio.microphone = "{gone}".into();
        assert_eq!(from_settings(&s, &mics(), 1).microphone, 1);
    }
}
