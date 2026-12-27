//! Shorter clips without a new picture: only the frames before the first keyframe of each part
//! that stays are coded again, everything else is copied. An hour of recording takes seconds,
//! and what is copied loses nothing.
//!
//! Nothing here may fail for the user: when a file is not of a kind that can be joined safely,
//! or the result is not exactly what it should be, the caller makes the whole picture again.
use super::{FfmpegClipEditor, MediaInfo, audio_filters, os, remake::part, seconds};
use crate::{
    av1, bitstream,
    encoder::{FfmpegEncoderProbe, encoder_name, software_av1},
    ffmpeg::Ffmpeg,
    mp4::{self, Video},
    pipe::{self, PipeMuxer},
    ts::{self, demux::TsDemuxer, mux::MuxPacket},
};
use medalcraft_core::{
    Error, Result,
    config::EncoderChoice,
    edit::{ClipEdit, RenderProgress},
    label,
    media::{Codec, EncodedPacket, TrackId},
    video::{EncoderBackend, HardwareEncoder, select_encoder},
};
use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    ops::Range,
    path::Path,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Fewer copied frames in a row are not worth two joins.
const FEWEST: usize = 15;
/// With less than this part of the frames copied it is not much faster.
const WORTH: f64 = 0.3;
/// Small pictures for the comparison with the source, one byte for a pixel.
const LOOK: (u32, u32) = (32, 18);
/// Mean difference of a pixel. Another coding changes less than 2, another picture far more.
const ALIKE: f64 = 6.0;
/// Copied frames that are looked at on each side of a join; more than an encoder mixes up.
const NEAR: usize = 32;
const WRITE_BATCH: usize = 1 << 20;

/// Why not; for the log.
type Why = &'static str;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    /// Coded again: places in `Video::samples`, in the order in which they are shown.
    Make(Vec<usize>),
    /// Copied: from a keyframe on, in the order of the file.
    Copy(Range<usize>),
}

impl Piece {
    fn samples(&self) -> Vec<usize> {
        match self {
            Self::Make(all) => all.clone(),
            Self::Copy(range) => range.clone().collect(),
        }
    }

    fn count(&self) -> usize {
        match self {
            Self::Make(all) => all.len(),
            Self::Copy(range) => range.len(),
        }
    }

    fn is_copy(&self) -> bool {
        matches!(self, Self::Copy(_))
    }
}

/// What is left of the picture, in order.
#[derive(Debug)]
struct Plan {
    pieces: Vec<Piece>,
    /// Time in the new file of every sample in the order of `pieces`, in ticks of the source.
    times: Vec<i64>,
}

fn plan(video: &Video, edit: &ClipEdit, duration_ms: u64) -> std::result::Result<Plan, Why> {
    let samples = &video.samples;
    let ticks = |ms: u64| (ms * u64::from(video.timescale)) as i64 / 1000;
    // Half a millisecond earlier, as in the filters of a full render.
    let half = i64::from(video.timescale) / 2000;
    let shown = in_order(video);
    if shown
        .windows(2)
        .any(|w| samples[w[0]].pts == samples[w[1]].pts)
    {
        return Err("two frames at one time");
    }
    // The first frame of what comes from here on, and the last one before.
    let mut least = vec![i64::MAX; samples.len() + 1];
    for (i, s) in samples.iter().enumerate().rev() {
        least[i] = least[i + 1].min(s.pts);
    }
    let mut most = i64::MIN;
    let before: Vec<i64> = samples
        .iter()
        .map(|s| {
            let latest = most.max(s.pts);
            std::mem::replace(&mut most, latest)
        })
        .collect();

    let (mut pieces, mut times, mut joined) = (Vec::new(), Vec::new(), 0);
    for (start, end) in edit.kept() {
        let from = ticks(start);
        let to = if end >= duration_ms {
            i64::MAX
        } else {
            ticks(end) - half
        };
        let first = shown.partition_point(|i| samples[*i].pts < from - half);
        let last = shown.partition_point(|i| samples[*i].pts < to);
        let kept = &shown[first..last];
        // Nothing before it is shown later, and nothing after it is shown before it.
        let key = kept.iter().copied().find(|i| {
            let s = &samples[*i];
            s.key && before[*i] < s.pts && least[*i + 1] > s.pts
        });
        let copied = key.map(|key| {
            let (mut latest, mut end) = (i64::MIN, key);
            for i in key..samples.len() {
                latest = latest.max(samples[i].pts);
                if latest >= to {
                    break;
                }
                // Up to here the frames are complete.
                if least[i + 1] > latest {
                    end = i + 1;
                }
            }
            key..end
        });
        let made = match copied.filter(|c| c.len() >= FEWEST) {
            Some(copied) => {
                let key = samples[copied.start].pts;
                let (head, rest) = kept.split_at(kept.partition_point(|i| samples[*i].pts < key));
                let tail = rest[copied.len()..].to_vec();
                vec![
                    Piece::Make(head.to_vec()),
                    Piece::Copy(copied),
                    Piece::Make(tail),
                ]
            }
            None => vec![Piece::Make(kept.to_vec())],
        };
        for piece in made.into_iter().filter(|p| p.count() > 0) {
            let there = |i: usize| samples[i].pts - from + joined;
            times.extend(piece.samples().into_iter().map(there));
            // Two of them next to each other are coded together.
            match (pieces.last_mut(), piece) {
                (Some(Piece::Make(all)), Piece::Make(more)) => all.extend(more),
                (_, piece) => pieces.push(piece),
            }
        }
        joined += ticks(end) - from;
    }
    // The first picture is there from the beginning.
    let first = (0..times.len()).min_by_key(|i| times[*i]);
    times[first.ok_or("no frames")?] = 0;
    let copied = pieces.iter().filter(|p| p.is_copy()).map(Piece::count);
    if (copied.sum::<usize>() as f64) < times.len() as f64 * WORTH {
        return Err("too little to copy");
    }
    Ok(Plan { pieces, times })
}

/// Places of the frames, in the order in which they are shown.
fn in_order(video: &Video) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..video.samples.len()).collect();
    shown.sort_by_key(|i| video.samples[*i].pts);
    shown
}

/// What a decoder has to know before the first frame, as it stands in the file.
struct Setup {
    codec: Codec,
    /// Parameter sets with start codes, or the sequence header of AV1.
    sets: Vec<u8>,
    /// Bytes before every unit of a frame that hold its size.
    prefix: usize,
    /// For the encoder of H.264
    profile: &'static str,
    /// Number for new parameter sets next to those of the file.
    free_id: u32,
}

const START: [u8; 4] = [0, 0, 0, 1];

/// The first number of a variable length in a unit, after `skip` bytes.
fn first_number(unit: &[u8], skip: usize) -> Option<u32> {
    let bytes = unit.get(skip..)?.iter().take(8);
    let bits: Vec<u32> = bytes
        .flat_map(|b| (0..8).rev().map(move |i| u32::from(b >> i & 1)))
        .collect();
    let zeros = bits.iter().position(|b| *b == 1)?;
    let value = bits.get(zeros..=2 * zeros)?;
    Some(value.iter().fold(0, |v, b| v << 1 | b) - 1)
}

/// This many units with their sizes in two bytes before them.
fn listed<'a>(c: &mut &'a [u8], count: usize) -> Option<Vec<&'a [u8]>> {
    let one = |_| {
        let (size, rest) = c.split_first_chunk::<2>()?;
        let (unit, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes(*size)))?;
        *c = rest;
        Some(unit)
    };
    (0..count).map(one).collect()
}

fn with_start_codes(units: &[&[u8]]) -> Vec<u8> {
    let each = units.iter().flat_map(|u| [&START[..], u]);
    each.collect::<Vec<_>>().concat()
}

impl Setup {
    fn read(video: &Video) -> std::result::Result<Self, Why> {
        const COLOURS: Why = "another kind of colours";
        let c = &video.config[..];
        let made = match &video.kind {
            b"avc1" | b"avc3" => {
                let profile = match c.get(1) {
                    Some(66) => "baseline",
                    Some(77) => "main",
                    Some(100) => "high",
                    _ => return Err(COLOURS),
                };
                Self::h264(c, profile)
            }
            b"hvc1" | b"hev1" => {
                // 4:2:0 with 8 bits
                let about = c.get(16..19).map(|a| (a[0] & 3, a[1] & 7, a[2] & 7));
                if about != Some((1, 0, 0)) {
                    return Err(COLOURS);
                }
                Self::hevc(c)
            }
            b"av01" => {
                if c.get(2).map(|b| b & 0x7C) != Some(0x0C) {
                    return Err(COLOURS);
                }
                c.get(4..)
                    .map(|sets| Self::new(Codec::Av1, sets.to_vec(), 0))
            }
            _ => return Err("another codec"),
        };
        let made = made.ok_or("a broken configuration")?;
        if made.free_id > 31 {
            return Err("no free number for parameters");
        }
        Ok(made)
    }

    fn new(codec: Codec, sets: Vec<u8>, prefix: u8) -> Self {
        Self {
            codec,
            sets,
            prefix: usize::from(prefix & 3) + 1,
            profile: "",
            free_id: 0,
        }
    }

    fn h264(c: &[u8], profile: &'static str) -> Option<Self> {
        let mut rest = c.get(6..)?;
        let first = listed(&mut rest, usize::from(c[5] & 31))?;
        let (count, mut rest) = rest.split_first()?;
        let second = listed(&mut rest, usize::from(*count))?;
        let ids = first.iter().map(|u| first_number(u, 4));
        let ids = ids.chain(second.iter().map(|u| first_number(u, 1)));
        let ids: Vec<u32> = ids.collect::<Option<_>>()?;
        Some(Self {
            profile,
            free_id: ids.into_iter().max()? + 1,
            ..Self::new(
                Codec::H264,
                with_start_codes(&[first, second].concat()),
                c[4],
            )
        })
    }

    fn hevc(c: &[u8]) -> Option<Self> {
        let mut rest = c.get(23..)?;
        let mut sets = Vec::new();
        for _ in 0..c[22] {
            let (head, after) = rest.split_first_chunk::<3>()?;
            rest = after;
            sets.extend(listed(
                &mut rest,
                usize::from(u16::from_be_bytes([head[1], head[2]])),
            )?);
        }
        Some(Self::new(Codec::Hevc, with_start_codes(&sets), c[21]))
    }

    fn is_unit(&self, unit: &[u8], kinds: &[u8]) -> bool {
        let kind = unit.first().map(|b| match self.codec {
            Codec::H264 => b & 31,
            _ => b >> 1 & 63,
        });
        kind.is_some_and(|k| kinds.contains(&k))
    }

    /// The units of a frame of the file.
    fn units<'a>(&self, mut sample: &'a [u8]) -> Option<Vec<&'a [u8]>> {
        let mut units = Vec::new();
        while !sample.is_empty() {
            let (size, rest) = sample.split_at_checked(self.prefix)?;
            let size = size.iter().fold(0, |n, b| n << 8 | usize::from(*b));
            let (unit, next) = rest.split_at_checked(size)?;
            units.push(unit);
            sample = next;
        }
        Some(units)
    }

    /// With a mark between pictures and these parameter sets instead of its own.
    fn picture<'a>(&self, units: impl IntoIterator<Item = &'a [u8]>, sets: &[u8]) -> Vec<u8> {
        let (mark, left_out): (&[u8], &[u8]) = match self.codec {
            Codec::H264 => (&[0x09, 0xF0], &[7, 8, 9]),
            _ => (&[0x46, 0x01, 0x50], &[32, 33, 34, 35]),
        };
        let mut out = [&START, mark, sets].concat();
        for unit in units {
            if !self.is_unit(unit, left_out) {
                out.extend(START);
                out.extend(unit);
            }
        }
        out
    }

    /// A decoder forgets everything here, also what came from another encoder.
    fn begins(&self, sample: &[u8]) -> bool {
        let kinds: &[u8] = match self.codec {
            Codec::Av1 => return av1::is_keyframe(sample),
            Codec::H264 => &[5],
            _ => &[19, 20],
        };
        let units = self.units(sample).unwrap_or_default();
        units.iter().any(|u| self.is_unit(u, kinds))
    }
}

/// The options of an encoder for the frames at the joins: better than the source, because they
/// are few and their neighbours are the originals.
fn coder(probe: &FfmpegEncoderProbe, setup: &Setup, rate: u64) -> Result<Vec<String>> {
    let none = || Error::unsupported("no encoder for the joins");
    let mut caps = probe.capabilities()?;
    // The frames are in the memory of the processor.
    caps.retain(|c| c.backend != EncoderBackend::Vaapi);
    let backend = match setup.codec {
        // The only one that can give its parameters another number.
        Codec::H264 => EncoderBackend::Software,
        codec => select_encoder(EncoderChoice::AutoHardware, codec, true, &caps)?,
    };
    let works = |c: &medalcraft_core::video::EncoderCapability| {
        c.backend == backend && c.codecs.contains(&setup.codec)
    };
    let name = encoder_name(backend, setup.codec).filter(|_| caps.iter().any(works));
    let name = name.ok_or_else(none)?;
    let rate = (rate * 3 / 2).clamp(2_000_000, 150_000_000);
    let limits = [
        ("-b:v", rate),
        ("-maxrate", rate * 2),
        ("-bufsize", rate * 2),
    ];
    let limits = limits.map(|(flag, rate)| [flag.to_owned(), rate.to_string()]);
    let limits: Vec<String> = limits.into_iter().flatten().collect();
    let text = match (setup.codec, backend) {
        (Codec::H264, _) => format!(
            "-preset fast -crf 17 -profile:v {} -bf 0 -x264-params sps-id={}",
            setup.profile, setup.free_id
        ),
        (Codec::Hevc, EncoderBackend::Software) => {
            "-preset fast -crf 18 -bf 0 -x265-params log-level=error".into()
        }
        (Codec::Av1, EncoderBackend::Software) => {
            software_av1(name, rate as u32, &limits).join(" ")
        }
        _ => limits.join(" ") + " -bf 0",
    };
    let args = ["-c:v", name].into_iter().chain(text.split(' '));
    Ok(args.map(Into::into).collect())
}

/// A frame that was coded again.
struct Made {
    data: Vec<u8>,
    key: bool,
}

struct Joiner<'a> {
    ffmpeg: &'a Ffmpeg,
    source: &'a Path,
    video: &'a Video,
    /// Which one a sample is, as they are shown
    place: Vec<usize>,
    setup: Setup,
    coder: Vec<String>,
}

impl Joiner<'_> {
    fn time(&self, sample: usize) -> f64 {
        self.video.samples[sample].pts as f64 / f64::from(self.video.timescale)
    }

    /// Stretches of frames that follow each other in the source, as they are shown.
    fn runs(&self, samples: &[usize]) -> Vec<Vec<usize>> {
        let mut sorted = samples.to_vec();
        sorted.sort_by_key(|i| self.place[*i]);
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for i in sorted {
            match runs.last_mut() {
                Some(run) if self.place[run[run.len() - 1]] + 1 == self.place[i] => run.push(i),
                _ => runs.push(vec![i]),
            }
        }
        runs
    }

    /// Options that read `count` frames from the one at this time on.
    fn reading(&self, file: &Path, at: f64, count: usize, strict: bool) -> Vec<OsString> {
        let mut args = os(["-loglevel", "error", "-nostdin"]);
        if strict {
            args.extend(os(["-xerror", "-err_detect", "explode"]));
        }
        // Between it and the one before, because times are rounded.
        if at > 0.002 {
            args.extend(os(["-ss", &format!("{:.6}", at - 0.002)]));
        }
        args.push("-i".into());
        args.push(file.into());
        args.extend(os(["-map", "0:v:0", "-an", "-fps_mode", "passthrough"]));
        args.extend(os(["-frames:v", &count.to_string()]));
        args
    }

    fn encode(&self, run: &[usize]) -> Result<Vec<Made>> {
        let mut args = self.reading(self.source, self.time(run[0]), run.len(), false);
        args.extend(self.coder.iter().map(Into::into));
        args.extend(os(["-pix_fmt", "yuv420p", "-f", "mpegts", "-"]));
        let data = self.ffmpeg.run(args)?;
        let mut demux = TsDemuxer::new();
        let mut frames = demux.push(&data);
        frames.extend(demux.flush());
        let made = frames.into_iter().map(|p| Made {
            key: bitstream::is_keyframe(self.setup.codec, &p.data),
            data: p.data,
        });
        let made: Vec<Made> = made.collect();
        if made.len() != run.len() || !made[0].key {
            return Err(Error::format("other frames than asked for"));
        }
        Ok(made)
    }

    /// Small pictures of the frames, all in a row.
    fn look(&self, file: &Path, at: f64, count: usize) -> Result<Vec<u8>> {
        let mut args = self.reading(file, at, count, file != self.source);
        let (w, h) = LOOK;
        args.extend(os([
            "-vf",
            &format!("scale={w}:{h}:flags=area,format=gray"),
        ]));
        args.extend(os(["-f", "rawvideo", "-"]));
        let data = self.ffmpeg.run(args)?;
        if data.len() != count * (w * h) as usize {
            return Err(Error::format("frames are missing"));
        }
        Ok(data)
    }

    /// A frame of the file for the pipe.
    fn copied(&self, data: Vec<u8>, key: bool, sets: Option<&[u8]>) -> Result<Vec<u8>> {
        let setup = &self.setup;
        if setup.codec == Codec::Av1 {
            return Ok(
                match key && !bitstream::has_parameter_sets(setup.codec, &data) {
                    true => [&setup.sets[..], &data].concat(),
                    false => data,
                },
            );
        }
        let own: &[u8] = match setup.codec {
            Codec::Hevc if key => &setup.sets,
            _ => &[],
        };
        let units = setup.units(&data);
        let units = units.ok_or_else(|| Error::format("a broken frame"))?;
        Ok(setup.picture(units, sets.unwrap_or(own)))
    }

    /// One that was coded again.
    fn coded(&self, frame: &Made, sets: Option<&[u8]>) -> Vec<u8> {
        let codec = self.setup.codec;
        if codec == Codec::Av1 {
            return frame.data.clone();
        }
        let own = match codec {
            Codec::H264 => Vec::new(),
            _ => bitstream::parameter_sets(codec, &frame.data),
        };
        let units = bitstream::nal_units(&frame.data);
        self.setup.picture(units, sets.unwrap_or(&own))
    }

    /// The whole picture of the new file; `made` holds the frames of every `Piece::Make`.
    fn write(
        &self,
        pieces: &[Piece],
        made: &[Vec<Made>],
        clock: &[(u64, u64)],
        sink: &mut dyn Write,
    ) -> Result<()> {
        let codec = self.setup.codec;
        // Players look for the parameters of H.264 only before the first frame.
        let all_sets = (codec == Codec::H264).then(|| {
            let new = made.iter().flatten().next();
            let new = new.map(|f| bitstream::parameter_sets(codec, &f.data));
            [&self.setup.sets[..], &new.unwrap_or_default()].concat()
        });
        let mut file = File::open(self.source)?;
        let mut muxer: Option<PipeMuxer> = None;
        let mut buffer = Vec::with_capacity(WRITE_BATCH + (1 << 16));
        let (mut made, mut clock) = (made.iter(), clock.iter());
        for piece in pieces {
            let coded = match piece {
                Piece::Make(_) => made.next(),
                Piece::Copy(_) => None,
            };
            for (i, sample) in piece.samples().into_iter().enumerate() {
                let sets = all_sets.as_deref().filter(|_| muxer.is_none());
                let (data, keyframe) = if let Some(coded) = coded {
                    let frame = coded.get(i);
                    let frame = frame.ok_or_else(|| Error::format("a frame is missing"))?;
                    (self.coded(frame, sets), frame.key)
                } else {
                    let s = &self.video.samples[sample];
                    let mut data = vec![0; s.size as usize];
                    file.seek(SeekFrom::Start(s.offset))?;
                    file.read_exact(&mut data)?;
                    if i == 0 && !self.setup.begins(&data) {
                        return Err(Error::unsupported("a keyframe that needs others"));
                    }
                    (self.copied(data, s.key, sets)?, s.key)
                };
                let muxer = match &mut muxer {
                    Some(muxer) => muxer,
                    None => muxer.insert(pipe_for(codec, &data)?),
                };
                let (pts, dts) = *clock.next().expect("a time for every frame");
                let packet = MuxPacket {
                    stream: 0,
                    pts,
                    dts,
                    keyframe,
                    data: &data,
                };
                muxer.write(packet, &mut buffer);
                if buffer.len() >= WRITE_BATCH {
                    sink.write_all(&buffer)?;
                    buffer.clear();
                }
            }
        }
        Ok(sink.write_all(&buffer)?)
    }

    /// Compares the finished file with the source: every frame at its time, and all those
    /// around the joins decoded and seen. The rest are the same bytes as before.
    fn verify(&self, plan: &Plan, clock: &[(u64, u64)], to: &Path, wanted_ms: u64) -> Result<()> {
        let made = mp4::video(to)?.ok_or_else(|| Error::format("no index"))?;
        if made.samples.len() != plan.times.len() {
            return Err(Error::format("another number of frames"));
        }
        let first = clock.iter().map(|c| c.0).min().unwrap_or(0);
        let near = |(sample, (shown, _)): (&mp4::Sample, &(u64, u64))| {
            let is = sample.pts as f64 / f64::from(made.timescale);
            (is - (shown - first) as f64 / ts::CLOCK_HZ as f64).abs() < 0.0015
        };
        if !made.samples.iter().zip(clock).all(near) {
            return Err(Error::format("frames at other times"));
        }
        if made.sound_ms.iter().any(|ms| *ms > wanted_ms + 150) {
            return Err(Error::format("sound longer than the picture"));
        }
        let all: Vec<usize> = plan.pieces.iter().flat_map(Piece::samples).collect();
        for range in around_joins(&plan.pieces, &made) {
            let begin = made.samples[range.clone()].iter().map(|s| s.pts).min();
            let begin = begin.unwrap_or(0) as f64 / f64::from(made.timescale);
            let new = self.look(to, begin, range.len())?;
            let mut old = Vec::with_capacity(new.len());
            for run in self.runs(&all[range]) {
                old.extend(self.look(self.source, self.time(run[0]), run.len())?);
            }
            let size = (LOOK.0 * LOOK.1) as usize;
            let differs = |(a, b): (&[u8], &[u8])| {
                let sum: u64 = a
                    .iter()
                    .zip(b)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                sum as f64 / size as f64 > ALIKE
            };
            if new.chunks(size).zip(old.chunks(size)).any(differs) {
                return Err(Error::format("other pictures"));
            }
        }
        Ok(())
    }
}

fn pipe_for(codec: Codec, first: &[u8]) -> Result<PipeMuxer> {
    let head = EncodedPacket {
        track: TrackId::VIDEO,
        codec,
        pts: Duration::ZERO,
        dts: Duration::ZERO,
        duration: Duration::ZERO,
        keyframe: true,
        data: first.to_vec().into(),
    };
    PipeMuxer::new(&[(TrackId::VIDEO, codec)], |_| Some(&head))
}

/// Frames of the new file that a decoder has to be asked about: all that were coded again, and
/// the copied ones next to them.
fn around_joins(pieces: &[Piece], made: &Video) -> Vec<Range<usize>> {
    let mut seen: Vec<Range<usize>> = Vec::new();
    let mut look = |range: Range<usize>| match seen.last_mut() {
        Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
        _ => seen.push(range),
    };
    let mut at = 0;
    for piece in pieces {
        let end = at + piece.count();
        if piece.is_copy() {
            // Not between frames that are shown in another order.
            let apart = |i: &usize| {
                let pts = |range: Range<usize>| made.samples[range].iter().map(|s| s.pts);
                let before = pts(i.saturating_sub(NEAR).max(at)..*i).max();
                before < pts(*i..(i + NEAR).min(end)).min()
            };
            look(at..(at + NEAR..end).find(apart).unwrap_or(end));
            let late = end.saturating_sub(NEAR).max(at);
            look((at..late).rev().find(apart).unwrap_or(at)..end);
        } else {
            look(at..end);
        }
        at = end;
    }
    seen
}

/// Times for the pipe in 90 kHz: when a frame is shown and when it is decoded. Frames of the
/// file may come in another order than they are shown, those that are coded again never do.
fn clock(times: &[i64], timescale: u32) -> Vec<(u64, u64)> {
    let scale = u64::from(timescale);
    let ticks = |t: &i64| (t.max(&0).unsigned_abs() * ts::CLOCK_HZ + scale / 2) / scale;
    let shown: Vec<u64> = times.iter().map(ticks).collect();
    let mut sorted = shown.clone();
    sorted.sort_unstable();
    // Nothing is decoded later than it is shown.
    let late = sorted
        .iter()
        .zip(&shown)
        .map(|(s, own)| s.saturating_sub(*own));
    let delay = late.max().unwrap_or(0);
    let pairs = shown.iter().zip(&sorted);
    // The clock of a stream runs ahead of its frames.
    pairs
        .map(|(own, s)| (own + delay + ts::CLOCK_HZ, s + ts::CLOCK_HZ))
        .collect()
}

/// Bytes of the picture that stay.
pub(super) fn picture_bytes(source: &Path, edit: &ClipEdit) -> Option<u64> {
    let video = mp4::video(source).ok()??;
    let ms = |s: &mp4::Sample| s.pts.unsigned_abs() * 1000 / u64::from(video.timescale);
    let kept = edit.kept();
    let stays = |s: &&mp4::Sample| kept.iter().any(|(a, b)| (*a..*b).contains(&ms(s)));
    let stay = video.samples.iter().filter(stays);
    Some(stay.map(|s| u64::from(s.size)).sum())
}

fn attempt(
    ffmpeg: &Ffmpeg,
    probe: &FfmpegEncoderProbe,
    (source, to): (&Path, &Path),
    (edit, info): (&ClipEdit, &MediaInfo),
    sound: u64,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    if info.held {
        return Err(Error::unsupported("a picture that stays"));
    }
    let video = mp4::video(source)?.ok_or_else(|| Error::unsupported("another kind of file"))?;
    let setup = Setup::read(&video).map_err(Error::unsupported)?;
    let plan = plan(&video, edit, info.duration_ms).map_err(Error::unsupported)?;
    let bytes: u64 = video.samples.iter().map(|s| u64::from(s.size)).sum();
    let coder = coder(probe, &setup, bytes * 8000 / info.duration_ms.max(1))?;
    let mut place = vec![0; video.samples.len()];
    for (n, i) in in_order(&video).into_iter().enumerate() {
        place[i] = n;
    }
    let joiner = Joiner {
        ffmpeg,
        source,
        video: &video,
        place,
        setup,
        coder,
    };
    let coded: usize = plan
        .pieces
        .iter()
        .filter(|p| !p.is_copy())
        .map(Piece::count)
        .sum();
    // The frames at the joins, then the file, then a look at it.
    let (mut made, mut done) = (Vec::new(), 0);
    for piece in plan.pieces.iter().filter(|p| !p.is_copy()) {
        let mut frames = Vec::new();
        for run in joiner.runs(&piece.samples()) {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            frames.extend(joiner.encode(&run)?);
            done += run.len();
            progress(0.5 * done as f32 / coded as f32);
        }
        made.push(frames);
    }
    if joiner.setup.codec == Codec::Av1 {
        let old = av1::Sequence::parse(&joiner.setup.sets);
        let same = |frame: &Made| {
            let new = av1::Sequence::parse(&frame.data);
            old.as_ref()
                .zip(new.as_ref())
                .is_some_and(|(old, new)| old.same_picture(new))
        };
        if !made.iter().all(|frames| same(&frames[0])) {
            return Err(Error::unsupported("the encoder has other parameters"));
        }
    }
    let clock = clock(&plan.times, video.timescale);
    let feed = |pipe: &mut dyn Write| joiner.write(&plan.pieces, &made, &clock, pipe);

    let graph = audio_filters(edit, &info.sounds);
    let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
    args.extend(os(["-ss", &seconds(edit.start_ms)]));
    args.extend(os(["-t", &seconds(edit.span_ms()), "-i"]));
    args.push(source.into());
    let (format, options) = pipe::formats(joiner.setup.codec);
    args.extend(os(["-f", format, "-i", "pipe:0"]));
    if !graph.filters.is_empty() {
        args.extend(os(["-filter_complex", &graph.filters]));
    }
    args.extend(os(["-map", "1:v:0"]));
    for (label, _) in &graph.outputs {
        args.extend(os(["-map", label]));
    }
    args.extend(info.titles(edit, &graph.outputs));
    args.extend(os(["-c:v", "copy", "-c:a", "aac"]));
    args.extend(os(["-b:a", &sound.to_string()]));
    args.extend(options.iter().map(Into::into));
    args.extend(os(["-movflags", "+faststart"]));
    args.extend(os(["-progress", "pipe:1", "-f", "mp4"]));
    args.push(to.into());
    let writing = part(progress, 0.5, 0.95);
    let length = edit.output_ms();
    FfmpegClipEditor::run_fed(ffmpeg, args, length, &writing, cancel, Some(&feed))?;
    joiner.verify(&plan, &clock, to, length)?;
    progress(1.0);
    tracing::info!(
        clip = %label::clip(source),
        coded,
        copied = plan.times.len() - coded,
        "only the frames at the joins were coded again"
    );
    Ok(())
}

/// Makes `to` out of the frames of `source`. False when the picture has to be made anew.
/// `sound` = bits in a second for each track.
pub(super) fn render(
    ffmpeg: &Ffmpeg,
    probe: &FfmpegEncoderProbe,
    files: (&Path, &Path),
    what: (&ClipEdit, &MediaInfo),
    sound: u64,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<bool> {
    match attempt(ffmpeg, probe, files, what, sound, progress, cancel) {
        Ok(()) => Ok(true),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(e) => {
            tracing::info!(clip = %label::clip(files.0), why = %e, "the whole picture is made again");
            let _ = std::fs::remove_file(files.1);
            progress(0.0);
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        inspect,
        numbered::{self, heard, left, numbers},
    };
    use super::*;
    use crate::encoder::parse_encoder_list;
    use medalcraft_core::edit::Cut;
    use std::{sync::Arc, time::Instant};

    fn cut(start_ms: u64, end_ms: u64) -> Cut {
        Cut { start_ms, end_ms }
    }

    /// `order`: times of the frames as they are in the file. A keyframe every `gop` of them.
    fn video(order: impl IntoIterator<Item = i64>, gop: usize) -> Video {
        let sample = |(i, n): (usize, i64)| mp4::Sample {
            offset: 0,
            size: 1,
            pts: n * 100,
            key: i.is_multiple_of(gop),
        };
        Video {
            timescale: 1_000,
            kind: *b"avc1",
            config: Vec::new(),
            samples: order.into_iter().enumerate().map(sample).collect(),
            sound_ms: Vec::new(),
        }
    }

    #[test]
    fn only_the_frames_at_the_joins_are_coded() {
        // Ten frames in a second, a keyframe every two seconds.
        let plain = video(0..100, 20);
        let edit = ClipEdit {
            start_ms: 1_500,
            end_ms: 9_000,
            cuts: vec![cut(5_000, 5_700)],
            ..ClipEdit::default()
        };
        let p = plan(&plain, &edit, 10_000).unwrap();
        let wanted = [
            Piece::Make((15..20).collect()),
            Piece::Copy(20..50),
            Piece::Make((57..60).collect()),
            Piece::Copy(60..90),
        ];
        assert_eq!(p.pieces, wanted);
        assert_eq!((p.times[0], p.times[35], p.times.len()), (0, 3_500, 68));
        assert!(p.times.windows(2).all(|w| w[1] - w[0] == 100));

        // From a keyframe to the end nothing is coded at all.
        let edit = ClipEdit {
            start_ms: 2_000,
            ..ClipEdit::whole(10_000)
        };
        let p = plan(&plain, &edit, 10_000).unwrap();
        assert_eq!(p.pieces, [Piece::Copy(20..100)]);
        // Nearly everything would be coded.
        let edit = ClipEdit {
            start_ms: 2_100,
            end_ms: 4_000,
            ..ClipEdit::default()
        };
        assert!(plan(&plain, &edit, 10_000).is_err());
    }

    #[test]
    fn frames_out_of_order_stay_complete() {
        // I P b b: the times 0 3 1 2, 4 7 5 6 …
        let order = (0..25).flat_map(|n| [0, 3, 1, 2].map(|k| 4 * n + k));
        let mixed = video(order, 20);
        let edit = ClipEdit {
            start_ms: 2_000,
            end_ms: 6_200,
            ..ClipEdit::default()
        };
        let p = plan(&mixed, &edit, 10_000).unwrap();
        // The frames of 6.0 and 6.1 s need the one of 6.3 s, which is gone.
        assert_eq!(p.pieces[0], Piece::Copy(20..61));
        assert_eq!(p.pieces[1..], [Piece::Make(vec![62])]);
        let clock = clock(&p.times, 1_000);
        assert!(clock.iter().all(|(shown, decoded)| shown >= decoded));
        assert!(clock.windows(2).all(|w| w[0].1 < w[1].1));
        // A keyframe with frames after it that are shown before it is no place to begin.
        let open = video([0, 1, 2, 3, 6, 4, 5, 7, 8, 9].into_iter().chain(10..60), 4);
        let edit = ClipEdit {
            start_ms: 350,
            ..ClipEdit::whole(6_000)
        };
        let p = plan(&open, &edit, 6_000).unwrap();
        assert_eq!(p.pieces[0], Piece::Make(vec![5, 6, 4, 7]));
        assert_eq!(p.pieces[1], Piece::Copy(8..60));
    }

    #[test]
    fn numbers_of_parameter_sets_are_read() {
        // 1, 010, 011, 00100
        assert_eq!(first_number(&[9, 0b1000_0000], 1), Some(0));
        assert_eq!(first_number(&[0b0100_0000], 0), Some(1));
        assert_eq!(first_number(&[0b0110_0000], 0), Some(2));
        assert_eq!(first_number(&[0b0010_0000], 0), Some(3));
        assert_eq!(first_number(&[0], 0), None);
    }

    /// Through every codec that this FFmpeg can make: the frames, their times and the sound.
    #[tokio::test(flavor = "multi_thread")]
    async fn shorter_clips_are_joined_from_the_same_frames() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let listing = ffmpeg.run(["-encoders"]).unwrap();
        let there = parse_encoder_list(&String::from_utf8_lossy(&listing));
        let dir = tempfile::tempdir().unwrap();
        let probe = FfmpegEncoderProbe::new(ffmpeg.clone());
        let codings = [
            (
                "libx264",
                "-c:v libx264 -preset veryfast -g 60 -bf 0 -crf 14",
            ),
            // Another order of the frames, as other programs make them.
            (
                "libx264",
                "-c:v libx264 -preset veryfast -g 60 -bf 3 -crf 14",
            ),
            (
                "libx265",
                "-c:v libx265 -preset ultrafast -g 60 -bf 0 -crf 14 -tag:v hvc1 \
                 -x265-params log-level=error:keyint=60:no-open-gop=1",
            ),
            (
                "libsvtav1",
                "-c:v libsvtav1 -preset 10 -g 60 -crf 20 -svtav1-params pred-struct=1",
            ),
        ];
        for (i, (encoder, coding)) in codings.into_iter().enumerate() {
            if !there.contains(encoder) {
                eprintln!("skipped: no {encoder}");
                continue;
            }
            let source = dir.path().join(format!("{i}.mp4"));
            numbered::clip(&ffmpeg, &source, 10, coding);
            let info = inspect(&ffmpeg, &source).unwrap();
            let edits = [
                ClipEdit {
                    start_ms: 1_300,
                    end_ms: 9_000,
                    cuts: vec![cut(4_400, 5_100)],
                    ..ClipEdit::default()
                },
                ClipEdit {
                    end_ms: 7_250,
                    ..ClipEdit::default()
                },
            ];
            for edit in edits {
                let to = dir.path().join(format!("{i}-made.mp4"));
                let (files, quiet): (_, RenderProgress) =
                    ((source.as_path(), to.as_path()), Arc::new(|_| {}));
                let cancel = CancellationToken::new();
                let what = (&edit, &info);
                attempt(&ffmpeg, &probe, files, what, 192_000, &quiet, &cancel)
                    .unwrap_or_else(|e| panic!("{coding}: {e}"));
                assert_eq!(numbers(&ffmpeg, &to), left(&edit), "{coding}");
                let made = inspect(&ffmpeg, &to).unwrap();
                assert_eq!(made.codec, info.codec);
                let length = edit.output_ms();
                assert!(made.duration_ms.abs_diff(length) < 60, "{coding}: {made:?}");
                // Every tenth of a second has the tone of the picture that is seen.
                let sound = heard(&ffmpeg, &to);
                for (tenth, second) in sound.iter().enumerate() {
                    let at = edit.source_at(tenth as f64 * 100.0 + 50.0) as u64;
                    // Not where two of them meet.
                    if (at % 1_000).clamp(60, 940) == at % 1_000
                        && (3..sound.len() - 1).contains(&tenth)
                        && !edit.cuts.iter().any(|c| at.abs_diff(c.end_ms) < 100)
                    {
                        assert_eq!(*second, Some(at as u32 / 1000), "{coding}: {tenth}");
                    }
                }
            }
        }
    }

    /// Other files and damage must end in a full render, never in a broken clip.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_cannot_be_joined_is_left_to_the_full_render() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let probe = FfmpegEncoderProbe::new(ffmpeg.clone());
        let edit = ClipEdit {
            start_ms: 700,
            ..ClipEdit::whole(4_000)
        };
        for (i, coding) in [
            "-c:v mpeg4 -q:v 3",
            "-c:v libx264 -preset ultrafast -g 30 -movflags frag_keyframe",
            // One keyframe at the beginning
            "-c:v libx264 -preset ultrafast -g 9999 -bf 0",
        ]
        .into_iter()
        .enumerate()
        {
            let source = dir.path().join(format!("{i}.mp4"));
            numbered::clip(&ffmpeg, &source, 4, coding);
            let info = inspect(&ffmpeg, &source).unwrap();
            let to = dir.path().join("made.mp4");
            let (quiet, cancel): (RenderProgress, _) = (Arc::new(|_| {}), CancellationToken::new());
            let files = (source.as_path(), to.as_path());
            let what = (&edit, &info);
            let made = render(&ffmpeg, &probe, files, what, 192_000, &quiet, &cancel);
            assert!(!made.unwrap() && !to.exists(), "{coding}");
            let editor = FfmpegClipEditor::new(ffmpeg.clone());
            let made = medalcraft_core::edit::ClipEditor::render(
                &editor,
                source,
                edit.clone(),
                to.clone(),
                quiet,
                cancel,
            );
            made.await.unwrap();
            assert_eq!(numbers(&ffmpeg, &to), left(&edit), "{coding}");
            std::fs::remove_file(&to).unwrap();
        }
    }

    /// `cargo test how_fast -- --ignored --nocapture`: both ways in Full HD.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a measurement"]
    async fn how_fast_it_is() {
        let ffmpeg = Ffmpeg::locate(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for (seconds, coding) in [
            (300, "-c:v libx264 -preset ultrafast -b:v 20M -g 120 -bf 0"),
            (60, "-c:v libx264 -preset ultrafast -b:v 20M -g 120 -bf 0"),
            (60, "-c:v hevc_nvenc -b:v 20M -g 120 -bf 0"),
            (
                60,
                "-c:v libx265 -preset ultrafast -b:v 12M -x265-params log-level=error:keyint=120:no-open-gop=1:bframes=0",
            ),
            (60, "-c:v av1_nvenc -b:v 12M -g 120 -bf 0"),
            (
                60,
                "-c:v libsvtav1 -preset 12 -b:v 12M -g 120 -svtav1-params pred-struct=1:rc=1",
            ),
        ] {
            let source = dir.path().join("source.mp4");
            let input = format!("testsrc2=s=1920x1080:r=60:d={seconds},noise=alls=12:allf=t");
            let tone = format!("sine=440:r=48000:d={seconds}");
            let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i", &input]);
            args.extend(os(["-f", "lavfi", "-i", &tone]));
            args.extend(coding.split(' ').map(Into::into));
            args.extend(os(["-pix_fmt", "yuv420p", "-c:a", "aac"]));
            args.push(source.clone().into());
            if ffmpeg.run(args).is_err() {
                println!("{coding}: not here");
                continue;
            }
            let editor = FfmpegClipEditor::new(ffmpeg.clone());
            let edit = ClipEdit {
                start_ms: 5_300,
                end_ms: seconds * 1000 - 4_900,
                cuts: vec![cut(20_500, 30_900)],
                ..ClipEdit::default()
            };
            // The same length, but with something new in the picture.
            let full = ClipEdit {
                brightness: 101,
                ..edit.clone()
            };
            // The first one also finds out what the computer can do.
            let warm = dir.path().join("warm.mp4");
            for (name, edit) in [("warm", &edit), ("joined", &edit), ("full", &full)] {
                let begun = Instant::now();
                let made = medalcraft_core::edit::ClipEditor::render(
                    &editor,
                    source.clone(),
                    edit.clone(),
                    warm.clone(),
                    Arc::new(|_| {}),
                    CancellationToken::new(),
                );
                made.await.unwrap();
                let codec = inspect(&ffmpeg, &warm).unwrap().codec;
                println!(
                    "{name}, {seconds} s: {:?}, {codec}, {coding}",
                    begun.elapsed()
                );
            }
        }
    }
}
