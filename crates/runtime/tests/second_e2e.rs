//! Two test patterns recorded at once by two FFmpeg, saved as two files. Both draw the clock
//! of the computer in their corner, so the files themselves tell how far apart they are.
use medalcraft_capture::{
    edit::{MediaInfo, frame, inspect},
    ffmpeg::Ffmpeg,
    video::CLOCK_BITS,
};
use medalcraft_core::{
    config::{EncoderChoice, SecondChoice, SecondSource, Settings, TargetMode, Trigger},
    edit::{ClipEdit, Layout},
    hotkey::HotkeyAction,
    library::ClipRecord,
};
use medalcraft_runtime::engine::{Command, EngineEvent, EngineHandle, SecondStatus};
use std::{path::Path, time::Duration};
use tokio::sync::broadcast;

/// The clock in the picture at this time of the file, in milliseconds.
fn clock(ffmpeg: &Ffmpeg, path: &Path, info: &MediaInfo, at_ms: u64) -> i64 {
    let whole = ClipEdit::whole(info.duration_ms);
    let size = (info.width, info.height);
    let data = frame(ffmpeg, path, &whole, info, at_ms, size).unwrap();
    let cell = info.width / 32;
    let bit = |k: u32| {
        let (x, y) = (cell * k + cell / 2, cell / 2);
        u32::from(data[((y * size.0 + x) * 3) as usize] > 128)
    };
    let gray = (0..CLOCK_BITS).fold(0, |all, k| all | bit(k) << k);
    let mut value = gray;
    let mut shift = gray >> 1;
    while shift > 0 {
        value ^= shift;
        shift >>= 1;
    }
    i64::from(value)
}

/// Largest and average difference between the clocks of both files, in milliseconds.
fn compare(ffmpeg: &Ffmpeg, clip: &ClipRecord, apart_ms: u64) -> (i64, f64) {
    let second = clip.second.as_ref().expect("a pair");
    let infos = [clip, second].map(|c| inspect(ffmpeg, &c.path).unwrap());
    assert!(
        infos[0].duration_ms.abs_diff(infos[1].duration_ms) <= apart_ms,
        "{} and {} ms",
        infos[0].duration_ms,
        infos[1].duration_ms
    );
    let offset = second.offset_ms();
    let last = infos[0].duration_ms - 100;
    let turn = 1 << CLOCK_BITS;
    let found: Vec<i64> = (0..20)
        .map(|i| offset + 40 + (last - offset - 40) * i / 19)
        .map(|at| {
            let game = clock(ffmpeg, &clip.path, &infos[0], at);
            let other = clock(ffmpeg, &second.path, &infos[1], at - offset);
            (other - game + turn / 2).rem_euclid(turn) - turn / 2
        })
        .collect();
    let largest = found.iter().map(|d| d.abs()).max().unwrap();
    let average = found.iter().sum::<i64>() as f64 / found.len() as f64;
    println!(
        "MEASURE length {} ms, differences {found:?} ms",
        infos[0].duration_ms
    );
    println!("MEASURE largest {largest} ms, average {average:.1} ms");
    (largest, average)
}

async fn next<T>(
    events: &mut broadcast::Receiver<EngineEvent>,
    f: impl Fn(EngineEvent) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            match events.recv().await.unwrap() {
                EngineEvent::SaveFailed(m) | EngineEvent::SecondNotSaved(m) => panic!("{m}"),
                e => {
                    if let Some(found) = f(e) {
                        return found;
                    }
                }
            }
        }
    })
    .await
    .expect("an event in time")
}

async fn both_recorded(handle: &EngineHandle, seconds: u64) {
    let mut status = handle.watch();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let s = status.borrow_and_update().clone();
            if s.second == SecondStatus::Recording && s.buffered >= Duration::from_secs(seconds) {
                break;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("both pictures");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_pictures_are_saved_as_files_of_one_length_and_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.capture.target = TargetMode::TestPattern;
    settings.capture.encoder = EncoderChoice::Software;
    settings.capture.width = 640;
    settings.capture.height = 360;
    settings.capture.fps = 60;
    settings.capture.bitrate = 3_000_000;
    settings.second.width = 640;
    settings.second.height = 360;
    settings.second.bitrate = 2_000_000;
    settings.second.choice = SecondChoice {
        source: SecondSource::Monitor,
        monitor: "none: the test picture is used".into(),
        ..SecondChoice::default()
    };
    settings.detection.trigger = Trigger::Always;
    settings.clips.directory = dir.path().to_path_buf();
    settings.clips.clip_seconds = 4;
    settings.clips.hotkey = "Ctrl+Alt+Shift+F21".into();
    settings.hotkeys.recording = String::new();
    settings.hotkeys.screenshot = String::new();
    let frame = 1000 / i64::from(settings.second.fps);

    let services = match medalcraft_runtime::build(&settings, &dir.path().join("config.toml")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    let ffmpeg = Ffmpeg::locate(None).unwrap();
    let (handle, task) = medalcraft_runtime::engine::spawn(services, settings);
    let mut events = handle.events();
    both_recorded(&handle, 6).await;

    let send = |c| handle.send(c);
    send(Command::Press(HotkeyAction::SaveClip)).await.unwrap();
    let clip = next(&mut events, |e| match e {
        EngineEvent::ClipSaved { clip: r, .. } => Some(r),
        _ => None,
    })
    .await;
    let second = clip.second.clone().expect("two files");
    assert_eq!((clip.audio_tracks, second.audio_tracks), (1, 1));
    assert_eq!(clip.sounds, second.sounds);
    // The test source itself is late now and then on a busy computer, so single pictures get
    // more room than all of them together.
    let close =
        |(largest, average): (i64, f64)| largest <= 2 * frame && average.abs() <= frame as f64;
    assert!(close(compare(&ffmpeg, &clip, 2)));

    // One film of both.
    let film = Command::PrepareFilm {
        megabytes: 0,
        id: clip.id.clone(),
        layout: Layout::SideBySide,
    };
    send(film).await.unwrap();
    let film = next(&mut events, |e| match e {
        EngineEvent::FilmReady { path, .. } => Some(path),
        _ => None,
    })
    .await;
    let info = inspect(&ffmpeg, &film).unwrap();
    assert_eq!((info.width, info.height, info.audio_tracks), (1280, 360, 1));

    // A long recording of both, too.
    send(Command::StartRecording).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    send(Command::StopRecording).await.unwrap();
    let mut status = handle.watch();
    let recording = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let s = status.borrow_and_update().clone();
            let pair = s
                .clips
                .iter()
                .find(|c| c.id != clip.id && c.second.is_some());
            if let Some(pair) = pair {
                return pair.clone();
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("a recorded pair");
    // The sound ends with whole packets of 21 ms.
    assert!(close(compare(&ffmpeg, &recording, 25)));

    handle.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();
}
