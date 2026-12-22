//! Composition root shared by the CLI and the desktop app: picks the adapters available
//! on this OS/build and wires them into `EngineServices`.
use medalcraft_capture::{
    audio::{FfmpegAudioEncoder, TestToneAudioCapturer},
    edit::FfmpegClipEditor,
    encoder::encoder_name,
    ffmpeg::Ffmpeg,
    library::FsClipLibrary,
    mux::FfmpegClipMuxer,
    record::FfmpegRecorder,
    screenshot::FfmpegFrameGrabber,
    video::FfmpegVideoCapturer,
};
use medalcraft_core::{
    Result,
    audio::AudioCapturer,
    config::{Settings, TargetMode},
    video::{EncoderBackend, HardwareEncoder},
};
use medalcraft_engine::{EngineServices, config::clip_directory};
use medalcraft_platform::{
    catalog::GameCatalog, detection::ProcessGameDetector, displays, hotkeys::default_hotkeys,
};
use std::{path::Path, sync::Arc, time::Duration};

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
        Box::new(medalcraft_capture::audio::FfmpegAudioCapturer::new(
            ffmpeg.clone(),
            Arc::new(medalcraft_capture::audio::pulse_inputs),
        ))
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

pub fn locate_ffmpeg(settings: &Settings) -> Result<Ffmpeg> {
    Ffmpeg::locate(Some(&settings.ffmpeg.path))
}

/// Build every adapter, including cloud uploads when compiled with the `cloud` feature.
/// `config` is the settings file in use: another file has another upload queue and account.
pub fn build(settings: &Settings, config: &Path) -> Result<EngineServices> {
    #[cfg(not(feature = "cloud"))]
    let _ = config;
    let ffmpeg = locate_ffmpeg(settings)?;
    let video = FfmpegVideoCapturer::new(ffmpeg.clone())
        .with_display_resolver(Arc::new(displays::display_size));
    let library = FsClipLibrary::new(clip_directory(settings), Some(ffmpeg.clone()))?;
    let encoder_ffmpeg = ffmpeg.clone();
    Ok(EngineServices {
        video: Box::new(video),
        audio: audio_capturer(settings, &ffmpeg),
        audio_encoder: Box::new(move |s: &Settings| {
            Box::new(FfmpegAudioEncoder::new(
                encoder_ffmpeg.clone(),
                s.audio.bitrate,
            ))
        }),
        detector: Box::new(|s: &Settings| {
            let catalog = GameCatalog::new(&s.detection.extra_games, &s.detection.ignored);
            let poll = Duration::from_millis(s.detection.poll_interval_ms);
            Ok(Box::new(ProcessGameDetector::new(catalog, poll)?))
        }),
        muxer: Arc::new(FfmpegClipMuxer::new(ffmpeg.clone())),
        grabber: Arc::new(FfmpegFrameGrabber::new(ffmpeg.clone())),
        recorder: Arc::new(FfmpegRecorder::new(ffmpeg.clone())),
        editor: Arc::new(FfmpegClipEditor::new(ffmpeg)),
        library: Arc::new(library),
        hotkeys: default_hotkeys(),
        #[cfg(feature = "cloud")]
        uploads: Some(Arc::new(cloud::GoogleDriveUploads(config.into()))),
        #[cfg(not(feature = "cloud"))]
        uploads: None,
    })
}

/// Human-readable environment report for `probe` and the settings screen.
#[derive(Clone, Debug)]
pub struct ProbeReport {
    pub ffmpeg: std::result::Result<String, String>,
    pub encoders: Vec<(EncoderBackend, Vec<String>, bool)>,
    pub displays: Vec<displays::DisplayInfo>,
    pub per_application_audio: bool,
    pub microphones: Vec<(String, String)>,
}

pub fn probe(settings: &Settings) -> ProbeReport {
    let mut report = ProbeReport {
        ffmpeg: Err("not probed".into()),
        encoders: Vec::new(),
        displays: displays::list_displays(),
        per_application_audio: false,
        microphones: Vec::new(),
    };
    match locate_ffmpeg(settings) {
        Ok(ffmpeg) => {
            report.ffmpeg = ffmpeg
                .version()
                .map(|v| format!("{v} ({})", ffmpeg.path().display()))
                .map_err(|e| e.to_string());
            let probe = medalcraft_capture::encoder::FfmpegEncoderProbe::new(ffmpeg.clone());
            if let Ok(caps) = probe.capabilities() {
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
            }
        }
        Err(e) => report.ffmpeg = Err(e.to_string()),
    }
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        report.microphones =
            medalcraft_platform::windows::wasapi::WasapiAudioCapturer::microphones();
    }
    report
}

/// Google Drive uploads (`cloud` feature); the engine opens them when settings enable it.
#[cfg(feature = "cloud")]
mod cloud {
    use async_trait::async_trait;
    use medalcraft_cloud::{
        credentials::KeyringCredentialStore,
        google_drive::{GoogleDriveConfig, GoogleDriveUploader},
        queue::SqliteUploadQueue,
    };
    use medalcraft_core::{Error, Result, config::Settings, library::ClipLibrary};
    use medalcraft_engine::{
        config::{ENV_GOOGLE_CLIENT_SECRET, profile, uploads_path},
        uploads::{UploadManager, UploadSink, UploadSinkFactory},
    };
    use std::{path::PathBuf, sync::Arc};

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
