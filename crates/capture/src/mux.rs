//! Clip export: rebase timestamps, write MPEG-TS (Matroska for AV1) into FFmpeg's stdin, remux to MP4 in a
//! temporary file next to the destination and atomically rename it on success.
use crate::{
    bitstream,
    edit::{ALIGNED, LIMITER},
    ffmpeg::{Ffmpeg, StderrTail, hangs, wait_unless},
    pipe::{self, PipeMuxer},
    ts::{self, mux::MuxPacket},
};
use async_trait::async_trait;
pub use medalcraft_core::media::ClipMuxer;
use medalcraft_core::{
    Error, Result, label,
    media::{Clip, Codec, EncodedPacket, MuxOptions, TrackId, sound_order},
    programs::{Program, TrackNames},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

/// Offset added after rebasing so PCR (which runs ahead of DTS) stays non-negative.
const START_OFFSET_TICKS: u64 = ts::CLOCK_HZ;
const WRITE_BATCH: usize = 1 << 20;
/// The longest time for one clip, also on a slow disk. Less than the engine waits at its end.
const PATIENCE: Duration = Duration::from_secs(240);
/// A clip of an hour may have many gigabytes: they get the time of a slow disk, twice, because
/// the finished file is written once more.
const SLOW_DISK: u64 = 40 << 20;

fn patience(packets: &[EncodedPacket]) -> Duration {
    let bytes: u64 = packets.iter().map(|p| p.data.len() as u64).sum();
    PATIENCE.max(Duration::from_secs(60 + 2 * bytes / SLOW_DISK))
}

#[derive(Clone)]
pub struct FfmpegClipMuxer {
    ffmpeg: Ffmpeg,
}

impl FfmpegClipMuxer {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self { ffmpeg }
    }
}

/// Layout of a clip: one video track first, then the sound in the order of `sound_order`.
struct Plan {
    tracks: Vec<(TrackId, Codec)>,
    start: Duration,
    end: Duration,
}

/// What the file holds: with one mix there is only one track of sound. The programs get new
/// numbers, in the order of the file.
pub(crate) fn written_tracks(
    tracks: &[(TrackId, Codec)],
    options: &MuxOptions,
) -> (Vec<TrackId>, Vec<Program>) {
    if options.mix_audio && tracks.len() > 2 {
        return (vec![tracks[0].0, TrackId::MIXED], Vec::new());
    }
    let mut programs = Vec::new();
    let ids = tracks.iter().map(|(id, _)| {
        if id.program_number().is_none() {
            return *id;
        }
        programs.push(options.programs.program(*id).unwrap_or_default());
        TrackId::program(programs.len() as u8 - 1)
    });
    (ids.collect(), programs)
}

/// Nobody talked, or a program was quiet the whole time: a track of silence would only be in
/// the way in the clip. In a clip without programs the game and the microphone always stay.
fn without_silence(mut packets: Vec<EncodedPacket>) -> Vec<EncodedPacket> {
    let programs = packets.iter().any(|p| p.track.program_number().is_some());
    let may_go = |t: TrackId| programs || t == TrackId::VOICE;
    let sound = packets
        .iter()
        .filter(|p| !p.codec.is_video() && !p.is_silence());
    let heard: BTreeSet<TrackId> = sound.map(|p| p.track).collect();
    packets.retain(|p| p.codec.is_video() || !may_go(p.track) || heard.contains(&p.track));
    packets
}

fn plan(packets: &[EncodedPacket], names: &TrackNames) -> Result<Plan> {
    let first_key = packets
        .iter()
        .find(|p| p.codec.is_video() && p.keyframe)
        .ok_or_else(|| Error::format("clip has no video keyframe"))?;
    let mut tracks: BTreeMap<TrackId, Codec> = BTreeMap::new();
    for p in packets {
        if !pipe::can_carry(p.codec) {
            return Err(Error::unsupported(format!(
                "{:?} cannot be exported yet",
                p.codec
            )));
        }
        tracks.entry(p.track).or_insert(p.codec);
    }
    let video_count = tracks.values().filter(|c| c.is_video()).count();
    if video_count != 1 {
        return Err(Error::format(format!(
            "clip must have exactly one video track, found {video_count}"
        )));
    }
    let mut ordered: Vec<(TrackId, Codec)> = tracks.into_iter().collect();
    ordered.sort_by_key(|(id, codec)| (!codec.is_video(), sound_order(*id, names)));
    let start = packets
        .iter()
        .map(|p| p.dts.min(p.pts))
        .min()
        .unwrap_or(first_key.dts);
    let end = packets
        .iter()
        .filter(|p| p.codec.is_video())
        .map(EncodedPacket::end)
        .max()
        .unwrap_or(start);
    Ok(Plan {
        tracks: ordered,
        start,
        end,
    })
}

/// Silence from the start of the clip to the first sound of a track that began later, for example
/// after the microphone was turned on. FFmpeg gives up on a track it does not meet at once, and
/// players lose the sync.
pub(crate) fn late_starts(packets: &[&EncodedPacket], start: Duration) -> Vec<EncodedPacket> {
    let mut seen = BTreeSet::new();
    let mut made = Vec::new();
    for first in packets.iter().filter(|p| !p.codec.is_video()) {
        if !seen.insert(first.track) {
            continue;
        }
        // It comes from the disk when the buffer is a long one.
        let sound = first.data.bytes().unwrap_or_default();
        let Some(frame) = bitstream::silence(&sound) else {
            continue;
        };
        let frame: Arc<[u8]> = frame.into();
        let mut at = start;
        while at + bitstream::AAC_FRAME <= first.pts {
            made.push(EncodedPacket {
                pts: at,
                dts: at,
                data: Arc::clone(&frame).into(),
                ..(*first).clone()
            });
            at += bitstream::AAC_FRAME;
        }
    }
    made
}

/// Serialize packets into the stream for FFmpeg. Packets before the first video keyframe
/// are skipped and parameter sets are re-inserted into keyframes that lack them.
pub fn write_stream(
    packets: &[EncodedPacket],
    names: &TrackNames,
    mut sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<(Vec<(TrackId, Codec)>, Duration)> {
    let plan = plan(packets, names)?;
    let head = |p: &&EncodedPacket| !p.codec.is_video() || p.keyframe;
    let mut muxer = PipeMuxer::new(&plan.tracks, |track| {
        packets.iter().filter(head).find(|p| p.track == track)
    })?;
    let mut sorted: Vec<&EncodedPacket> = packets.iter().collect();
    sorted.sort_by_key(|p| p.dts);
    let first_key_dts = sorted
        .iter()
        .find(|p| p.codec.is_video() && p.keyframe)
        .map(|p| p.dts)
        .unwrap_or(plan.start);
    let silence = late_starts(&sorted, first_key_dts);
    if !silence.is_empty() {
        sorted.extend(&silence);
        sorted.sort_by_key(|p| p.dts);
    }
    let to_ticks =
        |d: Duration| ts::duration_to_ticks(d.saturating_sub(plan.start)) + START_OFFSET_TICKS;
    let mut parameter_sets: Option<Vec<u8>> = None;
    let mut buffer = Vec::with_capacity(WRITE_BATCH + 64 * 1024);
    for p in sorted {
        if p.dts < first_key_dts && p.codec.is_video() {
            continue;
        }
        let stream = plan
            .tracks
            .iter()
            .position(|(id, _)| *id == p.track)
            .expect("track in plan");
        let mut data = p.data.bytes()?;
        if p.codec.is_video() && p.keyframe {
            if bitstream::has_parameter_sets(p.codec, &data) {
                parameter_sets = Some(bitstream::parameter_sets(p.codec, &data));
            } else if let Some(ps) = &parameter_sets {
                let mut owned = ps.clone();
                owned.extend_from_slice(&data);
                data = std::borrow::Cow::Owned(owned);
            }
        }
        muxer.write(
            MuxPacket {
                stream,
                pts: to_ticks(p.pts),
                dts: to_ticks(p.dts),
                keyframe: p.keyframe,
                data: &data,
            },
            &mut buffer,
        );
        if buffer.len() >= WRITE_BATCH {
            sink(&buffer)?;
            buffer.clear();
        }
    }
    if !buffer.is_empty() {
        sink(&buffer)?;
    }
    Ok((plan.tracks, plan.end.saturating_sub(plan.start)))
}

/// Hidden, so the library does not list it, and next to its destination.
pub(crate) fn temp_path(destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "clip.mp4".into());
    destination.with_file_name(format!(".{name}.partial"))
}

/// A finished file gets its name only when it is really on the disk.
pub(crate) fn put_in_place(temp: &Path, destination: &Path) -> Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(temp)?
        .sync_all()?;
    // A virus scanner may hold a file that has just been closed.
    let mut tries = 0;
    while let Err(e) = std::fs::rename(temp, destination) {
        tries += 1;
        if tries == 20 {
            return Err(e.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn ffmpeg_args(
    tracks: &[(TrackId, Codec)],
    options: &MuxOptions,
    last: Option<Duration>,
    output: &Path,
) -> Vec<String> {
    let mut args = stream_args(tracks, options, output, &[], "+faststart");
    if let Some(last) = last {
        let ticks = ts::duration_to_ticks(last);
        // The clock of the packets is not the same in a transport stream and in Matroska.
        let ticks = format!("{ticks}/{}/TB", ts::CLOCK_HZ);
        let bsf = format!("setts=duration=if(eq(NEXT_PTS\\,NOPTS)\\,{ticks}\\,DURATION)");
        let file = args.len() - 1;
        args.splice(file..file, ["-bsf:v".into(), bsf]);
    }
    args
}

/// How long the last picture stays: it may not have changed until the end of the clip, and a
/// transport stream cannot say it.
fn last_held(packets: &[EncodedPacket], options: &MuxOptions) -> Option<Duration> {
    options.held_fps?;
    let last = packets.iter().rfind(|p| p.codec.is_video())?;
    Some(last.duration)
}

/// FFmpeg knows the size of a picture only after two more have come. On a screen that stands
/// still they may never come, so the first one is there so many times more, a moment apart.
pub(crate) const REPEATS: u32 = 2;
pub(crate) const CLOSE: Duration = Duration::from_millis(1);

fn repeat_first(packets: &mut Vec<EncodedPacket>) {
    let Some(place) = packets.iter().position(|p| p.codec.is_video()) else {
        return;
    };
    let first = packets[place].clone();
    let copies = (0..REPEATS).map(|_| first.clone());
    packets.splice(place..place, copies);
    let mut shown: Option<Duration> = None;
    for p in packets.iter_mut().filter(|p| p.codec.is_video()) {
        let at = shown.map_or(p.pts, |shown| p.pts.max(shown + CLOSE));
        p.duration = p.end().saturating_sub(at);
        (p.pts, p.dts) = (at, at);
        shown = Some(at);
    }
    packets.sort_by_key(|p| p.dts);
}

/// Name of the picture whose frames stay until the next one, before their usual number in a
/// second.
pub(crate) const HELD: &str = "MedalCraft second screen, fps: ";

fn title(track: TrackId, options: &MuxOptions) -> Option<String> {
    let given = options.track_titles.iter().find(|(t, _)| *t == track);
    given.map(|(_, title)| title.clone()).or_else(|| {
        track.program_number()?;
        Some(options.programs.program(track).unwrap_or_default().title())
    })
}

/// The stream of `PipeMuxer` on stdin to MP4; `input` holds more options for the input.
pub(crate) fn stream_args(
    tracks: &[(TrackId, Codec)],
    options: &MuxOptions,
    output: &Path,
    input: &[&str],
    movflags: &str,
) -> Vec<String> {
    let audio_count = tracks.iter().filter(|(_, c)| !c.is_video()).count();
    let before = ["-loglevel", "error", "-nostdin"];
    let video = tracks.iter().find(|(_, c)| c.is_video());
    let (format, clock) = pipe::formats(video.map_or(Codec::H264, |t| t.1));
    let after = ["-f", format, "-i", "pipe:0", "-map", "0:v:0"];
    let mut args: Vec<String> = before
        .iter()
        .chain(input)
        .chain(&after)
        .map(|s| s.to_string())
        .collect();
    if options.mix_audio && audio_count > 1 {
        let aligned: String = (0..audio_count)
            .map(|i| format!("[0:a:{i}]{ALIGNED}[a{i}];"))
            .collect();
        let inputs: String = (0..audio_count).map(|i| format!("[a{i}]")).collect();
        let limiter = match options.limiter {
            true => format!(",{LIMITER}"),
            false => String::new(),
        };
        args.extend([
            "-filter_complex".into(),
            format!(
                "{aligned}{inputs}amix=inputs={audio_count}:duration=longest:normalize=0{limiter}[mix]"
            ),
            "-map".into(),
            "[mix]".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
        ]);
    } else {
        if audio_count > 0 {
            args.extend(["-map".into(), "0:a".into()]);
        }
        args.extend(["-c".into(), "copy".into()]);
        let mut audio_index = 0;
        for (id, codec) in tracks {
            if codec.is_video() {
                continue;
            }
            if let Some(title) = title(*id, options) {
                // MP4 keeps `title` as a `name` atom; players show the handler name.
                for key in ["title", "handler_name"] {
                    args.push(format!("-metadata:s:a:{audio_index}"));
                    args.push(format!("{key}={title}"));
                }
            }
            audio_index += 1;
        }
    }
    if let Some(fps) = options.held_fps {
        args.push("-metadata:s:v:0".into());
        args.push(format!("handler_name={HELD}{fps}"));
    }
    args.extend(clock.iter().map(|s| s.to_string()));
    args.extend([
        "-movflags".into(),
        movflags.into(),
        "-f".into(),
        "mp4".into(),
        "-y".into(),
        output.to_string_lossy().into_owned(),
    ]);
    args
}

#[async_trait]
impl ClipMuxer for FfmpegClipMuxer {
    async fn write(
        &self,
        packets: Vec<EncodedPacket>,
        destination: PathBuf,
        options: MuxOptions,
    ) -> Result<Clip> {
        let ffmpeg = self.ffmpeg.clone();
        tokio::task::spawn_blocking(move || {
            let mut packets = without_silence(packets);
            if options.held_fps.is_some() {
                repeat_first(&mut packets);
            }
            mux_blocking(&ffmpeg, &packets, &destination, &options)
        })
        .await
        .map_err(|e| Error::backend(format!("mux task panicked: {e}")))?
    }
}

fn mux_blocking(
    ffmpeg: &Ffmpeg,
    packets: &[EncodedPacket],
    destination: &Path,
    options: &MuxOptions,
) -> Result<Clip> {
    let tracks = plan(packets, &options.programs)?.tracks;
    let (begun, patience) = (Instant::now(), patience(packets));
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = temp_path(destination);
    let mut child = ffmpeg
        .command()
        .args(ffmpeg_args(
            &tracks,
            options,
            last_held(packets, options),
            &temp,
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let tail = StderrTail::default();
    let stderr_thread = child.stderr.take().map(|s| tail.spawn_reader(s));
    let mut stdin = child.stdin.take().expect("stdin piped");
    let (written, fed, ended) = std::thread::scope(|scope| {
        // The end of the process ends a write that hangs.
        let writer = scope.spawn(move || {
            let written = write_stream(packets, &options.programs, |bytes| {
                stdin
                    .write_all(bytes)
                    .map_err(|e| Error::backend(format!("ffmpeg stdin: {e}")))
            });
            (written, begun.elapsed())
        });
        let ended = wait_unless(&mut child, || (begun.elapsed() > patience).then(hangs));
        let (written, fed) = writer
            .join()
            .unwrap_or_else(|_| (Err(Error::backend("writer panicked")), Duration::ZERO));
        (written, fed, ended)
    });
    if let Some(t) = stderr_thread {
        let _ = t.join();
    }
    let status = match ended {
        Ok(status) => status,
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
    };
    let result = match (written, status.success()) {
        (Ok((tracks, duration)), true) => put_in_place(&temp, destination).map(|()| {
            let (tracks, programs) = written_tracks(&tracks, options);
            Clip {
                path: destination.to_path_buf(),
                duration,
                tracks,
                programs,
            }
        }),
        (Err(e), _) => Err(match tail.summary() {
            Some(s) => Error::backend(format!("{e}; ffmpeg: {s}")),
            None => e,
        }),
        (Ok(_), false) => {
            Err(Error::backend(tail.summary().unwrap_or_else(|| {
                format!("ffmpeg remux failed ({status})")
            })))
        }
    };
    tracing::debug!(
        clip = %label::clip(destination),
        packets = packets.len(),
        tracks = tracks.len(),
        fed_ms = fed.as_millis() as u64,
        all_ms = begun.elapsed().as_millis() as u64,
        code = status.code(),
        "clip written"
    );
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ts::demux::TsDemuxer;
    use medalcraft_core::programs::{Category, Heard};

    fn pkt(track: u32, codec: Codec, ms: u64, key: bool, data: &[u8]) -> EncodedPacket {
        EncodedPacket {
            track: TrackId(track),
            codec,
            pts: Duration::from_millis(ms),
            dts: Duration::from_millis(ms),
            duration: Duration::from_millis(20),
            keyframe: key,
            data: data.to_vec().into(),
        }
    }

    const SPS_PPS_IDR: &[u8] = &[
        0, 0, 0, 1, 0x67, 1, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3,
    ];
    const IDR_ONLY: &[u8] = &[0, 0, 0, 1, 0x65, 4];
    const P_FRAME: &[u8] = &[0, 0, 0, 1, 0x41, 5];

    #[test]
    fn a_clip_of_a_screen_that_stood_still_is_one_long_picture() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("ffmpeg not available, skipped");
            return;
        };
        let mut all = crate::record::tests::packets(&ffmpeg, "320x180", 30, Duration::from_secs(5));
        // A keyframe and one more picture right after it, as `fit` leaves them.
        let mut seen = 0;
        all.retain(|p| {
            seen += u32::from(p.codec.is_video());
            !p.codec.is_video() || seen <= 2
        });
        let first = all.iter().find(|p| p.codec.is_video()).unwrap().pts;
        let next = all.iter_mut().rfind(|p| p.codec.is_video()).unwrap();
        next.pts = first + CLOSE;
        next.dts = next.pts;
        next.duration = Duration::from_secs(30);
        all.sort_by_key(|p| p.dts);
        repeat_first(&mut all);
        let options = MuxOptions {
            held_fps: Some(60),
            ..MuxOptions::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("still.mp4");
        mux_blocking(&ffmpeg, &all, &to, &options).unwrap();
        let info = crate::edit::inspect(&ffmpeg, &to).unwrap();
        assert!(info.held && info.audio_tracks == 1);
        assert!(info.duration_ms.abs_diff(30_000) < 200, "{info:?}");
    }

    #[test]
    fn rebases_and_reinserts_parameter_sets() {
        let packets = vec![
            pkt(0, Codec::H264, 10_000, true, SPS_PPS_IDR),
            pkt(1, Codec::Aac, 10_005, true, &[0xFF]),
            pkt(0, Codec::H264, 10_020, false, P_FRAME),
            pkt(0, Codec::H264, 10_040, true, IDR_ONLY),
        ];
        let mut out = Vec::new();
        let (tracks, duration) = write_stream(&packets, &TrackNames::default(), |b| {
            out.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            tracks,
            vec![(TrackId(0), Codec::H264), (TrackId(1), Codec::Aac)]
        );
        assert_eq!(duration, Duration::from_millis(60));
        let mut demux = TsDemuxer::new();
        let mut got = demux.push(&out);
        got.extend(demux.flush());
        got.sort_by_key(|p| p.dts);
        assert_eq!(got[0].pts, Some(START_OFFSET_TICKS));
        let last_video = got
            .iter()
            .rev()
            .find(|p| p.stream_type == ts::STREAM_TYPE_H264)
            .unwrap();
        assert!(last_video.random_access);
        assert!(bitstream::has_parameter_sets(Codec::H264, &last_video.data));
        assert!(last_video.data.ends_with(IDR_ONLY));
    }

    #[test]
    fn rejects_clip_without_keyframe() {
        let packets = vec![pkt(0, Codec::H264, 0, false, P_FRAME)];
        assert!(write_stream(&packets, &TrackNames::default(), |_| Ok(())).is_err());
    }

    #[test]
    fn builds_mix_and_title_arguments() {
        let tracks = [
            (TrackId(0), Codec::H264),
            (TrackId(1), Codec::Aac),
            (TrackId(2), Codec::Aac),
        ];
        let titled = MuxOptions {
            track_titles: vec![(TrackId(2), "Mikrofon".into())],
            ..Default::default()
        };
        let args = ffmpeg_args(&tracks, &titled, None, Path::new("out.mp4"));
        let held = Some(Duration::from_secs(2));
        let long = ffmpeg_args(&tracks, &titled, held, Path::new("out.mp4")).join(" ");
        assert!(long.contains("180000/90000/TB") && long.ends_with("out.mp4"));
        let joined = args.join(" ");
        assert!(joined.contains(
            "-map 0:a -c copy -metadata:s:a:1 title=Mikrofon -metadata:s:a:1 handler_name=Mikrofon"
        ));
        let mixed = MuxOptions {
            mix_audio: true,
            held_fps: Some(30),
            ..Default::default()
        };
        let joined = ffmpeg_args(&tracks, &mixed, None, Path::new("out.mp4")).join(" ");
        assert!(joined.contains("[a0][a1]amix=inputs=2"));
        assert!(joined.ends_with("-y out.mp4"));
        assert!(!joined.contains("alimiter"));
        let limited = MuxOptions {
            limiter: true,
            ..mixed
        };
        let joined = ffmpeg_args(&tracks, &limited, None, Path::new("out.mp4")).join(" ");
        assert!(joined.contains(&format!("normalize=0,{LIMITER}[mix]")));
    }

    #[test]
    fn the_limiter_keeps_loud_sounds_below_the_top() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let peak = |rest: &str| {
            let tone = |hz| format!("aevalsrc=0.8*sin({hz}*2*PI*t):s=48000:d=1");
            let (a, b) = (tone(440), tone(620));
            let graph = format!("{a}[a];{b}[b];[a][b]amix=inputs=2:normalize=0{rest}");
            let out = ffmpeg
                .command()
                .args(["-v", "error", "-filter_complex", &graph])
                .args(["-f", "f32le", "pipe:1"])
                .output()
                .unwrap();
            let samples = out.stdout.as_chunks::<4>().0.iter();
            let samples = samples.map(|b| f32::from_le_bytes(*b).abs());
            samples.fold(0.0, f32::max)
        };
        assert!(peak("") > 1.4);
        let limited = peak(&format!(",{LIMITER}"));
        assert!((0.9..=1.0).contains(&limited), "{limited}");
    }

    #[test]
    fn a_silent_conversation_leaves_no_track() {
        let clip = |voice: &[usize]| {
            let mut packets = vec![
                pkt(0, Codec::H264, 0, true, SPS_PPS_IDR),
                pkt(1, Codec::Aac, 0, true, &[0; 13]),
                pkt(2, Codec::Aac, 0, true, &[0; 13]),
            ];
            let voice = voice
                .iter()
                .map(|n| pkt(3, Codec::Aac, 5, true, &vec![1; *n]));
            packets.extend(voice);
            let left = without_silence(packets);
            plan(&left, &TrackNames::default())
                .unwrap()
                .tracks
                .iter()
                .map(|t| t.0.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(clip(&[28, 13, 13]), [0, 1, 2]);
        // The conversation goes between the game and the microphone.
        assert_eq!(clip(&[28, 13, 33]), [0, 1, 3, 2]);
    }

    #[test]
    fn only_the_programs_that_were_heard_get_tracks() {
        let names = TrackNames::default();
        for (n, category, file) in [
            (0, Category::Browser, "chrome.exe"),
            (1, Category::Game, "game.exe"),
            (2, Category::Music, "Spotify.exe"),
        ] {
            let program = Program::new(category, "", file);
            names.set(
                n,
                Heard {
                    program,
                    path: None,
                },
            );
        }
        let mut packets = vec![pkt(0, Codec::H264, 0, true, SPS_PPS_IDR)];
        for (track, size) in [
            (TrackId::MICROPHONE, 13),
            (TrackId::program(0), 200),
            (TrackId::program(1), 200),
            (TrackId::program(2), 28),
            (TrackId::program(3), 13),
        ] {
            packets.push(pkt(track.0, Codec::Aac, 0, true, &vec![1; size]));
        }
        let options = MuxOptions {
            programs: names.clone(),
            ..Default::default()
        };
        let left = without_silence(packets);
        let tracks = plan(&left, &names).unwrap().tracks;
        let (ids, programs) = written_tracks(&tracks, &options);
        assert_eq!(
            ids,
            [TrackId::VIDEO, TrackId::program(0), TrackId::program(1)]
        );
        let files: Vec<&str> = programs.iter().map(|p| p.file.as_str()).collect();
        assert_eq!(files, ["game.exe", "chrome.exe"]);
        let args = stream_args(&tracks, &options, Path::new("o.mp4"), &[], "").join(" ");
        assert!(
            args.contains("-metadata:s:a:0 title=Gra: game [game.exe]"),
            "{args}"
        );
        assert!(args.contains("-metadata:s:a:1 title=Przeglądarka: chrome [chrome.exe]"));
    }

    #[test]
    fn a_microphone_turned_on_late_does_not_cost_the_clip() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let begin = Duration::from_secs(5);
        let mut packets = crate::record::tests::packets(&ffmpeg, "320x180", 8, begin);
        let mut voice: Vec<_> = packets
            .iter()
            .filter(|p| !p.codec.is_video())
            .cloned()
            .collect();
        voice.retain(|p| p.pts > begin + Duration::from_secs(6));
        voice.iter_mut().for_each(|p| p.track = TrackId::MICROPHONE);
        packets.extend(voice);
        crate::record::tests::enlarge(&mut packets);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("Game 1.mp4");
        mux_blocking(&ffmpeg, &packets, &to, &MuxOptions::default()).unwrap();
        let info = crate::edit::inspect(&ffmpeg, &to).unwrap();
        assert_eq!(info.audio_tracks, 2);
        // Seconds of samples in the track that began late, together with its silence.
        let args = format!(
            "-loglevel error -i {} -map 0:a:1 -f f32le -ac 1 -ar 8000 -",
            to.display()
        );
        let heard = ffmpeg
            .run(
                args.replace("Game 1", "Game_1")
                    .split(' ')
                    .map(|a| a.replace("Game_1", "Game 1")),
            )
            .unwrap();
        let samples: Vec<f32> = heard
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let first = samples.iter().position(|s| s.abs() > 0.01).unwrap() as f32 / 8000.0;
        assert!((first - 6.0).abs() < 0.1, "{first}");
        assert!((samples.len() as f32 / 8000.0 - 8.0).abs() < 0.2);
    }

    #[test]
    fn temp_file_is_hidden_sibling() {
        let t = temp_path(Path::new("/clips/Game/a.mp4"));
        assert_eq!(t, Path::new("/clips/Game/.a.mp4.partial"));
    }

    /// A stand-in for FFmpeg that runs out of space half-way.
    #[cfg(windows)]
    #[test]
    fn a_full_disk_leaves_no_part_of_a_clip() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("ffmpeg.cmd");
        std::fs::write(
            &script,
            "@echo off\r\nfor %%a in (%*) do set last=%%~a\r\necho half>\"%last%\"\r\n\
             if exist \"%last%\" echo written, then: No space left on device 1>&2\r\nexit 1\r\n",
        )
        .unwrap();
        let ffmpeg = Ffmpeg::locate(Some(&script)).unwrap();
        let to = dir.path().join("Game").join("Game 1.mp4");
        let packets = [
            pkt(0, Codec::H264, 0, true, SPS_PPS_IDR),
            pkt(0, Codec::H264, 20, false, P_FRAME),
        ];
        let error = mux_blocking(&ffmpeg, &packets, &to, &MuxOptions::default()).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("written, then: No space left"), "{text}");
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 0);
    }
}
