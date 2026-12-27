//! One destination of a live stream: its own queue, thread and connection, so that a slow or a
//! lost one changes nothing for the others.
use crate::{
    bitstream::{self, AdtsHeader},
    ffmpeg::{Ffmpeg, StderrTail},
    rtmp::{Publisher, Value, without},
    ts::{
        self,
        mux::{EsConfig, MuxPacket, TsMuxer},
    },
};
use medalcraft_core::{
    Error, Result,
    live::{LiveAddress, LiveLink, LiveLinkStatus, LiveScheme, LiveService, LiveSettings},
    media::{Codec, EncodedPacket},
};
use rustls::ClientConfig;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    net::{Shutdown, TcpStream},
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// What may wait for a slow network. Then pictures are left out up to the next key frame.
const LONGEST: Duration = Duration::from_secs(4);
/// Between two tries; the last one again and again.
const PAUSES: [u64; 5] = [2, 4, 8, 15, 30];
/// A connection that lasted this long was a good one.
const STEADY: Duration = Duration::from_secs(20);
const LISTEN: Duration = Duration::from_millis(250);
const MEASURE: Duration = Duration::from_secs(2);

/// Where it goes. The key is never shown, not even by `Debug`.
#[derive(Clone)]
pub(crate) struct Place {
    pub service: LiveService,
    pub address: LiveAddress,
    pub key: String,
}

/// Ends a write that waits for the other side.
enum Closer {
    Socket(TcpStream),
    Process(Arc<Mutex<Child>>),
}

impl Closer {
    fn close(&self) {
        match self {
            Self::Socket(s) => drop(s.shutdown(Shutdown::Both)),
            Self::Process(p) => drop(lock(p).kill()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct State {
    packets: VecDeque<EncodedPacket>,
    /// The next picture has to be a key frame.
    skipping: bool,
    ended: bool,
    link: LiveLink,
    retry_at: Option<Instant>,
    problem: Option<String>,
    /// It was live already, so what does not go out now is missed.
    counts: bool,
    dropped: u64,
    measured: Option<Instant>,
    bytes: u64,
    kbps: u32,
    closer: Option<Closer>,
}

impl State {
    fn span(&self) -> Duration {
        let ends = self.packets.front().zip(self.packets.back());
        ends.map_or(Duration::ZERO, |(a, b)| b.dts.saturating_sub(a.dts))
    }

    /// The sound is small and a listener misses it more, so the pictures go first.
    fn make_room(&mut self) {
        let last = self.packets.back().filter(|p| is_key(p)).cloned();
        let pictures = self.packets.iter().filter(|p| p.codec.is_video()).count();
        self.miss(pictures as u64 - u64::from(last.is_some()));
        self.packets.retain(|p| !p.codec.is_video());
        self.skipping = last.is_none();
        self.packets.extend(last);
        while self.span() > LONGEST / 2 {
            self.packets.pop_front();
        }
    }

    fn miss(&mut self, pictures: u64) {
        if self.counts {
            self.dropped += pictures;
        }
    }
}

fn is_key(p: &EncodedPacket) -> bool {
    p.codec.is_video() && p.keyframe
}

pub(crate) struct Uplink {
    place: Place,
    state: Mutex<State>,
    news: Condvar,
    /// Its thread has ended.
    done: AtomicBool,
}

impl Uplink {
    pub fn start(
        place: Place,
        settings: &LiveSettings,
        ffmpeg: &Ffmpeg,
        trust: &Arc<ClientConfig>,
    ) -> Result<Arc<Self>> {
        let this = Arc::new(Self {
            place,
            state: Mutex::new(State {
                skipping: true,
                ..State::default()
            }),
            news: Condvar::new(),
            done: AtomicBool::new(false),
        });
        let (own, settings) = (Arc::clone(&this), settings.clone());
        let (ffmpeg, trust) = (ffmpeg.clone(), Arc::clone(trust));
        std::thread::Builder::new()
            .name(format!("live-{}", own.place.service.id()))
            .spawn(move || {
                own.run(&settings, &ffmpeg, &trust);
                own.done.store(true, Ordering::Release);
            })?;
        Ok(this)
    }

    /// Never waits.
    pub fn push(&self, packet: &EncodedPacket) {
        let mut s = lock(&self.state);
        if s.ended {
            return;
        }
        if packet.codec.is_video() {
            if s.skipping && !packet.keyframe {
                return s.miss(1);
            }
            s.skipping = false;
        }
        s.packets.push_back(packet.clone());
        if s.span() > LONGEST {
            s.make_room();
        }
        self.news.notify_one();
    }

    pub fn status(&self) -> LiveLinkStatus {
        let s = lock(&self.state);
        let link = match (&s.link, s.retry_at) {
            (LiveLink::Waiting(_), Some(at)) => {
                let left = at.saturating_duration_since(Instant::now());
                LiveLink::Waiting(left.as_secs_f64().ceil() as u64)
            }
            (link, _) => link.clone(),
        };
        let fresh = s.measured.is_some_and(|m| m.elapsed() < MEASURE * 2);
        LiveLinkStatus {
            service: self.place.service,
            kbps: if fresh && link == LiveLink::Live {
                s.kbps
            } else {
                0
            },
            link,
            dropped: s.dropped,
            problem: s.problem.clone(),
        }
    }

    pub fn end(&self) {
        lock(&self.state).ended = true;
        self.news.notify_all();
    }

    /// After `end`: gives it a moment to say goodbye.
    pub fn wait(&self, until: Instant) {
        while !self.done.load(Ordering::Acquire) {
            if Instant::now() > until {
                if let Some(c) = &lock(&self.state).closer {
                    c.close();
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn run(&self, settings: &LiveSettings, ffmpeg: &Ffmpeg, trust: &Arc<ClientConfig>) {
        let service = self.place.service.id();
        let mut tries = 0;
        while self.wait_for_picture() {
            tracing::info!(service, "live: connecting");
            let begun = Instant::now();
            let sent =
                Line::open(&self.place, ffmpeg, trust).and_then(|line| self.send(line, settings));
            let Err(e) = sent else { break };
            if begun.elapsed() > STEADY {
                tries = 0;
            }
            let pause = PAUSES[tries.min(PAUSES.len() - 1)];
            tries += 1;
            let problem = without(&e, &self.place.key);
            tracing::warn!(service, %problem, pause, "live: not connected");
            self.pause(problem, Duration::from_secs(pause));
        }
        lock(&self.state).closer = None;
        tracing::info!(service, dropped = lock(&self.state).dropped, "live: ended");
    }

    /// False at the end.
    fn wait_for_picture(&self) -> bool {
        let mut s = lock(&self.state);
        s.link = LiveLink::Ready;
        loop {
            if s.ended {
                return false;
            }
            if s.packets.iter().any(is_key) {
                s.link = LiveLink::Connecting;
                return true;
            }
            s = self.news.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn pause(&self, problem: String, pause: Duration) {
        let until = Instant::now() + pause;
        let mut s = lock(&self.state);
        s.closer = None;
        s.problem = Some(problem);
        s.link = LiveLink::Waiting(pause.as_secs());
        s.retry_at = Some(until);
        while !s.ended {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let waited = self.news.wait_timeout(s, left);
            s = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// What waited during the connection is old; the newest key frame is enough.
    fn begin(&self, line: &Line) {
        let mut s = lock(&self.state);
        s.closer = line.closer();
        if let Some(key) = s.packets.iter().rposition(is_key) {
            let old = s.packets.drain(..key);
            let missed = old.filter(|p| p.codec.is_video()).count();
            s.miss(missed as u64);
        }
    }

    fn next(&self) -> Next {
        let mut s = lock(&self.state);
        if s.packets.is_empty() && !s.ended {
            let waited = self.news.wait_timeout(s, LISTEN);
            s = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        match s.packets.pop_front() {
            _ if s.ended => Next::End,
            Some(packet) => Next::Packet(packet),
            None => Next::Nothing,
        }
    }

    fn sent(&self, bytes: usize) {
        let mut s = lock(&self.state);
        s.bytes += bytes as u64;
        let since = *s.measured.get_or_insert_with(Instant::now);
        let passed = since.elapsed();
        if passed >= MEASURE {
            s.kbps = (s.bytes as f64 * 8e-3 / passed.as_secs_f64()) as u32;
            s.bytes = 0;
            s.measured = Some(Instant::now());
        }
    }

    fn went_live(&self) {
        let mut s = lock(&self.state);
        (s.link, s.counts, s.problem) = (LiveLink::Live, true, None);
        (s.retry_at, s.measured, s.bytes) = (None, None, 0);
        drop(s);
        tracing::info!(service = self.place.service.id(), "live: connected");
    }

    /// Until the end of the stream, or an error of the connection.
    fn send(&self, mut line: Line, settings: &LiveSettings) -> Result<()> {
        self.begin(&line);
        let mut listened = Instant::now();
        let mut live = false;
        // Every connection has its own time, from its first picture.
        let mut start = None;
        loop {
            if !live && line.is_up() {
                self.went_live();
                live = true;
            }
            if listened.elapsed() >= LISTEN {
                line.listen()?;
                listened = Instant::now();
            }
            let packet = match self.next() {
                Next::End => break,
                Next::Nothing => continue,
                Next::Packet(packet) => packet,
            };
            if start.is_none() {
                if !is_key(&packet) {
                    continue;
                }
                line.introduce(settings)?;
                start = Some(packet.dts);
            }
            let Some(at) = start.and_then(|s| packet.dts.checked_sub(s)) else {
                continue;
            };
            line.send(&packet, at)?;
            self.sent(packet.data.len());
        }
        line.finish();
        Ok(())
    }
}

enum Next {
    Packet(EncodedPacket),
    Nothing,
    End,
}

/// The connection of a destination.
enum Line {
    Rtmp(Box<Rtmp>),
    Srt(Box<Srt>),
}

impl Line {
    fn open(place: &Place, ffmpeg: &Ffmpeg, trust: &Arc<ClientConfig>) -> Result<Self> {
        if place.address.scheme == LiveScheme::Srt {
            return Srt::open(&place.address, ffmpeg).map(|l| Self::Srt(Box::new(l)));
        }
        let to = Publisher::connect(&place.address, &place.key, trust)?;
        Ok(Self::Rtmp(Box::new(Rtmp {
            to,
            picture: Vec::new(),
            sound: [0; 2],
            body: Vec::new(),
        })))
    }

    fn closer(&self) -> Option<Closer> {
        match self {
            Self::Rtmp(l) => l.to.socket().map(Closer::Socket),
            Self::Srt(l) => Some(Closer::Process(Arc::clone(&l.child))),
        }
    }

    fn is_up(&self) -> bool {
        match self {
            Self::Rtmp(_) => true,
            Self::Srt(l) => l.up.load(Ordering::Relaxed),
        }
    }

    fn listen(&mut self) -> Result<()> {
        match self {
            Self::Rtmp(l) => l.to.listen(),
            Self::Srt(l) => match lock(&l.child).try_wait()? {
                Some(_) => Err(l.why()),
                None => Ok(()),
            },
        }
    }

    fn introduce(&mut self, settings: &LiveSettings) -> Result<()> {
        match self {
            Self::Rtmp(l) => l.to.metadata(about(settings)),
            Self::Srt(_) => Ok(()),
        }
    }

    fn send(&mut self, packet: &EncodedPacket, at: Duration) -> Result<()> {
        match self {
            Self::Rtmp(l) => l.send(packet, at),
            Self::Srt(l) => l.send(packet, at),
        }
    }

    fn finish(self) {
        match self {
            Self::Rtmp(l) => l.to.finish(),
            Self::Srt(l) => l.finish(),
        }
    }
}

fn about(s: &LiveSettings) -> Vec<(String, Value)> {
    let number = |name: &str, n: u32| (name.to_owned(), Value::Number(n.into()));
    vec![
        number("width", s.width),
        number("height", s.height),
        number("framerate", s.fps),
        number("videocodecid", 7),
        number("videodatarate", s.bitrate / 1000),
        number("audiocodecid", 10),
        number("audiodatarate", medalcraft_core::live::SOUND_BITRATE / 1000),
        number("audiosamplerate", 48_000),
        number("audiosamplesize", 16),
        ("stereo".into(), Value::Flag(true)),
        ("encoder".into(), Value::Text("MedalCraft".into())),
    ]
}

/// Packets as the bodies of FLV tags.
struct Rtmp {
    to: Publisher,
    /// What the server was told about the picture and the sound.
    picture: Vec<u8>,
    sound: [u8; 2],
    body: Vec<u8>,
}

impl Rtmp {
    fn send(&mut self, packet: &EncodedPacket, at: Duration) -> Result<()> {
        let ms = at.as_millis() as u32;
        if !packet.codec.is_video() {
            return self.send_sound(packet, ms);
        }
        if packet.keyframe
            && let Some(about) = avc_configuration(packet.data.fresh())
            && about != self.picture
        {
            self.to
                .video(ms, &[&[0x17, 0, 0, 0, 0], &about[..]].concat())?;
            self.picture = about;
        }
        let later = packet.pts.saturating_sub(packet.dts).as_millis() as u32;
        self.body.clear();
        self.body.push(if packet.keyframe { 0x17 } else { 0x27 });
        self.body.push(1);
        self.body.extend(&later.to_be_bytes()[1..]);
        for nal in bitstream::nal_units(packet.data.fresh()) {
            // The configuration has 7 and 8, and 9 only separates pictures.
            if matches!(nal[0] & 0x1F, 7..=9) {
                continue;
            }
            self.body.extend((nal.len() as u32).to_be_bytes());
            self.body.extend(nal);
        }
        self.to.video(ms, &self.body)
    }

    fn send_sound(&mut self, packet: &EncodedPacket, ms: u32) -> Result<()> {
        let header = AdtsHeader::parse(packet.data.fresh());
        let Some(header) = header.filter(|h| h.header_length < packet.data.len()) else {
            return Ok(());
        };
        let about = header.configuration();
        if about != self.sound {
            self.to.audio(ms, &[0xAF, 0, about[0], about[1]])?;
            self.sound = about;
        }
        self.body.clear();
        self.body.extend([0xAF, 1]);
        self.body
            .extend(&packet.data.fresh()[header.header_length..]);
        self.to.audio(ms, &self.body)
    }
}

/// `AVCDecoderConfigurationRecord` from the parameter sets of a key frame.
fn avc_configuration(access_unit: &[u8]) -> Option<Vec<u8>> {
    let find = |kind: u8| bitstream::nal_units(access_unit).find(move |n| n[0] & 0x1F == kind);
    let (sps, pps) = (find(7)?, find(8)?);
    let mut out = vec![1, *sps.get(1)?, *sps.get(2)?, *sps.get(3)?, 0xFF, 0xE1];
    out.extend(u16::try_from(sps.len()).ok()?.to_be_bytes());
    out.extend(sps);
    out.push(1);
    out.extend(u16::try_from(pps.len()).ok()?.to_be_bytes());
    out.extend(pps);
    // High profiles say more; this is what the encoders here make.
    if ![66, 77, 88].contains(&sps[1]) {
        out.extend([0xFD, 0xF8, 0xF8, 0]);
    }
    Some(out)
}

/// FFmpeg sends over SRT. Its address is in the list of processes, so it has no secrets.
struct Srt {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    muxer: TsMuxer,
    buffer: Vec<u8>,
    up: Arc<AtomicBool>,
    tail: StderrTail,
}

fn srt_args(address: &LiveAddress) -> Vec<String> {
    let mut url = format!(
        "srt://{}?mode=caller&pkt_size=1316&connect_timeout=5000",
        address.place()
    );
    if !address.stream.is_empty() {
        url.push_str("&streamid=");
        url.push_str(&address.stream);
    }
    let args = "-loglevel error -nostdin -nostats -stats_period 0.5 -progress pipe:1 -copyts \
                -f mpegts -probesize 2M -analyzeduration 500000 -i pipe:0 -map 0 -c copy \
                -f mpegts -muxdelay 0 -muxpreload 0 -flush_packets 1";
    let args = args.split_whitespace().map(String::from);
    args.chain([url]).collect()
}

impl Srt {
    fn open(address: &LiveAddress, ffmpeg: &Ffmpeg) -> Result<Self> {
        let mut child = ffmpeg
            .command()
            .args(srt_args(address))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let tail = StderrTail::quiet();
        if let Some(stderr) = child.stderr.take() {
            tail.spawn_reader(stderr);
        }
        let up = Arc::new(AtomicBool::new(false));
        if let Some(stdout) = child.stdout.take() {
            let up = Arc::clone(&up);
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                    let size = line.strip_prefix("total_size=");
                    if size.is_some_and(|s| s.trim().parse::<u64>().is_ok_and(|n| n > 0)) {
                        up.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
        let stream = |stream_type, is_video| EsConfig {
            stream_type,
            is_video,
        };
        Ok(Self {
            stdin: child.stdin.take(),
            child: Arc::new(Mutex::new(child)),
            muxer: TsMuxer::new(vec![
                stream(ts::STREAM_TYPE_H264, true),
                stream(ts::STREAM_TYPE_AAC_ADTS, false),
            ]),
            buffer: Vec::new(),
            up,
            tail,
        })
    }

    fn why(&self) -> Error {
        // The lines name the address; the reason is after the last colon.
        let last = self.tail.summary().unwrap_or_default();
        let reason = last.rsplit(": ").next().unwrap_or_default().trim();
        match reason.is_empty() || reason.contains("://") {
            true => Error::Network("the connection ended".into()),
            false => Error::Network(format!("no connection over SRT: {reason}")),
        }
    }

    fn send(&mut self, packet: &EncodedPacket, at: Duration) -> Result<()> {
        let ticks = |d: Duration| ts::duration_to_ticks(d) + ts::CLOCK_HZ;
        self.buffer.clear();
        self.muxer.write(
            MuxPacket {
                stream: usize::from(packet.codec == Codec::Aac),
                pts: ticks(at + packet.pts.saturating_sub(packet.dts)),
                dts: ticks(at),
                keyframe: packet.keyframe,
                data: packet.data.fresh(),
            },
            &mut self.buffer,
        );
        let Some(stdin) = &mut self.stdin else {
            return Ok(());
        };
        if stdin.write_all(&self.buffer).is_err() {
            // Its last words are on their way.
            std::thread::sleep(Duration::from_millis(100));
            return Err(self.why());
        }
        Ok(())
    }

    fn finish(mut self) {
        self.stdin = None;
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if !matches!(lock(&self.child).try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Srt {
    fn drop(&mut self) {
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::media::TrackId;

    fn packet(video: bool, keyframe: bool, ms: u64) -> EncodedPacket {
        let at = Duration::from_millis(ms);
        EncodedPacket {
            track: if video {
                TrackId::VIDEO
            } else {
                TrackId::MIXED
            },
            codec: if video { Codec::H264 } else { Codec::Aac },
            pts: at,
            dts: at,
            duration: Duration::from_millis(20),
            keyframe,
            data: vec![0].into(),
        }
    }

    fn idle() -> Uplink {
        Uplink {
            place: Place {
                service: LiveService::Server,
                address: LiveAddress::parse("rtmp://localhost/live").unwrap(),
                key: "k".into(),
            },
            state: Mutex::new(State {
                skipping: true,
                counts: true,
                ..State::default()
            }),
            news: Condvar::new(),
            done: AtomicBool::new(false),
        }
    }

    #[test]
    fn a_full_queue_goes_on_with_a_key_frame() {
        let link = idle();
        link.push(&packet(true, false, 0));
        assert!(
            lock(&link.state).packets.is_empty(),
            "begins with a key frame"
        );
        // Ten seconds that nobody takes, with a key frame every two.
        for i in 0..500u64 {
            link.push(&packet(true, i % 100 == 0, i * 20));
            link.push(&packet(false, true, i * 20 + 5));
        }
        let s = lock(&link.state);
        assert!(s.span() <= LONGEST);
        let pictures: Vec<_> = s.packets.iter().filter(|p| p.codec.is_video()).collect();
        assert!(pictures.first().is_none_or(|p| p.keyframe));
        let steps = pictures.windows(2);
        assert!(
            steps
                .clone()
                .all(|w| (w[1].dts - w[0].dts).as_millis() == 20)
        );
        assert!(s.packets.iter().any(|p| !p.codec.is_video()), "sound stays");
        assert_eq!(s.dropped + pictures.len() as u64, 501);
        let order: Vec<_> = s.packets.iter().map(|p| p.dts).collect();
        assert!(order.is_sorted());
    }

    #[test]
    fn a_new_connection_begins_with_the_newest_key_frame() {
        let link = idle();
        for i in 0..150u64 {
            link.push(&packet(true, i % 50 == 0, i * 20));
        }
        assert!(link.wait_for_picture());
        let ffmpeg = Ffmpeg::locate(None);
        let Ok(ffmpeg) = ffmpeg else { return };
        let address = LiveAddress::parse("srt://127.0.0.1:9?streamid=a").unwrap();
        assert!(srt_args(&address).last().unwrap().ends_with("&streamid=a"));
        let line = Line::Srt(Box::new(Srt::open(&address, &ffmpeg).unwrap()));
        link.begin(&line);
        let s = lock(&link.state);
        assert_eq!((s.packets.len(), s.packets[0].keyframe), (50, true));
    }

    #[test]
    fn a_server_that_takes_nothing_holds_nobody_back() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        // It agrees to the stream, and one of them stops to read then.
        let start = |stuck: bool| {
            let (port, server) = crate::rtmp::tests::server(None, false, stuck);
            let place = Place {
                service: LiveService::Server,
                address: LiveAddress::parse(&format!("rtmp://127.0.0.1:{port}/live")).unwrap(),
                key: "k".into(),
            };
            let trust = crate::rtmp::trust();
            let link = Uplink::start(place, &LiveSettings::default(), &ffmpeg, &trust);
            (link.unwrap(), server)
        };
        let ((stuck, _), (good, server)) = (start(true), start(false));
        let begun = Instant::now();
        let mut longest = Duration::ZERO;
        // About 80 Mbit/s for seven seconds, more than all buffers of the system take.
        for i in 0..350u64 {
            let mut p = packet(true, i % 50 == 0, i * 20);
            let kind = if p.keyframe { 0x65 } else { 0x41 };
            let sets = [0, 0, 1, 0x67, 66, 0, 30, 1, 0, 0, 1, 0x68, 1, 0, 0, 1, kind];
            p.data = [&sets[..], &vec![7; 200_000]].concat().into();
            let due = Duration::from_millis(i * 20);
            std::thread::sleep(due.saturating_sub(begun.elapsed()));
            let before = Instant::now();
            stuck.push(&p);
            good.push(&p);
            longest = longest.max(before.elapsed());
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(longest < Duration::from_millis(100), "{longest:?}");
        let (stuck_status, good_status) = (stuck.status(), good.status());
        assert!(stuck_status.dropped > 50, "{stuck_status:?}");
        assert_eq!(
            (good_status.dropped, &good_status.link),
            (0, &LiveLink::Live)
        );
        assert!(good_status.kbps > 50_000, "{good_status:?}");
        let ending = Instant::now();
        stuck.end();
        good.end();
        stuck.wait(ending + Duration::from_secs(1));
        good.wait(ending + Duration::from_secs(1));
        assert!(ending.elapsed() < Duration::from_secs(3));
        let pictures = server.join().unwrap();
        let pictures = pictures
            .iter()
            .filter(|(kind, body)| *kind == 9 && body[1] == 1);
        assert_eq!(pictures.count(), 350);
    }
}
