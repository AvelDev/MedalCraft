//! WASAPI capture: default-output loopback, per-process loopback (Windows 10 2004 or newer)
//! and microphones. One thread per route owns its COM objects; packets carry QPC-derived
//! session timestamps and are handed over with `try_send` (never blocking the device).
use super::{QpcMapper, build_number, programs, voice};
use crate::programs::{CHANNELS, RATE, Source, WIDTH, time_of};
use ::wasapi::{
    AudioClient, Device, DeviceEnumerator, DeviceState, Direction, SampleType, StreamMode,
    WaveFormat,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    audio::{
        AudioCapabilities, AudioCapturer, AudioPacket, AudioSource, AudioStream, TrackRoute,
        no_test_output, test_output,
    },
    clock::SessionClock,
    media::TrackId,
    programs::TrackNames,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc as std_mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The default output device, or only the one named by a test.
fn output_device(test: Option<&str>) -> std::result::Result<Device, String> {
    let e = |err: ::wasapi::WasapiError| err.to_string();
    let enumerator = DeviceEnumerator::new().map_err(e)?;
    let Some(id) = test else {
        return enumerator.get_default_device(Direction::Render).map_err(e);
    };
    // An id of a microphone would record the microphone.
    enumerator
        .get_device(id)
        .ok()
        .filter(|d| {
            d.get_direction() == Direction::Render
                && d.get_state().is_ok_and(|s| s == DeviceState::Active)
        })
        .ok_or_else(|| no_test_output(id))
}

fn open_client(source: &AudioSource) -> std::result::Result<AudioClient, String> {
    let e = |err: ::wasapi::WasapiError| match err {
        // Its text has the name of the device, and this error goes to the logs.
        ::wasapi::WasapiError::DeviceNotFound(_) => "the chosen device is not connected".into(),
        err => err.to_string(),
    };
    match source {
        AudioSource::SystemOutput => {
            let device = output_device(test_output().as_deref())?;
            device.get_iaudioclient().map_err(e)
        }
        AudioSource::Microphone(id) => {
            let enumerator = DeviceEnumerator::new().map_err(e)?;
            let device = if id == "default" {
                enumerator.get_default_device(Direction::Capture)
            } else {
                enumerator.get_device(id).or_else(|_| {
                    enumerator
                        .get_device_collection(Direction::Capture)
                        .and_then(|c| c.get_device_with_name(id))
                })
            }
            .map_err(e)?;
            device.get_iaudioclient().map_err(e)
        }
        AudioSource::Application { .. } => Err("a program has no device".into()),
        AudioSource::SystemWithout(_) | AudioSource::Programs(_) | AudioSource::EveryProgram(_) => {
            Err("the programs have their own threads".into())
        }
        AudioSource::TestTone { .. } => Err("test tones are not a WASAPI source".into()),
    }
}

/// The sound of a program and of those it started, or of everything except them.
pub(super) fn open_program(pid: u32, include: bool) -> std::result::Result<Stream, String> {
    let open = |autoconvert| {
        AudioClient::new_application_loopback_client(pid, include)
            .map_err(|e| e.to_string())
            .and_then(|client| Stream::with(client, autoconvert))
    };
    // Windows 10 was never promised to do this, and OBS Studio does without the flag there.
    open(true).or_else(|first| open(false).map_err(|_| first))
}

fn open(source: &AudioSource) -> std::result::Result<Stream, String> {
    match source {
        // "false" would mean everything except this process.
        AudioSource::Application { process, .. } => open_program(process.pid, true),
        source => Stream::with(open_client(source)?, true),
    }
}

/// A timestamp further away from now than this is wrong.
const TOO_OLD: Duration = Duration::from_secs(10);
const TOO_NEW: Duration = Duration::from_secs(1);
/// A hole after the previous packet that no buffer explains: the source was silent.
const PAUSE: Duration = Duration::from_millis(250);

/// When a packet of this length was heard. `told` is what Windows says; without it the packet
/// follows the previous one, `next` being its end, unless there was a pause between them.
fn heard_at(
    told: Option<Duration>,
    next: Option<Duration>,
    now: Duration,
    length: Duration,
) -> Duration {
    if let Some(told) = told.filter(|t| *t + TOO_OLD >= now && *t <= now + TOO_NEW) {
        return told;
    }
    let ended_now = now.saturating_sub(length);
    next.filter(|n| *n + PAUSE >= ended_now)
        .unwrap_or(ended_now)
}

/// A running capture client.
pub(super) struct Stream {
    client: AudioClient,
    event: ::wasapi::Handle,
    capture: ::wasapi::AudioCaptureClient,
    mapper: Option<QpcMapper>,
    next_pts: Option<Duration>,
    buffer: Vec<u8>,
}

impl Stream {
    fn with(mut client: AudioClient, autoconvert: bool) -> std::result::Result<Self, String> {
        let e = |err: ::wasapi::WasapiError| err.to_string();
        let format = WaveFormat::new(32, 32, SampleType::Float, RATE, CHANNELS, None);
        let mode = StreamMode::EventsShared {
            autoconvert,
            buffer_duration_hns: 1_000_000, // 100 ms of headroom against scheduling jitter
        };
        client
            .initialize_client(&format, Direction::Capture, mode, None)
            .map_err(e)?;
        let event = client.set_get_eventhandle().map_err(e)?;
        let capture = client.get_audiocaptureclient().map_err(e)?;
        client.start_stream().map_err(e)?;
        Ok(Self {
            client,
            event,
            capture,
            mapper: QpcMapper::new(),
            next_pts: None,
            buffer: vec![0u8; RATE * 4 * CHANNELS], // 1 s, far above one device packet
        })
    }

    /// Timeouts are normal: loopback of a device delivers nothing while it is silent.
    pub(super) fn wait(&self) {
        let _ = self.event.wait_for_event(50);
    }

    /// The next waiting packet: its time on the session clock and the samples.
    pub(super) fn read(&mut self) -> std::result::Result<Option<(Duration, Vec<f32>)>, String> {
        let e = |err: ::wasapi::WasapiError| err.to_string();
        if self.capture.get_next_packet_size().map_err(e)?.unwrap_or(0) == 0 {
            return Ok(None);
        }
        let (frames, info) = self.capture.read_from_device(&mut self.buffer).map_err(e)?;
        if frames == 0 {
            return Ok(None);
        }
        let told = match (self.mapper, info.timestamp, info.flags.timestamp_error) {
            (Some(m), ts, false) if ts > 0 => Some(SessionClock::at(m.to_instant(ts))),
            _ => None,
        };
        let length = time_of(frames as usize);
        let pts = heard_at(told, self.next_pts, SessionClock::now(), length);
        self.next_pts = Some(pts + length);
        let samples = self.buffer[..frames as usize * 4 * CHANNELS]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Ok(Some((pts, samples)))
    }
}

impl Source for Stream {
    fn read(&mut self) -> std::result::Result<Option<(Duration, Vec<f32>)>, String> {
        Self::read(self)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

/// Where the packets of a route go; never blocks the device.
pub(super) struct Sink {
    pub track: TrackId,
    pub tx: mpsc::Sender<AudioPacket>,
    pub dropped: Arc<AtomicU64>,
}

impl Sink {
    /// False when nobody listens any more.
    pub(super) fn send(&self, pts: Duration, samples: Vec<f32>) -> bool {
        let packet = AudioPacket {
            track: self.track,
            pts,
            sample_rate: RATE as u32,
            channels: match self.track {
                TrackId::PROGRAMS => WIDTH as u16,
                _ => CHANNELS as u16,
            },
            samples: Arc::from(samples),
        };
        match self.tx.try_send(packet) {
            Err(mpsc::error::TrySendError::Closed(_)) => return false,
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Ok(()) => {}
        }
        true
    }
}

/// How often a route looks for a new default device, and the pause between attempts to
/// open a device that went away.
pub(super) const DEVICE_CHECK: Duration = Duration::from_secs(1);

/// Id of the default device that a route follows; `None` for a chosen device or process.
fn followed_device(source: &AudioSource) -> Option<String> {
    let direction = match source {
        AudioSource::SystemOutput if test_output().is_none() => Direction::Render,
        AudioSource::Microphone(id) if id == "default" => Direction::Capture,
        _ => return None,
    };
    DeviceEnumerator::new()
        .and_then(|e| e.get_default_device(direction)?.get_id())
        .ok()
}

pub(super) type Ready = std_mpsc::Sender<std::result::Result<(), String>>;

/// Runs on the route thread until `stop`. Reports the first init success/failure once.
/// A device that goes away later is opened again; the encoder fills the gap with silence.
pub(super) fn capture_thread(
    source: AudioSource,
    sink: Sink,
    stop: CancellationToken,
    ready: Ready,
) {
    let _ = ::wasapi::initialize_mta();
    let mut opened = false;
    keep_open(&stop, DEVICE_CHECK, || {
        let result = capture_device(&source, &sink, &stop, || {
            if !std::mem::replace(&mut opened, true) {
                let _ = ready.send(Ok(()));
            }
        });
        match result {
            Err(message) if !opened => {
                let _ = ready.send(Err(message));
                false
            }
            Err(message) => {
                tracing::debug!(error = %message, "audio device is not available");
                !sink.tx.is_closed()
            }
            Ok(()) => !sink.tx.is_closed(),
        }
    });
}

/// Repeat `run` with pauses until it returns false or the route is stopped.
fn keep_open(stop: &CancellationToken, pause: Duration, mut run: impl FnMut() -> bool) {
    while !stop.is_cancelled() && run() {
        let since = Instant::now();
        while !stop.is_cancelled() && since.elapsed() < pause {
            std::thread::sleep(Duration::from_millis(20).min(pause));
        }
    }
}

/// Capture from one device until it fails, stops being the default or the route ends.
fn capture_device(
    source: &AudioSource,
    sink: &Sink,
    stop: &CancellationToken,
    opened: impl FnOnce(),
) -> std::result::Result<(), String> {
    let followed = followed_device(source);
    let mut stream = open(source)?;
    tracing::info!(track = sink.track.0, "audio device opened");
    opened();
    let mut checked = Instant::now();
    while !stop.is_cancelled() {
        stream.wait();
        if followed.is_some() && checked.elapsed() > DEVICE_CHECK {
            checked = Instant::now();
            let current = followed_device(source);
            if current.is_some() && current != followed {
                tracing::info!("default audio device changed");
                break;
            }
        }
        while let Some((pts, samples)) = stream.read()? {
            if !sink.send(pts, samples) {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct WasapiAudioCapturer {
    routes: Vec<TrackRoute>,
    threads: Vec<JoinHandle<()>>,
    stop: Option<CancellationToken>,
    dropped: Arc<AtomicU64>,
    problem: voice::Problem,
    names: TrackNames,
    games: programs::Games,
}

impl WasapiAudioCapturer {
    pub fn dropped_packets(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Capture endpoints (microphones) as `(id, friendly name)`.
    pub fn microphones() -> Vec<(String, String)> {
        let list = || -> std::result::Result<Vec<(String, String)>, ::wasapi::WasapiError> {
            let _ = ::wasapi::initialize_mta();
            let collection = DeviceEnumerator::new()?.get_device_collection(Direction::Capture)?;
            let mut out = Vec::new();
            for device in &collection {
                let device = device?;
                out.push((device.get_id()?, device.get_friendlyname()?));
            }
            Ok(out)
        };
        // COM is initialised per thread; keep the caller's apartment untouched.
        std::thread::spawn(move || list().unwrap_or_default())
            .join()
            .unwrap_or_default()
    }
}

/// From here on Microsoft promises the sound of single programs.
const PROMISED_BUILD: u32 = 20348;
/// Windows 10 2004 can do it too once it has its updates, so there it is tried out.
const TRIED_BUILD: u32 = 19041;
/// A trial that failed is repeated after this: the sound may not have been ready yet.
const TRY_AGAIN: Duration = Duration::from_secs(30);

fn separates_programs(build: Option<u32>, works: impl FnOnce() -> bool) -> bool {
    build.is_some_and(|b| b >= PROMISED_BUILD || (b >= TRIED_BUILD && works()))
}

/// Opens both kinds of streams for a moment. Nothing is recorded and nothing is played.
fn try_programs() -> bool {
    let (tx, rx) = std_mpsc::channel();
    // The activation has no time limit of its own, so it may not hold up anybody else.
    std::thread::spawn(move || {
        let _ = ::wasapi::initialize_mta();
        let both = open_program(std::process::id(), true)
            .and_then(|_| open_program(voice::NOBODY, false))
            .map(drop);
        let _ = tx.send(both);
    });
    let result = rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|_| Err("no answer".into()));
    match &result {
        Ok(()) => tracing::info!("the sound of single programs works"),
        Err(e) => tracing::warn!(error = %e, "the sound of single programs does not work"),
    }
    result.is_ok()
}

/// Waits for the trial the first time, so not for the UI thread.
fn per_application_supported() -> bool {
    static TRIED: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
    separates_programs(build_number(), || {
        let mut tried = voice::lock(&TRIED);
        match *tried {
            Some((works, at)) if works || at.elapsed() < TRY_AGAIN => works,
            _ => {
                let works = try_programs();
                *tried = Some((works, Instant::now()));
                works
            }
        }
    })
}

#[async_trait]
impl AudioCapturer for WasapiAudioCapturer {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        let per_app = per_application_supported();
        Ok(AudioCapabilities {
            per_application: per_app,
            process_tree: per_app,
            // It hears every output device, so a test would record what the user listens to.
            system_without: per_app && test_output().is_none(),
            every_program: per_app && test_output().is_none(),
            separate_tracks: true,
        })
    }

    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        let mics = tokio::task::spawn_blocking(Self::microphones)
            .await
            .map_err(|e| Error::backend(e.to_string()))?;
        Ok(mics
            .into_iter()
            .map(|(id, name)| AudioStream {
                id,
                process: None,
                name,
            })
            .collect())
    }

    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()> {
        for (i, r) in routes.iter().enumerate() {
            if r.track == TrackId::VIDEO || routes[..i].iter().any(|o| o.track == r.track) {
                return Err(Error::config(format!("invalid audio track {:?}", r.track)));
            }
            match r.source {
                AudioSource::TestTone { .. } => {
                    return Err(Error::unsupported("WASAPI cannot generate test tones"));
                }
                AudioSource::Application { .. }
                | AudioSource::Programs(_)
                | AudioSource::SystemWithout(_)
                | AudioSource::EveryProgram(_)
                    if !per_application_supported() =>
                {
                    return Err(Error::unsupported(
                        "the sound of single programs on this Windows",
                    ));
                }
                _ => {}
            }
        }
        self.routes = routes;
        Ok(())
    }

    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if self.stop.is_some() {
            return Err(Error::InvalidState("audio capture already running"));
        }
        let stop = cancel.child_token();
        let mut pending = Vec::new();
        let names = self.routes.iter().find_map(|r| match &r.source {
            AudioSource::Programs(names) | AudioSource::SystemWithout(names) => Some(names.clone()),
            _ => None,
        });
        let watch = match names {
            Some(names) => {
                let stop = stop.clone();
                tokio::task::spawn_blocking(move || voice::Watch::start(names, stop))
                    .await
                    .map_err(|e| Error::backend(e.to_string()))?
            }
            None => Arc::default(),
        };
        self.problem = voice::Problem::default();
        for route in self.routes.clone() {
            let (ready_tx, ready_rx) = std_mpsc::channel();
            let stop = stop.clone();
            let sink = Sink {
                track: route.track,
                tx: packets.clone(),
                dropped: Arc::clone(&self.dropped),
            };
            let (watch, problem) = (Arc::clone(&watch), Arc::clone(&self.problem));
            let (names, games) = (self.names.clone(), Arc::clone(&self.games));
            let source = route.source.clone();
            let handle = std::thread::Builder::new()
                .name("wasapi-capture".into())
                .spawn(move || match source {
                    AudioSource::Programs(_) => {
                        voice::record_programs(&watch, &sink, &stop, &ready_tx);
                    }
                    AudioSource::SystemWithout(_) => {
                        voice::record_the_rest(&watch, sink, stop, ready_tx, &problem);
                    }
                    AudioSource::EveryProgram(sounds) => {
                        programs::record(sounds, names, games, sink, stop, ready_tx, &problem);
                    }
                    source => capture_thread(source, sink, stop, ready_tx),
                })
                .map_err(|e| Error::backend(e.to_string()))?;
            self.threads.push(handle);
            pending.push((route, ready_rx));
        }
        self.stop = Some(stop);
        let results = tokio::task::spawn_blocking(move || {
            pending
                .into_iter()
                .map(|(route, rx)| {
                    let r = rx
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap_or_else(|_| Err("audio device did not respond".into()));
                    (route, r)
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?;
        if let Some((route, Err(message))) = results.into_iter().find(|(_, r)| r.is_err()) {
            self.stop().await?;
            // The names of the programs would go to the logs with it.
            let source = match route.source {
                AudioSource::EveryProgram(_) => "every program".to_owned(),
                source => format!("{source:?}"),
            };
            return Err(Error::backend(format!(
                "audio source {source} failed: {message}"
            )));
        }
        Ok(())
    }

    fn problem(&self) -> Option<String> {
        voice::lock(&self.problem).clone()
    }

    fn programs(&self) -> TrackNames {
        self.names.clone()
    }

    fn forget_programs(&mut self) {
        self.names = TrackNames::default();
    }

    fn games(&self, games: Vec<(String, String)>) {
        *voice::lock(&self.games) = games;
    }

    async fn stop(&mut self) -> Result<()> {
        if let Some(stop) = self.stop.take() {
            stop.cancel();
        }
        let threads = std::mem::take(&mut self.threads);
        tokio::task::spawn_blocking(move || {
            for t in threads {
                let _ = t.join();
            }
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::audio::SILENT_OUTPUT;

    #[test]
    fn windows_10_separates_programs_when_a_trial_says_so() {
        let untried = || -> bool { panic!("nothing to try") };
        assert!(!separates_programs(None, untried));
        assert!(!separates_programs(Some(18363), untried));
        for build in [19041, 19045] {
            assert!(separates_programs(Some(build), || true));
            assert!(!separates_programs(Some(build), || false));
        }
        assert!(separates_programs(Some(20348), untried));
        assert!(separates_programs(Some(26200), untried));
    }

    #[test]
    fn a_packet_without_a_good_time_follows_the_previous_one() {
        let ms = Duration::from_millis;
        let (now, length) = (ms(60_000), ms(10));
        let at = |told, next| heard_at(told, next, now, length);
        assert_eq!(at(Some(ms(59_980)), Some(ms(59_000))), ms(59_980));
        assert_eq!(at(None, Some(ms(59_970))), ms(59_970));
        assert_eq!(at(None, None), ms(59_990));
        // Another clock, or the same moment for ever.
        assert_eq!(at(Some(ms(5)), Some(ms(59_970))), ms(59_970));
        assert_eq!(at(Some(ms(90_000)), None), ms(59_990));
        // The program was silent for a while.
        assert_eq!(at(None, Some(ms(50_000))), ms(59_990));
    }

    /// Records nothing: the streams are closed at once.
    #[test]
    #[ignore = "needs the sound of Windows"]
    fn streams_of_single_programs_open_here() {
        let begun = Instant::now();
        assert!(try_programs());
        println!("tried in {:?}", begun.elapsed());
    }

    #[test]
    fn a_missing_test_output_is_never_replaced() {
        let _ = ::wasapi::initialize_mta();
        let gone = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";
        for id in ["", "default", gone] {
            let error = output_device(Some(id)).unwrap_err();
            assert!(error.contains("MEDALCRAFT_TEST_AUDIO_OUTPUT"), "{error}");
        }
        for (id, _) in WasapiAudioCapturer::microphones() {
            assert!(output_device(Some(&id)).is_err(), "a microphone");
        }
        let Ok(device) = output_device(None) else {
            return;
        };
        let id = device.get_id().unwrap();
        let same = output_device(Some(&id)).unwrap();
        assert_eq!(same.get_id().unwrap(), id);
    }

    #[test]
    fn a_missing_microphone_is_neither_named_nor_replaced() {
        let _ = ::wasapi::initialize_mta();
        let gone = AudioSource::Microphone("Tajna Żaba (USB)".into());
        let Err(error) = open_client(&gone) else {
            panic!("another microphone was opened");
        };
        assert!(!error.contains("Żaba"), "{error}");
    }

    /// Needs an audio output device; loopback works even when nothing is playing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn system_loopback_starts_and_stops() {
        let mut cap = WasapiAudioCapturer::default();
        cap.separate_tracks(vec![TrackRoute {
            source: AudioSource::SystemOutput,
            track: TrackId::GAME_AUDIO,
        }])
        .unwrap();
        let (tx, mut rx) = mpsc::channel(512);
        match cap.capture_app_audio(tx, CancellationToken::new()).await {
            Ok(()) => {}
            Err(e) => {
                // "silent" is no device, so there is nothing to record.
                let silent = test_output().is_none_or(|id| id == SILENT_OUTPUT);
                assert!(silent, "{e}");
                eprintln!("skipping: no usable output device ({e})");
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        cap.stop().await.unwrap();
        // Silence yields no packets; anything received must be well-formed.
        while let Ok(p) = rx.try_recv() {
            assert_eq!(p.channels, 2);
            assert_eq!(p.sample_rate, 48_000);
            assert_eq!(p.samples.len() % 2, 0);
        }
    }

    #[test]
    fn a_lost_device_is_opened_again_until_the_route_stops() {
        let stop = CancellationToken::new();
        let mut runs = 0;
        keep_open(&stop, Duration::from_millis(1), || {
            runs += 1;
            if runs == 3 {
                stop.cancel();
            }
            true
        });
        assert_eq!(runs, 3);
        // The first failure is final: the engine reports it to the user.
        keep_open(&CancellationToken::new(), Duration::ZERO, || {
            runs += 1;
            false
        });
        assert_eq!(runs, 4);
    }

    #[test]
    fn rejects_duplicate_tracks() {
        let mut cap = WasapiAudioCapturer::default();
        let r = TrackRoute {
            source: AudioSource::SystemOutput,
            track: TrackId::GAME_AUDIO,
        };
        assert!(cap.separate_tracks(vec![r.clone(), r]).is_err());
    }
}
