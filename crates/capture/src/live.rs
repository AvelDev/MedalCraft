//! Live streaming next to the recording, from the same encoded packets, so the picture is
//! captured once and nothing that happens here reaches the buffer or a file.
//!
//! One FFmpeg process mixes the chosen tracks of sound. The picture goes through it as it is
//! when it fits the stream; otherwise the same process decodes, scales and encodes it again.
//! What it makes goes to every destination, see `uplink`.
use crate::{
    bitstream::{self, AAC_FRAME, AdtsSplitter},
    encoder::{VAAPI_DEVICE, encoder_name},
    ffmpeg::{Ffmpeg, StderrTail},
    pipe::{self, PipeMuxer},
    rtmp,
    ts::{self, TimestampUnwrapper, demux::TsDemuxer, mux::MuxPacket},
    uplink::{Place, Uplink},
};
use medalcraft_core::{
    Error, Result,
    live::{
        KEYFRAMES, LiveLink, LiveLinkStatus, LiveService, LiveSettings, LiveSounds, LiveSource,
        LiveStatus, LiveStream, LiveStreamer, SOUND_BITRATE,
    },
    media::{Codec, EncodedPacket, TrackId},
    video::EncoderBackend,
};
use rustls::ClientConfig;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Packets on the way to the mixer; a few seconds with a track for every program.
const QUEUE: usize = 4096;
/// A process that takes nothing for this long hangs.
const STUCK: Duration = Duration::from_secs(10);
/// Sound that is later than this is replaced by silence, because the mixer waits for all.
const LATE: Duration = Duration::from_millis(1500);
/// Before the first picture, so that no time of the pipe is negative.
const START: Duration = Duration::from_secs(1);
/// Between two tries to start the mixer.
const PAUSES: [u64; 4] = [1, 3, 10, 30];
const GOODBYE: Duration = Duration::from_secs(3);

/// Gives the key of a destination, from the keyring.
pub type KeyReader = Arc<dyn Fn(LiveService) -> Result<Option<String>> + Send + Sync>;

pub struct FfmpegLiveStreamer {
    ffmpeg: Ffmpeg,
    keys: KeyReader,
    trust: Arc<ClientConfig>,
}

impl FfmpegLiveStreamer {
    pub fn new(ffmpeg: Ffmpeg, keys: KeyReader) -> Self {
        Self {
            ffmpeg,
            keys,
            trust: rtmp::trust(),
        }
    }
}

impl LiveStreamer for FfmpegLiveStreamer {
    fn start(&self, settings: &LiveSettings) -> Result<Box<dyn LiveStream>> {
        settings.validate()?;
        let (mut places, mut missing) = (Vec::new(), Vec::new());
        for service in settings.enabled() {
            let address = settings.address(service)?;
            let key = match address.takes_a_key() {
                true => (self.keys)(service)?.filter(|k| !k.trim().is_empty()),
                false => Some(String::new()),
            };
            match key {
                Some(key) => places.push(Place {
                    service,
                    address,
                    key: key.trim().to_owned(),
                }),
                None => missing.push(service),
            }
        }
        if places.is_empty() {
            return Err(Error::config(match missing.is_empty() {
                true => "no destination of the stream is chosen",
                false => "the stream key is missing",
            }));
        }
        let mut links = Vec::new();
        for place in places {
            links.push(Uplink::start(place, settings, &self.ffmpeg, &self.trust)?);
        }
        let shared = Arc::new(Shared {
            links,
            state: Mutex::default(),
            child: Mutex::new(None),
            ended: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let worker = Worker {
            ffmpeg: self.ffmpeg.clone(),
            settings: settings.clone(),
            sounds: settings.sounds,
            shared: Arc::clone(&shared),
            source: None,
            mixer: None,
            heads: BTreeMap::new(),
            way: 0,
            failures: 0,
            retry_at: Instant::now(),
        };
        let worker = std::thread::Builder::new()
            .name("live-mixer".into())
            .spawn(move || worker.run(rx))?;
        Ok(Box::new(Running {
            tx: Some(tx),
            source: None,
            shared,
            missing,
            worker: Some(worker),
            skipping: true,
            dropped: 0,
            full_since: None,
        }))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct State {
    problem: Option<String>,
    as_recorded: bool,
    /// The newest that went to the destinations: picture and sound. A mixer that starts again
    /// must not go back in time.
    last: [Duration; 2],
}

struct Shared {
    links: Vec<Arc<Uplink>>,
    state: Mutex<State>,
    /// The mixer, to end it from outside when it hangs.
    child: Mutex<Option<Child>>,
    ended: AtomicBool,
}

impl Shared {
    fn kill(&self) {
        if let Some(child) = &mut *lock(&self.child) {
            let _ = child.kill();
        }
    }
}

enum Feed {
    Source(Box<LiveSource>),
    Sounds(LiveSounds),
    Packet(EncodedPacket),
}

struct Running {
    /// `None` at the end.
    tx: Option<mpsc::SyncSender<Feed>>,
    /// Goes before the next picture; the queue was full.
    source: Option<LiveSource>,
    shared: Arc<Shared>,
    missing: Vec<LiveService>,
    worker: Option<JoinHandle<()>>,
    /// The next picture has to be a key frame.
    skipping: bool,
    dropped: u64,
    full_since: Option<Instant>,
}

impl Running {
    fn give(&mut self, feed: Feed) -> bool {
        let sent = self.tx.as_ref().map(|tx| tx.try_send(feed));
        if let Some(Err(mpsc::TrySendError::Full(_))) = sent {
            let since = *self.full_since.get_or_insert_with(Instant::now);
            if since.elapsed() > STUCK {
                tracing::warn!("live: the mixer hangs, so it is ended");
                self.shared.kill();
                self.full_since = None;
            }
            return false;
        }
        self.full_since = None;
        true
    }
}

impl LiveStream for Running {
    fn source(&mut self, source: LiveSource) {
        self.skipping = true;
        self.source = Some(source);
    }

    fn push(&mut self, packet: &EncodedPacket) {
        let video = packet.codec.is_video();
        if self.skipping && !(video && packet.keyframe) {
            self.dropped += u64::from(video && self.full_since.is_some());
            return;
        }
        if let Some(source) = self.source.clone() {
            if !self.give(Feed::Source(Box::new(source))) {
                return;
            }
            self.source = None;
        }
        let fits = self.give(Feed::Packet(packet.clone()));
        self.dropped += u64::from(video && !fits);
        self.skipping = !fits;
    }

    fn sounds(&mut self, sounds: LiveSounds) {
        self.give(Feed::Sounds(sounds));
    }

    fn status(&self) -> LiveStatus {
        let missing = self.missing.iter().map(|service| LiveLinkStatus {
            service: *service,
            link: LiveLink::Ready,
            dropped: 0,
            kbps: 0,
            problem: Some("the stream key is missing".into()),
        });
        let links = self.shared.links.iter().map(|l| l.status());
        let mut links: Vec<_> = links.chain(missing).collect();
        links.sort_by_key(|l| l.service);
        let state = lock(&self.shared.state);
        LiveStatus {
            as_recorded: state.as_recorded,
            problem: state.problem.clone(),
            dropped: self.dropped,
            links,
            ..LiveStatus::default()
        }
    }

    fn stop(mut self: Box<Self>) {
        self.end();
    }
}

impl Running {
    fn end(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.tx = None;
        self.shared.ended.store(true, Ordering::Release);
        // What is still in the pipes is not worth waiting for.
        self.shared.links.iter().for_each(|l| l.end());
        self.shared.kill();
        let _ = worker.join();
        let until = Instant::now() + GOODBYE;
        self.shared.links.iter().for_each(|l| l.wait(until));
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// Feeds the mixer and starts it again when it is needed.
struct Worker {
    ffmpeg: Ffmpeg,
    settings: LiveSettings,
    sounds: LiveSounds,
    shared: Arc<Shared>,
    source: Option<LiveSource>,
    mixer: Option<Mixer>,
    /// The last frame of every track of sound, which says what kind of sound it is.
    heads: BTreeMap<TrackId, EncodedPacket>,
    /// Place in `ways`: the best one that works here.
    way: usize,
    failures: usize,
    retry_at: Instant,
}

impl Worker {
    fn run(mut self, feeds: mpsc::Receiver<Feed>) {
        for feed in feeds {
            match feed {
                Feed::Source(source) => {
                    self.close();
                    let known = |t: &TrackId| source.tracks.contains(t);
                    self.heads.retain(|t, _| known(t));
                    self.source = Some(*source);
                }
                Feed::Sounds(sounds) => self.sounds = sounds,
                Feed::Packet(packet) => self.take(packet),
            }
        }
        self.close();
    }

    fn take(&mut self, packet: EncodedPacket) {
        if self.shared.ended.load(Ordering::Acquire) {
            return;
        }
        let Some(source) = &self.source else { return };
        if packet.codec.is_video() && packet.keyframe {
            let sets = bitstream::parameter_sets(packet.codec, packet.data.fresh());
            let other = |m: &Mixer| !sets.is_empty() && sets != m.sets;
            if self.mixer.as_ref().is_some_and(other) {
                tracing::info!("live: the picture has another format");
                self.close();
            }
            if self.mixer.is_none() && !sets.is_empty() && Instant::now() >= self.retry_at {
                self.open(&packet, sets);
            }
        } else if !packet.codec.is_video() {
            // An unknown track would not have a place in the pipe.
            if !source.tracks.contains(&packet.track) {
                return;
            }
            self.heads.insert(packet.track, packet.clone());
        }
        let (Some(mixer), Some(source)) = (&mut self.mixer, &self.source) else {
            return;
        };
        if let Err(e) = mixer.write(&packet, &self.sounds, source) {
            self.failed(&e);
        }
    }

    fn open(&mut self, first: &EncodedPacket, sets: Vec<u8>) {
        let Some(source) = &self.source else { return };
        let as_recorded = fits(source, &self.settings, first);
        let begin = Begin {
            ffmpeg: &self.ffmpeg,
            settings: &self.settings,
            source,
            first,
            sets,
            heads: &self.heads,
            way: (!as_recorded).then(|| ways(source.encoder)[self.way]),
        };
        match Mixer::start(begin, &self.shared) {
            Ok(mixer) => {
                tracing::info!(as_recorded, way = self.way, "live: the mixer started");
                lock(&self.shared.state).as_recorded = as_recorded;
                self.mixer = Some(mixer);
            }
            Err(e) => self.failed(&e),
        }
    }

    fn close(&mut self) {
        if let Some(mixer) = self.mixer.take() {
            mixer.finish(&self.shared);
        }
    }

    fn failed(&mut self, error: &Error) {
        let (made, why) = match self.mixer.take() {
            Some(m) => (m.made.load(Ordering::Relaxed), m.finish(&self.shared)),
            None => (false, None),
        };
        let why = why.unwrap_or_else(|| error.to_string());
        let last = self
            .source
            .as_ref()
            .is_none_or(|s| self.way + 1 >= ways(s.encoder).len());
        tracing::warn!(problem = %why, made, "live: the mixer ended");
        if made {
            self.failures = 0;
        } else if !last {
            // At once in the next way; it may be a graphics card that cannot do all of it.
            self.way += 1;
            return;
        }
        let pause = PAUSES[self.failures.min(PAUSES.len() - 1)];
        self.failures += 1;
        self.retry_at = Instant::now() + Duration::from_secs(pause);
        lock(&self.shared.state).problem = Some(why);
    }
}

/// The recorded picture may go out as it is. It costs almost nothing.
fn fits(source: &LiveSource, settings: &LiveSettings, first: &EncodedPacket) -> bool {
    let e = &source.video.encoder;
    e.codec == Codec::H264
        && source.video.fps == settings.fps
        && !source.video.sparse
        && e.keyframe_interval <= KEYFRAMES
        // The recording may take half as much again for a moment.
        && u64::from(e.bitrate) * 3 / 2 <= u64::from(settings.bitrate)
        && bitstream::h264_size(first.data.fresh()) == Some((settings.width, settings.height))
}

/// How the recorded picture is decoded and scaled before it is encoded again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// It never leaves the graphics card.
    Cuda,
    /// Only decoded there.
    Helped,
    Processor,
}

fn ways(backend: EncoderBackend) -> &'static [Way] {
    match backend {
        EncoderBackend::Nvenc => &[Way::Cuda, Way::Helped, Way::Processor],
        EncoderBackend::Software => &[Way::Processor],
        _ => &[Way::Helped, Way::Processor],
    }
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split_whitespace().map(String::from)
}

/// The filters between the recorded picture and the encoder. A second screen or a camera
/// would be another input, laid over the picture here.
fn picture(settings: &LiveSettings, fps: u32, backend: EncoderBackend, way: Way) -> String {
    let (w, h) = (settings.width, settings.height);
    let fit = "force_original_aspect_ratio=decrease:force_divisible_by=2";
    if way == Way::Cuda {
        return format!(
            "[0:v:0]fps={fps},scale_cuda={w}:{h}:{fit}:format=nv12,pad_cuda={w}:{h}:-1:-1[v]"
        );
    }
    let format = match backend {
        EncoderBackend::Software => "format=yuv420p",
        EncoderBackend::Vaapi => "format=nv12,hwupload",
        _ => "format=nv12",
    };
    format!("[0:v:0]fps={fps},scale={w}:{h}:{fit},pad={w}:{h}:-1:-1,{format}[v]")
}

/// All tracks as one, each in its own time.
fn sound(tracks: usize) -> String {
    let first = START.as_secs() * 48_000;
    let one = format!(
        "aresample=48000:async=1:first_pts={first},aformat=sample_fmts=fltp:channel_layouts=stereo"
    );
    let each: String = (0..tracks)
        .map(|i| format!("[0:a:{i}]{one}[a{i}];"))
        .collect();
    let inputs: String = (0..tracks).map(|i| format!("[a{i}]")).collect();
    format!(
        "{each}{inputs}amix=inputs={tracks}:duration=longest:normalize=0,\
         alimiter=limit=0.95:level=false[a]"
    )
}

/// A constant bitrate, as the services want it.
fn encoder(settings: &LiveSettings, fps: u32, backend: EncoderBackend) -> Result<Vec<String>> {
    let name = encoder_name(backend, Codec::H264)
        .ok_or_else(|| Error::unsupported("H.264 on this encoder"))?;
    let own = match backend {
        EncoderBackend::Nvenc => "-preset p4 -tune hq -rc cbr -forced-idr 1",
        EncoderBackend::Amf => "-usage transcoding -quality balanced -rc cbr -forced_idr 1",
        EncoderBackend::QuickSync => "-preset medium -look_ahead 0 -forced_idr 1",
        EncoderBackend::Vaapi => "-rc_mode CBR",
        EncoderBackend::MediaFoundation => "-hw_encoding 1 -rate_control cbr",
        EncoderBackend::Software => {
            "-preset veryfast -tune zerolatency -forced-idr 1 -x264-params scenecut=0:nal-hrd=cbr"
        }
    };
    let every = KEYFRAMES.as_secs();
    let (rate, gop) = (settings.bitrate, u64::from(fps) * every);
    let mut args: Vec<String> = words(&format!("-c:v {name} {own}")).collect();
    args.extend(words(&format!(
        "-b:v {rate} -maxrate {rate} -bufsize {} -bf 0 -g {gop} -force_key_frames",
        u64::from(rate) * 2
    )));
    args.push(format!(
        "expr:isnan(prev_forced_t)+gte(t,prev_forced_t+{every})"
    ));
    Ok(args)
}

struct Begin<'a> {
    ffmpeg: &'a Ffmpeg,
    settings: &'a LiveSettings,
    source: &'a LiveSource,
    first: &'a EncodedPacket,
    sets: Vec<u8>,
    heads: &'a BTreeMap<TrackId, EncodedPacket>,
    /// `None` = the picture goes out as it is.
    way: Option<Way>,
}

fn mixer_args(b: &Begin<'_>, tracks: usize) -> Result<Vec<String>> {
    let backend = b.source.encoder;
    let mut args: Vec<String> = words("-loglevel error -nostdin -nostats -copyts").collect();
    let mut graph = sound(tracks);
    let mut video = vec![
        "-map".to_owned(),
        "0:v:0".into(),
        "-c:v".into(),
        "copy".into(),
    ];
    if let Some(way) = b.way {
        if backend == EncoderBackend::Vaapi {
            args.extend(["-vaapi_device".into(), VAAPI_DEVICE.into()]);
        }
        args.extend(words(match way {
            Way::Cuda => "-hwaccel cuda -hwaccel_output_format cuda",
            Way::Helped if cfg!(windows) => "-hwaccel d3d11va",
            Way::Helped => "-hwaccel vaapi",
            Way::Processor => "",
        }));
        let fps = b.settings.fps.min(b.source.video.fps.max(1));
        graph = format!("{};{graph}", picture(b.settings, fps, backend, way));
        video = vec!["-map".to_owned(), "[v]".into()];
        video.extend(encoder(b.settings, fps, backend)?);
    }
    let (format, _) = pipe::formats(b.first.codec);
    args.extend(words(&format!(
        "-probesize 10M -analyzeduration 500000 -f {format} -i pipe:0 -filter_complex"
    )));
    args.push(graph);
    args.extend(video);
    args.extend(words(&format!(
        "-map [a] -c:a aac -b:a {SOUND_BITRATE} -ar 48000 -ac 2 \
         -f mpegts -muxdelay 0 -muxpreload 0 -flush_packets 1 pipe:1"
    )));
    Ok(args)
}

/// A silent frame of the same kind as the others of its track.
fn silent(like: Option<&EncodedPacket>) -> Arc<[u8]> {
    let frame = like.and_then(|p| bitstream::silence(p.data.fresh()));
    frame.unwrap_or(bitstream::SILENT_STEREO.as_slice()).into()
}

/// A track of sound in the pipe.
struct Track {
    id: TrackId,
    /// Until where the pipe has it.
    end: Duration,
    silence: Arc<[u8]>,
}

/// A running FFmpeg, which is killed by its owner.
struct Mixer {
    stdin: ChildStdin,
    reader: JoinHandle<()>,
    tail: StderrTail,
    muxer: PipeMuxer,
    /// The place of the first picture in the time of the session.
    start: Duration,
    sound: Vec<Track>,
    sets: Vec<u8>,
    buffer: Vec<u8>,
    made: Arc<AtomicBool>,
}

impl Mixer {
    fn start(b: Begin<'_>, shared: &Arc<Shared>) -> Result<Self> {
        let audio = b.source.tracks.iter().filter(|t| **t != TrackId::VIDEO);
        let mut sound: Vec<_> = audio
            .map(|id| Track {
                id: *id,
                end: b.first.dts,
                silence: silent(b.heads.get(id)),
            })
            .collect();
        if sound.is_empty() {
            // Services do not take a stream without any sound.
            sound.push(Track {
                id: TrackId::MIXED,
                end: b.first.dts,
                silence: silent(None),
            });
        }
        let heads: Vec<_> = sound
            .iter()
            .map(|t| silence_at(t, b.first.dts))
            .chain([b.first.clone()])
            .collect();
        let mut tracks = vec![(b.first.track, b.first.codec)];
        tracks.extend(sound.iter().map(|t| (t.id, Codec::Aac)));
        let muxer = PipeMuxer::new(&tracks, |id| heads.iter().find(|p| p.track == id))?;
        let mut child = b
            .ffmpeg
            .command()
            .args(mixer_args(&b, sound.len())?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let tail = StderrTail::default();
        if let Some(stderr) = child.stderr.take() {
            tail.spawn_reader(stderr);
        }
        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        *lock(&shared.child) = Some(child);
        let made = Arc::new(AtomicBool::new(false));
        let start = b.first.dts;
        let (own, made_too) = (Arc::clone(shared), Arc::clone(&made));
        let reader = std::thread::Builder::new()
            .name("live-out".into())
            .spawn(move || hand_out(stdout, start, &own, &made_too))?;
        Ok(Self {
            stdin,
            reader,
            tail,
            muxer,
            start,
            sound,
            sets: b.sets,
            buffer: Vec::new(),
            made,
        })
    }

    fn put(&mut self, stream: usize, p: &EncodedPacket, data: &[u8]) {
        let ticks = |t: Duration| ts::duration_to_ticks(t.saturating_sub(self.start) + START);
        let (pts, dts, keyframe) = (ticks(p.pts), ticks(p.dts), p.keyframe);
        let packet = MuxPacket {
            stream,
            pts,
            dts,
            keyframe,
            data,
        };
        self.muxer.write(packet, &mut self.buffer);
    }

    fn write(&mut self, p: &EncodedPacket, sounds: &LiveSounds, source: &LiveSource) -> Result<()> {
        if p.dts < self.start {
            return Ok(());
        }
        if p.codec.is_video() {
            if p.keyframe && !bitstream::has_parameter_sets(p.codec, p.data.fresh()) {
                let data = [&self.sets[..], p.data.fresh()].concat();
                self.put(0, p, &data);
            } else {
                self.put(0, p, p.data.fresh());
            }
        } else if let Some(i) = self.sound.iter().position(|t| t.id == p.track) {
            let track = &mut self.sound[i];
            // Its place has silence already.
            if p.pts + AAC_FRAME / 2 < track.end {
                return Ok(());
            }
            track.end = p.end();
            let heard = sounds.lets(p.track, &source.programs);
            let silence = Arc::clone(&track.silence);
            self.put(i + 1, p, if heard { p.data.fresh() } else { &silence[..] });
        }
        self.fill_late(p.dts);
        let written = self.stdin.write_all(&self.buffer);
        self.buffer.clear();
        written.map_err(Into::into)
    }

    /// A track may never give anything, and the others would wait for it.
    fn fill_late(&mut self, now: Duration) {
        for i in 0..self.sound.len() {
            while self.sound[i].end + LATE < now {
                let frame = silence_at(&self.sound[i], self.sound[i].end);
                self.sound[i].end = frame.end();
                self.put(i + 1, &frame, frame.data.fresh());
            }
        }
    }

    /// What it said when it failed.
    fn finish(self, shared: &Shared) -> Option<String> {
        drop(self.stdin);
        let until = Instant::now() + GOODBYE;
        while !self.reader.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        let child = lock(&shared.child).take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = self.reader.join();
        self.tail.summary()
    }
}

fn silence_at(track: &Track, at: Duration) -> EncodedPacket {
    EncodedPacket {
        track: track.id,
        codec: Codec::Aac,
        pts: at,
        dts: at,
        duration: AAC_FRAME,
        keyframe: true,
        data: Arc::clone(&track.silence).into(),
    }
}

/// Gives what the mixer makes to every destination, on the clock of the session.
fn hand_out(mut stdout: impl Read, start: Duration, shared: &Shared, made: &AtomicBool) {
    let mut demux = TsDemuxer::without_waiting();
    let mut clock = TimestampUnwrapper::default();
    let mut buffer = vec![0; 1 << 16];
    while let Ok(n @ 1..) = stdout.read(&mut buffer) {
        for unit in demux.push(&buffer[..n]) {
            let Some(codec) = ts::codec_for_stream_type(unit.stream_type) else {
                continue;
            };
            let Some(pts) = unit.pts else { continue };
            let (pts, dts) = (clock.unwrap(pts), clock.unwrap(unit.dts.unwrap_or(pts)));
            let time = |ticks| (ts::ticks_to_duration(ticks) + start).saturating_sub(START);
            let mut packet = EncodedPacket {
                track: if codec.is_video() {
                    TrackId::VIDEO
                } else {
                    TrackId::MIXED
                },
                codec,
                pts: time(pts),
                dts: time(dts),
                duration: AAC_FRAME,
                keyframe: true,
                data: Vec::new().into(),
            };
            if codec.is_video() {
                packet.keyframe = bitstream::is_keyframe(codec, &unit.data);
                packet.data = unit.data.into();
                give(shared, &packet);
                if !made.swap(true, Ordering::Relaxed) {
                    lock(&shared.state).problem = None;
                }
                continue;
            }
            let mut frames = AdtsSplitter::default();
            frames.push(&unit.data);
            while let Some((_, frame)) = frames.next_frame() {
                packet.data = frame.into();
                give(shared, &packet);
                packet.pts += AAC_FRAME;
                packet.dts = packet.pts;
            }
        }
    }
}

fn give(shared: &Shared, packet: &EncodedPacket) {
    let kind = usize::from(!packet.codec.is_video());
    {
        let mut state = lock(&shared.state);
        if packet.dts <= state.last[kind] {
            return;
        }
        state.last[kind] = packet.dts;
    }
    for link in &shared.links {
        link.push(packet);
    }
}

#[cfg(test)]
mod tests;
