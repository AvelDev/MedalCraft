//! Composition root shared by the CLI and the desktop app: picks the adapters available
//! on this OS/build and wires them into `EngineServices`.
pub mod broken;
pub mod events;
pub mod live;
pub mod report;
pub mod voice;

use medalcraft_capture::{
    audio::{FfmpegAudioEncoder, TestToneAudioCapturer},
    camera::FfmpegCameras,
    denoise,
    edit::FfmpegClipEditor,
    encoder::encoder_name,
    ffmpeg::Ffmpeg,
    library::FsClipLibrary,
    mux::FfmpegClipMuxer,
    record::FfmpegRecorder,
    replay::GopReplayBuffer,
    screenshot::FfmpegFrameGrabber,
    video::FfmpegVideoCapturer,
};
#[cfg(target_os = "linux")]
use medalcraft_core::audio::{AudioSource, no_test_output, test_output};
use medalcraft_core::{
    Error, Result,
    audio::AudioCapturer,
    community::Community,
    config::{GameAudio, Settings, TargetMode},
    video::{
        Cameras, EncoderBackend, EncoderCapability, HardwareEncoder, Picture, Pictures,
        ScreenAccess, VideoCapturer, select_recording,
    },
};
use medalcraft_engine::{CameraServices, EngineServices, SecondServices, config::clip_directory};
use medalcraft_platform::{
    catalog::GameCatalog, detection::ProcessGameDetector, displays, hotkeys::default_hotkeys,
    icons::LocalIcons, screens::SystemScreens,
};
use std::{path::Path, sync::Arc, time::Duration};

pub use medalcraft_capture::denoise::RATE as MICROPHONE_RATE;
pub use medalcraft_capture::ffmpeg::ENV_FFMPEG;
pub use medalcraft_engine as engine;

fn audio_capturer(settings: &Settings, ffmpeg: &Ffmpeg) -> Box<dyn AudioCapturer> {
    if settings.capture.target == TargetMode::TestPattern {
        return Box::new(TestToneAudioCapturer::default());
    }
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        let _ = ffmpeg;
        Box::new(medalcraft_platform::windows::wasapi::WasapiAudioCapturer::default())
    }
    #[cfg(target_os = "linux")]
    {
        let devices = Box::new(medalcraft_capture::audio::FfmpegAudioCapturer::new(
            ffmpeg.clone(),
            Arc::new(|source: &AudioSource| match test_output() {
                // PulseAudio has other device names; at least the speakers stay out of it.
                Some(id) if *source == AudioSource::SystemOutput => {
                    Err(Error::unsupported(no_test_output(&id)))
                }
                _ => medalcraft_capture::audio::pulse_inputs(source),
            }),
        ));
        #[cfg(feature = "linux-native")]
        let devices =
            Box::new(medalcraft_platform::linux::pipewire::GameAudioCapturer::new(devices));
        devices
    }
    #[cfg(not(any(
        target_os = "linux",
        all(target_os = "windows", feature = "windows-native")
    )))]
    {
        Box::new(medalcraft_capture::audio::FfmpegAudioCapturer::new(
            ffmpeg.clone(),
            Arc::new(medalcraft_capture::audio::dshow_inputs),
        ))
    }
}

/// Under Wayland the desktop asks the user about the screen and hands over the pictures.
type Screen = (Option<Arc<dyn ScreenAccess>>, Option<Arc<dyn Pictures>>);

fn screen(config: &Path) -> Screen {
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    if medalcraft_core::session::is_wayland() {
        let profile = medalcraft_engine::config::profile(config);
        let portal = medalcraft_platform::linux::screen::ScreenPortal::new(profile.as_deref());
        let portal = Arc::new(portal);
        return (Some(portal.clone()), Some(portal));
    }
    let _ = config;
    (None, None)
}

fn second_video(ffmpeg: &Ffmpeg, config: &Path) -> Box<dyn VideoCapturer> {
    let video = FfmpegVideoCapturer::new(ffmpeg.clone())
        .with_studio(displays::studio())
        .with_output_resolver(Arc::new(displays::duplicated));
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    if medalcraft_core::session::is_wayland() {
        use medalcraft_platform::linux::{screen::ScreenPortal, second::SharedCapturer};
        let profile = medalcraft_engine::config::profile(config);
        let portal = Arc::new(ScreenPortal::for_second(profile.as_deref()));
        let video = video.with_pictures(Some(portal.clone()));
        return Box::new(SharedCapturer::new(Box::new(video), portal));
    }
    let _ = config;
    Box::new(video)
}

/// A monitor as the desktop shares it under Wayland. It may ask the user first.
pub async fn look_at_monitor(config: &Path, monitor: &displays::DisplayInfo) -> Result<Picture> {
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        let profile = medalcraft_engine::config::profile(config);
        let place = (monitor.x, monitor.y);
        medalcraft_platform::linux::second::look(profile.as_deref(), place).await
    }
    #[cfg(not(all(target_os = "linux", feature = "linux-native")))]
    {
        let _ = (config, monitor);
        Err(Error::unsupported("a picture from the desktop"))
    }
}

pub fn locate_ffmpeg(settings: &Settings) -> Result<Ffmpeg> {
    Ffmpeg::locate(Some(&settings.ffmpeg.path))
}

/// For a file picked by the user; starts it, so not on the UI thread.
pub fn check_ffmpeg(path: &Path) -> Result<()> {
    Ffmpeg::locate(Some(path))?.check()
}

/// Everything the application keeps outside the clip folder: settings, the upload queue, the
/// logs, what was downloaded for the voice, the stream keys, the files in the folders of games
/// and the sign-in. Not for a running application.
pub fn forget(config: &Path) -> Result<()> {
    #[cfg(feature = "cloud")]
    let signed_out = cloud::sign_out(config);
    #[cfg(not(feature = "cloud"))]
    let signed_out = Ok(());
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    let signed_out = medalcraft_platform::linux::secrets::forget(
        medalcraft_engine::config::profile(config).as_deref(),
    )
    .and(signed_out);
    let signed_out = live::forget(config).and(signed_out);
    let voice = voice::forget(config);
    let events = events::forget(config);
    let logs = medalcraft_logs::report::forget(&medalcraft_engine::config::logs_path(config));
    medalcraft_engine::config::forget(config)
        .and(signed_out)
        .and(voice)
        .and(events)
        .and(logs.map_err(Into::into))
}

/// The account in the community; `None` without a server in the settings or in this build.
pub fn community(settings: &Settings, config: &Path) -> Result<Option<Arc<dyn Community>>> {
    #[cfg(feature = "cloud")]
    if settings.community.is_set() {
        return cloud::community(settings, config).map(Some);
    }
    let _ = (settings, config);
    Ok(None)
}

/// Build every adapter, including cloud uploads when compiled with the `cloud` feature.
/// `config` is the settings file in use: another file has another upload queue and account.
pub fn build(settings: &Settings, config: &Path) -> Result<EngineServices> {
    let ffmpeg = locate_ffmpeg(settings)?;
    let (screen, pictures) = screen(config);
    let buffer = medalcraft_capture::library::buffer_folder(&clip_directory(settings));
    let video = FfmpegVideoCapturer::new(ffmpeg.clone())
        .with_buffer_folder(buffer.clone())
        .with_pictures(pictures.clone())
        .with_studio(displays::studio())
        .with_display_resolver(Arc::new(displays::display_area))
        .with_output_resolver(Arc::new(displays::duplicated));
    let library = FsClipLibrary::new(clip_directory(settings), Some(ffmpeg.clone()))?;
    let encoder_ffmpeg = ffmpeg.clone();
    Ok(EngineServices {
        video: Box::new(video),
        second: Some(SecondServices {
            video: second_video(&ffmpeg, config),
            buffer: Box::new(GopReplayBuffer::default().with_folder(buffer.clone())),
            screens: Arc::new(SystemScreens),
        }),
        camera: Some(CameraServices {
            video: Box::new(FfmpegVideoCapturer::new(ffmpeg.clone())),
            buffer: Box::new(GopReplayBuffer::default().with_folder(buffer)),
        }),
        audio: audio_capturer(settings, &ffmpeg),
        audio_encoder: Box::new(move |s: &Settings| {
            let encoder = FfmpegAudioEncoder::new(encoder_ffmpeg.clone(), s.audio.bitrate);
            let encoder = encoder.with_noise_reduction(s.audio.noise_reduction);
            Box::new(encoder.with_mono(s.audio.microphone_mono))
        }),
        detector: Box::new(|s: &Settings| {
            let catalog = GameCatalog::new(&s.detection.extra_games, &s.detection.ignored);
            let poll = Duration::from_millis(s.detection.poll_interval_ms);
            Ok(Box::new(ProcessGameDetector::new(catalog, poll)?))
        }),
        muxer: Arc::new(FfmpegClipMuxer::new(ffmpeg.clone())),
        grabber: Arc::new(
            FfmpegFrameGrabber::new(ffmpeg.clone())
                .with_pictures(pictures)
                .with_studio(displays::studio())
                .with_display_resolver(Arc::new(displays::display_area))
                .with_output_resolver(Arc::new(displays::duplicated)),
        ),
        screen,
        recorder: Arc::new(FfmpegRecorder::new(ffmpeg.clone())),
        editor: Arc::new(FfmpegClipEditor::new(ffmpeg.clone())),
        icons: Some(Arc::new(LocalIcons::new(clip_directory(settings)))),
        library: Arc::new(library),
        memory: medalcraft_platform::system::memory(),
        hotkeys: default_hotkeys(),
        voice: voice::listener(settings, &ffmpeg, config),
        live: Some(live::streamer(ffmpeg.clone(), config)),
        events: events::listener(config),
        #[cfg(feature = "cloud")]
        uploads: Some(Arc::new(cloud::GoogleDriveUploads(config.into()))),
        #[cfg(not(feature = "cloud"))]
        uploads: None,
    })
}

/// Cameras for the settings. None is opened before somebody asks for its picture.
pub fn cameras(settings: &Settings) -> Result<Arc<dyn Cameras>> {
    Ok(Arc::new(FfmpegCameras::new(locate_ffmpeg(settings)?)))
}

/// Human-readable environment report for `probe` and the settings screen.
#[derive(Clone, Debug)]
pub struct ProbeReport {
    pub ffmpeg: std::result::Result<String, String>,
    pub encoders: Vec<(EncoderBackend, Vec<String>, bool)>,
    pub displays: Vec<displays::DisplayInfo>,
    pub per_application_audio: bool,
    /// The conversation can be kept out of the track of the game.
    pub voice_apart: bool,
    /// Every program can have its own track.
    pub programs_apart: bool,
    pub microphones: Vec<(String, String)>,
    /// Pictures in a second that the encoder of these settings makes.
    pub fastest: Option<u32>,
}

/// Measures the encoder that these settings would use.
fn fastest(settings: &Settings, ffmpeg: &Ffmpeg, caps: &[EncoderCapability]) -> Option<u32> {
    let c = &settings.capture;
    let software = c.allow_software_fallback;
    let (backend, codec) = select_recording(c.encoder, c.codec.codec(), software, caps).ok()?;
    let size = match (c.width, c.height) {
        (0, _) | (_, 0) => {
            let all = displays::list_displays();
            let biggest = all.iter().max_by_key(|d| d.width * d.height)?;
            (biggest.width & !1, biggest.height & !1)
        }
        size => size,
    };
    medalcraft_capture::encoder::speed(ffmpeg, backend, codec, size, c.bitrate).ok()?
}

pub fn probe(settings: &Settings) -> ProbeReport {
    let mut report = ProbeReport {
        ffmpeg: Err("not probed".into()),
        encoders: Vec::new(),
        displays: displays::list_displays(),
        per_application_audio: false,
        voice_apart: false,
        programs_apart: false,
        microphones: Vec::new(),
        fastest: None,
    };
    match locate_ffmpeg(settings) {
        Ok(ffmpeg) => {
            report.ffmpeg = ffmpeg
                .version()
                .map(|v| format!("{v} ({})", ffmpeg.path().display()))
                .map_err(|e| e.to_string());
            let probe = medalcraft_capture::encoder::FfmpegEncoderProbe::new(ffmpeg.clone());
            if let Ok(caps) = probe.capabilities() {
                report.fastest = fastest(settings, &ffmpeg, &caps);
                report.encoders = caps
                    .into_iter()
                    .map(|c| {
                        let names = c
                            .codecs
                            .iter()
                            .filter_map(|codec| encoder_name(c.backend, *codec))
                            .map(str::to_owned)
                            .collect();
                        (c.backend, names, c.gpu_import)
                    })
                    .collect();
            }
            if let Ok(caps) = audio_capturer(settings, &ffmpeg).capabilities() {
                report.per_application_audio = caps.per_application;
                report.voice_apart = caps.system_without;
                report.programs_apart = caps.every_program;
            }
        }
        Err(e) => report.ffmpeg = Err(e.to_string()),
    }
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        report.microphones =
            medalcraft_platform::windows::wasapi::WasapiAudioCapturer::microphones();
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        report.microphones = medalcraft_platform::linux::pipewire::microphones();
    }
    report
}

/// A short recording of the microphone, mono at `denoise::RATE`. It never reaches the disk.
#[derive(Clone, Debug, Default)]
pub struct MicrophoneTest {
    pub before: Vec<f32>,
    pub after: Vec<f32>,
}

/// Listen to the microphone of these settings; blocks for `length` and a moment more.
/// The test picture gets a test tone instead.
pub fn test_microphone(settings: &Settings, length: Duration) -> Result<MicrophoneTest> {
    let mut settings = settings.clone();
    settings.audio.game_audio = GameAudio::Off;
    let routes = medalcraft_engine::policy::audio_routes(&settings, None, None);
    if routes.is_empty() {
        return Err(Error::config("no microphone is selected"));
    }
    let mut capturer = audio_capturer(&settings, &locate_ffmpeg(&settings)?);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    runtime.block_on(async {
        capturer.separate_tracks(routes)?;
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let cancel = tokio_util::sync::CancellationToken::new();
        capturer.capture_app_audio(tx, cancel.clone()).await?;
        let (mut samples, mut format) = (Vec::new(), None);
        let listening = async {
            while let Some(p) = rx.recv().await {
                let own = (p.sample_rate, p.channels);
                if *format.get_or_insert(own) == own {
                    samples.extend_from_slice(&p.samples);
                }
            }
        };
        let _ = tokio::time::timeout(length, listening).await;
        cancel.cancel();
        capturer.stop().await?;
        let Some((rate, channels)) = format else {
            return Err(Error::backend("the microphone gave no sound"));
        };
        Ok(MicrophoneTest {
            before: denoise::whole(&samples, rate, channels, false),
            after: denoise::whole(&samples, rate, channels, true),
        })
    })
}

/// Google Drive uploads (`cloud` feature); the engine opens them when settings enable it.
#[cfg(feature = "cloud")]
mod cloud {
    use async_trait::async_trait;
    use medalcraft_cloud::{
        appwrite::{self, AppwriteCommunity},
        credentials::{CredentialStore, KeyringCredentialStore},
        google_drive::{GoogleDriveConfig, GoogleDriveUploader, TOKEN_KEY},
        queue::SqliteUploadQueue,
    };
    use medalcraft_core::{
        Error, Result, community::Community, config::Settings, library::ClipLibrary,
    };
    use medalcraft_engine::{
        config::{ENV_GOOGLE_CLIENT_SECRET, profile, uploads_path},
        uploads::{UploadManager, UploadSink, UploadSinkFactory},
    };
    use std::{
        path::{Path, PathBuf},
        sync::Arc,
    };

    pub fn sign_out(config: &Path) -> Result<()> {
        let store = KeyringCredentialStore::new(profile(config).as_deref());
        let drive = store.remove(TOKEN_KEY);
        appwrite::forget(&store).and(drive)
    }

    pub fn community(settings: &Settings, config: &Path) -> Result<Arc<dyn Community>> {
        let store = KeyringCredentialStore::new(profile(config).as_deref());
        let community = AppwriteCommunity::new(&settings.community, Arc::new(store))?;
        Ok(Arc::new(community))
    }

    pub struct GoogleDriveUploads(pub PathBuf);

    #[async_trait]
    impl UploadSinkFactory for GoogleDriveUploads {
        async fn open(
            &self,
            settings: &Settings,
            library: Arc<dyn ClipLibrary>,
        ) -> Result<Option<Arc<dyn UploadSink>>> {
            let cloud = &settings.cloud;
            if !cloud.enabled {
                return Ok(None);
            }
            if cloud.client_id.trim().is_empty() {
                return Err(Error::config(
                    "cloud.enabled needs cloud.client_id or MEDALCRAFT_GOOGLE_CLIENT_ID",
                ));
            }
            let mut config = GoogleDriveConfig::new(cloud.client_id.trim(), &cloud.folder_name);
            config.client_secret = std::env::var(ENV_GOOGLE_CLIENT_SECRET)
                .ok()
                .filter(|s| !s.trim().is_empty());
            let store = KeyringCredentialStore::new(profile(&self.0).as_deref());
            let uploader = GoogleDriveUploader::new(config, Arc::new(store))?;
            let queue = SqliteUploadQueue::open(&uploads_path(&self.0))?;
            let manager = UploadManager::start(
                Arc::new(uploader),
                Arc::new(queue),
                library,
                cloud.chunk_bytes,
            )
            .await;
            Ok(Some(manager))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::{
        clock::SessionClock,
        events::{
            AutoClip, EventGame, Followed, GameEvents, GameNews, Happened, Happening, MarkKind,
        },
    };

    /// Says what the test wants, as if a game did.
    struct Script(std::sync::mpsc::Sender<tokio::sync::mpsc::Sender<GameNews>>);

    impl GameEvents for Script {
        fn follow(&mut self, _: Followed, news: &tokio::sync::mpsc::Sender<GameNews>) {
            let _ = self.0.send(news.clone());
        }
    }

    /// With the real FFmpeg, a drawn picture and a synthetic sound.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_event_of_a_game_makes_a_file_with_a_name_and_marks() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.capture.target = TargetMode::TestPattern;
        settings.capture.encoder = medalcraft_core::config::EncoderChoice::Software;
        (settings.capture.width, settings.capture.height) = (320, 180);
        (settings.capture.fps, settings.capture.bitrate) = (30, 1_000_000);
        settings.capture.keyframe_interval_seconds = 1;
        settings.detection.trigger = medalcraft_core::config::Trigger::Always;
        settings.clips.directory = dir.path().join("clips");
        // No keys of this computer are taken.
        settings.clips.hotkey.clear();
        let keys = &mut settings.hotkeys;
        for key in [&mut keys.recording, &mut keys.screenshot, &mut keys.mark] {
            key.clear();
        }
        settings.events.cs2.enabled = true;
        settings.events.cs2.clips = vec![AutoClip::Ace];
        let Ok(mut services) = build(&settings, &dir.path().join("config.toml")) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        services.events = Some(Box::new(Script(tx)));
        let (handle, task) = engine::spawn(services, settings);
        let mut events = handle.events();
        let mut status = handle.watch();
        let ready = status.wait_for(|s| s.buffered >= Duration::from_secs(4));
        let ready = tokio::time::timeout(Duration::from_secs(30), ready).await;
        drop(ready.expect("a full buffer").unwrap());
        let news = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let now = SessionClock::now();
        let kill = Happened::Kill { headshot: false };
        for (ago, what) in [(2, kill), (1, kill), (0, kill), (0, Happened::Ace)] {
            let event = Happening {
                game: EventGame::Cs2,
                at: now - Duration::from_secs(ago),
                what,
                place: Some("Inferno".into()),
                row: 1,
            };
            news.send(GameNews::Happened(event)).await.unwrap();
        }
        let saved = tokio::time::timeout(Duration::from_secs(40), async {
            loop {
                match events.recv().await.unwrap() {
                    engine::EngineEvent::ClipSaved { clip, .. } => return clip,
                    engine::EngineEvent::SaveFailed(why) => panic!("{why}"),
                    _ => {}
                }
            }
        });
        let clip = saved.await.expect("a clip saved by itself");
        assert_eq!(clip.title, "Ace on Inferno");
        assert!(clip.automatic && clip.size_bytes > 10_000 && clip.path.is_file());
        assert_eq!(clip.mark_kinds, [MarkKind::Kill; 3]);
        // The last kill was 5 seconds before the end.
        let from_end = clip.duration_ms - clip.marks[2];
        assert!((4000..7500).contains(&from_end), "{from_end}");
        assert!((900..1100).contains(&(clip.marks[1] - clip.marks[0])));
        handle.send(engine::Command::Shutdown).await.unwrap();
        task.await.unwrap();
    }

    #[test]
    fn the_microphone_test_gives_both_versions() {
        let mut settings = Settings::default();
        settings.capture.target = TargetMode::TestPattern;
        if locate_ffmpeg(&settings).is_err() {
            return;
        }
        let length = Duration::from_millis(600);
        assert!(test_microphone(&settings, length).is_err(), "off");
        settings.audio.microphone = "default".into();
        let test = test_microphone(&settings, length).unwrap();
        assert_eq!(test.before.len(), test.after.len());
        assert!(test.before.len() > 20_000, "{}", test.before.len());
    }
}
