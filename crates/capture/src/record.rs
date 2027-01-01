//! Long recordings: packets go through FFmpeg straight into an MP4 file on disk.
//!
//! The file is written in fragments, so it can be played even when its writer is killed.
//! At the end FFmpeg turns it into a regular MP4 in place, without a second copy.
use crate::{
    bitstream,
    edit::inspect,
    ffmpeg::{Ffmpeg, StderrTail},
    mp4,
    mux::{CLOSE, REPEATS, late_starts, stream_args, written_tracks},
    pipe::PipeMuxer,
    ts::{self, mux::MuxPacket},
};
use medalcraft_core::{
    Error, Result, label,
    media::{
        Clip, Codec, EncodedPacket, MuxOptions, RecordingRequest, Sound, StreamRecorder, TrackId,
        sound_order,
    },
    programs::{Program, TrackNames},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    sync::{Arc, OnceLock, atomic::Ordering},
    thread::JoinHandle,
    time::Duration,
};
use tokio::sync::mpsc;

/// How long to wait for a track that has not delivered anything yet.
const TRACK_PATIENCE: Duration = Duration::from_secs(10);
/// The same for a track that came too late for the file before: it does exist.
const LATE_PATIENCE: Duration = Duration::from_secs(30);
/// Shorter pieces between two format changes are dropped.
const SHORTEST: Duration = Duration::from_secs(1);
/// Far below the 26.5 hours after which transport stream timestamps start again.
const LONGEST: Duration = Duration::from_secs(20 * 3600);
/// A longer hole in the sound is filled, because players ignore holes and lose the sync.
const AUDIO_HOLE: Duration = Duration::from_millis(60);
/// After a longer break, when the computer slept, the recording goes on in a new file.
const LONGEST_BREAK: Duration = Duration::from_secs(60);
/// Packets kept while there is no keyframe to start with.
const WAITING: usize = 4096;
const START_OFFSET_TICKS: u64 = ts::CLOCK_HZ;

pub struct FfmpegRecorder {
    ffmpeg: Ffmpeg,
    /// Whether this FFmpeg (7.1 or newer) can turn a fragmented file into a regular one.
    hybrid: OnceLock<bool>,
}

impl FfmpegRecorder {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self {
            ffmpeg,
            hybrid: OnceLock::new(),
        }
    }

    fn movflags(&self) -> &'static str {
        let hybrid = self.hybrid.get_or_init(|| {
            self.ffmpeg
                .run(["-h", "muxer=mp4"])
                .is_ok_and(|text| String::from_utf8_lossy(&text).contains("hybrid_fragmented"))
        });
        if *hybrid {
            "+hybrid_fragmented"
        } else {
            "+frag_keyframe+empty_moov+default_base_moof"
        }
    }
}

struct Part {
    child: Child,
    stdin: ChildStdin,
    tail: StderrTail,
    stderr: Option<JoinHandle<()>>,
    path: PathBuf,
    tracks: Vec<(TrackId, Codec)>,
    written: Vec<TrackId>,
    /// Whose the tracks of the programs are. Known at the end, when the file is tidied up.
    names: Option<TrackNames>,
    muxer: PipeMuxer,
    parameter_sets: Vec<u8>,
    start: Duration,
    end: Duration,
    /// End of the sound written so far, per track.
    sound: BTreeMap<TrackId, Duration>,
    /// Tracks without a place in this file that have appeared.
    unknown: BTreeSet<TrackId>,
    buffer: Vec<u8>,
    /// Its pictures come only when something changes, see `MuxOptions::held_fps`.
    held: bool,
    /// The last picture of a held track that was written, see `mux::repeat_first`.
    shown: Option<Duration>,
}

fn sets_of(p: &EncodedPacket) -> Vec<u8> {
    let data = p.data.bytes().unwrap_or_default();
    bitstream::parameter_sets(p.codec, &data)
}

impl Part {
    /// `packets`: at least one of every track of sound.
    #[allow(clippy::too_many_arguments)]
    fn open(
        ffmpeg: &Ffmpeg,
        movflags: &str,
        tracks: Vec<(TrackId, Codec)>,
        first: &EncodedPacket,
        packets: &[EncodedPacket],
        path: PathBuf,
        options: &MuxOptions,
    ) -> Result<Self> {
        let muxer = PipeMuxer::new(&tracks, |track| {
            let mut all = std::iter::once(first).chain(packets);
            all.find(|p| p.track == track)
        })?;
        let (written, programs) = written_tracks(&tracks, options);
        // The program of a track is not known yet, or it was not heard yet.
        let mut titled = options.clone();
        let slots = tracks
            .iter()
            .filter_map(|(t, _)| Some((*t, t.program_number()?)));
        titled
            .track_titles
            .extend(slots.map(|(t, n)| (t, Program::of_slot(n).title())));
        // Gaps in the timestamps are real: FFmpeg must not close them.
        let input = ["-copyts", "-start_at_zero"];
        let mut args = stream_args(&tracks, &titled, &path, &input, movflags);
        if !options.mix_audio && tracks.len() > 1 {
            // An older FFmpeg writes the header of a file in fragments before it adds this
            // on its own, and then refuses the sound.
            let output = args.len() - 1;
            args.splice(output..output, ["-bsf:a".into(), "aac_adtstoasc".into()]);
        }
        let mut child = ffmpeg
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let tail = StderrTail::default();
        Ok(Self {
            stdin: child.stdin.take().expect("stdin piped"),
            stderr: child.stderr.take().map(|s| tail.spawn_reader(s)),
            child,
            tail,
            path,
            muxer,
            parameter_sets: sets_of(first),
            start: first.dts.min(first.pts),
            end: first.end(),
            sound: BTreeMap::new(),
            unknown: BTreeSet::new(),
            buffer: Vec::new(),
            held: options.held_fps.is_some(),
            shown: None,
            written,
            names: (!programs.is_empty()).then(|| options.programs.clone()),
            tracks,
        })
    }

    /// This keyframe cannot go into the same file.
    fn ends_before(&self, p: &EncodedPacket) -> bool {
        if !p.codec.is_video() || !p.keyframe {
            return false;
        }
        let sets = sets_of(p);
        !self.unknown.is_empty()
            || self.tracks.iter().all(|t| *t != (p.track, p.codec))
            || (!sets.is_empty() && sets != self.parameter_sets)
            || p.dts.saturating_sub(self.start) > LONGEST
            || self.is_after_break(p)
    }

    fn is_after_break(&self, p: &EncodedPacket) -> bool {
        // A screen may show the same for long, so only the sound tells about a break.
        let sound = self.sound.values().max().filter(|_| self.held);
        if self.held && sound.is_none() {
            return false;
        }
        p.pts > self.end.max(sound.copied().unwrap_or_default()) + LONGEST_BREAK
    }

    /// The last picture stays as long as there is sound.
    fn end(&self) -> Duration {
        let sound = self.sound.values().max().filter(|_| self.held);
        self.end.max(sound.copied().unwrap_or_default())
    }

    fn put(&mut self, p: &EncodedPacket, at: Duration, data: &[u8]) {
        let Some(stream) = self.tracks.iter().position(|t| *t == (p.track, p.codec)) else {
            self.unknown.insert(p.track);
            return;
        };
        let ticks =
            |d: Duration| ts::duration_to_ticks(d.saturating_sub(self.start)) + START_OFFSET_TICKS;
        let (pts, dts) = if at == p.pts {
            (ticks(p.pts), ticks(p.dts))
        } else {
            (ticks(at), ticks(at))
        };
        self.muxer.write(
            MuxPacket {
                stream,
                pts,
                dts,
                keyframe: p.keyframe,
                data,
            },
            &mut self.buffer,
        );
    }

    fn write(&mut self, p: &EncodedPacket) -> Result<()> {
        // The new file begins with the next keyframe.
        if p.pts.max(p.dts) < self.start || self.is_after_break(p) {
            return Ok(());
        }
        let data = p.data.bytes()?;
        if p.codec.is_video() {
            self.end = self.end.max(p.end());
            let mut at = p.pts;
            if self.held {
                if self.shown.is_none() {
                    for _ in 0..REPEATS {
                        self.put(p, at, &data);
                        at += CLOSE;
                    }
                }
                at = self.shown.map_or(at, |shown| at.max(shown + CLOSE));
                self.shown = Some(at);
            }
            if p.keyframe
                && !self.parameter_sets.is_empty()
                && !bitstream::has_parameter_sets(p.codec, &data)
            {
                let data = [&self.parameter_sets[..], &data].concat();
                self.put(p, at, &data);
            } else {
                self.put(p, at, &data);
            }
        } else {
            let mut end = self.sound.get(&p.track).copied().unwrap_or(self.start);
            if p.end() <= end {
                return Ok(()); // already written
            }
            if p.pts > end + AUDIO_HOLE
                && let Some(frame) = bitstream::silence(&data)
            {
                while end + bitstream::AAC_FRAME <= p.pts {
                    self.put(p, end, frame);
                    end += bitstream::AAC_FRAME;
                    if self.buffer.len() > 1 << 20 {
                        self.flush()?;
                    }
                }
            }
            self.put(p, p.pts, &data);
            self.sound.insert(p.track, p.end());
        }
        self.flush()
    }

    fn flush(&mut self) -> Result<()> {
        let result = self.stdin.write_all(&self.buffer);
        self.buffer.clear();
        result.map_err(|e| Error::backend(format!("ffmpeg stdin: {e}")))
    }

    /// Close the file. One that FFmpeg gave up on is kept when it can be played.
    fn finish(self, ffmpeg: &Ffmpeg) -> (Option<Clip>, Result<()>) {
        let end = self.end();
        let Self {
            mut child, stdin, ..
        } = self;
        drop(stdin);
        let status = child.wait();
        if let Some(t) = self.stderr {
            let _ = t.join();
        }
        let mut clip = Clip {
            path: self.path,
            duration: end.saturating_sub(self.start),
            tracks: self.written,
            programs: Vec::new(),
        };
        if status.is_ok_and(|s| s.success()) {
            if let Some(names) = &self.names {
                name_tracks(ffmpeg, &mut clip, names);
            }
            return (Some(clip), Ok(()));
        }
        let reason = self
            .tail
            .summary()
            .unwrap_or_else(|| "ffmpeg stopped writing the recording".into());
        let kept = match inspect(ffmpeg, &clip.path) {
            Ok(info) => {
                clip.duration = Duration::from_millis(info.duration_ms);
                if let Some(names) = &self.names {
                    name_tracks(ffmpeg, &mut clip, names);
                }
                Some(clip)
            }
            Err(Error::Format(_)) => {
                let _ = std::fs::remove_file(&clip.path);
                None
            }
            // Nobody knows what is in it; the next start of the application looks again.
            Err(_) => None,
        };
        (kept, Err(Error::backend(reason)))
    }
}

/// Leaves only the programs that were heard, with their names. The clip is whole without it, so
/// a failure only means more tracks than needed.
fn name_tracks(ffmpeg: &Ffmpeg, clip: &mut Clip, names: &TrackNames) {
    let tidied = mp4::tidy(&clip.path, names).and_then(|done| match done {
        Some(titles) => Ok(Some(titles)),
        // An older FFmpeg leaves the file in fragments.
        None => {
            rewrite(ffmpeg, &clip.path)?;
            mp4::tidy(&clip.path, names)
        }
    });
    let titles = match tidied {
        Ok(Some(titles)) => titles,
        other => {
            tracing::warn!(error = ?other.err(), "the tracks of the recording keep their numbers");
            if let Ok(info) = inspect(ffmpeg, &clip.path) {
                clip.tracks = info.tracks();
                clip.programs = info.programs;
            }
            return;
        }
    };
    let named = Sound::from_titles(&titles);
    let video = clip.tracks.iter().copied().take(1);
    clip.tracks = video
        .chain(named.sounds.iter().map(|s| s.track()))
        .collect();
    clip.programs = named.programs;
}

/// A regular file in the place of one with fragments.
fn rewrite(ffmpeg: &Ffmpeg, path: &Path) -> Result<()> {
    let whole = path.with_extension("repaired");
    let mut args: Vec<std::ffi::OsString> =
        ["-loglevel", "error", "-nostdin"].map(Into::into).into();
    // The last picture may be cut in half.
    args.extend(["-fflags", "+discardcorrupt", "-i"].map(Into::into));
    args.push(path.into());
    args.extend(["-map", "0", "-c", "copy", "-f", "mp4", "-y"].map(Into::into));
    args.push((&whole).into());
    let rewritten = ffmpeg
        .run(args)
        .and_then(|_| inspect(ffmpeg, &whole))
        .and_then(|_| Ok(std::fs::rename(&whole, path)?));
    if rewritten.is_err() {
        let _ = std::fs::remove_file(&whole);
    }
    rewritten
}

/// Packets before the first file and the tracks it waits for.
struct Waiting {
    packets: Vec<EncodedPacket>,
    tracks: Vec<TrackId>,
    patience: Duration,
}

impl Waiting {
    fn new(tracks: Vec<TrackId>) -> Self {
        Self {
            packets: Vec::new(),
            tracks,
            patience: TRACK_PATIENCE,
        }
    }

    fn key(&self) -> Option<&EncodedPacket> {
        self.packets
            .iter()
            .find(|p| p.codec.is_video() && p.keyframe)
    }

    /// Sound for a file that starts with `key`. Older sound is left out, and FFmpeg gives up on
    /// a track that has nothing at the beginning.
    fn sound<'a>(&'a self, key: &EncodedPacket) -> impl Iterator<Item = &'a EncodedPacket> {
        let start = key.dts.min(key.pts);
        let fits = move |p: &&EncodedPacket| !p.codec.is_video() && p.pts >= start;
        self.packets.iter().filter(fits)
    }

    fn push(&mut self, p: EncodedPacket) {
        self.packets.push(p);
        if self.packets.len() > WAITING && self.key().is_none() {
            self.packets.drain(..WAITING / 2);
        }
    }

    fn ready(&self) -> bool {
        let Some(key) = self.key() else { return false };
        // Sound may be far ahead of a late picture, which says nothing about the other tracks.
        let mut pictures = self.packets.iter().rev().filter(|p| p.codec.is_video());
        let last = pictures.next().map_or(key.pts, |p| p.pts);
        last.saturating_sub(key.pts) > self.patience
            || self
                .tracks
                .iter()
                .all(|t| self.sound(key).any(|p| p.track == *t))
    }

    fn layout(&self, names: &TrackNames) -> Vec<(TrackId, Codec)> {
        let Some(key) = self.key() else {
            return Vec::new();
        };
        let sound: BTreeMap<TrackId, Codec> = self.sound(key).map(|p| (p.track, p.codec)).collect();
        let mut tracks = vec![(key.track, key.codec)];
        tracks.extend(sound);
        tracks[1..].sort_by_key(|(id, _)| sound_order(*id, names));
        tracks
    }
}

impl StreamRecorder for FfmpegRecorder {
    fn record(
        &self,
        mut request: RecordingRequest,
        mut packets: mpsc::Receiver<EncodedPacket>,
    ) -> Result<()> {
        let mut waiting = Waiting::new(request.tracks.clone());
        let mut part: Option<Part> = None;
        let mut closing: Vec<JoinHandle<Result<()>>> = Vec::new();
        let mut result = Ok(());
        loop {
            let packet = packets.blocking_recv();
            let ended = packet.is_none();
            if let Some(p) = packet {
                request
                    .bytes
                    .fetch_add(p.data.len() as u64, Ordering::Relaxed);
                if let Some(old) = part.take_if(|part| part.ends_before(&p)) {
                    let file = label::clip(&old.path);
                    tracing::info!(%file, "the recording goes on in a new file");
                    waiting.tracks = old.tracks.iter().skip(1).map(|t| t.0).collect();
                    waiting.patience = TRACK_PATIENCE;
                    if !old.unknown.is_empty() {
                        // The others may be late as well.
                        waiting.tracks = request.tracks.clone();
                        waiting.tracks.extend(&old.unknown);
                        waiting.patience = LATE_PATIENCE;
                    }
                    // FFmpeg finishes the old file while the new one is written.
                    let (ffmpeg, finished) = (self.ffmpeg.clone(), Arc::clone(&request.finished));
                    closing.push(std::thread::spawn(move || {
                        let short = old.end().saturating_sub(old.start) < SHORTEST;
                        let (clip, result) = old.finish(&ffmpeg);
                        match clip {
                            Some(clip) if short => {
                                let _ = std::fs::remove_file(&clip.path);
                            }
                            Some(clip) => finished(clip),
                            None => {}
                        }
                        result
                    }));
                }
                match &mut part {
                    Some(part) => result = part.write(&p),
                    None => waiting.push(p),
                }
            }
            if part.is_none() && (waiting.ready() || ended) && waiting.key().is_some() {
                let first = waiting.key().expect("just checked").clone();
                let opened = (request.next_file)(first.dts.min(first.pts)).and_then(|path| {
                    Part::open(
                        &self.ffmpeg,
                        self.movflags(),
                        waiting.layout(&request.options.programs),
                        &first,
                        &waiting.packets,
                        path,
                        &request.options,
                    )
                });
                match opened {
                    Ok(mut new) => {
                        let mut packets = std::mem::take(&mut waiting.packets);
                        packets.sort_by_key(|p| p.dts);
                        let fits: Vec<_> = packets.iter().filter(|p| p.pts >= new.start).collect();
                        let silence = late_starts(&fits, new.start);
                        packets.extend(silence);
                        packets.sort_by_key(|p| p.dts);
                        result = packets.iter().try_for_each(|p| new.write(p));
                        part = Some(new);
                    }
                    Err(e) => result = Err(e),
                }
            }
            if ended || result.is_err() {
                break;
            }
        }
        if let Some(part) = part {
            let (clip, finished) = part.finish(&self.ffmpeg);
            if let Some(clip) = clip {
                (request.finished)(clip);
            }
            // The exit of FFmpeg explains a broken pipe.
            result = finished.and(result);
        }
        for thread in closing {
            let finished = thread
                .join()
                .unwrap_or_else(|_| Err(Error::backend("recorder thread panicked")));
            result = result.and(finished);
        }
        result
    }

    fn repair(&self, path: &Path, names: &TrackNames) -> Result<Clip> {
        if let Err(e) = rewrite(&self.ffmpeg, path) {
            // Not enough space for a copy, for example. The fragments can be played too.
            tracing::debug!(error = %e, "the recording stays in fragments");
        }
        let mut info = inspect(&self.ffmpeg, path)?;
        if info.programs.iter().any(|p| p.slot().is_some()) {
            match mp4::tidy(path, names) {
                Ok(_) => info = inspect(&self.ffmpeg, path)?,
                Err(e) => tracing::warn!(error = %e, "the tracks keep their numbers"),
            }
        }
        Ok(Clip {
            path: path.to_path_buf(),
            duration: Duration::from_millis(info.duration_ms),
            tracks: info.tracks(),
            programs: info.programs,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use medalcraft_core::programs::{Category, Heard};
    use std::sync::{Mutex, atomic::AtomicU64};

    /// Video and one track of sound made by FFmpeg, as packets on the session clock.
    /// Makes the pictures as big as those of a real game.
    pub(crate) fn enlarge(packets: &mut [EncodedPacket]) {
        for p in packets.iter_mut().filter(|p| p.codec.is_video()) {
            let filler = [&[0, 0, 1, 12][..], &[0xff; 60_000], &[0x80]].concat();
            p.data = [&p.data.bytes().unwrap()[..], &filler].concat().into();
        }
    }

    pub(crate) fn packets(
        ffmpeg: &Ffmpeg,
        size: &str,
        seconds: u32,
        at: Duration,
    ) -> Vec<EncodedPacket> {
        let mut all = packets_of(ffmpeg, "libx264 -preset ultrafast -bf 0", size, seconds);
        for p in &mut all {
            (p.pts, p.dts) = (p.pts + at, p.dts + at);
        }
        all
    }

    fn packets_of(ffmpeg: &Ffmpeg, encoder: &str, size: &str, seconds: u32) -> Vec<EncodedPacket> {
        let args = format!(
            "-loglevel error -f lavfi -i testsrc2=s={size}:r=30:d={seconds} \
             -f lavfi -i sine=440:r=48000:d={seconds} -c:v {encoder} \
             -g 30 -c:a aac -ac 2 -f mpegts pipe:1"
        );
        let stream = ffmpeg.run(args.split_whitespace()).unwrap();
        let mut demux = ts::demux::TsDemuxer::new();
        let mut units = demux.push(&stream);
        units.extend(demux.flush());
        let ticks = |t: u64| ts::ticks_to_duration(t);
        let first = units.iter().filter_map(|u| u.pts).min().unwrap();
        let mut out = Vec::new();
        for u in units {
            let codec = ts::codec_for_stream_type(u.stream_type).unwrap();
            let pts = u.pts.unwrap();
            let time = ticks(pts - first);
            if codec.is_video() {
                out.push(EncodedPacket {
                    track: TrackId::VIDEO,
                    codec,
                    pts: time,
                    dts: time,
                    duration: Duration::from_millis(33),
                    keyframe: bitstream::is_keyframe(codec, &u.data),
                    data: u.data.into(),
                });
                continue;
            }
            let mut split = bitstream::AdtsSplitter::default();
            split.push(&u.data);
            let mut n = 0;
            while let Some((_, frame)) = split.next_frame() {
                let pts = time + bitstream::AAC_FRAME * n;
                n += 1;
                out.push(EncodedPacket {
                    track: TrackId::GAME_AUDIO,
                    codec,
                    pts,
                    dts: pts,
                    duration: bitstream::AAC_FRAME,
                    keyframe: true,
                    data: frame.into(),
                });
            }
        }
        out.sort_by_key(|p| p.dts);
        out
    }

    struct Made {
        clips: Vec<Clip>,
        result: Result<()>,
        dir: tempfile::TempDir,
    }

    fn record(ffmpeg: &Ffmpeg, tracks: Vec<TrackId>, packets: Vec<EncodedPacket>) -> Made {
        record_with(ffmpeg, tracks, MuxOptions::default(), packets)
    }

    fn record_with(
        ffmpeg: &Ffmpeg,
        tracks: Vec<TrackId>,
        options: MuxOptions,
        packets: Vec<EncodedPacket>,
    ) -> Made {
        let dir = tempfile::tempdir().unwrap();
        let clips = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel(packets.len().max(1));
        for p in packets {
            tx.try_send(p).unwrap();
        }
        drop(tx);
        let (list, folder) = (Arc::clone(&clips), dir.path().to_path_buf());
        let mut n = 0;
        let result = FfmpegRecorder::new(ffmpeg.clone()).record(
            RecordingRequest {
                tracks,
                options,
                next_file: Box::new(move |_| {
                    n += 1;
                    Ok(folder.join(format!("{n}.mp4")))
                }),
                finished: Arc::new(move |c| list.lock().unwrap().push(c)),
                bytes: Arc::new(AtomicU64::new(0)),
            },
            rx,
        );
        let mut clips = std::mem::take(&mut *clips.lock().unwrap());
        clips.sort_by(|a, b| a.path.cmp(&b.path));
        Made { clips, result, dir }
    }

    fn ffmpeg() -> Option<Ffmpeg> {
        Ffmpeg::locate(None)
            .inspect_err(|e| eprintln!("skipping: {e}"))
            .ok()
    }

    /// (track length, number of samples) for picture and sound.
    fn streams(ffmpeg: &Ffmpeg, path: &Path) -> Vec<(f64, u32)> {
        let out = crate::ffmpeg::command_for(&ffmpeg.ffprobe().unwrap())
            .args(["-v", "error", "-show_entries", "stream=duration,nb_frames"])
            .args(["-of", "csv=p=0"])
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let (a, b) = l.trim().split_once(',')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            })
            .collect()
    }

    fn decodes(ffmpeg: &Ffmpeg, path: &Path) {
        let args = ["-v", "error", "-xerror", "-i", path.to_str().unwrap()];
        let out = ffmpeg
            .command()
            .args(args)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && text.trim().is_empty(), "{text}");
    }

    #[test]
    fn a_pause_keeps_one_file_and_the_sync() {
        let Some(ffmpeg) = ffmpeg() else { return };
        // The source comes back after seven seconds.
        let mut all = packets(&ffmpeg, "320x180", 3, Duration::from_secs(100));
        all.extend(packets(&ffmpeg, "320x180", 3, Duration::from_secs(110)));
        let made = record(&ffmpeg, vec![TrackId::GAME_AUDIO], all);
        made.result.unwrap();
        let [clip] = made.clips.as_slice() else {
            panic!("{:?}", made.clips)
        };
        assert!((clip.duration.as_secs_f64() - 13.0).abs() < 0.1);
        decodes(&ffmpeg, &clip.path);
        let s = streams(&ffmpeg, &clip.path);
        assert!(
            (s[0].0 - 13.0).abs() < 0.1 && (s[1].0 - 13.0).abs() < 0.1,
            "{s:?}"
        );
        // The hole in the sound is filled with frames, not with a longer one.
        assert!(
            (f64::from(s[1].1) * 1024.0 / 48_000.0 - 13.0).abs() < 0.1,
            "{s:?}"
        );
        assert_eq!(s[0].1, 180);
    }

    #[test]
    fn sound_that_comes_late_starts_one_new_file_not_many() {
        let Some(ffmpeg) = ffmpeg() else { return };
        // The processor is busy: every sound comes 12 seconds after its picture.
        let mut all = packets(&ffmpeg, "320x180", 25, Duration::from_secs(5));
        let late =
            |p: &EncodedPacket| p.pts + Duration::from_secs(12) * u32::from(!p.codec.is_video());
        all.sort_by_key(late);
        let made = record(&ffmpeg, vec![TrackId::GAME_AUDIO], all);
        made.result.unwrap();
        let sound = |c: &Clip| inspect(&ffmpeg, &c.path).unwrap().audio_tracks;
        assert_eq!(made.clips.iter().map(sound).collect::<Vec<_>>(), [0, 1]);

        // Two tracks, one later than the other: still one new file.
        let mut all = packets(&ffmpeg, "320x180", 30, Duration::from_secs(5));
        let mut second: Vec<_> = all
            .iter()
            .filter(|p| !p.codec.is_video())
            .cloned()
            .collect();
        second
            .iter_mut()
            .for_each(|p| p.track = TrackId::MICROPHONE);
        all.extend(second);
        let late = |p: &EncodedPacket| match p.track {
            TrackId::VIDEO => p.pts,
            TrackId::GAME_AUDIO => p.pts + Duration::from_secs(12),
            _ => p.pts + Duration::from_secs(16),
        };
        all.sort_by_key(late);
        let tracks = vec![TrackId::GAME_AUDIO, TrackId::MICROPHONE];
        let made = record(&ffmpeg, tracks, all);
        made.result.unwrap();
        assert_eq!(made.clips.iter().map(sound).collect::<Vec<_>>(), [0, 2]);
    }

    #[test]
    fn sound_that_begins_late_does_not_cost_the_recording() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let mut all = packets(&ffmpeg, "320x180", 9, Duration::from_secs(5));
        all.retain(|p| p.codec.is_video() || p.pts > Duration::from_secs(11));
        enlarge(&mut all);
        let made = record(&ffmpeg, vec![TrackId::GAME_AUDIO], all);
        made.result.unwrap();
        assert_eq!(made.clips.len(), 1);
        let info = inspect(&ffmpeg, &made.clips[0].path).unwrap();
        assert_eq!((info.audio_tracks, info.duration_ms / 1000), (1, 9));
    }

    #[test]
    fn a_screen_that_stands_still_stays_in_one_file() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let at = Duration::from_secs(5);
        let mut all = packets(&ffmpeg, "320x180", 80, at);
        // One picture, another after 70 seconds, and nothing new until the end.
        let first = all.iter().find(|p| p.codec.is_video()).unwrap().pts;
        let shown = [first, first + Duration::from_secs(70)];
        all.retain(|p| {
            !p.codec.is_video() || shown.iter().any(|s| s.abs_diff(p.pts).as_millis() < 10)
        });
        let options = MuxOptions {
            held_fps: Some(60),
            ..MuxOptions::default()
        };
        let made = record_with(&ffmpeg, vec![TrackId::GAME_AUDIO], options, all);
        made.result.unwrap();
        let [clip] = made.clips.as_slice() else {
            panic!("{:?}", made.clips)
        };
        assert!((clip.duration.as_secs_f64() - 80.0).abs() < 0.2);
        let info = inspect(&ffmpeg, &clip.path).unwrap();
        assert!(info.held && info.audio_tracks == 1);
        assert!(info.duration_ms.abs_diff(80_000) < 200, "{info:?}");
        decodes(&ffmpeg, &clip.path);
    }

    #[test]
    fn a_night_of_sleep_starts_a_new_file() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let morning = Duration::from_secs(8 * 3600);
        let mut all = packets(&ffmpeg, "320x180", 2, Duration::from_secs(5));
        let after = packets(&ffmpeg, "320x180", 3, morning);
        // Sound and pictures that need an older one come first.
        let sound = after.iter().find(|p| !p.codec.is_video()).unwrap();
        all.push(sound.clone());
        let second = morning + Duration::from_millis(900);
        all.extend(after.into_iter().filter(|p| p.pts > second));
        let made = record(&ffmpeg, vec![TrackId::GAME_AUDIO], all);
        made.result.unwrap();
        let lengths: Vec<u64> = made
            .clips
            .iter()
            .map(|c| c.duration.as_millis() as u64 + 1)
            .collect();
        assert_eq!(
            lengths.iter().map(|ms| ms / 1000).collect::<Vec<_>>(),
            [2, 2],
            "{:?}",
            made.clips
        );
        made.clips.iter().for_each(|c| decodes(&ffmpeg, &c.path));
    }

    #[test]
    fn another_picture_format_starts_a_new_file() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let at = Duration::from_secs;
        let mut all = packets(&ffmpeg, "320x180", 3, at(5));
        // A splash screen for a moment, then the game.
        all.extend(
            packets(&ffmpeg, "160x120", 1, at(8))
                .into_iter()
                .filter(|p| p.pts < Duration::from_millis(8500)),
        );
        all.extend(packets(&ffmpeg, "640x360", 2, at(9)));
        let made = record(&ffmpeg, vec![TrackId::GAME_AUDIO], all);
        made.result.unwrap();
        let sizes: Vec<_> = made
            .clips
            .iter()
            .map(|c| {
                decodes(&ffmpeg, &c.path);
                let info = inspect(&ffmpeg, &c.path).unwrap();
                (info.width, info.duration_ms / 500, info.audio_tracks)
            })
            .collect();
        assert_eq!(sizes, [(320, 6, 1), (640, 4, 1)]);
        assert_eq!(std::fs::read_dir(made.dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_silent_track_does_not_hold_up_the_file() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let all = packets(&ffmpeg, "320x180", 5, Duration::ZERO);
        let tracks = vec![TrackId::GAME_AUDIO, TrackId::MICROPHONE];
        let made = record(&ffmpeg, tracks, all);
        made.result.unwrap();
        assert_eq!(made.clips[0].tracks, [TrackId::VIDEO, TrackId::GAME_AUDIO]);
        assert_eq!(streams(&ffmpeg, &made.clips[0].path).len(), 2);
    }

    #[test]
    fn a_killed_writer_leaves_a_file_that_can_be_repaired() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let recorder = FfmpegRecorder::new(ffmpeg.clone());
        let all = packets(&ffmpeg, "320x180", 8, Duration::from_secs(3));
        let tracks = vec![
            (TrackId::VIDEO, Codec::H264),
            (TrackId::GAME_AUDIO, Codec::Aac),
        ];
        let first = all.iter().find(|p| p.codec.is_video()).unwrap();
        let options = MuxOptions::default();
        let mut part = Part::open(
            &ffmpeg,
            recorder.movflags(),
            tracks,
            first,
            &all,
            path.clone(),
            &options,
        )
        .unwrap();
        all.iter().for_each(|p| part.write(p).unwrap());
        // Wait until most of it is on the disk, then pull the plug.
        for _ in 0..100 {
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        part.child.kill().unwrap();
        part.child.wait().unwrap();
        let before = inspect(&ffmpeg, &path).unwrap().duration_ms;
        assert!(before > 2000, "{before} ms");
        let clip = recorder.repair(&path, &TrackNames::default()).unwrap();
        assert_eq!(clip.tracks.len(), 2);
        assert!(clip.duration.as_millis() as u64 + 200 > before);
        decodes(&ffmpeg, &path);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// Twelve tracks as the encoder gives them. Three are heard: Chrome from the start, the game
    /// from the third second, the microphone all the time.
    pub(crate) fn with_programs(ffmpeg: &Ffmpeg, seconds: u32) -> (Vec<EncodedPacket>, TrackNames) {
        let at = Duration::from_secs(5);
        let mut all = packets(ffmpeg, "320x180", seconds, at);
        let sound: Vec<_> = all
            .iter()
            .filter(|p| !p.codec.is_video())
            .cloned()
            .collect();
        all.retain(|p| p.codec.is_video());
        for p in sound {
            let sound = p.data.bytes().unwrap();
            let quiet: Arc<[u8]> = bitstream::silence(&sound).unwrap().into();
            for n in 0..12 {
                let heard = n == 0 || (n == 5 && p.pts >= at + Duration::from_secs(3));
                all.push(EncodedPacket {
                    track: TrackId::program(n),
                    data: if heard {
                        p.data.clone()
                    } else {
                        Arc::clone(&quiet).into()
                    },
                    ..p.clone()
                });
            }
            all.push(EncodedPacket {
                track: TrackId::MICROPHONE,
                ..p
            });
        }
        all.sort_by_key(|p| p.dts);
        let names = TrackNames::default();
        for (n, category, name, file) in [
            (0, Category::Browser, "Google Chrome", "chrome.exe"),
            (5, Category::Game, "Wiedźmin: Dziki Gon", "witcher3.exe"),
        ] {
            let program = Program::new(category, name, file);
            names.set(
                n,
                Heard {
                    program,
                    path: None,
                },
            );
        }
        (all, names)
    }

    /// As the engine gives them.
    pub(crate) fn options(programs: TrackNames) -> MuxOptions {
        MuxOptions {
            track_titles: vec![(TrackId::MICROPHONE, Sound::Microphone.title().into())],
            programs,
            ..Default::default()
        }
    }

    fn slots() -> Vec<TrackId> {
        (0..12)
            .map(TrackId::program)
            .chain([TrackId::MICROPHONE])
            .collect()
    }

    /// The game goes first and nothing silent stays.
    fn has_the_right_tracks(ffmpeg: &Ffmpeg, clip: &Clip) {
        let files: Vec<&str> = clip.programs.iter().map(|p| p.file.as_str()).collect();
        assert_eq!(files, ["witcher3.exe", "chrome.exe"]);
        assert_eq!(clip.programs[0].name, "Wiedźmin: Dziki Gon");
        let (game, chrome) = (TrackId::program(0), TrackId::program(1));
        assert_eq!(
            clip.tracks,
            [TrackId::VIDEO, game, chrome, TrackId::MICROPHONE]
        );
        let info = inspect(ffmpeg, &clip.path).unwrap();
        assert_eq!(
            (&info.tracks(), &info.programs),
            (&clip.tracks, &clip.programs)
        );
        decodes(ffmpeg, &clip.path);
        // The game is silent for three seconds, so its sound begins there.
        for (track, begins) in [(0, 3.0), (1, 0.0), (2, 0.0)] {
            let args = [
                "-loglevel",
                "error",
                "-i",
                clip.path.to_str().unwrap(),
                "-map",
            ];
            let map = format!("0:a:{track}");
            let raw = ffmpeg
                .run(
                    args.into_iter()
                        .chain([map.as_str(), "-f", "f32le", "-ac", "1", "-"]),
                )
                .unwrap();
            let samples = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b));
            let first = samples.clone().position(|s| s.abs() > 0.03).unwrap() as f32 / 48_000.0;
            assert!((first - begins).abs() < 0.08, "{track}: {first}");
        }
    }

    #[test]
    fn a_recording_keeps_the_programs_that_were_heard() {
        let Some(ffmpeg) = ffmpeg() else { return };
        for hybrid in [true, false] {
            let (all, names) = with_programs(&ffmpeg, 6);
            let dir = tempfile::tempdir().unwrap();
            let made = Arc::new(Mutex::new(Vec::new()));
            let (tx, rx) = mpsc::channel(all.len());
            all.into_iter().for_each(|p| tx.try_send(p).unwrap());
            drop(tx);
            let recorder = FfmpegRecorder::new(ffmpeg.clone());
            if !hybrid {
                recorder.hybrid.set(false).unwrap();
            }
            let (list, path) = (Arc::clone(&made), dir.path().join("a.mp4"));
            let request = RecordingRequest {
                tracks: slots(),
                options: options(names),
                next_file: Box::new(move |_| Ok(path.clone())),
                finished: Arc::new(move |c| list.lock().unwrap().push(c)),
                bytes: Arc::default(),
            };
            recorder.record(request, rx).unwrap();
            let made = made.lock().unwrap();
            let [clip] = made.as_slice() else {
                panic!("{made:?}")
            };
            assert!((clip.duration.as_secs_f32() - 6.0).abs() < 0.1);
            has_the_right_tracks(&ffmpeg, clip);
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
            // Once more changes nothing.
            mp4::tidy(&clip.path, &TrackNames::default())
                .unwrap()
                .unwrap();
            has_the_right_tracks(&ffmpeg, clip);
        }
    }

    #[test]
    fn a_killed_recording_gets_its_programs_back() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let recorder = FfmpegRecorder::new(ffmpeg.clone());
        let (all, names) = with_programs(&ffmpeg, 12);
        let mut waiting = Waiting::new(slots());
        all.iter().cloned().for_each(|p| waiting.push(p));
        let first = waiting.key().unwrap();
        let options = options(names.clone());
        let layout = waiting.layout(&names);
        let flags = recorder.movflags();
        let mut part =
            Part::open(&ffmpeg, flags, layout, first, &all, path.clone(), &options).unwrap();
        all.iter().for_each(|p| part.write(p).unwrap());
        for _ in 0..100 {
            if inspect(&ffmpeg, &path).is_ok_and(|i| i.duration_ms > 6_000) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        part.child.kill().unwrap();
        part.child.wait().unwrap();
        let clip = recorder.repair(&path, &names).unwrap();
        assert!(
            clip.duration > Duration::from_secs(5),
            "{:?}",
            clip.duration
        );
        has_the_right_tracks(&ffmpeg, &clip);
    }

    #[test]
    fn a_failed_write_is_reported() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let all = packets(&ffmpeg, "320x180", 2, Duration::ZERO);
        let (tx, rx) = mpsc::channel(all.len());
        all.into_iter().for_each(|p| tx.try_send(p).unwrap());
        drop(tx);
        let request = RecordingRequest {
            tracks: vec![TrackId::GAME_AUDIO],
            options: MuxOptions::default(),
            next_file: Box::new(|_| Ok("/no such folder/x/a.mp4".into())),
            finished: Arc::new(|c| panic!("{c:?}")),
            bytes: Arc::default(),
        };
        let e = FfmpegRecorder::new(ffmpeg)
            .record(request, rx)
            .unwrap_err()
            .to_string();
        assert!(e.contains("No such file"), "{e}");
    }

    /// Hours of a recording in a minute. `MEDALCRAFT_TEST_LONG` chooses one kind of it, so that
    /// all of them can run at once; `MEDALCRAFT_TEST_HOURS` its length and `MEDALCRAFT_TEST_DIR`
    /// the folder for the file.
    #[test]
    #[ignore = "writes long files"]
    fn hours_fit_in_one_file() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let set = |name: &str| std::env::var(name).ok();
        let hours = set("MEDALCRAFT_TEST_HOURS").map_or(3.0, |h| h.parse::<f64>().unwrap());
        let chosen = set("MEDALCRAFT_TEST_LONG");
        for kind in ["plain", "large", "programs", "mix", "av1", "still"] {
            if chosen.as_deref().is_none_or(|c| c == kind) {
                long_recording(&ffmpeg, kind, hours);
            }
        }
    }

    fn long_recording(ffmpeg: &Ffmpeg, kind: &str, hours: f64) {
        const PIECE: u32 = 10;
        let mut how = MuxOptions::default();
        let mut tracks = vec![TrackId::GAME_AUDIO];
        let mut piece = match kind {
            "av1" => packets_of(ffmpeg, "libsvtav1 -preset 12", "320x180", PIECE),
            "programs" => {
                let (all, names) = with_programs(ffmpeg, PIECE);
                (how, tracks) = (options(names), slots());
                all
            }
            _ => packets(ffmpeg, "320x180", PIECE, Duration::ZERO),
        };
        match kind {
            "large" => enlarge(&mut piece),
            "mix" => {
                let game = piece.iter().filter(|p| !p.codec.is_video());
                let voice = game.cloned().map(|p| EncodedPacket {
                    track: TrackId::MICROPHONE,
                    ..p
                });
                let voice: Vec<_> = voice.collect();
                piece.extend(voice);
                piece.sort_by_key(|p| p.dts);
                tracks.push(TrackId::MICROPHONE);
                how.mix_audio = true;
            }
            "still" => {
                piece.retain(|p| !p.codec.is_video() || p.keyframe);
                how.held_fps = Some(60);
            }
            _ => {}
        }
        let turns = (hours * 3600.0 / f64::from(PIECE)) as u32;
        let dir = match std::env::var_os("MEDALCRAFT_TEST_DIR") {
            Some(folder) => tempfile::tempdir_in(folder),
            None => tempfile::tempdir(),
        }
        .unwrap();
        let clips = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel(4096);
        let feeder = std::thread::spawn(move || {
            for turn in 0..turns {
                let later = Duration::from_secs(u64::from(PIECE)) * turn;
                for p in &piece {
                    let mut p = p.clone();
                    (p.pts, p.dts) = (p.pts + later, p.dts + later);
                    if tx.blocking_send(p).is_err() {
                        return Some(later);
                    }
                }
            }
            None
        });
        let (list, folder) = (Arc::clone(&clips), dir.path().to_path_buf());
        let mut n = 0;
        let result = FfmpegRecorder::new(ffmpeg.clone()).record(
            RecordingRequest {
                tracks,
                options: how,
                next_file: Box::new(move |_| {
                    n += 1;
                    Ok(folder.join(format!("{n}.mp4")))
                }),
                finished: Arc::new(move |c| list.lock().unwrap().push(c)),
                bytes: Arc::default(),
            },
            rx,
        );
        let stopped = feeder.join().unwrap();
        assert!(result.is_ok(), "{kind}: {result:?} at {stopped:?}");
        let clips = clips.lock().unwrap();
        let [clip] = clips.as_slice() else {
            panic!("{kind}: {clips:?}")
        };
        let whole = f64::from(turns * PIECE);
        let written = inspect(ffmpeg, &clip.path).unwrap().duration_ms as f64 / 1000.0;
        for length in [clip.duration.as_secs_f64(), written] {
            assert!(
                (length - whole).abs() < 2.0,
                "{kind}: {length} s of {whole}"
            );
        }
    }
}
