//! End-to-end pipeline against a real FFmpeg binary using synthetic sources, so it runs
//! headless in CI. Skipped (with a message) when FFmpeg is not installed.
use medalcraft_capture::{
    audio::{FfmpegAudioEncoder, TestToneAudioCapturer},
    ffmpeg::Ffmpeg,
    host::HostOs,
    mux::FfmpegClipMuxer,
    ts::demux::TsDemuxer,
    video::{FfmpegVideoCapturer, build_args},
};
use medalcraft_core::{
    audio::{AudioCapturer, AudioEncoder, AudioSource, TrackRoute},
    config::EncoderChoice,
    media::{ClipMuxer, MuxOptions, TrackId},
    video::{
        CaptureTarget, EncoderConfig, ReplayConfig, VideoCapturer, VideoConfig, select_encoder,
    },
};
use std::{process::Command, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn ffmpeg() -> Option<Ffmpeg> {
    match Ffmpeg::locate(None) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

fn probe(ffprobe: &std::path::Path, file: &std::path::Path, entries: &str) -> String {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            entries,
            "-of",
            "default=nw=1",
        ])
        .arg(file)
        .output()
        .expect("run ffprobe");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn synthetic_capture_to_mp4_clip() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let mut video = FfmpegVideoCapturer::new(ffmpeg.clone());
    let caps = video.hardware_encoder().capabilities().unwrap();
    // Software keeps the test deterministic on machines without a GPU.
    let backend = select_encoder(
        EncoderChoice::Software,
        medalcraft_core::media::Codec::H264,
        true,
        &caps,
    )
    .expect("libx264 available");

    let cancel = CancellationToken::new();
    let (packet_tx, mut packet_rx) = mpsc::channel(1024);
    video
        .start(
            VideoConfig {
                canvas: None,
                target: CaptureTarget::TestPattern,
                width: 640,
                height: 360,
                fps: 30,
                encoder: EncoderConfig {
                    backend,
                    codec: medalcraft_core::media::Codec::H264,
                    bitrate: 2_000_000,
                    keyframe_interval: Duration::from_secs(1),
                },
                draw_cursor: false,
                blend: Default::default(),
                hdr: false,
                paired: false,
                sparse: false,
            },
            packet_tx.clone(),
            cancel.clone(),
        )
        .await
        .expect("video starts");

    let mut tone = TestToneAudioCapturer::default();
    tone.separate_tracks(vec![
        TrackRoute {
            source: AudioSource::TestTone { frequency_hz: 440 },
            track: TrackId::GAME_AUDIO,
        },
        TrackRoute {
            source: AudioSource::TestTone { frequency_hz: 880 },
            track: TrackId::MICROPHONE,
        },
    ])
    .unwrap();
    let (pcm_tx, pcm_rx) = mpsc::channel(256);
    tone.capture_app_audio(pcm_tx, cancel.clone())
        .await
        .unwrap();
    let mut encoder = FfmpegAudioEncoder::new(ffmpeg.clone(), 128_000);
    encoder
        .start(pcm_rx, packet_tx, cancel.clone())
        .await
        .unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let replay = video.replay_buffer();
    replay
        .configure(ReplayConfig {
            duration: Duration::from_secs(3),
            max_bytes: 64 << 20,
            max_disk: 0,
        })
        .unwrap();
    while tokio::time::Instant::now() < deadline {
        if let Ok(Some(p)) =
            tokio::time::timeout(Duration::from_millis(200), packet_rx.recv()).await
        {
            if std::env::var_os("MC_DEBUG").is_some() {
                eprintln!(
                    "{:?} {:?} key={} len={}",
                    p.track,
                    p.pts,
                    p.keyframe,
                    p.data.len()
                );
            }
            replay.push(p).unwrap();
        }
    }
    let stats = replay.stats();
    assert!(stats.buffered >= Duration::from_secs(3), "{stats:?}");
    assert!(stats.buffered < Duration::from_millis(4500), "{stats:?}");
    let packets = replay.snapshot(Duration::from_secs(2)).unwrap();
    assert!(packets.iter().any(|p| p.track == TrackId::GAME_AUDIO));
    assert!(packets.iter().any(|p| p.track == TrackId::MICROPHONE));

    tone.stop().await.unwrap();
    encoder.stop().await.unwrap();
    video.stop().await.unwrap();
    assert!(!video.health().running);

    let dir = tempfile::tempdir().unwrap();
    let destination = dir.path().join("Test Game").join("clip.mp4");
    let muxer = FfmpegClipMuxer::new(ffmpeg.clone());
    let clip = muxer
        .write(
            packets.clone(),
            destination.clone(),
            MuxOptions {
                track_titles: vec![
                    (TrackId::GAME_AUDIO, "Game".into()),
                    (TrackId::MICROPHONE, "Microphone".into()),
                ],
                ..Default::default()
            },
        )
        .await
        .expect("mux succeeds");
    assert_eq!(clip.path, destination);
    assert!(clip.duration >= Duration::from_secs(2));
    assert!(
        clip.duration < Duration::from_millis(3200),
        "{:?}",
        clip.duration
    );
    assert!(destination.is_file());
    assert_eq!(
        std::fs::read_dir(destination.parent().unwrap())
            .unwrap()
            .count(),
        1,
        "temporary file must be renamed away"
    );

    let Some(ffprobe) = ffmpeg.ffprobe() else {
        return;
    };
    let streams = probe(&ffprobe, &destination, "stream=codec_name,width,height");
    assert!(streams.contains("codec_name=h264"), "{streams}");
    assert!(streams.contains("width=640"), "{streams}");
    assert_eq!(streams.matches("codec_name=aac").count(), 2, "{streams}");
    let titles = probe(&ffprobe, &destination, "stream_tags=handler_name");
    assert!(titles.contains("Microphone"), "{titles}");
    let duration: f64 = probe(&ffprobe, &destination, "format=duration")
        .trim()
        .trim_start_matches("duration=")
        .parse()
        .unwrap();
    assert!((1.9..3.3).contains(&duration), "duration {duration}");

    // A/V alignment: audio must start within 150 ms of video.
    let starts = probe(&ffprobe, &destination, "stream=start_time");
    let values: Vec<f64> = starts
        .lines()
        .filter_map(|l| l.strip_prefix("start_time=")?.parse().ok())
        .collect();
    assert_eq!(values.len(), 3, "{starts}");
    for v in &values[1..] {
        assert!((v - values[0]).abs() < 0.15, "start times {values:?}");
    }

    // Mixed export produces exactly one audio stream.
    let mixed = dir.path().join("mixed.mp4");
    muxer
        .write(
            packets,
            mixed.clone(),
            MuxOptions {
                mix_audio: true,
                ..Default::default()
            },
        )
        .await
        .expect("mixed mux succeeds");
    let streams = probe(&ffprobe, &mixed, "stream=codec_name");
    assert_eq!(streams.matches("codec_name=aac").count(), 1, "{streams}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_reports_ffmpeg_errors() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let mut video = FfmpegVideoCapturer::new(ffmpeg);
    let (tx, _rx) = mpsc::channel(16);
    // Window capture of an executable that cannot exist must fail fast with a reason.
    let target = if cfg!(windows) {
        CaptureTarget::Window("definitely-not-running-medalcraft.exe".into())
    } else {
        CaptureTarget::Window("0x1".into())
    };
    let result = video
        .start(
            VideoConfig {
                canvas: None,
                target,
                width: 0,
                height: 0,
                fps: 30,
                encoder: EncoderConfig {
                    backend: medalcraft_core::video::EncoderBackend::Software,
                    codec: medalcraft_core::media::Codec::H264,
                    bitrate: 2_000_000,
                    keyframe_interval: Duration::from_secs(1),
                },
                draw_cursor: false,
                blend: Default::default(),
                hdr: false,
                paired: false,
                sparse: false,
            },
            tx,
            CancellationToken::new(),
        )
        .await;
    assert!(result.is_err());
    assert!(!video.health().running);
}

/// `gfxcapture` limited to 60 pictures per second gives about 62.
#[test]
fn a_source_faster_than_the_encoder_has_no_two_pictures_at_once() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let config = VideoConfig {
        canvas: None,
        target: CaptureTarget::TestPattern,
        width: 320,
        height: 180,
        fps: 60,
        encoder: EncoderConfig {
            backend: medalcraft_core::video::EncoderBackend::Software,
            codec: medalcraft_core::media::Codec::H264,
            bitrate: 1_000_000,
            keyframe_interval: Duration::from_secs(1),
        },
        draw_cursor: false,
        blend: Default::default(),
        hdr: false,
        paired: false,
        sparse: false,
    };
    let (args, _) = build_args(&config, HostOs::current(), None, None).unwrap();
    let mut args: Vec<String> = args
        .into_iter()
        .filter(|a| a != "-re")
        .map(|a| a.replace(":rate=60", ":rate=125/2"))
        .collect();
    let output = args.len() - 1;
    let clock = ["-enc_time_base", "1/60", "-t", "4"].map(String::from);
    args.splice(output..output, clock);
    let stream = ffmpeg.run(&args).unwrap();
    let mut demuxer = TsDemuxer::new();
    let mut pictures = demuxer.push(&stream);
    pictures.extend(demuxer.flush());
    let times: Vec<u64> = pictures.iter().filter_map(|p| p.pts).collect();
    assert!((235..=241).contains(&times.len()), "{}", times.len());
    // 90 kHz clock: one picture lasts 1500 ticks.
    let shortest = times.windows(2).map(|t| t[1] - t[0]).min();
    assert!(shortest >= Some(1499), "{shortest:?}");
}
