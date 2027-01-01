//! Monitors through Desktop Duplication, as Windows 10 needs them.
#![cfg(all(target_os = "windows", feature = "windows-native"))]
use medalcraft_capture::{
    encoder::FfmpegEncoderProbe, ffmpeg::Ffmpeg, screenshot::preview, video::FfmpegVideoCapturer,
};
use medalcraft_core::{
    Result,
    config::Region,
    media::{Codec, EncodedPacket},
    video::{
        CaptureTarget, EncoderBackend, EncoderConfig, HardwareEncoder, Output, VideoCapturer,
        VideoConfig,
    },
};
use medalcraft_platform::displays::{duplicated, list_displays};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn config(target: CaptureTarget, backend: EncoderBackend, bound: (u32, u32)) -> VideoConfig {
    VideoConfig {
        canvas: None,
        target,
        width: bound.0,
        height: bound.1,
        fps: 30,
        encoder: EncoderConfig {
            backend,
            codec: Codec::H264,
            bitrate: 6_000_000,
            keyframe_interval: Duration::from_secs(1),
        },
        draw_cursor: true,
        blend: Default::default(),
        hdr: false,
        paired: true,
        sparse: true,
    }
}

/// The pictures of two seconds and how they were taken.
async fn record(
    mut video: FfmpegVideoCapturer,
    config: VideoConfig,
) -> Result<(Vec<EncodedPacket>, String)> {
    let (tx, mut rx) = mpsc::channel(1024);
    video.start(config, tx, CancellationToken::new()).await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let pipeline = video.health().pipeline;
    video.stop().await?;
    let mut packets = Vec::new();
    while let Ok(p) = rx.try_recv() {
        packets.push(p);
    }
    Ok((packets, pipeline))
}

/// Never looks at the screen: there is no monitor with this number, and the last way is the
/// test pattern.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_monitor_that_cannot_be_duplicated_is_taken_in_the_usual_way() {
    let Ok(ffmpeg) = Ffmpeg::locate(None) else {
        eprintln!("ffmpeg not available, skipped");
        return;
    };
    let nowhere = Output {
        adapter: 0,
        index: 99,
        rotation: 0,
        width: 640,
        height: 360,
    };
    let video = FfmpegVideoCapturer::new(ffmpeg).with_output_resolver(Arc::new(move |_| {
        // The rest is as on a real monitor.
        Some(nowhere)
    }));
    let c = config(
        CaptureTarget::TestPattern,
        EncoderBackend::Software,
        (640, 360),
    );
    let (packets, pipeline) = record(video, c).await.unwrap();
    assert_eq!(pipeline, "testsrc2 → libx264");
    assert!(packets.len() > 20 && packets[0].keyframe);
}

/// Pictures stay in the memory, and only their number and size are looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "records the screens; needs MEDALCRAFT_TEST_WINDOWS_BUILD=19045"]
async fn every_monitor_is_duplicated() {
    let ffmpeg = Ffmpeg::locate(None).unwrap();
    println!("{}", ffmpeg.version().unwrap());
    let caps = FfmpegEncoderProbe::new(ffmpeg.clone())
        .capabilities()
        .unwrap();
    let new =
        || FfmpegVideoCapturer::new(ffmpeg.clone()).with_output_resolver(Arc::new(duplicated));
    let part = Region {
        x: 101,
        y: 7,
        width: 640,
        height: 480,
    };
    for d in list_displays() {
        let monitor = |part| CaptureTarget::Monitor {
            handle: d.handle,
            area: d.area(),
            part,
        };
        let output = duplicated(&monitor(None)).expect("forced Windows 10");
        println!("{output:?}");
        for backend in caps.iter().map(|c| c.backend) {
            for (what, target, bound) in [
                ("whole", monitor(None), (0, 0)),
                ("scaled", monitor(None), (1280, 720)),
                ("part", monitor(Some(part)), (0, 0)),
                ("small part", monitor(Some(part)), (320, 320)),
                (
                    "by number",
                    CaptureTarget::Display(d.index.to_string()),
                    (0, 0),
                ),
            ] {
                let taken = record(new(), config(target, backend, bound)).await;
                let (packets, pipeline) = taken.unwrap();
                println!("{backend:?} {what}: {} by {pipeline}", packets.len());
                assert!(pipeline.starts_with("ddagrab"), "{pipeline}");
                assert!(packets.len() > 40 && packets[0].keyframe);
                assert!(packets.windows(2).all(|p| p[0].pts < p[1].pts));
            }
        }
        let png = preview(&ffmpeg, &monitor(Some(part)), Some(output), (0, 0)).unwrap();
        let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        assert_eq!((side(16), side(20)), (640, 480));
    }
    // The game and the second picture, on two monitors and both on the same one.
    let all = list_displays();
    let backend = caps[0].backend;
    for (a, b) in [(all.first(), all.last()), (all.first(), all.first())] {
        let take = |index: u32| {
            let target = CaptureTarget::Display(index.to_string());
            record(new(), config(target, backend, (1920, 1080)))
        };
        let (a, b) = tokio::join!(take(a.unwrap().index), take(b.unwrap().index));
        for (packets, pipeline) in [a.unwrap(), b.unwrap()] {
            println!("together: {} by {pipeline}", packets.len());
            assert!(pipeline.starts_with("ddagrab") && packets.len() > 40);
        }
    }
}
