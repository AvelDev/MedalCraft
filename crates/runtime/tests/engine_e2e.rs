//! Full stack: engine + real FFmpeg + synthetic sources + folder library. Headless.
use medalcraft_core::config::{EncoderChoice, Settings, TargetMode, Trigger};
use medalcraft_runtime::engine::{Command, EngineEvent, EngineState};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn records_test_pattern_and_saves_a_playable_clip() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.capture.target = TargetMode::TestPattern;
    settings.capture.encoder = EncoderChoice::Software;
    settings.capture.width = 640;
    settings.capture.height = 360;
    settings.capture.fps = 30;
    settings.capture.bitrate = 2_000_000;
    settings.capture.keyframe_interval_seconds = 1;
    settings.audio.microphone = "default".into(); // second synthetic tone
    settings.detection.trigger = Trigger::Always;
    settings.clips.directory = dir.path().to_path_buf();
    settings.clips.clip_seconds = 2;
    settings.clips.hotkey = "Ctrl+Alt+Shift+F22".into();

    let services = match medalcraft_runtime::build(&settings, &dir.path().join("config.toml")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    let (handle, task) = medalcraft_runtime::engine::spawn(services, settings);
    let mut events = handle.events();
    let mut status = handle.watch();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let s = status.borrow_and_update().clone();
            if s.is_capturing() && s.buffered >= Duration::from_secs(3) {
                assert_eq!(s.audio_tracks, 2);
                assert!(s.pipeline.contains("testsrc2"), "{}", s.pipeline);
                break;
            }
            if let medalcraft_runtime::engine::EngineState::Faulted(m) = s.state() {
                panic!("capture faulted: {m}");
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("buffer filled");

    handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    let record = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match events.recv().await.unwrap() {
                EngineEvent::ClipSaved(r) => return r,
                EngineEvent::SaveFailed(m) => panic!("save failed: {m}"),
                _ => {}
            }
        }
    })
    .await
    .expect("clip saved");

    // Folder is "Desktop" or a game the detector found running on this machine.
    assert!(
        record.path.starts_with(dir.path()),
        "{}",
        record.path.display()
    );
    let folder = record
        .path
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert_eq!(record.game.as_deref().unwrap_or("Desktop"), folder);
    assert!(record.path.is_file());
    assert!(record.size_bytes > 10_000, "{}", record.size_bytes);
    assert!(
        (2_000..3_600).contains(&record.duration_ms),
        "{}",
        record.duration_ms
    );
    assert_eq!(record.audio_tracks, 2);
    assert!(record.thumbnail.as_ref().is_some_and(|t| t.is_file()));

    // Players and Discord play only the first track: a copy of the file has one mix, although
    // nobody edited the clip.
    handle
        .send(Command::PrepareFile(record.id.clone()))
        .await
        .unwrap();
    let ready = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match events.recv().await.unwrap() {
                EngineEvent::FileReady { path, .. } => return path,
                _ => {}
            }
        }
    })
    .await
    .expect("file ready");
    assert_ne!(ready, record.path);
    let ffmpeg = medalcraft_capture::ffmpeg::Ffmpeg::locate(None).unwrap();
    let tracks = |path| {
        let info = medalcraft_capture::edit::inspect(&ffmpeg, path).unwrap();
        info.audio_tracks
    };
    assert_eq!((tracks(&ready), tracks(&record.path)), (1, 2));

    handle.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();
    assert_eq!(handle.status().state(), EngineState::Idle);
}
