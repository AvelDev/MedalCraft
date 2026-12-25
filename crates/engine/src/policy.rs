//! Pure decisions of the engine: when to capture, what to capture, which audio routes.
use medalcraft_core::{
    audio::{AudioCapabilities, AudioSource, TrackRoute},
    config::{GameAudio, Settings, TargetMode, Trigger, VoiceAudio},
    detection::{GameWindow, ProcessInfo},
    media::{MuxOptions, Sound, TrackId},
    video::CaptureTarget,
};

/// Explicit user intent overrides the trigger until the next game session starts.
pub fn should_capture(trigger: Trigger, games_running: bool, manual: Option<bool>) -> bool {
    manual.unwrap_or(match trigger {
        Trigger::Always => true,
        Trigger::Games => games_running,
        Trigger::Manual => false,
    })
}

/// Video target for the current situation. The window target needs a window that shows
/// pictures; the detector reports it later when a game is still starting.
/// With `portal` the user picks the source in a window of the desktop, once.
pub fn video_target(
    settings: &Settings,
    game: Option<&ProcessInfo>,
    portal: bool,
) -> CaptureTarget {
    if portal && settings.capture.target != TargetMode::TestPattern {
        return CaptureTarget::PortalSelection {
            window: settings.capture.target == TargetMode::GameWindow,
        };
    }
    let display = CaptureTarget::Display(settings.capture.display.to_string());
    match (settings.capture.target, game) {
        (TargetMode::TestPattern, _) => CaptureTarget::TestPattern,
        (TargetMode::GameWindow, Some(game)) => game
            .window
            .filter(|w| !w.minimized)
            .map(|w| CaptureTarget::Window(window_selector(w)))
            .unwrap_or(display),
        _ => display,
    }
}

/// The size gives the picture its shape and makes another target out of a resized window.
fn window_selector(w: GameWindow) -> String {
    match w.size {
        Some((width, height)) => format!("id:{}:{width}x{height}", w.handle),
        None => format!("id:{}", w.handle),
    }
}

pub fn window_handle(target: &CaptureTarget) -> Option<u64> {
    let CaptureTarget::Window(selector) = target else {
        return None;
    };
    let handle = selector.strip_prefix("id:")?.split(':').next()?;
    handle.parse().ok()
}

/// The same window, perhaps of another size.
pub fn same_window(a: &CaptureTarget, b: &CaptureTarget) -> bool {
    window_handle(a).is_some_and(|h| window_handle(b) == Some(h))
}

pub fn display_target(settings: &Settings) -> CaptureTarget {
    if settings.capture.target == TargetMode::TestPattern {
        return CaptureTarget::TestPattern;
    }
    CaptureTarget::Display(settings.capture.display.to_string())
}

/// Audio routes, one for each track. Per-application capture falls back to the output
/// loopback when no game is known or the OS lacks support. The programs for talking are
/// never in the track of the game where the system can leave them out.
pub fn audio_routes(
    settings: &Settings,
    game: Option<&ProcessInfo>,
    caps: Option<&AudioCapabilities>,
) -> Vec<TrackRoute> {
    let mut routes = Vec::new();
    if settings.capture.target == TargetMode::TestPattern {
        if settings.audio.game_audio != GameAudio::Off {
            routes.push(TrackRoute {
                source: AudioSource::TestTone { frequency_hz: 440 },
                track: TrackId::GAME_AUDIO,
            });
        }
        if settings.audio.voice_audio == VoiceAudio::Separate {
            routes.push(TrackRoute {
                source: AudioSource::TestTone { frequency_hz: 1320 },
                track: TrackId::VOICE,
            });
        }
        if settings.audio.microphone_enabled() {
            routes.push(TrackRoute {
                source: AudioSource::TestTone { frequency_hz: 880 },
                track: TrackId::MICROPHONE,
            });
        }
        return routes;
    }
    let per_app = caps.is_some_and(|c| c.per_application);
    let programs: Vec<String> = {
        let named = settings.audio.voice_programs.iter().map(|p| p.trim());
        named.filter(|p| !p.is_empty()).map(Into::into).collect()
    };
    let system = if caps.is_some_and(|c| c.system_without)
        && settings.audio.voice_audio != VoiceAudio::Together
        && !programs.is_empty()
    {
        AudioSource::SystemWithout(programs.clone())
    } else {
        AudioSource::SystemOutput
    };
    let game_source = match (settings.audio.game_audio, game) {
        (GameAudio::Off, _) => None,
        (GameAudio::Application, Some(g)) if per_app => Some(AudioSource::Application {
            process: g.identity.clone(),
            include_children: settings.audio.include_process_children,
        }),
        (GameAudio::Application | GameAudio::System, _) => Some(system),
    };
    // In the track of the game already: a second copy would only be louder.
    let mixed = game_source == Some(AudioSource::SystemOutput);
    if let Some(source) = game_source {
        routes.push(TrackRoute {
            source,
            track: TrackId::GAME_AUDIO,
        });
    }
    if settings.audio.voice_enabled() && per_app && !mixed {
        routes.push(TrackRoute {
            source: AudioSource::Programs(programs),
            track: TrackId::VOICE,
        });
    }
    if settings.audio.microphone_enabled() {
        routes.push(TrackRoute {
            source: AudioSource::Microphone(settings.audio.microphone.trim().to_owned()),
            track: TrackId::MICROPHONE,
        });
    }
    routes
}

/// "Only the game" was chosen, but the whole system is recorded.
pub fn everything_is_heard(settings: &Settings, routes: &[TrackRoute]) -> bool {
    settings.audio.game_audio == GameAudio::Application
        && routes.iter().any(|r| {
            matches!(
                r.source,
                AudioSource::SystemOutput | AudioSource::SystemWithout(_)
            )
        })
}

/// The conversation was wanted on its own track or not at all, but the system cannot do it.
pub fn voice_is_missing(settings: &Settings, routes: &[TrackRoute]) -> bool {
    settings.capture.target != TargetMode::TestPattern
        && match settings.audio.voice_audio {
            VoiceAudio::Off => routes.iter().any(|r| r.source == AudioSource::SystemOutput),
            _ => settings.audio.voice_enabled() && routes.iter().all(|r| r.track != TrackId::VOICE),
        }
}

pub fn mux_options(settings: &Settings) -> MuxOptions {
    MuxOptions {
        mix_audio: settings.clips.mix_audio_on_export,
        track_titles: Sound::ALL.map(|s| (s.track(), s.title().into())).into(),
        held_fps: None,
    }
}

/// Settings whose change requires restarting an active capture session.
pub fn capture_changed(old: &Settings, new: &Settings) -> bool {
    old.capture != new.capture
        || old.audio != new.audio
        || old.replay != new.replay
        || old.ffmpeg != new.ffmpeg
        // The game is recorded with another clock next to a second picture.
        || old.second.is_used() != new.second.is_used()
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::{
        detection::{Evidence, GraphicsApi, Runtime},
        media::ProcessIdentity,
    };
    use std::path::PathBuf;

    fn game() -> ProcessInfo {
        ProcessInfo {
            identity: ProcessIdentity {
                pid: 42,
                started_at_unix_ms: 1,
            },
            name: "Game".into(),
            file: "game.exe".into(),
            executable: PathBuf::from(r"C:\Games\Game\game.exe"),
            parent: None,
            why: Evidence::Known,
            runtime: Runtime::Native,
            graphics: GraphicsApi::Unknown,
            steam_app_id: None,
            window: Some(GameWindow {
                handle: 77,
                minimized: false,
                size: None,
            }),
        }
    }

    #[test]
    fn trigger_policy_with_manual_override() {
        assert!(should_capture(Trigger::Always, false, None));
        assert!(!should_capture(Trigger::Games, false, None));
        assert!(should_capture(Trigger::Games, true, None));
        assert!(!should_capture(Trigger::Games, true, Some(false)));
        assert!(should_capture(Trigger::Manual, false, Some(true)));
        assert!(!should_capture(Trigger::Manual, true, None));
    }

    #[test]
    fn window_target_only_with_a_game() {
        let mut s = Settings::default();
        s.capture.target = TargetMode::Display;
        s.capture.display = 1;
        assert_eq!(
            video_target(&s, Some(&game()), false),
            CaptureTarget::Display("1".into())
        );
        s.capture.target = TargetMode::GameWindow;
        assert_eq!(
            video_target(&s, None, false),
            CaptureTarget::Display("1".into())
        );
        assert_eq!(
            video_target(&s, Some(&game()), false),
            CaptureTarget::Window("id:77".into())
        );
        let mut resized = game();
        resized.window.as_mut().unwrap().size = Some((1280, 720));
        assert_eq!(
            video_target(&s, Some(&resized), false),
            CaptureTarget::Window("id:77:1280x720".into())
        );
        assert_eq!(
            video_target(&s, Some(&game()), true),
            CaptureTarget::PortalSelection { window: true }
        );
        let mut hidden = game();
        hidden.window.as_mut().unwrap().minimized = true;
        assert_eq!(
            video_target(&s, Some(&hidden), false),
            CaptureTarget::Display("1".into())
        );
    }

    #[test]
    fn audio_routes_follow_settings_and_capabilities() {
        let mut s = Settings::default();
        let caps = AudioCapabilities {
            per_application: true,
            process_tree: true,
            system_without: true,
            separate_tracks: true,
        };
        let voice = s.audio.voice_programs.clone();
        let r = audio_routes(&s, Some(&game()), Some(&caps));
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].source, AudioSource::SystemWithout(voice.clone()));
        assert_eq!(r[1].source, AudioSource::Programs(voice.clone()));
        assert_eq!(r[1].track, TrackId::VOICE);
        assert!(!voice_is_missing(&s, &r));
        // Where the programs cannot be left out, everything is in one track, once.
        for caps in [
            None,
            Some(AudioCapabilities {
                system_without: false,
                ..caps.clone()
            }),
        ] {
            let r = audio_routes(&s, Some(&game()), caps.as_ref());
            assert_eq!(r.len(), 1);
            assert_eq!(r[0].source, AudioSource::SystemOutput);
            assert!(voice_is_missing(&s, &r));
        }
        // Nobody wanted the conversation: it is left out, not mixed into the game.
        s.audio.voice_audio = VoiceAudio::Off;
        assert!(voice_is_missing(&s, &audio_routes(&s, None, None)));
        let r = audio_routes(&s, Some(&game()), Some(&caps));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].source, AudioSource::SystemWithout(voice.clone()));
        s.audio.voice_audio = VoiceAudio::Together;
        let r = audio_routes(&s, Some(&game()), Some(&caps));
        assert_eq!((r.len(), &r[0].source), (1, &AudioSource::SystemOutput));
        assert!(!voice_is_missing(&s, &r));
        s.audio.voice_audio = VoiceAudio::Auto;

        s.audio.game_audio = GameAudio::Application;
        s.audio.microphone = "default".into();
        let r = audio_routes(&s, Some(&game()), Some(&caps));
        assert!(matches!(r[0].source, AudioSource::Application { .. }));
        assert!(!everything_is_heard(&s, &r));
        assert_eq!(r[1].track, TrackId::MICROPHONE);
        assert_eq!(r.len(), 2);
        // No game yet: at least without the conversation, which was not asked for.
        let r = audio_routes(&s, None, Some(&caps));
        assert_eq!(r[0].source, AudioSource::SystemWithout(voice.clone()));
        assert!(everything_is_heard(&s, &r));
        s.audio.voice_audio = VoiceAudio::Separate;
        let r = audio_routes(&s, Some(&game()), Some(&caps));
        assert_eq!(r[1].source, AudioSource::Programs(voice));
        s.audio.voice_audio = VoiceAudio::Auto;
        // No per-app support -> system loopback rather than silence.
        let r = audio_routes(&s, Some(&game()), None);
        assert_eq!(r[0].source, AudioSource::SystemOutput);
        assert!(everything_is_heard(&s, &r));

        s.audio.game_audio = GameAudio::Off;
        s.audio.microphone = "off".into();
        assert!(audio_routes(&s, None, Some(&caps)).is_empty());
    }

    #[test]
    fn detects_capture_relevant_changes() {
        let a = Settings::default();
        let mut b = a.clone();
        b.clips.hotkey = "F9".into();
        b.second.fps = 25;
        assert!(!capture_changed(&a, &b));
        b.second.choice.source = medalcraft_core::config::SecondSource::Monitor;
        assert!(capture_changed(&a, &b));
        b.second = a.second.clone();
        b.capture.fps = 30;
        assert!(capture_changed(&a, &b));
    }
}
