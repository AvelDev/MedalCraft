//! Audio: PCM → AAC encoder worker, a synthetic tone source and an FFmpeg-device source.
use crate::{
    bitstream::AdtsSplitter,
    denoise::{self, Denoiser},
    ffmpeg::{Ffmpeg, StderrTail},
    ts::demux::TsDemuxer,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    audio::{
        AudioCapabilities, AudioCapturer, AudioEncoder, AudioPacket, AudioSource, AudioStream,
        Levels, TrackRoute,
    },
    clock::{OffsetEstimator, SessionClock},
    media::{Codec, EncodedPacket, TrackId},
};
use std::{
    collections::HashMap,
    io::{Read, Write},
    process::{Child, Stdio},
    sync::{Arc, mpsc as std_mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Silence is inserted / samples dropped when a source drifts further than this.
const DRIFT_TOLERANCE: Duration = Duration::from_millis(40);
/// Beyond this gap the encoder restarts with a new time base instead of writing silence.
const RESTART_GAP: Duration = Duration::from_secs(5);
/// Idle tracks are padded with silence up to `now - HEARTBEAT_LAG`.
const HEARTBEAT_LAG: Duration = Duration::from_millis(100);
/// But not so soon after a packet: on a busy computer the next one may only be late, and
/// sound that finds silence in its place is lost.
const PATIENCE: Duration = Duration::from_secs(1);
/// Blocks of 10 ms waiting for the encoder process. A game that takes the whole CPU can
/// hold it up for seconds; what does not fit becomes silence.
const PCM_QUEUE: usize = 1000;
/// Longest wait for an encoder that is told to end. Its last sound belongs to a clip.
const FINISH_PATIENCE: Duration = Duration::from_secs(10);
/// Pause before an encoder that ended on its own or did not start is started again.
const ENCODER_RETRY: Duration = Duration::from_secs(5);
const AAC_FRAME: u32 = 1024;

pub fn reject_duplicate_tracks(routes: &[TrackRoute]) -> Result<()> {
    for (i, r) in routes.iter().enumerate() {
        if r.track == TrackId::VIDEO {
            return Err(Error::config("audio routes cannot use the video track id"));
        }
        if routes[..i].iter().any(|o| o.track == r.track) {
            return Err(Error::config(format!(
                "audio track {:?} is used by more than one source",
                r.track
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Encoder
// ---------------------------------------------------------------------------------------

struct TrackEncoder {
    sample_rate: u32,
    channels: u16,
    base: Duration,
    written_frames: u64,
    heard: Instant,
    dropped_chunks: u64,
    pcm: Option<std_mpsc::SyncSender<Vec<f32>>>,
    child: Child,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
}

/// The same sound in every channel.
fn to_middle(samples: &mut [f32], channels: u16) {
    for frame in samples.chunks_exact_mut(usize::from(channels.max(1))) {
        let middle = frame.iter().sum::<f32>() / frame.len() as f32;
        frame.fill(middle);
    }
}

/// One process encodes all programs. Twelve of them would take twelve times the memory, and
/// the tracks could drift apart.
fn program_args(tracks: u16) -> Vec<String> {
    let mut filter = format!("[0:a]asplit={tracks}");
    for n in 0..tracks {
        filter += &format!("[i{n}]");
    }
    for n in 0..tracks {
        let (left, right) = (2 * n, 2 * n + 1);
        filter += &format!(";[i{n}]pan=stereo|c0=c{left}|c1=c{right}[o{n}]");
    }
    let mut args = vec!["-filter_complex".to_owned(), filter];
    for n in 0..tracks {
        args.extend(["-map".to_owned(), format!("[o{n}]")]);
    }
    args
}

/// Frames of AAC from what FFmpeg writes: plain ones of a single track, or MPEG-TS with many.
enum Unpacker {
    One(AdtsSplitter),
    Many(TsDemuxer, HashMap<u16, AdtsSplitter>),
}

/// FFmpeg numbers the streams from here, in the order of the tracks.
const FIRST_PID: u16 = 0x100;

impl Unpacker {
    /// Number of the track, samples and the frame.
    fn push(&mut self, bytes: &[u8]) -> Vec<(usize, u32, Vec<u8>)> {
        let mut out = Vec::new();
        let mut read = |n: usize, splitter: &mut AdtsSplitter, bytes: &[u8]| {
            splitter.push(bytes);
            while let Some((header, frame)) = splitter.next_frame() {
                out.push((n, header.samples(), frame));
            }
        };
        match self {
            Self::One(splitter) => read(0, splitter, bytes),
            Self::Many(demuxer, splitters) => {
                for pes in demuxer.push(bytes) {
                    let Some(n) = pes.pid.checked_sub(FIRST_PID) else {
                        continue;
                    };
                    read(
                        usize::from(n),
                        splitters.entry(pes.pid).or_default(),
                        &pes.data,
                    );
                }
            }
        }
        out
    }
}

impl TrackEncoder {
    /// The first packet sets the format and the start of the track.
    fn spawn(
        ffmpeg: &Ffmpeg,
        first: &AudioPacket,
        bitrate: u32,
        denoise: bool,
        mono: bool,
        output: mpsc::Sender<EncodedPacket>,
    ) -> Result<Self> {
        let (track, base) = (first.track, first.pts);
        let (sample_rate, channels) = (first.sample_rate, first.channels);
        let mut denoiser = denoise.then(|| Denoiser::new(sample_rate, channels));
        let encoded_rate = if denoise { denoise::RATE } else { sample_rate };
        let many = track == TrackId::PROGRAMS;
        let tracks: Vec<TrackId> = if many {
            (0..channels / 2)
                .map(|n| TrackId::program(n as u8))
                .collect()
        } else {
            vec![track]
        };
        let mut command = ffmpeg.command();
        command
            .args(["-loglevel", "error", "-nostdin", "-f", "f32le", "-ar"])
            .arg(encoded_rate.to_string())
            .arg("-ac")
            .arg(channels.to_string())
            .args(["-i", "pipe:0"]);
        if many {
            command.args(program_args(channels / 2));
        }
        command
            .args(["-c:a", "aac", "-b:a"])
            .arg(bitrate.to_string());
        if many {
            // A packet for every frame, so nothing waits.
            command.args(["-pes_payload_size", "0", "-f", "mpegts"]);
        } else {
            command.args(["-f", "adts"]);
        }
        let mut child = command
            .args(["-flush_packets", "1", "pipe:1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::backend(format!("cannot start audio encoder: {e}")))?;
        let mut stdin = child.stdin.take().expect("stdin piped");
        let mut stdout = child.stdout.take().expect("stdout piped");
        StderrTail::default().spawn_reader(child.stderr.take().expect("stderr piped"));
        let (pcm_tx, pcm_rx) = std_mpsc::sync_channel::<Vec<f32>>(PCM_QUEUE);
        let writer = std::thread::Builder::new()
            .name("audio-enc-in".into())
            .spawn(move || {
                let mut write = |samples: &[f32]| {
                    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                    stdin.write_all(&bytes).is_ok()
                };
                for mut chunk in pcm_rx {
                    if mono {
                        to_middle(&mut chunk, channels);
                    }
                    let ok = match &mut denoiser {
                        Some(d) => write(&d.process(&chunk)),
                        None => write(&chunk),
                    };
                    if !ok {
                        return;
                    }
                }
                if let Some(d) = denoiser {
                    write(&d.finish());
                }
                // Dropping stdin lets FFmpeg flush the final frames and exit.
            })
            .map_err(|e| Error::backend(e.to_string()))?;
        let reader = std::thread::Builder::new()
            .name("audio-enc-out".into())
            .spawn(move || {
                let mut unpacker = if many {
                    Unpacker::Many(TsDemuxer::without_waiting(), HashMap::new())
                } else {
                    Unpacker::One(AdtsSplitter::default())
                };
                let mut samples_out = vec![0u64; tracks.len()];
                let mut buf = vec![0u8; 16 * 1024];
                let rate = u64::from(encoded_rate.max(1));
                loop {
                    let n = match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    for (n, samples, frame) in unpacker.push(&buf[..n]) {
                        let Some(track) = tracks.get(n).copied() else {
                            continue;
                        };
                        // The AAC encoder primes one frame; frame k starts at k*1024 - 1024.
                        let start = samples_out[n].saturating_sub(u64::from(AAC_FRAME));
                        let pts = base + Duration::from_nanos(start * 1_000_000_000 / rate);
                        let samples = u64::from(samples);
                        samples_out[n] += samples;
                        let packet = EncodedPacket {
                            track,
                            codec: Codec::Aac,
                            pts,
                            dts: pts,
                            duration: Duration::from_nanos(samples * 1_000_000_000 / rate),
                            keyframe: true,
                            data: frame.into(),
                        };
                        if output.blocking_send(packet).is_err() {
                            return;
                        }
                    }
                }
            })
            .map_err(|e| Error::backend(e.to_string()))?;
        Ok(Self {
            sample_rate,
            channels,
            base,
            written_frames: 0,
            heard: Instant::now(),
            dropped_chunks: 0,
            pcm: Some(pcm_tx),
            child,
            writer: Some(writer),
            reader: Some(reader),
        })
    }

    fn expected(&self) -> Duration {
        self.base
            + Duration::from_nanos(
                self.written_frames * 1_000_000_000 / u64::from(self.sample_rate.max(1)),
            )
    }

    fn frames_for(&self, d: Duration) -> u64 {
        (d.as_nanos() * u128::from(self.sample_rate) / 1_000_000_000) as u64
    }

    fn write(&mut self, samples: &[f32]) {
        let frames = samples.len() as u64 / u64::from(self.channels.max(1));
        if frames == 0 {
            return;
        }
        if let Some(pcm) = &self.pcm {
            match pcm.try_send(samples.to_vec()) {
                Ok(()) => self.written_frames += frames,
                // Not advancing the counter turns this into a gap filled with silence later.
                Err(_) => self.dropped_chunks += 1,
            }
        }
    }

    fn write_silence(&mut self, mut frames: u64) {
        let ch = u64::from(self.channels.max(1));
        while frames > 0 {
            let n = frames.min(u64::from(self.sample_rate) / 10).max(1);
            let zeros = vec![0f32; (n * ch) as usize];
            let before = self.written_frames;
            self.write(&zeros);
            if self.written_frames == before {
                break;
            }
            frames -= n;
        }
    }

    /// Place a packet on the timeline: pad gaps, trim overlaps, write the rest.
    fn push(&mut self, packet: &AudioPacket) {
        self.heard = Instant::now();
        let expected = self.expected();
        let ch = usize::from(self.channels.max(1));
        if packet.pts > expected + DRIFT_TOLERANCE {
            let gap = self.frames_for(packet.pts - expected);
            self.write_silence(gap);
            self.write(&packet.samples);
        } else if packet.pts + DRIFT_TOLERANCE < expected {
            let skip = self.frames_for(expected - packet.pts) as usize;
            if skip < packet.frames() {
                self.write(&packet.samples[skip * ch..]);
            }
        } else {
            self.write(&packet.samples);
        }
    }

    /// The encoder ended although nobody told it to.
    fn is_dead(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    fn finish(mut self) {
        self.pcm.take();
        let deadline = Instant::now() + FINISH_PATIENCE;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        // A process that hangs also holds the thread that writes to it.
        let _ = self.child.kill();
        let _ = self.child.wait();
        for thread in [self.writer.take(), self.reader.take()]
            .into_iter()
            .flatten()
        {
            let _ = thread.join();
        }
        if self.dropped_chunks > 0 {
            tracing::warn!(
                dropped = self.dropped_chunks,
                "audio chunks dropped before encoding"
            );
        }
    }
}

/// The encoders of a session: one for every track, and one for all programs.
struct Encoders {
    ffmpeg: Ffmpeg,
    bitrate: u32,
    denoise: bool,
    mono: bool,
    output: mpsc::Sender<EncodedPacket>,
    open: HashMap<TrackId, TrackEncoder>,
    /// Tracks whose encoder failed, with the time of the next try.
    failed: HashMap<TrackId, Instant>,
}

impl Encoders {
    async fn push(&mut self, packet: AudioPacket) {
        let track = packet.track;
        let restart = self.open.get(&track).is_some_and(|t| {
            t.sample_rate != packet.sample_rate
                || t.channels != packet.channels
                || packet.pts > t.expected() + RESTART_GAP
        });
        if restart && let Some(old) = self.open.remove(&track) {
            let _ = tokio::task::spawn_blocking(move || old.finish()).await;
        }
        if !self.open.contains_key(&track) {
            if self.failed.get(&track).is_some_and(|t| Instant::now() < *t) {
                return;
            }
            let denoise = self.denoise && track == TrackId::MICROPHONE;
            let mono = self.mono && track == TrackId::MICROPHONE;
            let (output, bitrate) = (self.output.clone(), self.bitrate);
            match TrackEncoder::spawn(&self.ffmpeg, &packet, bitrate, denoise, mono, output) {
                Ok(t) => {
                    let (rate, channels) = (packet.sample_rate, packet.channels);
                    tracing::debug!(track = track.0, rate, channels, "audio encoder started");
                    self.open.insert(track, t);
                }
                Err(e) => {
                    tracing::error!(track = track.0, error = %e, "audio encoder failed to start");
                    self.failed.insert(track, Instant::now() + ENCODER_RETRY);
                    return;
                }
            }
        }
        if let Some(t) = self.open.get_mut(&track) {
            t.push(&packet);
        }
    }

    async fn tick(&mut self, now: Duration) {
        let mut dead = Vec::new();
        for (track, t) in &mut self.open {
            if t.is_dead() {
                tracing::error!(
                    track = track.0,
                    "the audio encoder ended; starting another one"
                );
                dead.push(*track);
            }
        }
        for track in dead {
            self.failed.insert(track, Instant::now() + ENCODER_RETRY);
            if let Some(old) = self.open.remove(&track) {
                let _ = tokio::task::spawn_blocking(move || old.finish()).await;
            }
        }
        let horizon = now.saturating_sub(HEARTBEAT_LAG);
        let mut slept = Vec::new();
        for (track, t) in &mut self.open {
            let expected = t.expected();
            if t.heard.elapsed() <= PATIENCE || horizon <= expected + HEARTBEAT_LAG {
                continue;
            }
            if horizon > expected + RESTART_GAP {
                // The computer slept: hours of silence would have to be encoded.
                let frames = t.sample_rate as usize / 100 * usize::from(t.channels);
                slept.push(AudioPacket {
                    track: *track,
                    pts: horizon,
                    sample_rate: t.sample_rate,
                    channels: t.channels,
                    samples: vec![0.0; frames].into(),
                });
            } else {
                let frames = t.frames_for(horizon - expected);
                t.write_silence(frames);
            }
        }
        for silence in slept {
            self.push(silence).await;
        }
    }

    async fn finish(&mut self) {
        let mut all: Vec<TrackEncoder> = self.open.drain().map(|(_, t)| t).collect();
        // All of them begin to end now, so the slowest one sets the time.
        all.iter_mut().for_each(|t| drop(t.pcm.take()));
        let _ = tokio::task::spawn_blocking(move || {
            all.into_iter().for_each(TrackEncoder::finish);
        })
        .await;
    }
}

pub struct FfmpegAudioEncoder {
    ffmpeg: Ffmpeg,
    bitrate: u32,
    denoise: bool,
    mono: bool,
    levels: Arc<Levels>,
    running: Option<(CancellationToken, tokio::task::JoinHandle<()>)>,
}

impl FfmpegAudioEncoder {
    pub fn new(ffmpeg: Ffmpeg, bitrate: u32) -> Self {
        Self {
            ffmpeg,
            bitrate,
            denoise: false,
            mono: false,
            levels: Arc::default(),
            running: None,
        }
    }

    /// The microphone sounds the same on both sides.
    pub fn with_mono(mut self, on: bool) -> Self {
        self.mono = on;
        self
    }

    /// Reduce the noise of the microphone track; other tracks stay as they are.
    pub fn with_noise_reduction(mut self, on: bool) -> Self {
        self.denoise = on;
        self
    }
}

async fn dispatch(
    mut encoders: Encoders,
    mut input: mpsc::Receiver<AudioPacket>,
    levels: Arc<Levels>,
    cancel: CancellationToken,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            // Waiting packets go before silence.
            biased;
            _ = cancel.cancelled() => break,
            packet = input.recv() => match packet {
                Some(packet) => {
                    levels.hear(&packet);
                    encoders.push(packet).await;
                }
                None => break,
            },
            _ = tick.tick() => encoders.tick(SessionClock::now()).await,
        }
    }
    // The last moments may still wait here when the computer is busy.
    input.close();
    while let Some(packet) = input.recv().await {
        encoders.push(packet).await;
    }
    encoders.finish().await;
}

#[async_trait]
impl AudioEncoder for FfmpegAudioEncoder {
    fn measure(&mut self, levels: Arc<Levels>) {
        self.levels = levels;
    }
    async fn start(
        &mut self,
        input: mpsc::Receiver<AudioPacket>,
        output: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if self.running.is_some() {
            return Err(Error::InvalidState("audio encoder already running"));
        }
        let stop = cancel.child_token();
        let encoders = Encoders {
            ffmpeg: self.ffmpeg.clone(),
            bitrate: self.bitrate,
            denoise: self.denoise,
            mono: self.mono,
            output,
            open: HashMap::new(),
            failed: HashMap::new(),
        };
        let task = tokio::spawn(dispatch(
            encoders,
            input,
            Arc::clone(&self.levels),
            stop.clone(),
        ));
        self.running = Some((stop, task));
        Ok(())
    }

    async fn stop(&mut self) -> Result<()> {
        if let Some((stop, task)) = self.running.take() {
            stop.cancel();
            task.await
                .map_err(|e| Error::backend(format!("audio encoder task: {e}")))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------
// Sources
// ---------------------------------------------------------------------------------------

/// Real-time paced sine generator. Lets the whole pipeline run without devices.
#[derive(Default)]
pub struct TestToneAudioCapturer {
    routes: Vec<TrackRoute>,
    threads: Vec<JoinHandle<()>>,
    stop: Option<CancellationToken>,
}

const TONE_RATE: u32 = 48_000;
const CHUNK_FRAMES: usize = 480;

#[async_trait]
impl AudioCapturer for TestToneAudioCapturer {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        Ok(AudioCapabilities {
            per_application: false,
            process_tree: false,
            system_without: false,
            every_program: false,
            separate_tracks: true,
        })
    }

    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        Ok(vec![AudioStream {
            id: "test-tone".into(),
            process: None,
            name: "Test tone".into(),
        }])
    }

    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()> {
        reject_duplicate_tracks(&routes)?;
        if routes
            .iter()
            .any(|r| !matches!(r.source, AudioSource::TestTone { .. }))
        {
            return Err(Error::unsupported(
                "test tone capturer only generates tones",
            ));
        }
        self.routes = routes;
        Ok(())
    }

    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let stop = cancel.child_token();
        for route in self.routes.clone() {
            let AudioSource::TestTone { frequency_hz } = route.source else {
                continue;
            };
            let (tx, stop) = (packets.clone(), stop.clone());
            self.threads.push(std::thread::spawn(move || {
                let start = Instant::now();
                let base = SessionClock::at(start);
                let mut frames: u64 = 0;
                let step = std::f32::consts::TAU * frequency_hz as f32 / TONE_RATE as f32;
                while !stop.is_cancelled() {
                    let mut samples = Vec::with_capacity(CHUNK_FRAMES * 2);
                    for i in 0..CHUNK_FRAMES as u64 {
                        let v = 0.2 * ((frames + i) as f32 * step).sin();
                        samples.extend([v, v]);
                    }
                    let pts =
                        base + Duration::from_nanos(frames * 1_000_000_000 / u64::from(TONE_RATE));
                    frames += CHUNK_FRAMES as u64;
                    let packet = AudioPacket {
                        track: route.track,
                        pts,
                        sample_rate: TONE_RATE,
                        channels: 2,
                        samples: Arc::from(samples),
                    };
                    if tx.blocking_send(packet).is_err() {
                        break;
                    }
                    let due =
                        start + Duration::from_nanos(frames * 1_000_000_000 / u64::from(TONE_RATE));
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                }
            }));
        }
        self.stop = Some(stop);
        Ok(())
    }

    async fn stop(&mut self) -> Result<()> {
        if let Some(s) = self.stop.take() {
            s.cancel();
        }
        let threads = std::mem::take(&mut self.threads);
        let _ = tokio::task::spawn_blocking(move || {
            for t in threads {
                let _ = t.join();
            }
        })
        .await;
        Ok(())
    }
}

/// Builds FFmpeg input arguments for an audio route on this platform.
pub type InputResolver = Arc<dyn Fn(&AudioSource) -> Result<Vec<String>> + Send + Sync>;

/// PulseAudio / PipeWire-pulse inputs on Linux. The sound of one application comes from
/// PipeWire itself and is reported as unsupported here rather than silently recording all.
pub fn pulse_inputs(source: &AudioSource) -> Result<Vec<String>> {
    let device = match source {
        AudioSource::SystemOutput => "@DEFAULT_MONITOR@".to_owned(),
        AudioSource::Microphone(name) if name == "default" => "default".to_owned(),
        AudioSource::Microphone(name) => name.clone(),
        AudioSource::Application { .. }
        | AudioSource::Programs(_)
        | AudioSource::EveryProgram(_)
        | AudioSource::SystemWithout(_) => {
            return Err(Error::unsupported(
                "PulseAudio has no sound of one application",
            ));
        }
        AudioSource::TestTone { frequency_hz } => {
            return Ok(lavfi_tone(*frequency_hz));
        }
    };
    Ok(vec![
        "-f".into(),
        "pulse".into(),
        "-fragment_size".into(),
        "3840".into(),
        "-i".into(),
        device,
    ])
}

/// DirectShow inputs on Windows (microphones only; loopback goes through WASAPI).
pub fn dshow_inputs(source: &AudioSource) -> Result<Vec<String>> {
    match source {
        AudioSource::Microphone(name) if name != "default" => Ok(vec![
            "-f".into(),
            "dshow".into(),
            "-audio_buffer_size".into(),
            "20".into(),
            "-i".into(),
            format!("audio={name}"),
        ]),
        AudioSource::TestTone { frequency_hz } => Ok(lavfi_tone(*frequency_hz)),
        _ => Err(Error::unsupported(
            "DirectShow audio supports named microphones only",
        )),
    }
}

pub fn lavfi_tone(frequency_hz: u32) -> Vec<String> {
    vec![
        "-re".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("sine=frequency={frequency_hz}:sample_rate=48000"),
    ]
}

/// Generic FFmpeg input device → f32 PCM source with a sample-count clock anchored to
/// the session clock by arrival time.
pub struct FfmpegAudioCapturer {
    ffmpeg: Ffmpeg,
    inputs: InputResolver,
    routes: Vec<TrackRoute>,
    children: Vec<Child>,
    threads: Vec<JoinHandle<()>>,
    stop: Option<CancellationToken>,
}

const PCM_RATE: u32 = 48_000;
const PCM_CHANNELS: u16 = 2;

impl FfmpegAudioCapturer {
    pub fn new(ffmpeg: Ffmpeg, inputs: InputResolver) -> Self {
        Self {
            ffmpeg,
            inputs,
            routes: Vec::new(),
            children: Vec::new(),
            threads: Vec::new(),
            stop: None,
        }
    }
}

fn pcm_reader(
    mut stdout: impl Read,
    track: TrackId,
    tx: mpsc::Sender<AudioPacket>,
    stop: CancellationToken,
) {
    let frame_bytes = 4 * usize::from(PCM_CHANNELS);
    let chunk_bytes = CHUNK_FRAMES * frame_bytes;
    let mut buf = vec![0u8; chunk_bytes];
    let mut filled = 0;
    let mut frames_read: u64 = 0;
    let mut estimator = OffsetEstimator::new(50);
    let mut pending: Vec<(Duration, Vec<f32>)> = Vec::new();
    let to_dur = |frames: u64| Duration::from_nanos(frames * 1_000_000_000 / u64::from(PCM_RATE));
    while !stop.is_cancelled() {
        match stdout.read(&mut buf[filled..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => filled += n,
        }
        if filled < chunk_bytes {
            continue;
        }
        filled = 0;
        let samples: Vec<f32> = buf
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let start = to_dur(frames_read);
        frames_read += CHUNK_FRAMES as u64;
        let arrival = SessionClock::now();
        // Re-anchor if the device clock drifted far from the session clock.
        if let Some(mapped_end) = estimator.map(to_dur(frames_read))
            && estimator.is_frozen()
            && (mapped_end + Duration::from_millis(250) < arrival
                || mapped_end > arrival + Duration::from_millis(50))
        {
            estimator = OffsetEstimator::new(10);
        }
        estimator.observe(to_dur(frames_read), arrival);
        pending.push((start, samples));
        if !estimator.is_frozen() {
            continue;
        }
        for (start, samples) in pending.drain(..) {
            let packet = AudioPacket {
                track,
                pts: estimator.map(start).unwrap_or_default(),
                sample_rate: PCM_RATE,
                channels: PCM_CHANNELS,
                samples: Arc::from(samples),
            };
            if tx.try_send(packet).is_err() && tx.is_closed() {
                return;
            }
        }
    }
}

#[async_trait]
impl AudioCapturer for FfmpegAudioCapturer {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        Ok(AudioCapabilities {
            per_application: false,
            process_tree: false,
            system_without: true,
            every_program: false,
            separate_tracks: true,
        })
    }

    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        Ok(Vec::new())
    }

    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()> {
        reject_duplicate_tracks(&routes)?;
        for r in &routes {
            (self.inputs)(&r.source)?;
        }
        self.routes = routes;
        Ok(())
    }

    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let stop = cancel.child_token();
        for route in self.routes.clone() {
            let input = (self.inputs)(&route.source)?;
            let mut child = self
                .ffmpeg
                .command()
                .args(["-loglevel", "error", "-nostdin"])
                .args(&input)
                .args(["-vn", "-f", "f32le", "-ar"])
                .arg(PCM_RATE.to_string())
                .arg("-ac")
                .arg(PCM_CHANNELS.to_string())
                .arg("pipe:1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| Error::backend(format!("cannot start audio capture: {e}")))?;
            let stdout = child.stdout.take().expect("stdout piped");
            StderrTail::default().spawn_reader(child.stderr.take().expect("stderr piped"));
            let (tx, stop) = (packets.clone(), stop.clone());
            let track = route.track;
            self.threads.push(
                std::thread::Builder::new()
                    .name("audio-capture".into())
                    .spawn(move || pcm_reader(stdout, track, tx, stop))
                    .map_err(|e| Error::backend(e.to_string()))?,
            );
            self.children.push(child);
        }
        self.stop = Some(stop);
        Ok(())
    }

    async fn stop(&mut self) -> Result<()> {
        if let Some(s) = self.stop.take() {
            s.cancel();
        }
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.children.clear();
        let threads = std::mem::take(&mut self.threads);
        let _ = tokio::task::spawn_blocking(move || {
            for t in threads {
                let _ = t.join();
            }
        })
        .await;
        Ok(())
    }
}

impl Drop for FfmpegAudioCapturer {
    fn drop(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(track: u32) -> TrackRoute {
        TrackRoute {
            source: AudioSource::TestTone { frequency_hz: 440 },
            track: TrackId(track),
        }
    }

    #[test]
    fn mono_puts_one_sided_sound_in_the_middle() {
        let mut sound = [0.8, 0.0, -0.4, 0.2];
        to_middle(&mut sound, 2);
        assert_eq!(sound, [0.4, 0.4, -0.1, -0.1]);
        to_middle(&mut sound, 1);
        assert_eq!(sound, [0.4, 0.4, -0.1, -0.1]);
    }

    #[test]
    fn rejects_duplicate_and_video_track_ids() {
        assert!(reject_duplicate_tracks(&[route(1), route(2)]).is_ok());
        assert!(reject_duplicate_tracks(&[route(1), route(1)]).is_err());
        assert!(reject_duplicate_tracks(&[route(0)]).is_err());
    }

    #[test]
    fn pulse_and_dshow_inputs() {
        let a = pulse_inputs(&AudioSource::SystemOutput).unwrap().join(" ");
        assert!(a.ends_with("-i @DEFAULT_MONITOR@"));
        assert!(
            pulse_inputs(&AudioSource::Application {
                process: medalcraft_core::media::ProcessIdentity {
                    pid: 1,
                    started_at_unix_ms: 0
                },
                include_children: true
            })
            .is_err()
        );
        let d = dshow_inputs(&AudioSource::Microphone("Mic (USB)".into()))
            .unwrap()
            .join(" ");
        assert!(d.ends_with("-i audio=Mic (USB)"));
        assert!(dshow_inputs(&AudioSource::SystemOutput).is_err());
    }

    #[tokio::test]
    async fn tone_capturer_produces_paced_packets() {
        let mut cap = TestToneAudioCapturer::default();
        cap.separate_tracks(vec![route(1)]).unwrap();
        let (tx, mut rx) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        cap.capture_app_audio(tx, cancel.clone()).await.unwrap();
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.len() < 10 {
            got.push(rx.recv().await.unwrap());
        }
        cap.stop().await.unwrap();
        assert!(t0.elapsed() >= Duration::from_millis(80));
        assert!(got.windows(2).all(|w| w[1].pts > w[0].pts));
        assert_eq!(got[0].frames(), CHUNK_FRAMES);
        assert_eq!(got[0].duration(), Duration::from_millis(10));
    }

    /// Both tracks get the same speech with noise at the same moments.
    async fn encoded(ffmpeg: &Ffmpeg, reduce: bool, rate: u32) -> HashMap<TrackId, Vec<f32>> {
        use crate::denoise::tests::{hiss, voice};
        let clean = voice(rate, 3.0);
        let noise = hiss(clean.len(), 0.02);
        let noisy: Vec<f32> = clean.iter().zip(&noise).map(|(a, b)| a + b).collect();
        let mut encoder =
            FfmpegAudioEncoder::new(ffmpeg.clone(), 160_000).with_noise_reduction(reduce);
        let (tx, rx) = mpsc::channel(4096);
        let (out_tx, mut out) = mpsc::channel(4096);
        encoder
            .start(rx, out_tx, CancellationToken::new())
            .await
            .unwrap();
        let block = rate as usize / 100;
        // In the future, so that no silence is added while the test runs.
        let start = SessionClock::now() + Duration::from_secs(60);
        for (i, part) in noisy.chunks(block).enumerate() {
            for track in [TrackId::GAME_AUDIO, TrackId::MICROPHONE] {
                let packet = AudioPacket {
                    track,
                    pts: start + Duration::from_millis(10 * i as u64),
                    sample_rate: rate,
                    channels: 1,
                    samples: Arc::from(part),
                };
                tx.send(packet).await.unwrap();
            }
        }
        drop(tx);
        let mut streams: HashMap<TrackId, Vec<u8>> = HashMap::new();
        let mut last: HashMap<TrackId, Duration> = HashMap::new();
        while let Some(p) = out.recv().await {
            if let std::collections::hash_map::Entry::Vacant(first) = last.entry(p.track) {
                assert_eq!(p.pts, start);
                first.insert(p.pts);
            }
            last.insert(p.track, p.pts);
            streams
                .entry(p.track)
                .or_default()
                .extend(&p.data.bytes().unwrap()[..]);
        }
        // All the sound came at once, as after a stall, and none of it may be lost.
        for end in last.values() {
            assert!(*end >= start + Duration::from_millis(2_950), "{end:?}");
        }
        encoder.stop().await.unwrap();
        let ends: Vec<i128> = last.values().map(|d| d.as_millis() as i128).collect();
        assert!((ends[0] - ends[1]).abs() <= 25, "{ends:?}");
        let mut tracks = HashMap::new();
        for (track, bytes) in streams {
            let own_rate = match track == TrackId::MICROPHONE && reduce {
                true => denoise::RATE,
                false => rate,
            };
            // The priming samples of AAC; the time stamps already leave them out.
            let priming = AAC_FRAME * denoise::RATE / own_rate;
            let samples = decode(ffmpeg, &bytes).into_iter();
            tracks.insert(track, samples.skip(priming as usize).collect());
        }
        tracks
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn noise_reduction_keeps_the_time_and_the_track_of_the_game() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        for rate in [48_000, 44_100] {
            let plain = encoded(&ffmpeg, false, rate).await;
            let reduced = encoded(&ffmpeg, true, rate).await;
            let game = &reduced[&TrackId::GAME_AUDIO];
            assert!(
                game == &plain[&TrackId::GAME_AUDIO],
                "the game track changed"
            );
            let mic = &reduced[&TrackId::MICROPHONE];
            assert!(mic != &plain[&TrackId::MICROPHONE]);
            let moved = crate::denoise::tests::shift(game, mic);
            assert!(moved.abs() <= 3, "{rate}: {moved} samples");
        }
    }

    fn decode(ffmpeg: &Ffmpeg, bytes: &[u8]) -> Vec<f32> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.aac");
        std::fs::write(&file, bytes).unwrap();
        let raw = ffmpeg
            .command()
            .args(["-loglevel", "error", "-i"])
            .arg(&file)
            .args(["-f", "f32le", "-ar", "48000", "-ac", "1", "pipe:1"])
            .output()
            .unwrap()
            .stdout;
        let samples = raw.as_chunks::<4>().0;
        samples.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    fn block(track: TrackId, pts: Duration) -> AudioPacket {
        AudioPacket {
            track,
            pts,
            sample_rate: TONE_RATE,
            channels: 1,
            samples: vec![0.1; CHUNK_FRAMES].into(),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sound_that_waits_at_the_end_is_encoded() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let (tx, rx) = mpsc::channel(4096);
        let (out_tx, mut out) = mpsc::channel(4096);
        let start = SessionClock::now();
        for i in 0..200 {
            let at = start + Duration::from_millis(10 * i);
            tx.try_send(block(TrackId::GAME_AUDIO, at)).unwrap();
        }
        let mut encoder = FfmpegAudioEncoder::new(ffmpeg, 160_000);
        let cancel = CancellationToken::new();
        // The end comes before the encoder has read anything.
        cancel.cancel();
        encoder.start(rx, out_tx, cancel).await.unwrap();
        encoder.stop().await.unwrap();
        let mut end = start;
        while let Some(p) = out.recv().await {
            end = p.end();
        }
        assert!(end + Duration::from_millis(25) > start + Duration::from_secs(2));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_encoder_that_ended_is_replaced_and_sleep_is_not_encoded() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let (output, mut out) = mpsc::channel(4096);
        let mut encoders = Encoders {
            ffmpeg,
            bitrate: 160_000,
            denoise: false,
            mono: false,
            output,
            open: HashMap::new(),
            failed: HashMap::new(),
        };
        let track = TrackId::GAME_AUDIO;
        encoders.push(block(track, Duration::ZERO)).await;
        encoders.open.get_mut(&track).unwrap().child.kill().unwrap();
        while !encoders.failed.contains_key(&track) {
            encoders.tick(Duration::ZERO).await;
        }
        // Not at once: a program that cannot run would be started a hundred times a second.
        encoders.push(block(track, Duration::ZERO)).await;
        assert!(encoders.open.is_empty());
        encoders.failed.insert(track, Instant::now());
        encoders.push(block(track, Duration::ZERO)).await;
        assert!(encoders.open.contains_key(&track));

        let morning = Duration::from_secs(8 * 3600);
        let t = encoders.open.get_mut(&track).unwrap();
        t.heard = Instant::now().checked_sub(PATIENCE * 2).unwrap();
        encoders.tick(morning).await;
        assert!(encoders.open[&track].expected() + PATIENCE > morning);
        encoders.finish().await;
        let mut packets = 0;
        while out.try_recv().is_ok() {
            packets += 1;
        }
        assert!(packets < 20, "{packets}");
    }

    /// Twelve tracks from one process: every sound is on its own track, at its own moment.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn programs_are_encoded_together_and_stay_apart() {
        const TRACKS: usize = 12;
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        // Track, first and last block of 10 ms: from the start, in the middle, at the end.
        let heard = [(0, 0..300), (4, 100..200), (11, 250..300)];
        let start = SessionClock::now() + Duration::from_secs(60);
        let (tx, rx) = mpsc::channel(4096);
        let (out_tx, mut out) = mpsc::channel(8192);
        for i in 0..300 {
            let mut samples = vec![0.0f32; CHUNK_FRAMES * TRACKS * 2];
            for (track, _) in heard.iter().filter(|h| h.1.contains(&i)) {
                for n in 0..CHUNK_FRAMES {
                    let t = (i * CHUNK_FRAMES + n) as f32;
                    let s = 0.4 * (t * (0.05 + 0.01 * *track as f32)).sin();
                    samples[(n * TRACKS + track) * 2] = s;
                    samples[(n * TRACKS + track) * 2 + 1] = s;
                }
            }
            tx.try_send(AudioPacket {
                track: TrackId::PROGRAMS,
                pts: start + Duration::from_millis(10 * i as u64),
                sample_rate: TONE_RATE,
                channels: TRACKS as u16 * 2,
                samples: samples.into(),
            })
            .unwrap();
        }
        drop(tx);
        let mut encoder = FfmpegAudioEncoder::new(ffmpeg.clone(), 160_000);
        let cancel = CancellationToken::new();
        encoder.start(rx, out_tx, cancel).await.unwrap();
        let mut streams: HashMap<TrackId, Vec<EncodedPacket>> = HashMap::new();
        while let Some(p) = out.recv().await {
            streams.entry(p.track).or_default().push(p);
        }
        encoder.stop().await.unwrap();
        assert_eq!(streams.len(), TRACKS);
        for n in 0..TRACKS {
            let packets = &streams[&TrackId::program(n as u8)];
            assert_eq!(packets[0].pts, start);
            let end = packets.last().unwrap().end();
            assert!(end >= start + Duration::from_millis(2_950), "{n}: {end:?}");
            let Some((_, blocks)) = heard.iter().find(|h| h.0 == n) else {
                assert!(packets.iter().all(EncodedPacket::is_silence), "{n}");
                continue;
            };
            let bytes: Vec<u8> = packets
                .iter()
                .flat_map(|p| p.data.bytes().unwrap().to_vec())
                .collect();
            let samples = decode(&ffmpeg, &bytes);
            let samples = &samples[AAC_FRAME as usize..];
            let loud = |s: &f32| s.abs() > 0.1;
            let first = samples.iter().position(loud).unwrap() as f32 / 48.0;
            let last = samples.iter().rposition(loud).unwrap() as f32 / 48.0;
            let (from, to) = (blocks.start as f32 * 10.0, blocks.end as f32 * 10.0);
            assert!(
                (first - from).abs() < 3.0 && (last - to).abs() < 25.0,
                "{n}: {first} {last}"
            );
        }
    }

    /// On a busy computer the sound comes in bursts, long after it was heard.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn late_sound_is_not_replaced_by_silence() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let mut encoder = FfmpegAudioEncoder::new(ffmpeg.clone(), 160_000);
        let (tx, rx) = mpsc::channel(4096);
        let (out_tx, mut out) = mpsc::channel(4096);
        let start = SessionClock::now();
        let send = |blocks: std::ops::Range<usize>| {
            for i in blocks {
                let tone = |n: usize| 0.3 * ((i * CHUNK_FRAMES + n) as f32 * 0.05).sin();
                let samples: Vec<f32> = (0..CHUNK_FRAMES).map(tone).collect();
                let packet = AudioPacket {
                    track: TrackId::GAME_AUDIO,
                    pts: start + Duration::from_millis(10 * i as u64),
                    sample_rate: TONE_RATE,
                    channels: 1,
                    samples: Arc::from(samples),
                };
                tx.try_send(packet).unwrap();
            }
        };
        tokio::time::sleep(Duration::from_secs(2)).await;
        send(0..200);
        let cancel = CancellationToken::new();
        encoder.start(rx, out_tx, cancel).await.unwrap();
        tokio::time::sleep(Duration::from_millis(600)).await;
        send(200..260);
        // A source that went quiet for good still gets its silence.
        tokio::time::sleep(Duration::from_millis(1800)).await;
        encoder.stop().await.unwrap();
        let (mut bytes, mut end) = (Vec::new(), start);
        while let Some(p) = out.recv().await {
            bytes.extend(&p.data.bytes().unwrap()[..]);
            end = p.pts;
        }
        assert!(end > start + Duration::from_millis(4000), "{end:?}");
        let sound = decode(&ffmpeg, &bytes);
        let quiet = sound[AAC_FRAME as usize..]
            .chunks(CHUNK_FRAMES)
            .take(258)
            .filter(|b| b.iter().all(|s| s.abs() < 0.1))
            .count();
        assert_eq!(quiet, 0);
    }
}
