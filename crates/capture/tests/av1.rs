//! AV1 all the way: capture, replay buffer, clip, long recording, library, editor. Everything is
//! small and encoded by the processor, so it runs anywhere. The graphics card has its own test:
//!   cargo test -p medalcraft-capture --test av1 -- --ignored --nocapture
use medalcraft_capture::{
    audio::{FfmpegAudioEncoder, TestToneAudioCapturer},
    bitstream::{self, AAC_FRAME, AdtsSplitter},
    edit::{FfmpegClipEditor, inspect},
    encoder::{FfmpegEncoderProbe, encoder_name},
    ffmpeg::Ffmpeg,
    host::HostOs,
    library::FsClipLibrary,
    mux::FfmpegClipMuxer,
    record::FfmpegRecorder,
    ts::{demux::TsDemuxer, ticks_to_duration},
    video::{FfmpegVideoCapturer, build_args},
};
use medalcraft_core::{
    audio::{AudioCapturer, AudioEncoder, AudioSource, TrackRoute},
    edit::{ClipEdit, ClipEditor, Ratio},
    library::ClipLibrary,
    media::{
        ClipMuxer, Codec, EncodedPacket, MuxOptions, RecordingRequest, StreamRecorder, TrackId,
    },
    video::{
        CaptureTarget, EncoderBackend, EncoderConfig, HardwareEncoder, ReplayConfig, VideoCapturer,
        VideoConfig,
    },
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// `None` also where this FFmpeg cannot encode AV1 on the processor.
fn ffmpeg() -> Option<Ffmpeg> {
    let ffmpeg = Ffmpeg::locate(None)
        .inspect_err(|e| eprintln!("skipping: {e}"))
        .ok()?;
    let name = encoder_name(EncoderBackend::Software, Codec::Av1).unwrap();
    let list = ffmpeg.run(["-encoders"]).unwrap();
    if !String::from_utf8_lossy(&list).contains(name) {
        eprintln!("skipping: no {name}");
        return None;
    }
    Some(ffmpeg)
}

fn config(backend: EncoderBackend, width: u32, height: u32, paired: bool) -> VideoConfig {
    VideoConfig {
        canvas: None,
        target: CaptureTarget::TestPattern,
        width,
        height,
        fps: 30,
        encoder: EncoderConfig {
            backend,
            codec: Codec::Av1,
            bitrate: 1_000_000,
            keyframe_interval: Duration::from_secs(1),
        },
        draw_cursor: false,
        blend: Default::default(),
        hdr: false,
        paired,
        sparse: false,
    }
}

fn probe(ffmpeg: &Ffmpeg, file: &Path, args: &[&str]) -> String {
    let out = Command::new(ffmpeg.ffprobe().expect("ffprobe"))
        .args(["-v", "error"])
        .args(args)
        .args(["-of", "csv=p=0"])
        .arg(file)
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn decodes(ffmpeg: &Ffmpeg, file: &Path) {
    let out = ffmpeg
        .command()
        .args(["-v", "error", "-xerror", "-i"])
        .arg(file)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.trim().is_empty(), "{text}");
}

/// The start of the file is a key frame, and `av1C` holds the header of the stream itself.
fn is_whole(ffmpeg: &Ffmpeg, file: &Path, first: &EncodedPacket) {
    decodes(ffmpeg, file);
    let data = std::fs::read(file).unwrap();
    let at = data.windows(4).position(|w| w == b"av1C").expect("av1C") + 4;
    assert_eq!(data[at], 0x81);
    let header = bitstream::parameter_sets(Codec::Av1, &first.data.bytes().unwrap());
    assert!(data[at + 4..].starts_with(&header));
    let flags = probe(
        ffmpeg,
        file,
        &["-select_streams", "v", "-show_entries", "packet=flags"],
    );
    assert!(flags.starts_with('K'), "{flags}");
}

/// Two seconds and a half of a picture and a tone with the arguments of a capture.
fn packets(ffmpeg: &Ffmpeg, size: (u32, u32), at: Duration) -> Vec<EncodedPacket> {
    let c = config(EncoderBackend::Software, size.0, size.1, false);
    let (mut args, _) = build_args(&c, HostOs::current(), None, None).unwrap();
    args.retain(|a| a != "-re");
    let source = args.iter().position(|a| a == "-vf").unwrap();
    let tone = ["-f", "lavfi", "-i", "sine=440:r=48000"].map(String::from);
    args.splice(source..source, tone);
    let output = args.len() - 1;
    let sound = ["-c:a", "aac", "-ac", "2", "-t", "2.5"].map(String::from);
    args.splice(output..output, sound);
    args.retain(|a| a != "-an");
    let stream = ffmpeg.run(&args).unwrap();
    let mut demux = TsDemuxer::new();
    let mut units = demux.push(&stream);
    units.extend(demux.flush());
    let first = units.iter().filter_map(|u| u.pts).min().unwrap();
    let mut out = Vec::new();
    for u in units {
        let codec = medalcraft_capture::ts::codec_for_stream_type(u.stream_type).unwrap();
        let time = at + ticks_to_duration(u.pts.unwrap() - first);
        let packet = |track, pts, duration, data: Vec<u8>| EncodedPacket {
            track,
            codec,
            pts,
            dts: pts,
            duration,
            keyframe: bitstream::is_keyframe(codec, &data),
            data: data.into(),
        };
        if codec.is_video() {
            let frame = Duration::from_nanos(1_000_000_000 / 30);
            out.push(packet(TrackId::VIDEO, time, frame, u.data));
            continue;
        }
        let mut split = AdtsSplitter::default();
        split.push(&u.data);
        let mut pts = time;
        while let Some((_, frame)) = split.next_frame() {
            out.push(packet(TrackId::GAME_AUDIO, pts, AAC_FRAME, frame));
            pts += AAC_FRAME;
        }
    }
    out.sort_by_key(|p| p.dts);
    out
}

fn times(all: &[EncodedPacket], track: TrackId) -> Vec<f64> {
    let of = all.iter().filter(|p| p.track == track);
    let start = all.iter().map(|p| p.pts).min().unwrap();
    of.map(|p| (p.pts - start).as_secs_f64()).collect()
}

/// A recording has no sound from before its first picture.
fn from_first_picture(mut all: Vec<EncodedPacket>) -> Vec<EncodedPacket> {
    let first = all.iter().find(|p| p.codec.is_video()).unwrap().pts;
    all.retain(|p| p.pts >= first);
    all
}

fn same_times(ffmpeg: &Ffmpeg, file: &Path, all: &[EncodedPacket]) {
    for (stream, track) in [("v", TrackId::VIDEO), ("a", TrackId::GAME_AUDIO)] {
        let entries = [
            "-select_streams",
            stream,
            "-show_entries",
            "packet=pts_time",
        ];
        let read = probe(ffmpeg, file, &entries);
        let read: Vec<f64> = read
            .lines()
            .filter_map(|l| l.trim_end_matches(',').trim().parse().ok())
            .collect();
        let wanted = times(all, track);
        assert_eq!(read.len(), wanted.len(), "{stream}");
        for (a, b) in read.iter().zip(&wanted) {
            assert!((a - b).abs() < 0.001, "{stream}: {a} instead of {b}");
        }
    }
}

/// Every packet keeps its time, so the sound stays with the picture.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_and_a_recording_keep_the_times_of_every_packet() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let all = packets(&ffmpeg, (320, 180), Duration::from_secs(7));
    let video: Vec<_> = all.iter().filter(|p| p.codec == Codec::Av1).collect();
    assert_eq!(video.len(), 75);
    // Forced ones, as often as asked for.
    let keys: Vec<_> = (0..75).filter(|i| video[*i].keyframe).collect();
    assert_eq!(keys, [0, 30, 60]);

    let clip = dir.path().join("Game").join("a.mp4");
    let made = FfmpegClipMuxer::new(ffmpeg.clone())
        .write(all.clone(), clip.clone(), MuxOptions::default())
        .await
        .unwrap();
    assert_eq!(made.tracks, [TrackId::VIDEO, TrackId::GAME_AUDIO]);
    is_whole(&ffmpeg, &clip, video[0]);
    same_times(&ffmpeg, &clip, &all);
    let info = inspect(&ffmpeg, &clip).unwrap();
    assert_eq!((info.width, info.height), (320, 180));
    assert_eq!((info.codec.as_str(), info.fps), ("av1", 30.0));

    // Another size on the way: a new file, as with the other codecs.
    let all = from_first_picture(all);
    let video: Vec<_> = all.iter().filter(|p| p.codec == Codec::Av1).collect();
    let mut other = from_first_picture(packets(&ffmpeg, (640, 360), Duration::from_millis(9_500)));
    // Sound that comes before the new picture still belongs to the first file.
    let begins = other.iter().find(|p| p.codec.is_video()).unwrap().pts;
    other.retain(|p| p.codec.is_video() || p.pts > begins);
    let mut both = all.clone();
    both.extend(other);
    let (tx, rx) = mpsc::channel(both.len());
    both.into_iter().for_each(|p| tx.try_send(p).unwrap());
    drop(tx);
    let files: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let (list, folder, mut n) = (Arc::clone(&files), dir.path().to_path_buf(), 0);
    let request = RecordingRequest {
        tracks: vec![TrackId::GAME_AUDIO],
        options: MuxOptions::default(),
        next_file: Box::new(move |_| {
            n += 1;
            Ok(folder.join(format!("długie {n}.mp4")))
        }),
        finished: Arc::new(move |c| list.lock().unwrap().push(c.path)),
        bytes: Arc::default(),
    };
    let recorder = FfmpegRecorder::new(ffmpeg.clone());
    let recorder = tokio::task::spawn_blocking(move || {
        recorder.record(request, rx).unwrap();
        recorder
    });
    let recorder = recorder.await.unwrap();
    let mut files = files.lock().unwrap().clone();
    files.sort();
    assert_eq!(files.len(), 2);
    is_whole(&ffmpeg, &files[0], video[0]);
    same_times(&ffmpeg, &files[0], &all);
    decodes(&ffmpeg, &files[1]);
    assert_eq!(inspect(&ffmpeg, &files[1]).unwrap().width, 640);
    // The way of a recording whose writer was killed.
    recorder.repair(&files[0], &Default::default()).unwrap();
    same_times(&ffmpeg, &files[0], &all);
}

/// A screen gives a picture only when something changes, so the last one may stay for long.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picture_that_stands_still_lasts_until_the_end_of_the_clip() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut all = from_first_picture(packets(&ffmpeg, (320, 180), Duration::from_secs(7)));
    let mut seen = 0;
    all.retain(|p| {
        seen += u32::from(p.codec.is_video());
        !p.codec.is_video() || seen <= 6
    });
    let last = all.iter_mut().rfind(|p| p.codec.is_video()).unwrap();
    last.duration = Duration::from_millis(2_300);
    let clip = dir.path().join("a.mp4");
    let options = MuxOptions {
        held_fps: Some(30),
        ..MuxOptions::default()
    };
    FfmpegClipMuxer::new(ffmpeg.clone())
        .write(all, clip.clone(), options)
        .await
        .unwrap();
    decodes(&ffmpeg, &clip);
    let lasts = [
        "-select_streams",
        "v",
        "-show_entries",
        "packet=duration_time",
    ];
    let lasts = probe(&ffmpeg, &clip, &lasts);
    let last = lasts.lines().last().unwrap().trim_end_matches(',');
    let last: f64 = last.trim().parse().unwrap();
    assert!((last - 2.3).abs() < 0.001, "{last}");
    assert!(inspect(&ffmpeg, &clip).unwrap().held);
}

/// Records for a while and gives what the buffer holds.
async fn capture(
    ffmpeg: &Ffmpeg,
    config: VideoConfig,
    seconds: u64,
) -> Result<Vec<EncodedPacket>, medalcraft_core::Error> {
    let mut video = FfmpegVideoCapturer::new(ffmpeg.clone());
    let cancel = CancellationToken::new();
    let (tx, mut rx) = mpsc::channel(1024);
    video.start(config, tx.clone(), cancel.clone()).await?;
    let mut tone = TestToneAudioCapturer::default();
    tone.separate_tracks(vec![TrackRoute {
        source: AudioSource::TestTone { frequency_hz: 440 },
        track: TrackId::GAME_AUDIO,
    }])?;
    let (pcm_tx, pcm_rx) = mpsc::channel(256);
    tone.capture_app_audio(pcm_tx, cancel.clone()).await?;
    let mut encoder = FfmpegAudioEncoder::new(ffmpeg.clone(), 128_000);
    encoder.start(pcm_rx, tx, cancel.clone()).await?;
    video.replay_buffer().configure(ReplayConfig {
        duration: Duration::from_secs(seconds),
        max_bytes: 64 << 20,
        max_disk: 0,
    })?;
    let end = tokio::time::Instant::now() + Duration::from_secs(seconds + 2);
    while let Ok(Some(p)) = tokio::time::timeout_at(end, rx.recv()).await {
        video.replay_buffer().push(p)?;
    }
    tone.stop().await?;
    encoder.stop().await?;
    video.stop().await?;
    video.replay_buffer().snapshot(Duration::from_secs(2))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_picture_goes_through_the_buffer_the_library_and_the_editor() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    // Next to a second screen the times are made in another way.
    for paired in [true, false] {
        let c = config(EncoderBackend::Software, 320, 180, paired);
        let packets = capture(&ffmpeg, c, 2).await.unwrap();
        let first = packets.iter().find(|p| p.codec.is_video()).unwrap();
        assert!(first.codec == Codec::Av1 && first.keyframe);
        let clip = dir.path().join("a.mp4");
        FfmpegClipMuxer::new(ffmpeg.clone())
            .write(packets.clone(), clip.clone(), MuxOptions::default())
            .await
            .unwrap();
        is_whole(&ffmpeg, &clip, first);
        let starts = probe(&ffmpeg, &clip, &["-show_entries", "stream=start_time"]);
        let starts: Vec<f64> = starts.lines().map(|l| l.trim().parse().unwrap()).collect();
        assert!((starts[0] - starts[1]).abs() < 0.15, "{starts:?}");
    }

    let source = dir.path().join("a.mp4");
    let library = FsClipLibrary::new(dir.path().join("clips"), Some(ffmpeg.clone())).unwrap();
    let record = library.import(&source).await.unwrap();
    assert!(record.thumbnail.is_some(), "{record:?}");

    let length = inspect(&ffmpeg, &source).unwrap().duration_ms;
    let editor = FfmpegClipEditor::new(ffmpeg.clone());
    let to = |name: &str| dir.path().join(name);
    let make = async |edit: ClipEdit, name: &str| {
        let (progress, cancel) = (Arc::new(|_| {}), CancellationToken::new());
        let made = editor.render(source.clone(), edit, to(name), progress, cancel);
        made.await.unwrap();
        decodes(&ffmpeg, &to(name));
        inspect(&ffmpeg, &to(name)).unwrap()
    };
    // Quieter sound does not need a new picture.
    let quiet = ClipEdit {
        game_volume: 50,
        ..ClipEdit::whole(length)
    };
    assert_eq!(make(quiet, "b.mp4").await.codec, "av1");
    let cut = ClipEdit {
        start_ms: 300,
        end_ms: 1_500,
        ratio: Ratio::Square,
        max_megabytes: 5,
        ..ClipEdit::default()
    };
    let made = make(cut.clone(), "c.mp4").await;
    assert_eq!((made.codec.as_str(), made.width), ("h264", made.height));
    assert!(made.duration_ms.abs_diff(1_200) < 100, "{made:?}");
    let small = ClipEdit {
        max_megabytes: 1,
        ..ClipEdit::whole(length)
    };
    make(small, "d.mp4").await;
    assert!(std::fs::metadata(to("d.mp4")).unwrap().len() <= 1_000_000);
    let (progress, cancel) = (Arc::new(|_| {}), CancellationToken::new());
    editor
        .gif(source.clone(), cut, to("e.gif"), progress, cancel)
        .await
        .unwrap();
    decodes(&ffmpeg, &to("e.gif"));

    // As the player reads a picture from the middle.
    let args = "-loglevel error -nostdin -ss 1.300 -i a.mp4 -t 0.4 -map 0:v:0 -f rawvideo \
                -pix_fmt rgb24 -";
    let args = args.split_whitespace().map(|a| match a {
        "a.mp4" => source.clone().into_os_string(),
        a => a.into(),
    });
    let raw = ffmpeg.run(args).unwrap();
    assert_eq!(raw.len(), 12 * 320 * 180 * 3);
}

/// Loads the graphics card for a few seconds. Opens no windows, plays nothing and does not look
/// at the screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "uses the graphics card"]
async fn the_graphics_card_encodes_av1() {
    let ffmpeg = Ffmpeg::locate(None).unwrap();
    println!("{}", ffmpeg.version().unwrap());
    let caps = FfmpegEncoderProbe::new(ffmpeg.clone())
        .capabilities()
        .unwrap();
    println!("{caps:?}");
    let dir = tempfile::tempdir().unwrap();
    let mut tried = 0;
    for c in caps.iter().filter(|c| c.backend.is_hardware()) {
        if !c.codecs.contains(&Codec::Av1) {
            continue;
        }
        tried += 1;
        let mut config = config(c.backend, 1280, 720, false);
        config.encoder.bitrate = 8_000_000;
        let packets = capture(&ffmpeg, config.clone(), 3).await.unwrap();
        let first = packets.iter().find(|p| p.codec.is_video()).unwrap();
        let clip = dir.path().join(format!("{:?}.mp4", c.backend));
        FfmpegClipMuxer::new(ffmpeg.clone())
            .write(packets.clone(), clip.clone(), MuxOptions::default())
            .await
            .unwrap();
        is_whole(&ffmpeg, &clip, first);
        println!("{:?}: {:?}", c.backend, inspect(&ffmpeg, &clip).unwrap());

        if !c.gpu_import {
            continue;
        }
        // Textures of the graphics card, as a capture of the screen gives them.
        config.target = CaptureTarget::Display("0".into());
        (config.width, config.height) = (0, 0);
        let (args, _) = build_args(&config, HostOs::Windows, None, None).unwrap();
        let mut args: Vec<String> = args
            .into_iter()
            .map(|a| match a.starts_with("ddagrab") {
                true => "testsrc2=s=1280x720:r=30:d=3".into(),
                false => a,
            })
            .collect();
        let upload = "-vf format=bgra,hwupload".split(' ').map(String::from);
        let coder = args.iter().position(|a| a == "-c:v").unwrap();
        args.splice(coder..coder, upload);
        let card = "-init_hw_device d3d11va=card -filter_hw_device card";
        args.splice(0..0, card.split(' ').map(String::from));
        let stream = ffmpeg.run(&args).unwrap();
        let mut demux = TsDemuxer::new();
        let mut units = demux.push(&stream);
        units.extend(demux.flush());
        let key = |d: &[u8]| {
            bitstream::is_keyframe(Codec::Av1, d) && bitstream::has_parameter_sets(Codec::Av1, d)
        };
        let keys: Vec<_> = (0..units.len()).filter(|i| key(&units[*i].data)).collect();
        println!("{:?} from textures: keys {keys:?}", c.backend);
        assert_eq!((units.len(), keys), (90, vec![0, 30, 60]));
    }
    assert!(tried > 0, "no graphics card here encodes AV1");
}
