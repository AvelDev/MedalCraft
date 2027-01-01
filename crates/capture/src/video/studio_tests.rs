//! Prepared pictures and mixing all the way to a clip, with real FFmpeg and a made-up source.
use super::*;
use crate::mux::FfmpegClipMuxer;
use medalcraft_core::{
    media::{ClipMuxer, MuxOptions},
    video::EncoderConfig,
};

const SIZE: (u32, u32) = (320, 180);
const LIGHT: Light = Light {
    peak: 1000.0,
    full: 400.0,
    darkest: 0.01,
    colours: [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]],
};

/// Grey pictures at uneven times, each a little brighter.
struct Fake {
    begun: Instant,
    fps: u32,
    format: PixelFormat,
}

impl Pictures for Fake {
    fn next(&self, after: u64, _: Duration) -> Result<Option<Picture>> {
        let number = after + 1;
        let late = [0.0, 0.3, 0.1, 0.4][(number % 4) as usize];
        let due = (number as f64 + late) / f64::from(self.fps);
        std::thread::sleep(Duration::from_secs_f64(due).saturating_sub(self.begun.elapsed()));
        let samples = (SIZE.0 * SIZE.1 * 3 / 2) as usize;
        let grey = (64 + number % 128) as u8;
        let data = match self.format {
            PixelFormat::P010 => [0, grey].repeat(samples),
            _ => vec![grey; samples],
        };
        Ok(Some(Picture {
            number,
            width: SIZE.0,
            height: SIZE.1,
            format: self.format,
            data: Arc::new(data),
        }))
    }
}

struct FakeStudio(bool);

impl Studio for FakeStudio {
    fn light(&self, _: &CaptureTarget) -> Option<Light> {
        self.0.then_some(LIGHT)
    }

    fn open(&self, t: &Treatment) -> Result<Arc<dyn Pictures>> {
        Ok(Arc::new(Fake {
            begun: Instant::now(),
            fps: t.fps,
            format: t.format,
        }))
    }
}

fn wanted(backend: EncoderBackend, codec: Codec, fps: u32) -> VideoConfig {
    VideoConfig {
        canvas: None,
        target: CaptureTarget::Display("0".into()),
        width: SIZE.0,
        height: SIZE.1,
        fps,
        encoder: EncoderConfig {
            backend,
            codec,
            bitrate: 2_000_000,
            keyframe_interval: Duration::from_secs(1),
        },
        draw_cursor: false,
        blend: Blend::Strong,
        hdr: true,
        paired: false,
        sparse: false,
    }
}

/// Records two seconds, however long this computer needs for them.
async fn taken(video: &mut FfmpegVideoCapturer, config: VideoConfig) -> Vec<EncodedPacket> {
    let enough = 2 * config.fps as usize;
    let (tx, mut rx) = mpsc::channel(4096);
    let cancel = CancellationToken::new();
    video.start(config, tx, cancel.clone()).await.unwrap();
    let mut packets = Vec::new();
    while packets.len() < enough {
        let next = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await;
        packets.push(next.expect("packets come").expect("the capture goes on"));
    }
    cancel.cancel();
    let _ = video.stop().await;
    packets
}

fn steps(packets: &[EncodedPacket]) -> Vec<f64> {
    let gap = |w: &[EncodedPacket]| (w[1].pts.as_secs_f64() - w[0].pts.as_secs_f64()) * 1000.0;
    packets.windows(2).map(gap).collect()
}

/// `None`, with a message: this computer cannot do it.
fn ffmpeg() -> Option<Ffmpeg> {
    Ffmpeg::locate(None)
        .inspect_err(|e| eprintln!("skipped: {e}"))
        .ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uneven_pictures_make_an_even_clip() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let mut video = FfmpegVideoCapturer::new(ffmpeg).with_studio(Some(Arc::new(FakeStudio(false))));
    let packets = taken(
        &mut video,
        wanted(EncoderBackend::Software, Codec::H264, 60),
    )
    .await;
    let steps = steps(&packets);
    let uneven = steps.iter().filter(|s| (**s - 16.67).abs() > 1.0).count();
    assert!(uneven <= 3, "{uneven} of {}: {steps:?}", steps.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ffmpeg_mixes_the_test_pattern() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let mut video = FfmpegVideoCapturer::new(ffmpeg);
    let mut config = wanted(EncoderBackend::Software, Codec::H264, 30);
    config.target = CaptureTarget::TestPattern;
    let packets = taken(&mut video, config).await;
    for step in steps(&packets) {
        assert!((step - 33.33).abs() < 1.0, "{step}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clip_in_hdr_says_what_the_monitor_reaches() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let caps = FfmpegVideoCapturer::new(ffmpeg.clone())
        .hardware_encoder()
        .capabilities()
        .unwrap_or_default();
    for codec in [Codec::Hevc, Codec::Av1] {
        let works = |c: &medalcraft_core::video::EncoderCapability| {
            c.backend == EncoderBackend::Nvenc && c.codecs.contains(&codec)
        };
        if !caps.iter().any(works) {
            eprintln!("skipped: no NVENC for {codec:?}");
            continue;
        }
        let mut video =
            FfmpegVideoCapturer::new(ffmpeg.clone()).with_studio(Some(Arc::new(FakeStudio(true))));
        let packets = taken(&mut video, wanted(EncoderBackend::Nvenc, codec, 60)).await;
        assert!(
            video.health().pipeline.contains("HDR"),
            "{:?}",
            video.health()
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hdr.mp4");
        FfmpegClipMuxer::new(ffmpeg.clone())
            .write(packets, file.clone(), MuxOptions::default())
            .await
            .unwrap();
        let Some(ffprobe) = ffmpeg.ffprobe() else {
            return;
        };
        let out = crate::ffmpeg::command_for(&ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v",
                "-read_intervals",
                "%+#1",
            ])
            .args([
                "-show_entries",
                "stream=pix_fmt,color_transfer,color_primaries:frame",
            ])
            .arg(&file)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&out.stdout);
        for part in [
            "pix_fmt=yuv420p10le",
            "color_transfer=smpte2084",
            "color_primaries=bt2020",
            "Mastering display metadata",
            "Content light level metadata",
            "max_content=1000",
            "max_average=400",
        ] {
            assert!(out.contains(part), "{codec:?} {part}: {out}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_in_hdr_gives_usual_colours_without_the_choice() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let mut video = FfmpegVideoCapturer::new(ffmpeg).with_studio(Some(Arc::new(FakeStudio(true))));
    let mut config = wanted(EncoderBackend::Software, Codec::H264, 30);
    config.blend = Blend::Off;
    assert!(!taken(&mut video, config).await.is_empty());
    let pipeline = video.health().pipeline;
    assert!(pipeline.starts_with("studio(SDR of HDR)"), "{pipeline}");
}

#[test]
fn more_pictures_are_taken_only_as_far_as_they_can_be_copied() {
    assert_eq!(samples(Blend::Off, 30), (1, 1));
    assert_eq!(samples(Blend::Light, 30), (4, 2));
    assert_eq!(samples(Blend::Strong, 60), (4, 4));
    assert_eq!(samples(Blend::Strong, 120), (2, 2));
    assert_eq!(samples(Blend::Strong, 144), (1, 1));
    let mut c = wanted(EncoderBackend::Nvenc, Codec::H264, 60);
    let on = |c: &VideoConfig, os| build_args(c, os, None, None).unwrap().0.join(" ");
    let mixed = on(&c, HostOs::Linux);
    assert!(mixed.contains("-framerate 240"), "{mixed}");
    assert!(mixed.contains("tmix=frames=4,fps=60"), "{mixed}");
    assert!(mixed.contains("-g 60 "), "{mixed}");
    assert!(
        !on(&c, HostOs::Windows).contains("tmix"),
        "the studio does it"
    );
    (c.fps, c.width, c.height) = (540, 0, 0);
    let fast = on(&c, HostOs::Windows);
    assert!(
        fast.contains("ddagrab=output_idx=0:framerate=540"),
        "{fast}"
    );
    assert!(
        fast.contains("-preset p1") && fast.contains("-g 540 "),
        "{fast}"
    );
    assert!(on(&c, HostOs::Linux).contains("-framerate 540"));
}
