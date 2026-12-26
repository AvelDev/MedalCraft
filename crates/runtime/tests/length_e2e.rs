//! A clip of the chosen length from real FFmpeg, with both pictures, when the length was
//! changed in the middle of the recording. `MEDALCRAFT_TEST_LENGTH`: more seconds, by hand.
use medalcraft_capture::{edit::inspect, ffmpeg::Ffmpeg};
use medalcraft_core::{
    config::{EncoderChoice, SecondChoice, SecondSource, Settings, TargetMode, Trigger},
    hotkey::NoHotkeys,
    library::ClipRecord,
};
use medalcraft_runtime::engine::{Command, EngineEvent, EngineHandle, SecondStatus};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

async fn buffered(handle: &EngineHandle, seconds: u64) {
    let mut status = handle.watch();
    tokio::time::timeout(Duration::from_secs(seconds + 30), async {
        loop {
            let s = status.borrow_and_update().clone();
            if s.second == SecondStatus::Recording && s.buffered >= Duration::from_secs(seconds) {
                break;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("enough in the memory");
}

async fn saved(events: &mut broadcast::Receiver<EngineEvent>) -> (ClipRecord, bool) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match events.recv().await.unwrap() {
                EngineEvent::ClipSaved { clip, short } => return (clip, short),
                EngineEvent::SaveFailed(m) | EngineEvent::SecondNotSaved(m) => panic!("{m}"),
                EngineEvent::CaptureFailed(m) => panic!("{m}"),
                _ => {}
            }
        }
    })
    .await
    .expect("a clip")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_files_have_the_length_chosen_during_the_recording() {
    let given = std::env::var("MEDALCRAFT_TEST_LENGTH").ok();
    let length: u32 = given.map_or(12, |s| s.parse().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.capture.target = TargetMode::TestPattern;
    settings.capture.encoder = EncoderChoice::Software;
    settings.capture.width = 640;
    settings.capture.height = 360;
    settings.capture.fps = 30;
    settings.capture.bitrate = 2_000_000;
    settings.capture.keyframe_interval_seconds = 1;
    settings.second.width = 640;
    settings.second.height = 360;
    settings.second.bitrate = 1_000_000;
    settings.second.choice = SecondChoice {
        source: SecondSource::Monitor,
        monitor: "none: the test picture is used".into(),
        ..SecondChoice::default()
    };
    settings.detection.trigger = Trigger::Always;
    settings.clips.directory = dir.path().to_path_buf();
    settings.clips.clip_seconds = 6;
    settings.replay.duration_seconds = 0;

    let mut services = match medalcraft_runtime::build(&settings, &dir.path().join("config.toml")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    services.hotkeys = Box::new(NoHotkeys);
    let ffmpeg = Ffmpeg::locate(None).unwrap();
    let (handle, task) = medalcraft_runtime::engine::spawn(services, settings.clone());
    let mut events = handle.events();

    // More than there is: everything is saved, and it says so.
    buffered(&handle, 3).await;
    let more = Command::SaveClip { seconds: Some(60) };
    handle.send(more).await.unwrap();
    let (clip, short) = saved(&mut events).await;
    assert!(short);
    assert!(
        (3_000..15_000).contains(&clip.duration_ms),
        "{}",
        clip.duration_ms
    );

    buffered(&handle, 6).await;
    settings.clips.clip_seconds = length;
    let change = Command::ReloadSettings(Box::new(settings));
    handle.send(change).await.unwrap();
    let begun = Instant::now();
    buffered(&handle, length.into()).await;
    let waited = begun.elapsed();
    handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    let (clip, short) = saved(&mut events).await;
    assert!(!short);
    let second = clip.second.as_ref().expect("a pair");
    let lengths = [&clip.path, &second.path].map(|p| inspect(&ffmpeg, p).unwrap().duration_ms);
    println!("MEASURE asked {length} s, files {lengths:?} ms, waited {waited:?}");
    let asked = u64::from(length) * 1000;
    // Up to one part between keyframes more, never less.
    for ms in lengths {
        assert!((asked - 100..asked + 1_600).contains(&ms), "{lengths:?}");
    }
    assert!(
        waited < Duration::from_secs(u64::from(length) - 4),
        "what was before the change was lost: {waited:?}"
    );
    handle.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();
}
