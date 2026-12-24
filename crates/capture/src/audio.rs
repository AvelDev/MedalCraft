//! Audio: PCM → AAC encoder worker, a synthetic tone source and an FFmpeg-device source.
use crate::{
    bitstream::AdtsSplitter,
    denoise::{self, Denoiser},
    ffmpeg::{Ffmpeg, StderrTail},
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    audio::{
        AudioCapabilities, AudioCapturer, AudioEncoder, AudioPacket, AudioSource, AudioStream,
        TrackRoute,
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

impl TrackEncoder {
    /// The first packet sets the format and the start of the track.
    fn spawn(
        ffmpeg: &Ffmpeg,
        first: &AudioPacket,
        bitrate: u32,
        denoise: bool,
        output: mpsc::Sender<EncodedPacket>,
    ) -> Result<Self> {
        let (track, base) = (first.track, first.pts);
        let (sample_rate, channels) = (first.sample_rate, first.channels);
        let mut denoiser = denoise.then(|| Denoiser::new(sample_rate, channels));
        let encoded_rate = if denoise { denoise::RATE } else { sample_rate };
        let mut child = ffmpeg
            .command()
            .args(["-loglevel", "error", "-nostdin", "-f", "f32le", "-ar"])
            .arg(encoded_rate.to_string())
            .arg("-ac")
            .arg(channels.to_string())
            .args(["-i", "pipe:0", "-c:a", "aac", "-b:a"])
            .arg(bitrate.to_string())
            .args(["-f", "adts", "-flush_packets", "1", "pipe:1"])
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
                for chunk in pcm_rx {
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
                let mut splitter = AdtsSplitter::default();
                let mut samples_out: u64 = 0;
                let mut buf = vec![0u8; 16 * 1024];
                let rate = u64::from(encoded_rate.max(1));
                loop {
                    let n = match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    splitter.push(&buf[..n]);
                    while let Some((header, frame)) = splitter.next_frame() {
                        // The AAC encoder primes one frame; frame k starts at k*1024 - 1024.
                        let start = samples_out.saturating_sub(u64::from(AAC_FRAME));
                        let pts = base + Duration::from_nanos(start * 1_000_000_000 / rate);
                        let samples = u64::from(header.samples());
                        samples_out += samples;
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

    fn finish(mut self) {
        self.pcm.take();
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        if self.dropped_chunks > 0 {
            tracing::warn!(
                dropped = self.dropped_chunks,
                "audio chunks dropped before encoding"
            );
        }
    }
}

pub struct FfmpegAudioEncoder {
    ffmpeg: Ffmpeg,
    bitrate: u32,
    denoise: bool,
    running: Option<(CancellationToken, tokio::task::JoinHandle<()>)>,
}

impl FfmpegAudioEncoder {
    pub fn new(ffmpeg: Ffmpeg, bitrate: u32) -> Self {
        Self {
            ffmpeg,
            bitrate,
            denoise: false,
            running: None,
        }
    }

    /// Reduce the noise of the microphone track; other tracks stay as they are.
    pub fn with_noise_reduction(mut self, on: bool) -> Self {
        self.denoise = on;
        self
    }
}

async fn finish_all(tracks: &mut HashMap<TrackId, TrackEncoder>) {
    let all: Vec<TrackEncoder> = tracks.drain().map(|(_, t)| t).collect();
    let _ =
        tokio::task::spawn_blocking(move || all.into_iter().for_each(TrackEncoder::finish)).await;
}

async fn dispatch(
    ffmpeg: Ffmpeg,
    bitrate: u32,
    denoise: bool,
    mut input: mpsc::Receiver<AudioPacket>,
    output: mpsc::Sender<EncodedPacket>,
    cancel: CancellationToken,
) {
    let mut tracks: HashMap<TrackId, TrackEncoder> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            // Waiting packets go before silence.
            biased;
            _ = cancel.cancelled() => break,
            packet = input.recv() => {
                let Some(packet) = packet else { break };
                let restart = tracks.get(&packet.track).is_some_and(|t| {
                    t.sample_rate != packet.sample_rate
                        || t.channels != packet.channels
                        || packet.pts > t.expected() + RESTART_GAP
                });
                if restart && let Some(old) = tracks.remove(&packet.track) {
                    let _ = tokio::task::spawn_blocking(move || old.finish()).await;
                }
                if let std::collections::hash_map::Entry::Vacant(slot) = tracks.entry(packet.track) {
                    match TrackEncoder::spawn(
                        &ffmpeg,
                        &packet,
                        bitrate,
                        denoise && packet.track == TrackId::MICROPHONE,
                        output.clone(),
                    ) {
                        Ok(t) => {
                            let (rate, channels) = (packet.sample_rate, packet.channels);
                            let track = packet.track.0;
                            tracing::debug!(track, rate, channels, "audio encoder started");
                            slot.insert(t);
                        }
                        Err(e) => {
                            tracing::error!(error = %e, "audio encoder failed to start");
                            continue;
                        }
                    }
                }
                if let Some(t) = tracks.get_mut(&packet.track) {
                    t.push(&packet);
                }
            }
            _ = tick.tick() => {
                let horizon = SessionClock::now().saturating_sub(HEARTBEAT_LAG);
                for t in tracks.values_mut().filter(|t| t.heard.elapsed() > PATIENCE) {
                    let expected = t.expected();
                    if horizon > expected + HEARTBEAT_LAG {
                        let frames = t.frames_for(horizon - expected);
                        t.write_silence(frames);
                    }
                }
            }
        }
    }
    finish_all(&mut tracks).await;
}

#[async_trait]
impl AudioEncoder for FfmpegAudioEncoder {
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
        let task = tokio::spawn(dispatch(
            self.ffmpeg.clone(),
            self.bitrate,
            self.denoise,
            input,
            output,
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
            streams.entry(p.track).or_default().extend(&p.data[..]);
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
            bytes.extend(&p.data[..]);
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
