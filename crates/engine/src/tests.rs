//! Engine behaviour against in-memory fakes: no FFmpeg, devices or GPU needed.
use super::*;
#[path = "tests/live.rs"]
mod live;

use async_trait::async_trait;
use medalcraft_capture::{library::FsClipLibrary, replay::GopReplayBuffer};
use medalcraft_core::{
    audio::{AudioPacket, AudioSource, AudioStream},
    config::{
        DetectionSettings, HotkeyEntry, Region, SecondChoice, SecondSource, TargetMode, Trigger,
    },
    detection::{Evidence, GameWindow, Runtime},
    events::{AutoClip, Followed, Happened, Happening, MarkKind},
    library::{ClipKind, DiskSpace},
    media::{Clip, Codec, MuxOptions, ProcessIdentity, RecordingRequest, TrackId},
    programs::{Category, Heard, Program, TrackNames},
    video::{
        Area, CaptureHealth, HardwareEncoder, ReplayBuffer, ScreenPermit, ScreenRequest, Sharing,
    },
    voice::{Phrase, Wanted},
};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

/// Finds nothing until somebody asks to look again so many times.
#[derive(Clone, Default)]
struct Probe(Arc<AtomicUsize>, Arc<AtomicBool>);
impl HardwareEncoder for Probe {
    fn forget(&self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
    fn capabilities(&self) -> Result<Vec<EncoderCapability>> {
        if self.0.load(Ordering::SeqCst) > 0 {
            return Ok(Vec::new());
        }
        let mut codecs = vec![Codec::H264, Codec::Hevc];
        codecs.extend(self.1.load(Ordering::SeqCst).then_some(Codec::Av1));
        Ok(vec![EncoderCapability {
            backend: EncoderBackend::Nvenc,
            codecs,
            gpu_import: true,
        }])
    }
}

type Shape = Option<(u32, u32)>;

#[derive(Clone, Default)]
struct VideoControl {
    running: Arc<AtomicBool>,
    starts: Arc<AtomicUsize>,
    targets: Arc<Mutex<Vec<CaptureTarget>>>,
    /// The size of the window, and the ones that had to stay.
    shape: Arc<Mutex<Shape>>,
    kept: Arc<Mutex<Vec<Shape>>>,
    codecs: Arc<Mutex<Vec<Codec>>>,
    fail_windows: Arc<AtomicBool>,
    fail_displays: Arc<AtomicBool>,
    refuse: Arc<AtomicBool>,
    fail_av1: Arc<AtomicBool>,
    probe: Probe,
}

struct FakeVideo {
    control: VideoControl,
    replay: GopReplayBuffer,
    probe: Probe,
    task: Option<tokio::task::JoinHandle<()>>,
    /// The shape of the window when the capture began.
    seen: Shape,
}

#[async_trait]
impl VideoCapturer for FakeVideo {
    async fn start(
        &mut self,
        config: VideoConfig,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.control
            .targets
            .lock()
            .unwrap()
            .push(config.target.clone());
        self.control.kept.lock().unwrap().push(config.canvas);
        self.seen = *self.control.shape.lock().unwrap();
        self.control
            .codecs
            .lock()
            .unwrap()
            .push(config.encoder.codec);
        if matches!(config.target, CaptureTarget::Window(_))
            && self.control.fail_windows.load(Ordering::SeqCst)
        {
            return Err(Error::backend("window not found"));
        }
        if !matches!(config.target, CaptureTarget::Window(_))
            && self.control.fail_displays.load(Ordering::SeqCst)
        {
            return Err(Error::backend("no display"));
        }
        if config.encoder.codec == Codec::Av1 && self.control.fail_av1.load(Ordering::SeqCst) {
            return Err(Error::backend("no capable devices"));
        }
        if self.control.refuse.load(Ordering::SeqCst) {
            return Err(Error::PermissionDenied("the screen was not shared".into()));
        }
        self.control.starts.fetch_add(1, Ordering::SeqCst);
        self.control.running.store(true, Ordering::SeqCst);
        let running = Arc::clone(&self.control.running);
        self.task = Some(tokio::spawn(async move {
            let mut i = 0u64;
            let mut tick = tokio::time::interval(Duration::from_millis(5));
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = tick.tick() => {}
                }
                if !running.load(Ordering::SeqCst) {
                    break;
                }
                let now = SessionClock::now();
                let packet = EncodedPacket {
                    track: TrackId::VIDEO,
                    codec: Codec::H264,
                    pts: now,
                    dts: now,
                    duration: Duration::from_millis(5),
                    keyframe: i.is_multiple_of(20),
                    data: vec![0u8; 100].into(),
                };
                i += 1;
                if packets.send(packet).await.is_err() {
                    break;
                }
            }
        }));
        Ok(())
    }
    async fn stop(&mut self) -> Result<()> {
        self.control.running.store(false, Ordering::SeqCst);
        if let Some(t) = self.task.take() {
            let _ = t.await;
        }
        Ok(())
    }
    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer {
        &mut self.replay
    }
    fn hardware_encoder(&self) -> &dyn HardwareEncoder {
        &self.probe
    }
    fn health(&self) -> CaptureHealth {
        CaptureHealth {
            running: self.control.running.load(Ordering::SeqCst),
            frames: 0,
            last_error: Some("fake device lost".into()),
            pipeline: "fake → nvenc".into(),
            canvas: self.seen,
            ..CaptureHealth::default()
        }
    }
}

#[derive(Default, Clone)]
struct AudioControl {
    problem: Arc<Mutex<Option<String>>>,
    routes: Arc<Mutex<Vec<TrackRoute>>>,
    /// The sound of the game is encoded so many milliseconds late; 0 = there is none.
    late: Arc<AtomicU64>,
    /// Every program can have its own track. The first is always heard, the second never, and
    /// the third as long as `third` says.
    every_program: Arc<AtomicBool>,
    third: Arc<AtomicBool>,
    names: Arc<Mutex<TrackNames>>,
    games: Arc<Mutex<Vec<(String, String)>>>,
}

struct FakeAudio(AudioControl);

#[async_trait]
impl AudioCapturer for FakeAudio {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        Ok(AudioCapabilities {
            per_application: true,
            process_tree: true,
            system_without: true,
            every_program: self.0.every_program.load(Ordering::SeqCst),
            separate_tracks: true,
        })
    }
    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        Ok(Vec::new())
    }
    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()> {
        *self.0.routes.lock().unwrap() = routes;
        Ok(())
    }
    fn problem(&self) -> Option<String> {
        self.0.problem.lock().unwrap().clone()
    }
    fn programs(&self) -> TrackNames {
        self.0.names.lock().unwrap().clone()
    }
    fn forget_programs(&mut self) {
        *self.0.names.lock().unwrap() = TrackNames::default();
    }
    fn games(&self, games: Vec<(String, String)>) {
        *self.0.games.lock().unwrap() = games;
    }
    async fn capture_app_audio(
        &mut self,
        _: mpsc::Sender<AudioPacket>,
        _: CancellationToken,
    ) -> Result<()> {
        Ok(())
    }
    async fn stop(&mut self) -> Result<()> {
        Ok(())
    }
}

struct FakeEncoder(AudioControl);
#[async_trait]
impl AudioEncoder for FakeEncoder {
    async fn start(
        &mut self,
        _: mpsc::Receiver<AudioPacket>,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if self.0.every_program.load(Ordering::SeqCst) {
            let control = self.0.clone();
            tokio::spawn(async move {
                while !cancel.is_cancelled() {
                    let at = SessionClock::now();
                    let third = control.third.load(Ordering::SeqCst);
                    for (n, heard) in [(0, true), (1, false), (2, third)] {
                        let packet = EncodedPacket {
                            track: TrackId::program(n),
                            codec: Codec::Aac,
                            pts: at,
                            dts: at,
                            duration: Duration::from_millis(5),
                            keyframe: true,
                            data: vec![0u8; if heard { 100 } else { 13 }].into(),
                        };
                        let _ = packets.send(packet).await;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            return Ok(());
        }
        let late = Duration::from_millis(self.0.late.load(Ordering::SeqCst));
        if late.is_zero() {
            return Ok(());
        }
        let step = Duration::from_millis(5);
        let mut at = SessionClock::now();
        tokio::spawn(async move {
            while !cancel.is_cancelled() {
                tokio::time::sleep(step).await;
                while at + late < SessionClock::now() {
                    let packet = EncodedPacket {
                        track: TrackId::GAME_AUDIO,
                        codec: Codec::Aac,
                        pts: at,
                        dts: at,
                        duration: step,
                        keyframe: true,
                        data: vec![0u8; 10].into(),
                    };
                    let _ = packets.send(packet).await;
                    at += step;
                }
            }
        });
        Ok(())
    }
    async fn stop(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Reports what the test sends; the second one only applies the list of ignored games.
struct ScriptedDetector(
    Arc<Mutex<Option<mpsc::Receiver<GameEvent>>>>,
    DetectionSettings,
);
#[async_trait]
impl GameDetector for ScriptedDetector {
    async fn get_process_info(&self, _: &ProcessIdentity) -> Result<Option<ProcessInfo>> {
        Ok(None)
    }
    async fn snapshot(&self) -> Result<Vec<ProcessInfo>> {
        Ok(Vec::new())
    }
    async fn watch(
        &mut self,
        known: Vec<ProcessInfo>,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()> {
        for game in known.into_iter().filter(|g| self.1.ignores(&g.file)) {
            let _ = events.send(GameEvent::GameExited(game.identity)).await;
        }
        let rx = self.0.lock().unwrap().take();
        let Some(mut rx) = rx else { return Ok(()) };
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                e = rx.recv() => match e {
                    Some(e) => { let _ = events.send(e).await; }
                    None => return Ok(()),
                }
            }
        }
    }
}

/// Takes the given time to write a clip and may fail once. The file says when its video and its sound end.
#[derive(Default)]
struct FileMuxer(Duration, Arc<AtomicUsize>);
#[async_trait]
impl ClipMuxer for FileMuxer {
    async fn write(
        &self,
        packets: Vec<EncodedPacket>,
        destination: PathBuf,
        options: MuxOptions,
    ) -> Result<Clip> {
        assert!(packets.first().is_some_and(|p| p.keyframe));
        tokio::time::sleep(self.0).await;
        // The number says which of the next files fails; 0 = none.
        let count = |n: usize| n.checked_sub(1);
        if self.1.try_update(Ordering::SeqCst, Ordering::SeqCst, count) == Ok(1) {
            return Err(Error::Storage("no room".into()));
        }
        let end = |video| {
            let of_kind = packets.iter().filter(|p| p.codec.is_video() == video);
            of_kind.map(|p| p.end().as_micros()).max().unwrap_or(0)
        };
        std::fs::write(&destination, format!("{} {}", end(true), end(false)))?;
        let start = packets.first().unwrap().pts;
        let end = packets.last().unwrap().end();
        let mut tracks = vec![TrackId::VIDEO];
        let mut programs = Vec::new();
        // The real one leaves silent tracks out.
        for p in packets
            .iter()
            .filter(|p| p.track.program_number().is_some() && !p.is_silence())
        {
            if !tracks.contains(&p.track) {
                tracks.push(p.track);
                programs.push(options.programs.program(p.track).unwrap_or_default());
            }
        }
        Ok(Clip {
            path: destination,
            duration: end - start,
            tracks,
            programs,
        })
    }
}

/// Writes one line per packet into a single file.
struct LineRecorder;
impl StreamRecorder for LineRecorder {
    fn record(
        &self,
        mut request: RecordingRequest,
        mut packets: mpsc::Receiver<EncodedPacket>,
    ) -> Result<()> {
        let (mut path, mut text) = (None, String::new());
        let (mut start, mut end) = (Duration::ZERO, Duration::ZERO);
        while let Some(p) = packets.blocking_recv() {
            if path.is_none() {
                assert!(p.keyframe);
                start = p.pts;
                path = Some((request.next_file)(p.pts)?);
            }
            request
                .bytes
                .fetch_add(p.data.len() as u64, Ordering::Relaxed);
            end = p.end();
            let sound = if p.codec.is_video() { "" } else { "sound" };
            text.push_str(&format!("{}{sound}\n", p.pts.as_micros()));
        }
        let Some(path) = path else { return Ok(()) };
        std::fs::write(&path, text)?;
        (request.finished)(Clip {
            path,
            duration: end - start,
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        });
        Ok(())
    }
    fn repair(&self, path: &std::path::Path, _: &TrackNames) -> Result<Clip> {
        if std::fs::read(path)?.starts_with(b"broken") {
            return Err(Error::format("no video"));
        }
        Ok(Clip {
            path: path.to_path_buf(),
            duration: Duration::from_secs(9),
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        })
    }
}

/// Writes the name of the target instead of a picture.
struct NoteGrabber;
#[async_trait]
impl FrameGrabber for NoteGrabber {
    async fn grab(&self, target: CaptureTarget, _cursor: bool, to: &std::path::Path) -> Result<()> {
        if target == CaptureTarget::Display("7".into()) {
            return Err(Error::backend("no picture to take"));
        }
        Ok(std::fs::write(to, format!("{target:?}"))?)
    }
}

#[derive(Clone, Default)]
struct HotkeyControl {
    sender: Arc<Mutex<Option<mpsc::Sender<HotkeyEvent>>>>,
    registered: Arc<Mutex<Vec<String>>>,
    chords: Arc<Mutex<Vec<Chord>>>,
}
struct FakeHotkeys(HotkeyControl);
impl HotkeyService for FakeHotkeys {
    fn start(
        &mut self,
        chords: Vec<Chord>,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(usize, String)>> {
        let keys: Vec<String> = chords.iter().map(|c| c.keys.unwrap().to_string()).collect();
        let taken = keys.iter().enumerate().filter(|(_, k)| *k == "Ctrl+F1");
        let failed = taken.map(|(i, _)| (i, "taken".into())).collect();
        self.0.registered.lock().unwrap().extend(keys);
        *self.0.chords.lock().unwrap() = chords;
        *self.0.sender.lock().unwrap() = Some(events);
        Ok(failed)
    }
    fn stop(&mut self) {}
}

#[derive(Clone, Default)]
struct VoiceControl {
    started: Arc<Mutex<Vec<Wanted>>>,
    /// Missing while nobody listens.
    sender: Arc<Mutex<Option<mpsc::Sender<VoiceEvent>>>>,
}

impl VoiceListener for VoiceControl {
    fn start(&mut self, wanted: Wanted, events: mpsc::Sender<VoiceEvent>) -> Result<()> {
        self.started.lock().unwrap().push(wanted);
        events.try_send(VoiceEvent::Ready).unwrap();
        *self.sender.lock().unwrap() = Some(events);
        Ok(())
    }
    fn stop(&mut self) {
        *self.sender.lock().unwrap() = None;
    }
}

/// What the work on smaller clips does.
#[derive(Clone, Default)]
struct EditorControl {
    /// It does not end before this is set.
    go: Arc<AtomicBool>,
    /// How many times it began, and how many times it was interrupted.
    begun: Arc<AtomicUsize>,
    stopped: Arc<AtomicUsize>,
    /// Errors for the next of them.
    errors: Arc<Mutex<Vec<Error>>>,
    /// New versions of clips are not ready before this is unset.
    waits: Arc<AtomicBool>,
    /// The game (false) or the second picture (true) does not get below a limit.
    too_long: Arc<Mutex<Option<bool>>>,
    /// Does the work for real.
    real: Arc<Mutex<Option<Arc<medalcraft_capture::edit::FfmpegClipEditor>>>>,
}

/// "Renders" by writing the edit range into the destination.
struct CopyEditor(EditorControl);

#[async_trait]
impl ClipEditor for CopyEditor {
    async fn render(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: medalcraft_core::edit::RenderProgress,
        _: CancellationToken,
    ) -> Result<Clip> {
        let too_long = *self.0.too_long.lock().unwrap();
        let second = source.to_string_lossy().contains("second screen");
        if edit.max_megabytes > 0 && too_long == Some(second) {
            return Err(Error::unsupported(medalcraft_capture::edit::fit::TOO_LONG));
        }
        progress(0.5);
        tokio::time::sleep(Duration::from_millis(100)).await;
        std::fs::write(&destination, format!("{}-{}", edit.start_ms, edit.end_ms))?;
        Ok(Clip {
            path: destination,
            duration: Duration::from_millis(edit.length_ms()),
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        })
    }
    async fn compose(
        &self,
        parts: medalcraft_core::edit::Composition,
        destination: PathBuf,
        _: medalcraft_core::edit::RenderProgress,
        _: CancellationToken,
    ) -> Result<Clip> {
        assert!(parts.game.0.is_file() && parts.second.0.is_file());
        let text = format!("{:?} {}", parts.layout, parts.max_megabytes);
        std::fs::write(&destination, text)?;
        Ok(Clip {
            path: destination,
            duration: Duration::from_secs(1),
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        })
    }
    async fn remake(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: medalcraft_core::edit::RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip> {
        while self.0.waits.load(Ordering::SeqCst) {
            if cancel.is_cancelled() {
                std::fs::write(&destination, "half")?;
                return Err(Error::Cancelled);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let made = self.render(source, edit, destination, progress, cancel);
        let made = made.await?;
        match self.0.errors.lock().unwrap().pop() {
            Some(e) => Err(e),
            None => Ok(made),
        }
    }
    async fn shrink(
        &self,
        source: PathBuf,
        megabytes: u32,
        destination: PathBuf,
        progress: medalcraft_core::edit::RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        assert!(source.is_file());
        self.0.begun.fetch_add(1, Ordering::SeqCst);
        progress(0.5);
        while !self.0.go.load(Ordering::SeqCst) {
            if cancel.is_cancelled() {
                self.0.stopped.fetch_add(1, Ordering::SeqCst);
                return Err(Error::Cancelled);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if let Some(e) = self.0.errors.lock().unwrap().pop() {
            return Err(e);
        }
        let real = self.0.real.lock().unwrap().clone();
        if let Some(real) = real {
            return real
                .shrink(source, megabytes, destination, progress, cancel)
                .await;
        }
        std::fs::write(&destination, format!("{megabytes} MB"))?;
        Ok(())
    }
    async fn frame(
        &self,
        _: PathBuf,
        edit: ClipEdit,
        at_ms: u64,
        destination: PathBuf,
    ) -> Result<()> {
        std::fs::write(&destination, format!("{at_ms}-{}", edit.pan))?;
        Ok(())
    }
    async fn sound(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: medalcraft_core::edit::RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let made = self.render(source, edit, destination, progress, cancel);
        made.await.map(|_| ())
    }
    async fn gif(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: medalcraft_core::edit::RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let made = self.render(source, edit, destination, progress, cancel);
        made.await.map(|_| ())
    }
}

/// Two monitors, of which the second one is 1920x1080 to the left, and one program.
#[derive(Clone)]
struct FakeScreens {
    monitors: Arc<Mutex<Vec<medalcraft_core::video::Monitor>>>,
    window: Arc<Mutex<Option<medalcraft_core::video::ProgramWindow>>>,
    filled: Arc<Mutex<Option<String>>>,
}

impl Default for FakeScreens {
    fn default() -> Self {
        let monitor = |id: &str, handle, x, width, height| medalcraft_core::video::Monitor {
            id: id.into(),
            handle,
            area: medalcraft_core::video::Area {
                x,
                y: 0,
                width,
                height,
            },
        };
        let monitors = vec![
            monitor("BIG#1", 1, 0, 3440, 1440),
            monitor("SMALL#2", 2, -1920, 1920, 1080),
        ];
        Self {
            monitors: Arc::new(Mutex::new(monitors)),
            window: Arc::default(),
            filled: Arc::default(),
        }
    }
}

impl medalcraft_core::video::Screens for FakeScreens {
    fn monitors(&self) -> Vec<medalcraft_core::video::Monitor> {
        self.monitors.lock().unwrap().clone()
    }
    fn window_of(&self, _: &str) -> Option<medalcraft_core::video::ProgramWindow> {
        self.window.lock().unwrap().clone()
    }
    fn filled_by(&self, _: u64) -> Option<String> {
        self.filled.lock().unwrap().clone()
    }
}

/// Remembers what it was asked for and finds everything.
#[derive(Clone, Default)]
struct FakeIcons {
    played: Arc<Mutex<Vec<String>>>,
    searched: Arc<Mutex<Vec<Vec<String>>>>,
}

impl IconStore for FakeIcons {
    fn keep(&self, _: &str, _: &std::path::Path) {}
    fn keep_game(&self, game: &ProcessInfo) -> bool {
        self.played.lock().unwrap().push(game.name.clone());
        true
    }
    fn find_games(&self, names: &[String]) -> bool {
        self.searched.lock().unwrap().push(names.to_vec());
        !names.is_empty()
    }
    fn game_names(&self) -> HashMap<String, String> {
        let played = self.played.lock().unwrap();
        played
            .iter()
            .map(|n| (n.to_lowercase(), n.clone()))
            .collect()
    }
}

/// Games that say what the test wants.
#[derive(Clone, Default)]
struct FakeGames {
    followed: Arc<Mutex<Vec<Followed>>>,
    news: Arc<Mutex<Option<mpsc::Sender<GameNews>>>>,
}

impl GameEvents for FakeGames {
    fn follow(&mut self, wanted: Followed, news: &mpsc::Sender<GameNews>) {
        self.followed.lock().unwrap().push(wanted);
        *self.news.lock().unwrap() = Some(news.clone());
    }
}

struct Harness {
    handle: EngineHandle,
    task: tokio::task::JoinHandle<()>,
    games: mpsc::Sender<GameEvent>,
    video: VideoControl,
    second: VideoControl,
    camera: VideoControl,
    screens: FakeScreens,
    audio: AudioControl,
    hotkeys: HotkeyControl,
    voice: VoiceControl,
    live: live::Control,
    says: FakeGames,
    editor: EditorControl,
    icons: FakeIcons,
    /// Free space the library reports.
    free: Arc<AtomicU64>,
    dir: tempfile::TempDir,
}

fn harness(settings: Settings) -> Harness {
    harness_with(settings, FileMuxer::default())
}

fn harness_with(settings: Settings, muxer: FileMuxer) -> Harness {
    harness_in(tempfile::tempdir().unwrap(), settings, muxer)
}

fn harness_in(dir: tempfile::TempDir, settings: Settings, muxer: FileMuxer) -> Harness {
    harness_on(dir, settings, muxer, None)
}

/// A desktop that asks. The test answers.
#[derive(Clone, Default)]
struct FakeScreen {
    asked: Arc<Mutex<Vec<ScreenRequest>>>,
    answers: Arc<Mutex<Option<mpsc::Receiver<bool>>>>,
    shared: Arc<AtomicBool>,
    /// Questions that nobody waits for any more.
    dropped: Arc<AtomicUsize>,
}

struct FakePermit(Arc<AtomicBool>);

impl ScreenPermit for FakePermit {
    fn is_alive(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Drop for FakePermit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[async_trait]
impl ScreenAccess for FakeScreen {
    async fn ask(&self, request: ScreenRequest) -> Result<Arc<dyn ScreenPermit>> {
        struct Pending(Arc<AtomicUsize>, bool);
        impl Drop for Pending {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        self.asked.lock().unwrap().push(request);
        let mut pending = Pending(Arc::clone(&self.dropped), false);
        let answer = std::future::poll_fn(|cx| {
            let mut answers = self.answers.lock().unwrap();
            answers.as_mut().unwrap().poll_recv(cx)
        })
        .await;
        pending.1 = true;
        if answer != Some(true) {
            return Err(Error::PermissionDenied("the screen was not shared".into()));
        }
        self.shared.store(true, Ordering::SeqCst);
        Ok(Arc::new(FakePermit(Arc::clone(&self.shared))))
    }
}

/// Stands for a build without the `cloud` feature.
const NO_UPLOADS: &str = "no uploads";
const SLOW: &str = "slow";

/// `prepare` changes the sound before the engine starts.
fn harness_that(settings: Settings, prepare: impl FnOnce(&AudioControl)) -> Harness {
    let audio = AudioControl::default();
    prepare(&audio);
    let dir = tempfile::tempdir().unwrap();
    harness_with_sound(dir, settings, FileMuxer::default(), None, audio)
}

fn harness_on(
    dir: tempfile::TempDir,
    settings: Settings,
    muxer: FileMuxer,
    screen: Option<FakeScreen>,
) -> Harness {
    harness_with_sound(dir, settings, muxer, screen, AudioControl::default())
}

fn harness_with_sound(
    dir: tempfile::TempDir,
    settings: Settings,
    muxer: FileMuxer,
    screen: Option<FakeScreen>,
    audio: AudioControl,
) -> Harness {
    let video = VideoControl::default();
    let (second, screens) = (VideoControl::default(), FakeScreens::default());
    let sound = audio.clone();
    let hotkeys = HotkeyControl::default();
    let voice = VoiceControl::default();
    let live = live::Control::default();
    let says = FakeGames::default();
    let editor = EditorControl::default();
    let icons = FakeIcons::default();
    let (games_tx, games_rx) = mpsc::channel(8);
    let slot = Arc::new(Mutex::new(Some(games_rx)));
    let free = Arc::new(AtomicU64::new(100 << 30));
    let left = Arc::clone(&free);
    let library = FsClipLibrary::new(dir.path(), None)
        .unwrap()
        .with_space(Box::new(move |_| {
            Ok(DiskSpace {
                free: left.load(Ordering::SeqCst),
                total: 500 << 30,
            })
        }));
    let camera = VideoControl::default();
    let services = EngineServices {
        camera: Some(crate::CameraServices {
            video: Box::new(FakeVideo {
                control: camera.clone(),
                replay: GopReplayBuffer::default(),
                probe: Probe::default(),
                task: None,
                seen: None,
            }),
            buffer: Box::new(GopReplayBuffer::default()),
        }),
        second: Some(SecondServices {
            video: Box::new(FakeVideo {
                control: second.clone(),
                replay: GopReplayBuffer::default(),
                probe: Probe::default(),
                task: None,
                seen: None,
            }),
            buffer: Box::new(GopReplayBuffer::default()),
            screens: Arc::new(screens.clone()),
        }),
        video: Box::new(FakeVideo {
            control: video.clone(),
            replay: GopReplayBuffer::default(),
            probe: video.probe.clone(),
            task: None,
            seen: None,
        }),
        audio: Box::new(FakeAudio(audio.clone())),
        audio_encoder: Box::new(move |_| Box::new(FakeEncoder(sound.clone()))),
        detector: Box::new(move |s| {
            Ok(Box::new(ScriptedDetector(
                Arc::clone(&slot),
                s.detection.clone(),
            )))
        }),
        muxer: Arc::new(muxer),
        recorder: Arc::new(LineRecorder),
        icons: Some(Arc::new(icons.clone())),
        grabber: Arc::new(NoteGrabber),
        screen: screen.map(|s| Arc::new(s) as Arc<dyn ScreenAccess>),
        library: Arc::new(library),
        editor: Arc::new(CopyEditor(editor.clone())),
        hotkeys: Box::new(FakeHotkeys(hotkeys.clone())),
        voice: Some(Box::new(voice.clone())),
        live: Some(Arc::new(live.clone())),
        events: Some(Box::new(says.clone())),
        memory: Some(16 << 30),
        uploads: (settings.cloud.client_id != NO_UPLOADS).then(|| Arc::new(FakeUploads) as _),
    };
    let (handle, task) = spawn(services, settings);
    Harness {
        handle,
        task,
        games: games_tx,
        video,
        second,
        camera,
        screens,
        audio,
        hotkeys,
        voice,
        live,
        says,
        editor,
        icons,
        free,
        dir,
    }
}

fn game(pid: u32, name: &str) -> ProcessInfo {
    ProcessInfo {
        identity: ProcessIdentity {
            pid,
            started_at_unix_ms: 99,
        },
        name: name.into(),
        file: format!("{name}.exe"),
        executable: PathBuf::from(format!("C:/Games/{name}/{name}.exe")),
        parent: None,
        why: Evidence::Known,
        runtime: Runtime::Native,
        protected: false,
        steam_app_id: None,
        window: Some(GameWindow {
            handle: u64::from(pid),
            minimized: false,
            size: None,
        }),
    }
}

async fn wait_for(
    handle: &EngineHandle,
    what: &str,
    f: impl Fn(&EngineStatus) -> bool,
) -> EngineStatus {
    let mut rx = handle.watch();
    let result = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            {
                let s = rx.borrow_and_update().clone();
                if f(&s) {
                    return s;
                }
            }
            if rx.changed().await.is_err() {
                panic!("engine stopped while waiting for {what}");
            }
        }
    })
    .await;
    result.unwrap_or_else(|_| panic!("timed out waiting for {what}: {:?}", handle.status().state))
}

/// For what happens outside the status of the engine.
async fn eventually(what: &str, f: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !f() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

async fn next_event(
    events: &mut broadcast::Receiver<EngineEvent>,
    f: impl Fn(&EngineEvent) -> bool,
) -> EngineEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = events.recv().await.expect("event stream");
            if f(&e) {
                return e;
            }
        }
    })
    .await
    .expect("event in time")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn games_trigger_records_saves_and_stops() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Games;
    settings.clips.clip_seconds = 1;
    let h = harness(settings);
    let mut events = h.handle.events();
    let s = wait_for(&h.handle, "hotkey registered", |s| s.hotkey.is_some()).await;
    assert_eq!(s.state(), EngineState::Idle);
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 0);
    assert_eq!(
        h.hotkeys.registered.lock().unwrap().as_slice(),
        ["F8", "Shift+F8", "Ctrl+F8"]
    );

    h.games
        .send(GameEvent::GameStarted(game(7, "Hades II")))
        .await
        .unwrap();
    let s = wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(s.game.as_deref(), Some("Hades II"));
    assert_eq!(s.encoder, Some(EncoderBackend::Nvenc));
    assert_eq!(s.audio_tracks, 2, "the game and the conversation");
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;

    // Global hotkey saves a clip labelled with the running game.
    let hotkey = h.hotkeys.sender.lock().unwrap().clone().unwrap();
    hotkey.send(HotkeyEvent::Pressed(0)).await.unwrap();
    let saved = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip: record, .. } = saved else {
        unreachable!()
    };
    assert_eq!(record.game.as_deref(), Some("Hades II"));
    assert!(record.path.is_file());
    let s = wait_for(&h.handle, "library refresh", |s| s.clips.len() == 1).await;
    assert_eq!(s.saving, 0);

    h.games
        .send(GameEvent::GameExited(game(7, "Hades II").identity))
        .await
        .unwrap();
    wait_for(&h.handle, "stopped", |s| s.state() == EngineState::Idle).await;
    // Buffer survives the session: a post-game clip still works and keeps the label.
    h.handle
        .send(Command::SaveClip { seconds: Some(1) })
        .await
        .unwrap();
    let saved = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip: record, .. } = saved else {
        unreachable!()
    };
    assert_eq!(record.game.as_deref(), Some("Hades II"));

    // Later the old video is gone and the hotkey says that nothing is recorded.
    wait_for(&h.handle, "empty buffer", |s| s.buffered.is_zero()).await;
    hotkey.send(HotkeyEvent::Pressed(0)).await.unwrap();
    let failed = next_event(&mut events, |e| {
        matches!(
            e,
            EngineEvent::SaveFailed(_) | EngineEvent::ClipSaved { .. }
        )
    })
    .await;
    assert!(matches!(failed, EngineEvent::SaveFailed(m) if m.starts_with("nothing to save yet")));

    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_commands_override_always_trigger() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    let h = harness(settings);
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StopCapture).await.unwrap();
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "capturing again", |s| s.is_capturing()).await;
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 2);
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_waits_for_a_clip_that_is_being_written() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    let h = harness_with(
        settings,
        FileMuxer(Duration::from_millis(1500), Arc::default()),
    );
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    h.handle
        .send(Command::SaveClip { seconds: Some(1) })
        .await
        .unwrap();
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
    let saved = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    assert!(matches!(saved, EngineEvent::ClipSaved { clip: c, .. } if c.path.is_file()));
}

/// Presses and releases go through the task that waits for held keys.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_hotkey_saves_once_and_a_short_press_does_not() {
    let mut settings = always();
    settings.clips.clip_seconds = 1;
    settings.hotkeys.hold = vec![HotkeyAction::SaveClip];
    settings.hotkeys.hold_ms = 300;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    let keys = || h.hotkeys.sender.lock().unwrap().clone().unwrap();
    let down = HotkeyEvent::Pressed(0);
    let up = HotkeyEvent::Released(0);
    let begun = |events: &mut broadcast::Receiver<EngineEvent>| {
        std::iter::from_fn(|| events.try_recv().ok())
            .filter(|e| matches!(e, EngineEvent::SaveStarted { .. } | EngineEvent::SaveBusy))
            .count()
    };
    for (held, saves) in [(50, 0), (900, 1)] {
        keys().send(down.clone()).await.unwrap();
        for _ in 0..held / 50 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            // The keyboard repeats the key.
            keys().send(down.clone()).await.unwrap();
        }
        keys().send(up.clone()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(begun(&mut events), saves, "held for {held} ms");
    }

    // Other settings while the key is down: the old press is forgotten.
    keys().send(down.clone()).await.unwrap();
    settings.hotkeys.hold_ms = 400;
    let new = Box::new(settings.clone());
    h.handle.send(Command::ReloadSettings(new)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    keys().send(up.clone()).await.unwrap();
    assert_eq!(begun(&mut events), 0);
    settings.hotkeys.hold.clear();
    let new = Box::new(settings);
    h.handle.send(Command::ReloadSettings(new)).await.unwrap();
    wait_for(&h.handle, "no holding", |s| {
        s.settings.hotkeys.hold.is_empty()
    })
    .await;
    keys().send(down).await.unwrap();
    let started = |e: &EngineEvent| matches!(e, EngineEvent::SaveStarted { .. });
    next_event(&mut events, started).await;
    finish(h).await;
}

/// The events about saving, up to the last one that is expected.
async fn story(events: &mut broadcast::Receiver<EngineEvent>, length: usize) -> Vec<&'static str> {
    let mut story = Vec::new();
    while story.len() < length {
        let e = next_event(events, |_| true).await;
        story.push(match e {
            EngineEvent::SaveStarted { .. } => "started",
            EngineEvent::SaveUndone => "undone",
            EngineEvent::SaveBusy => "busy",
            EngineEvent::ClipSaved { .. } => "saved",
            EngineEvent::SaveFailed(_) => "failed",
            _ => continue,
        });
    }
    story
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_player_hears_about_a_clip_before_it_is_written() {
    let slow = FileMuxer(Duration::from_millis(1500), Arc::default());
    let mut settings = two_pictures();
    settings.clips.clip_seconds = 60;
    let h = harness_with(settings, slow);
    let mut events = h.handle.events();
    with_both(&h).await;
    let asked = Instant::now();
    press(&h, HotkeyAction::SaveClip).await;
    let started = |e: &EngineEvent| matches!(e, EngineEvent::SaveStarted { .. });
    let EngineEvent::SaveStarted { length, short, .. } = next_event(&mut events, started).await
    else {
        unreachable!()
    };
    assert!(asked.elapsed() < Duration::from_millis(700));
    // The last picture lasts a moment longer; the file takes 1.5 s.
    let told = SessionClock::now() + Duration::from_millis(100);
    assert!(short && length > Duration::from_millis(400));
    // The same clip again and again is one clip; another length is another one.
    press(&h, HotkeyAction::SaveClip).await;
    press(&h, HotkeyAction::SaveClip).await;
    let other = Command::SaveClip { seconds: Some(1) };
    h.handle.send(other).await.unwrap();
    // Each of the two has two files and is told about once.
    let mut story = story(&mut events, 5).await;
    // The command does not take the way of the keys, so it may be first.
    story[..3].sort_unstable();
    assert_eq!(story, ["busy", "busy", "started", "saved", "saved"]);
    let s = wait_for(&h.handle, "clips", |s| s.clips.len() == 2 && s.saving == 0).await;
    assert!(s.clips.iter().all(|c| c.second.is_some()));
    // The clip ended when the key went down, not when the file was ready.
    let end = s.clips.iter().map(end_of).min().unwrap();
    assert!(Duration::from_micros(end) <= told, "{end} {told:?}");
    press(&h, HotkeyAction::SaveClip).await;
    next_event(&mut events, started).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_later_press_saves_another_clip_while_the_first_is_written() {
    let slow = FileMuxer(Duration::from_millis(3000), Arc::default());
    let h = harness_with(always(), slow);
    let mut events = h.handle.events();
    wait_for(&h.handle, "video", |s| s.buffer_bytes > 0).await;
    press(&h, HotkeyAction::SaveClip).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    press(&h, HotkeyAction::SaveClip).await;
    let told = story(&mut events, 4).await;
    assert_eq!(told, ["started", "started", "saved", "saved"]);
    wait_for(&h.handle, "clips", |s| s.clips.len() == 2 && s.saving == 0).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_that_is_not_written_is_taken_back() {
    let broken = FileMuxer(Duration::ZERO, Arc::new(AtomicUsize::new(1)));
    let h = harness_with(always(), broken);
    let mut events = h.handle.events();
    wait_for(&h.handle, "video", |s| s.buffer_bytes > 0).await;
    press(&h, HotkeyAction::SaveClip).await;
    let told = story(&mut events, 3).await;
    assert_eq!(told, ["started", "undone", "failed"]);
    h.handle.send(Command::RetryClip).await.unwrap();
    assert_eq!(story(&mut events, 2).await, ["started", "saved"]);
    // Without space it is known at once, and nobody hears about a saved clip.
    h.free.store(10 << 20, Ordering::SeqCst);
    press(&h, HotkeyAction::SaveClip).await;
    assert_eq!(story(&mut events, 1).await, ["failed"]);
    h.free.store(50 << 30, Ordering::SeqCst);
    h.handle.send(Command::RetryClip).await.unwrap();
    assert_eq!(story(&mut events, 2).await, ["started", "saved"]);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn save_without_buffer_reports_failure() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    h.handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::SaveFailed(_))).await;
    assert!(matches!(e, EngineEvent::SaveFailed(m) if m.contains("nothing to save")));
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capture_fault_restarts_with_backoff() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.video.fail_displays.store(true, Ordering::SeqCst);
    h.video.running.store(false, Ordering::SeqCst); // device lost
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::CaptureFailed(_))).await;
    assert_eq!(e, EngineEvent::CaptureFailed("fake device lost".into()));
    wait_for(&h.handle, "faulted", |s| {
        matches!(s.state(), EngineState::Faulted(_))
    })
    .await;
    h.video.fail_displays.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "restarted", |s| s.is_capturing()).await;
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 2);
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

/// A driver that is just being updated must not stop recording until the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_encoder_is_looked_for_again_and_reported_once() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    h.video.probe.0.store(2, Ordering::SeqCst);
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let mut failures = 0;
    while let Ok(e) = events.try_recv() {
        failures += usize::from(matches!(e, EngineEvent::CaptureFailed(_)));
    }
    assert_eq!(failures, 1);
    finish(h).await;
}

/// The settings may come from a computer with a newer graphics card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_an_encoder_for_av1_the_recording_goes_on_in_h264() {
    let mut settings = Settings::default();
    settings.capture.codec = medalcraft_core::config::CodecChoice::Av1;
    let h = harness(settings);
    let mut events = h.handle.events();
    for _ in 0..2 {
        h.handle.send(Command::StartCapture).await.unwrap();
        wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
        h.handle.send(Command::StopCapture).await.unwrap();
        wait_for(&h.handle, "stopped", |s| !s.is_capturing()).await;
    }
    assert_eq!(*h.video.codecs.lock().unwrap(), [Codec::H264; 2]);
    let mut told = 0;
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(e, EngineEvent::CaptureFailed(_)));
        told += usize::from(matches!(e, EngineEvent::Warning(w) if w == NO_AV1));
    }
    assert_eq!(told, 1);
    finish(h).await;
}

/// An encoder that passed its test may refuse a real recording.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn av1_that_never_starts_gives_way_to_h264() {
    let h = harness(Settings::default());
    h.video.probe.1.store(true, Ordering::SeqCst);
    h.video.fail_av1.store(true, Ordering::SeqCst);
    let mut events = h.handle.events();
    let mut settings = Settings::default();
    settings.capture.codec = medalcraft_core::config::CodecChoice::Av1;
    let reload = |s: &Settings| Command::ReloadSettings(Box::new(s.clone()));
    h.handle.send(reload(&settings)).await.unwrap();
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let codecs = || std::mem::take(&mut *h.video.codecs.lock().unwrap());
    assert_eq!(codecs(), [Codec::Av1, Codec::Av1, Codec::H264]);
    let (mut failed, mut told) = (0, 0);
    while let Ok(e) = events.try_recv() {
        failed += usize::from(matches!(e, EngineEvent::CaptureFailed(_)));
        told += usize::from(matches!(e, EngineEvent::Warning(w) if w == NO_AV1));
    }
    assert_eq!((failed, told), (1, 1));
    // The next recordings do not try again until the encoder is chosen anew.
    h.handle.send(Command::StopCapture).await.unwrap();
    wait_for(&h.handle, "stopped", |s| !s.is_capturing()).await;
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(codecs(), [Codec::H264]);
    h.video.fail_av1.store(false, Ordering::SeqCst);
    settings.capture.allow_software_fallback ^= true;
    h.handle.send(reload(&settings)).await.unwrap();
    let last = Arc::clone(&h.video.codecs);
    eventually("AV1 again", || {
        last.lock().unwrap().last() == Some(&Codec::Av1)
    })
    .await;
    finish(h).await;
}

/// The screen is to blame, so the codec stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_screen_does_not_take_av1_away() {
    let mut settings = Settings::default();
    settings.capture.codec = medalcraft_core::config::CodecChoice::Av1;
    let h = harness(settings);
    h.video.probe.1.store(true, Ordering::SeqCst);
    h.video.fail_displays.store(true, Ordering::SeqCst);
    let mut events = h.handle.events();
    h.handle.send(Command::StartCapture).await.unwrap();
    let codecs = Arc::clone(&h.video.codecs);
    eventually("two tries", || codecs.lock().unwrap().len() >= 3).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    h.video.fail_displays.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(codecs.lock().unwrap().last(), Some(&Codec::Av1));
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(e, EngineEvent::Warning(w) if w == NO_AV1));
    }
    finish(h).await;
}

/// Entering or leaving full screen ends the display source for a moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_picture_resumes_and_keeps_the_buffer() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(900)
    })
    .await;
    h.video.running.store(false, Ordering::SeqCst);
    let starts = Arc::clone(&h.video.starts);
    let s = wait_for(&h.handle, "resumed", |_| starts.load(Ordering::SeqCst) == 2).await;
    assert!(s.is_capturing());
    let s = wait_for(&h.handle, "old and new pictures", |s| {
        s.buffered > Duration::from_millis(1900)
    })
    .await;
    assert!(s.is_capturing() && s.last_error.is_none());
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(e, EngineEvent::CaptureFailed(_)), "{e:?}");
    }
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_recording_keeps_the_size_of_its_picture() {
    let mut settings = Settings::default();
    settings.capture.target = medalcraft_core::config::TargetMode::GameWindow;
    let h = harness(settings);
    let (wide, small) = (Some((2580, 1080)), Some((1280, 720)));
    *h.video.shape.lock().unwrap() = wide;
    let started = GameEvent::GameStarted(game(9, "Deadlock"));
    h.games.send(started).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    let starts = Arc::clone(&h.video.starts);
    let kept = Arc::clone(&h.video.kept);
    // Twice, so the size is the one from the beginning and not the last one.
    for again in [2, 3] {
        *h.video.shape.lock().unwrap() = small;
        h.video.running.store(false, Ordering::SeqCst);
        wait_for(&h.handle, "back", |_| {
            starts.load(Ordering::SeqCst) == again
        })
        .await;
    }
    assert_eq!(*kept.lock().unwrap(), [None, wide, wide]);
    h.handle.send(Command::StopRecording).await.unwrap();
    wait_for(&h.handle, "own shape", |_| {
        starts.load(Ordering::SeqCst) == 4
    })
    .await;
    assert_eq!(kept.lock().unwrap().last(), Some(&None));
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resized_window_goes_on() {
    let mut settings = Settings::default();
    settings.capture.target = medalcraft_core::config::TargetMode::GameWindow;
    let h = harness(settings);
    let started = GameEvent::GameStarted(game(9, "Deadlock"));
    h.games.send(started).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let starts = Arc::clone(&h.video.starts);
    for again in [2, 3] {
        h.video.running.store(false, Ordering::SeqCst);
        wait_for(&h.handle, "back", |_| {
            starts.load(Ordering::SeqCst) == again
        })
        .await;
    }
    // Only a window that is gone gives way to the display.
    h.video.fail_windows.store(true, Ordering::SeqCst);
    h.video.running.store(false, Ordering::SeqCst);
    let targets = Arc::clone(&h.video.targets);
    let display = CaptureTarget::Display("0".into());
    wait_for(&h.handle, "display", |_| {
        targets.lock().unwrap().last() == Some(&display)
    })
    .await;
    let window = CaptureTarget::Window("id:9".into());
    assert_eq!(
        targets.lock().unwrap()[..3],
        [(); 3].map(|()| window.clone())
    );
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn window_capture_waits_for_the_window_and_ends_with_the_game() {
    let mut settings = Settings::default();
    settings.capture.target = medalcraft_core::config::TargetMode::GameWindow;
    let h = harness(settings);
    let mut events = h.handle.events();
    let mut starting = game(9, "Deadlock");
    let window = starting.window.take();
    let send = |e: GameEvent| async { h.games.send(e).await.unwrap() };
    send(GameEvent::GameStarted(starting.clone())).await;
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    starting.window = window;
    send(GameEvent::WindowChanged(starting.clone())).await;
    let starts = Arc::clone(&h.video.starts);
    wait_for(&h.handle, "window", |_| starts.load(Ordering::SeqCst) == 2).await;
    assert_eq!(
        *h.video.targets.lock().unwrap(),
        [
            CaptureTarget::Display("0".into()),
            CaptureTarget::Window("id:9".into())
        ]
    );
    // The window closes a moment before the detector notices the exit.
    h.video.running.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(h.handle.status().is_capturing());
    send(GameEvent::GameExited(starting.identity)).await;
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    while let Ok(e) = events.try_recv() {
        assert!(
            !matches!(e, EngineEvent::CaptureFailed(_) | EngineEvent::Warning(_)),
            "{e:?}"
        );
    }
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resized_window_changes_the_picture_after_a_long_recording() {
    let h = harness(Settings::default());
    let mut playing = game(9, "Deadlock");
    let send = |e: GameEvent| async { h.games.send(e).await.unwrap() };
    send(GameEvent::GameStarted(playing.clone())).await;
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let starts = Arc::clone(&h.video.starts);
    let last = || h.video.targets.lock().unwrap().last().cloned();
    let sized = |size: &str| Some(CaptureTarget::Window(format!("id:9:{size}")));

    playing.window.as_mut().unwrap().size = Some((1280, 720));
    send(GameEvent::WindowChanged(playing.clone())).await;
    wait_for(&h.handle, "size", |_| starts.load(Ordering::SeqCst) == 2).await;
    assert_eq!(last(), sized("1280x720"));

    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    playing.window.as_mut().unwrap().size = Some((3440, 1440));
    send(GameEvent::WindowChanged(playing.clone())).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    h.handle.send(Command::StopRecording).await.unwrap();
    wait_for(&h.handle, "new size", |_| {
        starts.load(Ordering::SeqCst) == 3
    })
    .await;
    assert_eq!(last(), sized("3440x1440"));
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_window_falls_back_to_display_and_app_audio_targets_game() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Games;
    settings.capture.target = medalcraft_core::config::TargetMode::GameWindow;
    settings.audio.game_audio = medalcraft_core::config::GameAudio::Application;
    settings.audio.microphone = "default".into();
    let h = harness(settings);
    h.video.fail_windows.store(true, Ordering::SeqCst);
    h.games
        .send(GameEvent::GameStarted(game(9, "Deadlock")))
        .await
        .unwrap();
    let s = wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(s.audio_tracks, 2);
    let targets = h.video.targets.lock().unwrap().clone();
    assert_eq!(
        targets,
        vec![
            CaptureTarget::Window("id:9".into()),
            CaptureTarget::Display("0".into())
        ]
    );
    let routes = h.audio.routes.lock().unwrap().clone();
    assert!(
        matches!(&routes[0].source, AudioSource::Application { process, .. } if process.pid == 9)
    );
    assert_eq!(routes[1].source, AudioSource::Microphone("default".into()));
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_missing_sound_of_a_game_is_reported_once() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Games;
    settings.audio.game_audio = medalcraft_core::config::GameAudio::Application;
    let h = harness(settings);
    let mut events = h.handle.events();
    h.games
        .send(GameEvent::GameStarted(game(9, "Deadlock")))
        .await
        .unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    *h.audio.problem.lock().unwrap() = Some("no sound".into());
    wait_for(&h.handle, "problem", |s| s.audio_problem.is_some()).await;
    *h.audio.problem.lock().unwrap() = None;
    wait_for(&h.handle, "no problem", |s| s.audio_problem.is_none()).await;
    let mut warnings = 0;
    while let Ok(e) = events.try_recv() {
        warnings += usize::from(matches!(e, EngineEvent::Warning(w) if w == "no sound"));
    }
    assert_eq!(warnings, 1);
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_validates_and_reregisters_hotkey() {
    let h = harness(Settings::default());
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    let mut bad = Settings::default();
    bad.capture.fps = 0;
    let mut events = h.handle.events();
    h.handle
        .send(Command::ReloadSettings(Box::new(bad)))
        .await
        .unwrap();
    next_event(
        &mut events,
        |e| matches!(e, EngineEvent::Warning(m) if m.contains("rejected")),
    )
    .await;
    let mut good = Settings::default();
    good.clips.hotkey = "Alt+F10".into();
    h.handle
        .send(Command::ReloadSettings(Box::new(good)))
        .await
        .unwrap();
    let s = wait_for(&h.handle, "new hotkey", |s| {
        s.hotkey.as_deref() == Some("Alt+F10")
    })
    .await;
    assert_eq!(s.settings.clips.hotkey, "Alt+F10");
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

/// Opens a sink that finishes instantly, or never with the client id `SLOW`.
/// It reports the client id as its provider.
struct FakeUploads;

struct FakeSink {
    state: Mutex<CloudState>,
    library: Arc<dyn ClipLibrary>,
}

#[async_trait]
impl UploadSinkFactory for FakeUploads {
    async fn open(
        &self,
        settings: &Settings,
        library: Arc<dyn ClipLibrary>,
    ) -> Result<Option<Arc<dyn UploadSink>>> {
        if !settings.cloud.enabled {
            return Ok(None);
        }
        if settings.cloud.client_id.is_empty() {
            return Err(Error::config("no client id"));
        }
        Ok(Some(Arc::new(FakeSink {
            state: Mutex::new(CloudState {
                available: true,
                provider: settings.cloud.client_id.clone(),
                signed_in: true,
                ..CloudState::default()
            }),
            library,
        })))
    }
}

#[async_trait]
impl UploadSink for FakeSink {
    async fn share(&self, remote_id: &str) -> Result<String> {
        Ok(format!("https://link/{remote_id}"))
    }
    async fn upload(&self, clip: ClipRecord) -> Result<()> {
        let slow = self.state.lock().unwrap().provider == SLOW;
        let phase = if slow {
            uploads::UploadPhase::Uploading
        } else {
            self.library.set_remote_id(&clip.id, "remote").await?;
            uploads::UploadPhase::Done {
                remote_id: "remote".into(),
            }
        };
        self.state.lock().unwrap().uploads.push(UploadStatus {
            job_id: "j".into(),
            clip_id: clip.id,
            title: clip.title,
            confirmed_bytes: 1,
            total_bytes: 1,
            phase,
        });
        Ok(())
    }
    async fn sign_in(&self) -> Result<()> {
        Ok(())
    }
    async fn sign_out(&self) -> Result<()> {
        Ok(())
    }
    fn state(&self) -> CloudState {
        self.state.lock().unwrap().clone()
    }
    async fn shutdown(&self) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_settings_apply_without_restart_and_uploads_refresh_the_library() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    settings.clips.clip_seconds = 1;
    let h = harness(settings.clone());
    let s = wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    assert!(!s.cloud.available);

    let reload = |s: &Settings| Command::ReloadSettings(Box::new(s.clone()));
    settings.cloud.enabled = true;
    h.handle.send(reload(&settings)).await.unwrap();
    wait_for(&h.handle, "missing client id reported", |s| {
        s.warning.as_ref().is_some_and(|w| w.contains("client id"))
    })
    .await;
    settings.cloud.client_id = "abc".into();
    h.handle.send(reload(&settings)).await.unwrap();
    wait_for(&h.handle, "cloud available", |s| s.cloud.provider == "abc").await;

    h.handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    let s = wait_for(&h.handle, "clip saved", |s| s.clips.len() == 1).await;
    h.handle
        .send(Command::UploadClip(s.clips[0].id.clone()))
        .await
        .unwrap();
    wait_for(&h.handle, "clip marked as uploaded", |s| {
        s.clips[0].remote_id.as_deref() == Some("remote")
    })
    .await;

    settings.cloud.enabled = false;
    h.handle.send(reload(&settings)).await.unwrap();
    wait_for(&h.handle, "cloud detached", |s| !s.cloud.available).await;
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edits_are_rendered_for_files_copies_and_links() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    settings.clips.clip_seconds = 1;
    settings.cloud.enabled = true;
    settings.cloud.client_id = "abc".into();
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer and cloud", |s| {
        s.buffered > Duration::from_millis(300) && s.cloud.available
    })
    .await;
    let send = |c: Command| {
        let handle = h.handle.clone();
        async move { handle.send(c).await.unwrap() }
    };
    send(Command::SaveClip { seconds: None }).await;
    let s = wait_for(&h.handle, "clip saved", |s| s.clips.len() == 1).await;
    let clip = s.clips[0].clone();

    // Without an edit the original file is handed out.
    send(Command::PrepareFile(clip.id.clone())).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::FileReady { .. })).await;
    let EngineEvent::FileReady { path, .. } = e else {
        unreachable!()
    };
    assert_eq!(path, clip.path);

    let edit = ClipEdit {
        start_ms: 7,
        end_ms: 9,
        ..ClipEdit::default()
    };
    let patch = ClipPatch::Edit(Some(edit.clone()));
    let ids = vec![clip.id.clone()];
    send(Command::PatchClips { ids, patch }).await;
    send(Command::PrepareFile(clip.id.clone())).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::FileReady { .. })).await;
    let EngineEvent::FileReady { path, .. } = e else {
        unreachable!()
    };
    assert_ne!(path, clip.path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "7-9");
    assert!(clip.path.is_file(), "the original stays");

    // With a limit it is another file, so the first one can still be used.
    let id = clip.id.clone();
    send(Command::PrepareLimited { id, megabytes: 10 }).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::FileReady { .. })).await;
    let EngineEvent::FileReady { path: small, .. } = e else {
        unreachable!()
    };
    assert_ne!(small, path);
    assert!(small.to_string_lossy().ends_with("(10 MB).mp4"));

    let gif = Command::PrepareGif {
        id: clip.id.clone(),
        start_ms: 100,
        end_ms: 1_100,
        megabytes: 25,
    };
    // The second time the file is already there.
    for _ in 0..2 {
        send(gif.clone()).await;
        let e = next_event(&mut events, |e| matches!(e, EngineEvent::FileReady { .. })).await;
        let EngineEvent::FileReady { path, .. } = e else {
            unreachable!()
        };
        assert!(path.is_file() && path != small);
        let name = path.to_string_lossy();
        assert!(name.ends_with("0.1-1.1 s (25 MB).gif"), "{name}");
    }

    let (id, edit) = (clip.id.clone(), Box::new(edit));
    send(Command::SaveCopy { id, edit }).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::CopySaved(_))).await;
    let s = wait_for(&h.handle, "copy listed", |s| s.clips.len() == 2).await;
    assert!(s.renders.is_empty());

    send(Command::ShareClip(clip.id.clone())).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::LinkReady { .. })).await;
    let url = "https://link/remote".to_string();
    let clip_id = clip.id.clone();
    assert_eq!(e, EngineEvent::LinkReady { clip_id, url });
    wait_for(&h.handle, "link stored", |s| {
        s.clips.iter().any(|c| c.link.is_some())
    })
    .await;

    send(Command::TrashClips(vec![clip.id.clone()])).await;
    wait_for(&h.handle, "trashed", |s| {
        s.clips.len() == 1 && s.trash.len() == 1
    })
    .await;
    send(Command::RestoreClips(vec![clip.id.clone()])).await;
    wait_for(&h.handle, "restored", |s| {
        s.clips.len() == 2 && s.trash.is_empty()
    })
    .await;
    send(Command::Shutdown).await;
    h.task.await.unwrap();
}

fn always() -> Settings {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Always;
    settings.clips.clip_seconds = 1;
    settings
}

async fn finish(h: Harness) {
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

async fn recorded(events: &mut broadcast::Receiver<EngineEvent>) -> ClipRecord {
    let e = next_event(events, |e| {
        matches!(
            e,
            EngineEvent::RecordingSaved(_) | EngineEvent::RecordingFailed(_)
        )
    })
    .await;
    match e {
        EngineEvent::RecordingSaved(record) => record,
        e => panic!("{e:?}"),
    }
}

async fn press(h: &Harness, action: HotkeyAction) {
    let sender = h.hotkeys.sender.lock().unwrap().clone().unwrap();
    let place = {
        let chords = h.hotkeys.chords.lock().unwrap();
        let does = |c: &Chord| c.first().is_some_and(|s| s.action == action);
        chords.iter().position(does)
    };
    match place {
        Some(i) => sender.send(HotkeyEvent::Pressed(i)).await.unwrap(),
        // Without keys, as from the command line.
        None => h.handle.send(Command::Press(action)).await.unwrap(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_hotkey_saves_its_own_length() {
    let mut settings = always();
    settings.clips.clip_seconds = 1;
    settings.hotkeys.hold_ms = 300;
    let more = |keys: &str, hold, seconds| HotkeyEntry {
        action: HotkeyAction::SaveClip,
        keys: keys.into(),
        hold,
        seconds: Some(seconds),
    };
    settings.hotkeys.more = vec![more("F8", true, 3), more("F9", false, 2)];
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(3500)
    })
    .await;
    // One chord for both jobs of F8.
    assert_eq!(
        h.hotkeys.registered.lock().unwrap().as_slice(),
        ["F8", "Shift+F8", "Ctrl+F8", "F9"]
    );
    let keys = h.handle.status().keys;
    let of = |k: &WorkingKey| (k.keys.clone(), k.held, k.shortcut.seconds);
    assert_eq!(of(&keys[0]), ("F8".into(), false, None));
    assert_eq!(of(&keys[1]), ("F8".into(), true, Some(3)));
    let sender = h.hotkeys.sender.lock().unwrap().clone().unwrap();
    for (place, held, wanted) in [(0, 50, 1), (0, 500, 3), (3, 50, 2)] {
        sender.send(HotkeyEvent::Pressed(place)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(held)).await;
        sender.send(HotkeyEvent::Released(place)).await.unwrap();
        let started = |e: &EngineEvent| matches!(e, EngineEvent::SaveStarted { .. });
        let e = next_event(&mut events, started).await;
        let EngineEvent::SaveStarted { length, .. } = e else {
            unreachable!()
        };
        // Up to the keyframe before it.
        assert_eq!(length.as_millis().div_ceil(500) * 500 / 1000, wanted);
        next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
        // Never both jobs of one press.
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!std::iter::from_fn(|| events.try_recv().ok()).any(|e| started(&e)));
    }
    finish(h).await;
}

/// The first one has the keys, and the user hears about the other one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keys_set_twice_work_for_the_first_one() {
    let mut settings = Settings::default();
    settings.hotkeys.recording = "F8".into();
    let h = harness(settings);
    let s = wait_for(&h.handle, "hotkeys", |s| s.hotkey.is_some()).await;
    let why = "hotkey F8 is set twice".to_owned();
    assert_eq!(s.hotkey_problems, [(HotkeyAction::ToggleRecording, why)]);
    assert!(s.key(HotkeyAction::ToggleRecording).is_none());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hotkey_records_while_clips_are_saved() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    press(&h, HotkeyAction::ToggleRecording).await;
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 10_000)
    })
    .await;
    press(&h, HotkeyAction::SaveClip).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    assert!(matches!(e, EngineEvent::ClipSaved { clip: c, .. } if c.kind == ClipKind::Clip));
    assert!(h.handle.status().recording.is_some());

    press(&h, HotkeyAction::ToggleRecording).await;
    let record = recorded(&mut events).await;
    assert_eq!(record.kind, ClipKind::Recording);
    let s = wait_for(&h.handle, "library", |s| {
        s.clips.len() == 2 && s.saving == 0
    })
    .await;
    assert!(s.recording.is_none() && s.is_capturing());
    // Every picture exactly once, from the last keyframe before the start.
    let text = std::fs::read_to_string(&record.path).unwrap();
    let times: Vec<u64> = text.lines().map(|l| l.parse().unwrap()).collect();
    assert!(times.windows(2).all(|w| w[0] < w[1]), "{times:?}");
    assert!(times.windows(2).all(|w| w[1] - w[0] < 100_000), "{times:?}");
    let work = h.dir.path().join(".medalcraft/recordings");
    assert_eq!(std::fs::read_dir(work).unwrap().count(), 0);
    finish(h).await;
}

/// The names come while it records, and a program that starts late does not stop anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn programs_get_tracks_in_the_middle_of_a_session() {
    let mut settings = always();
    settings.capture.target = TargetMode::Display;
    let h = harness_that(settings, |audio| {
        audio.every_program.store(true, Ordering::SeqCst);
    });
    let mut events = h.handle.events();
    let buffered = |ms| move |s: &EngineStatus| s.buffered > Duration::from_millis(ms);
    wait_for(&h.handle, "buffer", buffered(200)).await;
    let routes = h.audio.routes.lock().unwrap().clone();
    assert!(
        matches!(
            routes[..],
            [TrackRoute {
                track: TrackId::PROGRAMS,
                ..
            }]
        ),
        "{routes:?}"
    );
    let heard = |n: u8, category, file: &str| {
        let program = Program::new(category, "", file);
        let names = h.audio.names.lock().unwrap().clone();
        names.set(
            n,
            Heard {
                program,
                path: None,
            },
        );
    };
    heard(0, Category::Browser, "chrome.exe");
    let saved = async |events: &mut _| {
        h.handle
            .send(Command::SaveClip { seconds: Some(60) })
            .await
            .unwrap();
        match next_event(events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await {
            EngineEvent::ClipSaved { clip, .. } => clip
                .programs
                .iter()
                .map(|p| p.file.clone())
                .collect::<Vec<_>>(),
            e => panic!("{e:?}"),
        }
    };
    assert_eq!(saved(&mut events).await, ["chrome.exe"]);

    press(&h, HotkeyAction::ToggleRecording).await;
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    let starts = h.video.starts.load(Ordering::SeqCst);
    heard(2, Category::Music, "Spotify.exe");
    h.audio.third.store(true, Ordering::SeqCst);
    wait_for(&h.handle, "two tracks", |s| s.audio_tracks == 2).await;
    // A crash now would keep the names.
    let work = h.dir.path().join(".medalcraft/recordings");
    let noted = || {
        let files = std::fs::read_dir(&work)
            .unwrap()
            .flatten()
            .map(|e| e.path());
        let mut notes = files.filter(|p| p.extension().is_some_and(|e| e == "json"));
        let text = notes.next().and_then(|p| std::fs::read_to_string(p).ok());
        let note: ClipMetadata =
            serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default();
        note.slots.get(&2).is_some_and(|p| p.file == "Spotify.exe")
    };
    eventually("the names", noted).await;
    h.games
        .send(GameEvent::GameStarted(game(9, "Deadlock")))
        .await
        .unwrap();
    let known = [("Deadlock.exe".to_owned(), "Deadlock".to_owned())];
    eventually("the game", || *h.audio.games.lock().unwrap() == known).await;
    assert_eq!(saved(&mut events).await, ["chrome.exe", "Spotify.exe"]);
    assert_eq!(
        h.video.starts.load(Ordering::SeqCst),
        starts,
        "nothing began again"
    );
    assert!(h.handle.status().buffered > Duration::from_millis(200));

    // The capture starts again while it records: the same tracks. Later: from the beginning.
    let restart = async |keep: bool| {
        let mut settings = h.handle.status().settings;
        settings.audio.bitrate += 1_000;
        h.handle
            .send(Command::ReloadSettings(Box::new(settings)))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        wait_for(&h.handle, "capture", |s| s.is_capturing()).await;
        assert_eq!(h.audio.names.lock().unwrap().all().is_empty(), !keep);
    };
    restart(true).await;
    press(&h, HotkeyAction::ToggleRecording).await;
    recorded(&mut events).await;
    restart(false).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moments_of_a_recording_are_marked() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    press(&h, HotkeyAction::AddMark).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::NothingToMark)).await;
    press(&h, HotkeyAction::Overlay).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::OverlayAsked)).await;
    press(&h, HotkeyAction::ToggleRecording).await;
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 5000)
    })
    .await;
    for _ in 0..2 {
        press(&h, HotkeyAction::AddMark).await;
        next_event(&mut events, |e| matches!(e, EngineEvent::MarkAdded { .. })).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let marks = h.handle.status().recording.map(|r| r.marks);
    assert_eq!(marks, Some(2));
    // A crash now would keep them.
    let work = h.dir.path().join(".medalcraft/recordings");
    let note = std::fs::read_dir(work).unwrap().flatten().map(|e| e.path());
    let note = note.filter(|p| p.extension().is_some_and(|e| e == "json"));
    let note = std::fs::read_to_string(note.last().unwrap()).unwrap();
    let note: ClipMetadata = serde_json::from_str(&note).unwrap();
    assert_eq!(note.marks.len(), 2);

    press(&h, HotkeyAction::ToggleRecording).await;
    let record = recorded(&mut events).await;
    assert_eq!(record.marks, note.marks);
    let [first, second] = record.marks[..] else {
        panic!("two marks")
    };
    assert!((250..2000).contains(&(second - first)), "{first} {second}");
    assert!(second <= record.duration_ms);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_ends_with_its_game() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    let send = |e: GameEvent| async { h.games.send(e).await.unwrap() };
    send(GameEvent::GameStarted(game(5, "Hades II"))).await;
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 5000)
    })
    .await;
    send(GameEvent::GameExited(game(5, "Hades II").identity)).await;
    let e = next_event(&mut events, |e| {
        matches!(e, EngineEvent::RecordingStopped(_))
    })
    .await;
    assert_eq!(e, EngineEvent::RecordingStopped(StopReason::GameEnded));
    let record = recorded(&mut events).await;
    assert_eq!(record.game.as_deref(), Some("Hades II"));
    finish(h).await;
}

/// The screen is recorded all the time. Only the window of a game takes its recording along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_of_the_screen_outlives_the_game() {
    let bytes = |s: &EngineStatus| s.recording.as_ref().map_or(0, |r| r.bytes);
    for target in [TargetMode::Display, TargetMode::GameWindow] {
        let mut settings = always();
        settings.capture.target = target;
        let h = harness(settings);
        let mut events = h.handle.events();
        let started = GameEvent::GameStarted(game(5, "Hades II"));
        h.games.send(started).await.unwrap();
        wait_for(&h.handle, "the game", |s| {
            s.game.is_some() && s.is_capturing()
        })
        .await;
        h.handle.send(Command::StartRecording).await.unwrap();
        wait_for(&h.handle, "recording", |s| bytes(s) > 5000).await;
        let exited = GameEvent::GameExited(game(5, "Hades II").identity);
        h.games.send(exited).await.unwrap();
        if target == TargetMode::Display {
            // Longer than a recording waits for its game.
            tokio::time::sleep(Duration::from_millis(1800)).await;
            let before = bytes(&h.handle.status());
            assert!(before > 0, "it ended with the game");
            wait_for(&h.handle, "more", |s| bytes(s) > before + 5000).await;
            h.handle.send(Command::StopRecording).await.unwrap();
        }
        let stopped = |e: &EngineEvent| matches!(e, EngineEvent::RecordingStopped(_));
        let reason = match target {
            TargetMode::Display => StopReason::User,
            _ => StopReason::GameEnded,
        };
        let e = next_event(&mut events, stopped).await;
        assert_eq!(e, EngineEvent::RecordingStopped(reason));
        let record = recorded(&mut events).await;
        assert_eq!(record.game.as_deref(), Some("Hades II"));
        finish(h).await;
    }
}

/// It was missed in one look at the list of programs, or it goes on in another process.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_waits_for_a_game_that_comes_back() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    let send = |e: GameEvent| async { h.games.send(e).await.unwrap() };
    let bytes = |s: &EngineStatus| s.recording.as_ref().map_or(0, |r| r.bytes);
    send(GameEvent::GameStarted(game(5, "Hades II"))).await;
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    let mut before = bytes(&wait_for(&h.handle, "recording", |s| bytes(s) > 5000).await);
    for (old, new) in [(5, 5), (5, 6)] {
        send(GameEvent::GameExited(game(old, "Hades II").identity)).await;
        send(GameEvent::GameStarted(game(new, "Hades II"))).await;
        // Longer than it waits for the game.
        tokio::time::sleep(Duration::from_millis(1800)).await;
        let s = wait_for(&h.handle, "more", |s| bytes(s) > before + 5000).await;
        before = bytes(&s);
    }
    // Another game does not get into it.
    send(GameEvent::GameExited(game(6, "Hades II").identity)).await;
    send(GameEvent::GameStarted(game(7, "Deadlock"))).await;
    let stopped = |e: &EngineEvent| matches!(e, EngineEvent::RecordingStopped(_));
    let e = next_event(&mut events, stopped).await;
    assert_eq!(e, EngineEvent::RecordingStopped(StopReason::GameEnded));
    let record = recorded(&mut events).await;
    assert_eq!(record.game.as_deref(), Some("Hades II"));
    let s = wait_for(&h.handle, "one file", |s| s.clips.len() == 1).await;
    assert!(s.recording.is_none());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_does_not_stop_what_was_started_by_hand() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Manual;
    let h = harness(settings);
    let bytes = |s: &EngineStatus| s.recording.as_ref().map_or(0, |r| r.bytes);
    h.handle.send(Command::StartRecording).await.unwrap();
    let before = bytes(&wait_for(&h.handle, "recording", |s| bytes(s) > 5000).await);
    let started = GameEvent::GameStarted(game(5, "Hades II"));
    h.games.send(started).await.unwrap();
    wait_for(&h.handle, "the game", |s| s.game.is_some()).await;
    let s = wait_for(&h.handle, "more", |s| bytes(s) > before + 20_000).await;
    assert!(s.is_capturing());
    // The capture was started for the recording and ends with it.
    let exited = GameEvent::GameExited(game(5, "Hades II").identity);
    h.games.send(exited).await.unwrap();
    let s = wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    assert!(s.recording.is_none());
    finish(h).await;
}

/// Also when the recording was switched off and on by hand during the game.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ignoring_the_game_stops_everything_at_once() {
    for by_hand in [false, true] {
        let mut settings = Settings::default();
        let h = harness(settings.clone());
        let mut events = h.handle.events();
        let started = GameEvent::GameStarted(game(5, "Kalkulator"));
        h.games.send(started).await.unwrap();
        let s = wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
        assert_eq!(s.game_file.as_deref(), Some("Kalkulator.exe"));
        if by_hand {
            h.handle.send(Command::StopCapture).await.unwrap();
            wait_for(&h.handle, "stopped by hand", |s| !s.is_capturing()).await;
            h.handle.send(Command::StartCapture).await.unwrap();
            wait_for(&h.handle, "started by hand", |s| s.is_capturing()).await;
        }
        h.handle.send(Command::StartRecording).await.unwrap();
        wait_for(&h.handle, "recording", |s| {
            s.recording.as_ref().is_some_and(|r| r.bytes > 5000)
        })
        .await;
        settings.detection.ignore("KALKULATOR.exe");
        let reload = Command::ReloadSettings(Box::new(settings));
        h.handle.send(reload).await.unwrap();
        recorded(&mut events).await; // the file is finished
        let s = wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
        assert_eq!((s.game, s.game_file), (None, None));
        finish(h).await;
    }
}

/// A program that may be a game is not recorded until the user says so, and is asked about once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsure_program_waits_for_the_answer() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Games;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    let program = Unsure {
        file: "Zagadka.exe".into(),
        name: "Zagadka".into(),
    };
    let asked = |e: &EngineEvent| matches!(e, EngineEvent::GameUnsure(_));
    let seen = GameEvent::Unsure(vec![program.clone()]);
    h.games.send(seen.clone()).await.unwrap();
    let event = next_event(&mut events, asked).await;
    assert_eq!(event, EngineEvent::GameUnsure(program.clone()));
    let s = wait_for(&h.handle, "a question", |s| !s.unsure.is_empty()).await;
    assert_eq!((s.unsure, s.game), (vec![program], None));

    // The interface keeps the question; that alone changes nothing about the detection.
    assert!(settings.detection.ask("zagadka.EXE"));
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    h.games.send(GameEvent::Unsure(vec![])).await.unwrap();
    wait_for(&h.handle, "no question", |s| s.unsure.is_empty()).await;
    h.games.send(seen).await.unwrap();
    wait_for(&h.handle, "the question", |s| !s.unsure.is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    while let Ok(event) = events.try_recv() {
        assert!(!asked(&event), "asked again");
    }
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 0);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_game_in_front_is_recorded() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Games;
    settings.audio.game_audio = medalcraft_core::config::GameAudio::Application;
    let h = harness(settings);
    let (first, second) = (game(5, "First"), game(6, "Second"));
    let named = |name: &'static str| move |s: &EngineStatus| s.game.as_deref() == Some(name);
    let starts = Arc::clone(&h.video.starts);
    let session = |n| {
        let starts = Arc::clone(&starts);
        move |s: &EngineStatus| s.is_capturing() && starts.load(Ordering::SeqCst) == n
    };
    let front = |g: &ProcessInfo| GameEvent::ForegroundChanged(Some(g.identity.clone()));
    for (event, name, sessions) in [
        (GameEvent::GameStarted(first.clone()), "First", 1),
        (GameEvent::GameStarted(second.clone()), "Second", 2),
        (front(&first), "First", 3),
        // The same game and a program that is not a game change nothing.
        (front(&first), "First", 3),
        (front(&game(9, "Notepad")), "First", 3),
        (GameEvent::GameExited(first.identity.clone()), "Second", 4),
    ] {
        h.games.send(event).await.unwrap();
        wait_for(&h.handle, name, named(name)).await;
        wait_for(&h.handle, "session", session(sessions)).await;
    }
    finish(h).await;
}

/// Broken sources, changed settings and restarted sessions do not split a recording.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_survives_restarts_of_the_capture() {
    let mut settings = always();
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    let grown =
        |by: u64| move |s: &EngineStatus| s.recording.as_ref().is_some_and(|r| r.bytes > by);
    wait_for(&h.handle, "recording", grown(5000)).await;

    settings.capture.fps = 30; // a new session
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    let starts = Arc::clone(&h.video.starts);
    wait_for(&h.handle, "second session", |_| {
        starts.load(Ordering::SeqCst) == 2
    })
    .await;
    h.video.running.store(false, Ordering::SeqCst); // the source goes away for a moment
    wait_for(&h.handle, "third source", |_| {
        starts.load(Ordering::SeqCst) == 3
    })
    .await;
    let bytes = h.handle.status().recording.unwrap().bytes;
    wait_for(&h.handle, "new pictures", grown(bytes + 5000)).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    let record = recorded(&mut events).await;
    wait_for(&h.handle, "one file", |s| {
        s.clips.len() == 1 && s.saving == 0
    })
    .await;
    let text = std::fs::read_to_string(&record.path).unwrap();
    let times: Vec<u64> = text.lines().map(|l| l.parse().unwrap()).collect();
    let pauses = times.windows(2).filter(|w| w[1] - w[0] > 100_000).count();
    assert!(pauses >= 1 && times.is_sorted(), "{pauses}");
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_ends_when_the_picture_does_not_come_back() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 2000)
    })
    .await;
    h.video.fail_displays.store(true, Ordering::SeqCst);
    h.video.running.store(false, Ordering::SeqCst);
    let mut late = h.handle.events();
    let e = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let EngineEvent::RecordingStopped(r) = late.recv().await.unwrap() {
                return r;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(e, StopReason::CaptureLost);
    recorded(&mut events).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_needs_free_space() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    h.free.store(RESERVE - 1, Ordering::SeqCst);
    h.handle.send(Command::StartRecording).await.unwrap();
    let failed = |e: &EngineEvent| matches!(e, EngineEvent::RecordingFailed(m) if m.contains("free disk space"));
    next_event(&mut events, failed).await;
    assert!(h.handle.status().recording.is_none());

    h.free.store(RESERVE * 2, Ordering::SeqCst);
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    h.free.store(RESERVE - 1, Ordering::SeqCst);
    let e = next_event(&mut events, |e| {
        matches!(e, EngineEvent::RecordingStopped(_))
    })
    .await;
    assert_eq!(e, EngineEvent::RecordingStopped(StopReason::LowSpace));
    recorded(&mut events).await;
    assert!(h.handle.status().is_capturing());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_starts_the_capture_and_shutdown_finishes_it() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "capturing", |s| {
        s.is_capturing() && s.recording.is_some()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    recorded(&mut events).await;
    wait_for(&h.handle, "idle again", |s| s.state() == EngineState::Idle).await;

    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording again", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 2000)
    })
    .await;
    let handle = h.handle.clone();
    finish(h).await;
    recorded(&mut events).await;
    let s = handle.status();
    assert_eq!((s.clips.len(), s.saving), (2, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recordings_of_a_killed_application_are_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let library = FsClipLibrary::new(dir.path(), None).unwrap();
    let film = |data: &str| {
        let path = library.film_path().unwrap();
        std::fs::write(&path, data).unwrap();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        medalcraft_core::layers::Film { file, offset_ms: 9 }
    };
    let films = vec![film("camera"), film("broken")];
    let edit = medalcraft_core::layers::LayerSettings::default().edit(films, None);
    let left = |name: &str, data: &str| {
        let metadata = ClipMetadata {
            game: Some(name.into()),
            created_unix_ms: 1_700_000_000_000,
            kind: ClipKind::Recording,
            marks: vec![700],
            edit: edit.clone(),
            ..ClipMetadata::default()
        };
        let path = library.recording_path(&metadata).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    };
    let good = left("Hades II", "pictures");
    let bad = left("Nothing", "broken");
    let h = harness_in(dir, Settings::default(), FileMuxer::default());
    let mut events = h.handle.events();
    let e = next_event(&mut events, |e| {
        matches!(e, EngineEvent::RecordingRecovered(_))
    })
    .await;
    let EngineEvent::RecordingRecovered(record) = e else {
        unreachable!()
    };
    assert_eq!(record.game.as_deref(), Some("Hades II"));
    assert_eq!(record.created_unix_ms, 1_700_000_000_000);
    assert_eq!(films_of(&record).len(), 1, "only the whole film");
    assert_eq!(
        (record.kind, record.duration_ms),
        (ClipKind::Recording, 9000)
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while good.exists() || bad.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(library.unfinished().is_empty());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn screenshots_need_no_capture_and_leave_a_running_one_alone() {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Manual;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    wait_for(&h.handle, "hotkeys", |s| s.hotkey.is_some()).await;
    let shot = async |events: &mut broadcast::Receiver<EngineEvent>| {
        press(&h, HotkeyAction::TakeScreenshot).await;
        next_event(events, |e| {
            matches!(
                e,
                EngineEvent::ScreenshotSaved(_) | EngineEvent::ScreenshotFailed(_)
            )
        })
        .await
    };
    let EngineEvent::ScreenshotSaved(first) = shot(&mut events).await else {
        panic!("no screenshot")
    };
    assert_eq!((first.kind, first.game), (ClipKind::Screenshot, None));
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 0);
    assert!(!h.handle.status().is_capturing());

    // A picture of something in the library goes the same way.
    let save_frame = Command::SaveFrame {
        id: first.id.clone(),
        edit: Box::default(),
        at_ms: 1_234,
    };
    h.handle.send(save_frame).await.unwrap();
    let e = next_event(&mut events, |e| {
        matches!(e, EngineEvent::ScreenshotSaved(_))
    });
    let EngineEvent::ScreenshotSaved(frame) = e.await else {
        unreachable!()
    };
    assert!(frame.id != first.id && frame.kind == ClipKind::Screenshot);
    assert!(
        std::fs::read_to_string(&frame.path)
            .unwrap()
            .starts_with("1234-")
    );

    h.games
        .send(GameEvent::GameStarted(game(5, "Hades II")))
        .await
        .unwrap();
    wait_for(&h.handle, "game", |s| s.game.is_some()).await;
    h.handle.send(Command::StartCapture).await.unwrap();
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    let EngineEvent::ScreenshotSaved(second) = shot(&mut events).await else {
        panic!("no screenshot")
    };
    assert_eq!(second.game.as_deref(), Some("Hades II"));
    let folder = second.path.parent().unwrap();
    assert_eq!(folder.file_name().unwrap(), "Hades II");
    let s = h.handle.status();
    assert!(s.recording.is_some() && s.saving == 0);
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 1);

    settings.capture.target = medalcraft_core::config::TargetMode::Display;
    settings.capture.display = 7;
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    wait_for(&h.handle, "display", |s| s.settings.capture.display == 7).await;
    assert!(matches!(
        shot(&mut events).await,
        EngineEvent::ScreenshotFailed(_)
    ));
    let s = wait_for(&h.handle, "library", |s| s.clips.len() == 3).await;
    assert!(s.clips.iter().all(|c| c.kind == ClipKind::Screenshot));
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_taken_hotkey_does_not_disable_the_others() {
    let mut settings = Settings::default();
    settings.hotkeys.recording = "Ctrl+F1".into();
    let h = harness(settings.clone());
    let s = wait_for(&h.handle, "hotkeys", |s| s.hotkey.is_some()).await;
    assert_eq!(
        s.hotkey_problems,
        [(HotkeyAction::ToggleRecording, "taken".into())]
    );
    settings.hotkeys.recording = String::new();
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    wait_for(&h.handle, "no problems", |s| s.hotkey_problems.is_empty()).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desktop_may_choose_other_keys_or_have_none() {
    let mut settings = always();
    settings.hotkeys.recording = "Shift+F8".into();
    let h = harness(settings);
    let s = wait_for(&h.handle, "hotkeys", |s| s.hotkey.is_some()).await;
    let recording = |s: &EngineStatus| {
        let key = s.key(HotkeyAction::ToggleRecording);
        key.map(|k| k.keys.clone())
    };
    assert_eq!(recording(&s).unwrap(), "Shift+F8");
    let sender = h.hotkeys.sender.lock().unwrap().clone().unwrap();
    let keys = vec![(1, "Meta+R".into())];
    let configurable = true;
    let event = HotkeyEvent::Assigned { configurable, keys };
    sender.send(event).await.unwrap();
    let s = wait_for(&h.handle, "other keys", |s| s.hotkey.is_none()).await;
    assert_eq!(recording(&s).unwrap(), "Meta+R");
    assert_eq!(s.hotkeys_by, HotkeyOwner::Desktop { configurable });
    assert_eq!(s.hotkey_error, None);
    let event = HotkeyEvent::Unavailable("no portal".into());
    sender.send(event).await.unwrap();
    let s = wait_for(&h.handle, "no keys", |s| s.keys.is_empty()).await;
    assert_eq!(s.hotkeys_by, HotkeyOwner::Nobody);
    // A command of the desktop does what the hotkey would.
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let press = Command::Press(HotkeyAction::ToggleRecording);
    h.handle.send(press).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    finish(h).await;
}

fn old_clip(dir: &std::path::Path, name: &str, megabytes: u64, sidecar: &str) {
    std::fs::create_dir_all(dir.join("Game")).unwrap();
    std::fs::create_dir_all(dir.join(".medalcraft/meta")).unwrap();
    let file = std::fs::File::create(dir.join("Game").join(format!("{name}.mp4"))).unwrap();
    file.set_len(megabytes << 20).unwrap();
    if !sidecar.is_empty() {
        let text = format!(r#"{{"title":"{name}","created_unix_ms":1000{sidecar}}}"#);
        let path = dir.join(format!(".medalcraft/meta/Game~{name}.mp4.json"));
        std::fs::write(path, text).unwrap();
    }
}

/// Older games once after the first look at the library, a new one as soon as it starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn icons_of_games_are_kept_and_looked_for() {
    let dir = tempfile::tempdir().unwrap();
    old_clip(dir.path(), "a", 1, r#","game":"Old Game""#);
    old_clip(dir.path(), "b", 1, r#","game":"Old Game""#);
    old_clip(dir.path(), "c", 1, "");
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Manual;
    let h = harness_in(dir, settings, FileMuxer::default());
    let s = wait_for(&h.handle, "icons", |s| s.icons == 1).await;
    assert!(s.library_ready && s.game_names.is_empty());
    let found = game(10, "New");
    h.games.send(GameEvent::GameStarted(found)).await.unwrap();
    let s = wait_for(&h.handle, "a new icon", |s| s.icons == 2).await;
    assert_eq!(s.game_names["new"], "New");
    // The next looks at the folder ask for nothing.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let searched = h.icons.searched.lock().unwrap().clone();
    assert_eq!(searched.len(), 1, "{searched:?}");
    assert!(searched[0].contains(&"Old Game".to_owned()));
    assert_eq!(*h.icons.played.lock().unwrap(), ["New"]);
    finish(h).await;
}

fn tidy_settings(auto_delete: bool) -> Settings {
    let mut s = Settings::default();
    s.storage.limit_gb = 1;
    s.storage.auto_delete = auto_delete;
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_clean_up_moves_only_unprotected_clips_to_the_trash() {
    let dir = tempfile::tempdir().unwrap();
    let of = |name: &str, extra: &str| {
        old_clip(
            dir.path(),
            name,
            180,
            &format!(r#","duration_ms":5000{extra}"#),
        );
    };
    of("usual", "");
    of("favorite", r#","favorite":true"#);
    of("album", r#","albums":["A"]"#);
    of("draft", r#","draft":{}"#);
    old_clip(dir.path(), "foreign", 180, "");
    // A foreign file that was once a favourite has metadata, but still no length.
    old_clip(dir.path(), "foreign2", 180, r#","favorite":false"#);

    let mut off = tidy_settings(false);
    off.cloud.client_id = NO_UPLOADS.into();
    let h = harness_in(dir, off, FileMuxer::default());
    let mut events = h.handle.events();
    let s = wait_for(&h.handle, "library", |s| s.library_ready).await;
    assert_eq!(s.clips.len(), 6);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(h.handle.status().clips.len(), 6, "off means off");

    let mut on = Box::new(tidy_settings(true));
    // Set by another build: this one has no uploads to wait for.
    on.cloud.enabled = true;
    h.handle.send(Command::ReloadSettings(on)).await.unwrap();
    let cleaned = |e: &EngineEvent| matches!(e, EngineEvent::CleanedUp { .. });
    assert_eq!(
        next_event(&mut events, cleaned).await,
        EngineEvent::CleanedUp {
            trashed: 1,
            purged: 0
        }
    );
    let s = wait_for(&h.handle, "trash", |s| s.trash.len() == 1).await;
    assert_eq!(s.trash[0].trashed_id, "Game/usual.mp4");
    assert!(s.trash[0].trashed_unix_ms > 0);
    assert_eq!(s.clips.len(), 5);
    assert_eq!(s.usage.trash, 180 << 20);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_clean_up_waits_for_a_recording() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a", "b"] {
        old_clip(dir.path(), name, 540, r#","duration_ms":5000"#);
    }
    let h = harness_in(dir, tidy_settings(false), FileMuxer::default());
    let mut events = h.handle.events();
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 2000)
    })
    .await;
    let on = Box::new(tidy_settings(true));
    h.handle.send(Command::ReloadSettings(on)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(h.handle.status().trash.is_empty());
    h.handle.send(Command::StopRecording).await.unwrap();
    let new = recorded(&mut events).await;
    let s = wait_for(&h.handle, "trash", |s| s.trash.len() == 1).await;
    assert!(s.clips.iter().any(|c| c.id == new.id));
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_disk_fails_a_save_before_it_starts() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "video", |s| s.buffer_bytes > 0).await;
    h.free.store(10 << 20, Ordering::SeqCst);
    let low = |e: &EngineEvent| matches!(e, EngineEvent::LowSpace(_));
    next_event(&mut events, low).await;
    for command in [Command::SaveClip { seconds: None }, Command::TakeScreenshot] {
        h.handle.send(command).await.unwrap();
        let failed = |e: &EngineEvent| {
            matches!(e, EngineEvent::SaveFailed(m) | EngineEvent::ScreenshotFailed(m)
                if m == "not enough free disk space to save")
        };
        next_event(&mut events, failed).await;
    }
    let files = std::fs::read_dir(h.dir.path()).unwrap().count();
    assert_eq!(files, 1, "only .medalcraft");
    // Once there is space again, the same clip can still be written.
    let asked = now_unix_ms();
    tokio::time::sleep(Duration::from_millis(20)).await;
    h.free.store(50 << 30, Ordering::SeqCst);
    h.handle.send(Command::RetryClip).await.unwrap();
    let saved = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    assert!(matches!(saved, EngineEvent::ClipSaved { clip: c, .. } if c.created_unix_ms <= asked));
    h.handle.send(Command::RetryClip).await.unwrap();
    next_event(&mut events, |e| matches!(e, EngineEvent::SaveFailed(_))).await;
    h.handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    finish(h).await;
}

/// A game that takes the whole processor makes the encoder of the sound late.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_end_waits_for_late_sound() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = always();
    settings.detection.trigger = Trigger::Manual;
    let h = harness_in(dir, settings, FileMuxer::default());
    h.audio.late.store(700, Ordering::SeqCst);
    let (mut events, mut recordings) = (h.handle.events(), h.handle.events());
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "buffer", |s| s.buffered > Duration::from_secs(2)).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.seconds >= 1)
    })
    .await;
    let clip = Command::SaveClip { seconds: None };
    for command in [clip, Command::StopRecording] {
        h.handle.send(command).await.unwrap();
    }
    let saved = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip, .. } = saved else {
        unreachable!()
    };
    let text = std::fs::read_to_string(clip.path).unwrap();
    let ends: Vec<u64> = text.split(' ').map(|n| n.parse().unwrap()).collect();
    assert!(
        ends[1] + 5_000 >= ends[0],
        "the sound ends earlier: {ends:?}"
    );

    let text = std::fs::read_to_string(recorded(&mut recordings).await.path).unwrap();
    let last = |sound: bool| -> u64 {
        let lines = text.lines().filter(|l| l.ends_with("sound") == sound);
        let times = lines.map(|l| l.trim_end_matches("sound").parse().unwrap());
        times.max().unwrap()
    };
    assert!(last(true) + 10_000 >= last(false));
    assert!(h.handle.status().is_capturing());
    finish(h).await;
}

fn asking_harness(settings: Settings) -> (Harness, FakeScreen, mpsc::Sender<bool>) {
    let (answer, answers) = mpsc::channel(4);
    let screen = FakeScreen {
        answers: Arc::new(Mutex::new(Some(answers))),
        ..FakeScreen::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let h = harness_on(dir, settings, FileMuxer::default(), Some(screen.clone()));
    (h, screen, answer)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capture_waits_for_the_consent_and_a_refusal_ends_it() {
    let (h, screen, answer) = asking_harness(Settings::default());
    let mut events = h.handle.events();
    let play = |pid| GameEvent::GameStarted(game(pid, "Deadlock"));
    h.games.send(play(9)).await.unwrap();
    let s = wait_for(&h.handle, "question", |s| s.consent == Consent::Asked).await;
    assert_eq!(s.state(), EngineState::AwaitingPermission);
    // The engine goes on in the meantime.
    h.handle.send(Command::RefreshLibrary).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(h.handle.status().state(), EngineState::AwaitingPermission);

    answer.send(false).await.unwrap();
    let s = wait_for(&h.handle, "refusal", |s| s.consent == Consent::Refused).await;
    assert_eq!(s.state(), EngineState::Idle);
    next_event(
        &mut events,
        |e| matches!(e, EngineEvent::Warning(m) if m.contains("not shared")),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(screen.asked.lock().unwrap().len(), 1, "asked again");

    // The user starts it by hand, agrees, and later takes the consent back.
    h.handle.send(Command::StartCapture).await.unwrap();
    answer.send(true).await.unwrap();
    let s = wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(s.consent, Consent::None);
    let target = CaptureTarget::PortalSelection {
        window: true,
        part: None,
    };
    assert_eq!(*h.video.targets.lock().unwrap(), [target]);
    screen.shared.store(false, Ordering::SeqCst);
    h.video.running.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "taken back", |s| s.consent == Consent::Refused).await;
    assert_eq!(h.handle.status().state(), EngineState::Idle);

    // The next game asks again; without games nobody watches the screen.
    let id = game(9, "Deadlock").identity;
    h.games.send(GameEvent::GameExited(id)).await.unwrap();
    h.games.send(play(10)).await.unwrap();
    answer.send(true).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let id = game(10, "Deadlock").identity;
    h.games.send(GameEvent::GameExited(id)).await.unwrap();
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    assert!(!screen.shared.load(Ordering::SeqCst));
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_sharing_is_opened_once_again() {
    let (h, screen, answer) = asking_harness(Settings::default());
    h.video.fail_displays.store(true, Ordering::SeqCst);
    answer.send(true).await.unwrap();
    answer.send(true).await.unwrap();
    h.handle.send(Command::StartCapture).await.unwrap();
    eventually("three tries", || h.video.targets.lock().unwrap().len() == 3).await;
    assert_eq!(screen.asked.lock().unwrap().len(), 2);
    h.video.fail_displays.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(screen.asked.lock().unwrap().len(), 2);
    h.handle.send(Command::Shutdown).await.unwrap();
    h.task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_starts_after_the_consent() {
    let (h, screen, answer) = asking_harness(Settings::default());
    h.handle.send(Command::StartRecording).await.unwrap();
    eventually("question", || screen.asked.lock().unwrap().len() == 1).await;
    // Changed their mind.
    h.handle.send(Command::StopRecording).await.unwrap();
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    eventually("question closed", || {
        screen.dropped.load(Ordering::SeqCst) == 1
    })
    .await;
    h.handle.send(Command::StartRecording).await.unwrap();
    answer.send(true).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    // The capture was borrowed for the recording, and the screen with it.
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    assert!(!screen.shared.load(Ordering::SeqCst));
    // A question that nobody answers does not hold up the end.
    h.handle.send(Command::TakeScreenshot).await.unwrap();
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "question", |s| s.consent == Consent::Asked).await;
    h.handle.send(Command::Shutdown).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), h.task)
        .await
        .expect("waits for the user")
        .unwrap();
}

/// The settings of a library without any recording.
fn quiet() -> Settings {
    let mut settings = Settings::default();
    settings.detection.trigger = Trigger::Manual;
    settings
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_clips_change_at_once_and_a_failure_does_not_stop_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..100 {
        old_clip(dir.path(), &format!("K{n}"), 0, "");
    }
    let h = harness_in(dir, quiet(), FileMuxer::default());
    let mut events = h.handle.events();
    let s = wait_for(&h.handle, "library", |s| s.clips.len() == 100).await;
    let mut ids: Vec<String> = s.clips.iter().map(|c| c.id.clone()).collect();
    ids.insert(50, "Game/not here.mp4".into());
    // Each on its own used to fill the queue, and the rest was lost.
    for id in &ids {
        let patch = ClipPatch::Favorite(true);
        let ids = vec![id.clone()];
        h.handle
            .try_send(Command::PatchClips { ids, patch })
            .unwrap();
    }
    wait_for(&h.handle, "favorites", |s| {
        s.clips.iter().filter(|c| c.favorite).count() == 100
    })
    .await;
    h.handle.try_send(Command::TrashClips(ids)).unwrap();
    let failed = |e: &EngineEvent| matches!(e, EngineEvent::Warning(m) if m.starts_with("1 of 101: cannot delete clip: not found: "));
    next_event(&mut events, failed).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::Trashed(_))).await;
    assert!(matches!(e, EngineEvent::Trashed(clips) if clips.len() == 100));
    // Nothing was moved, so nothing says that it was.
    let gone = vec!["Game/not here.mp4".to_owned()];
    h.handle.try_send(Command::TrashClips(gone)).unwrap();
    let e = next_event(&mut events, |e| {
        matches!(e, EngineEvent::Trashed(_) | EngineEvent::Warning(_))
    })
    .await;
    assert!(matches!(e, EngineEvent::Warning(_)));
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_from_outside_show_up_and_a_missing_folder_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let away = root.with_extension("away");
    old_clip(&root, "K1", 1, "");
    let h = harness_in(dir, quiet(), FileMuxer::default());
    let mut events = h.handle.events();
    wait_for(&h.handle, "library", |s| s.clips.len() == 1).await;
    old_clip(&root, "K2", 2, "");
    let s = wait_for(&h.handle, "a new file", |s| s.clips.len() == 2).await;
    assert_eq!(s.usage.clips, 3 << 20);

    std::fs::rename(&root, &away).unwrap();
    let s = wait_for(&h.handle, "problem", |s| s.library_problem.is_some()).await;
    assert_eq!(
        s.clips.len(),
        2,
        "the clips are not gone, only their folder"
    );
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let mut told = 0;
    while let Ok(e) = events.try_recv() {
        told += usize::from(matches!(e, EngineEvent::Warning(_)));
    }
    assert_eq!(told, 1);
    std::fs::rename(&away, &root).unwrap();
    wait_for(&h.handle, "folder", |s| s.library_problem.is_none()).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_clip_from_the_editor_is_finished_before_the_end() {
    let dir = tempfile::tempdir().unwrap();
    old_clip(dir.path(), "K1", 1, "");
    let h = harness_in(dir, quiet(), FileMuxer::default());
    let mut events = h.handle.events();
    let s = wait_for(&h.handle, "library", |s| s.clips.len() == 1).await;
    let id = s.clips[0].id.clone();
    let edit = Box::new(ClipEdit {
        end_ms: 5,
        ..ClipEdit::default()
    });
    h.handle.send(Command::SaveCopy { id, edit }).await.unwrap();
    finish(h).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::CopySaved(_))).await;
}

/// Records another monitor next to the game.
fn two_pictures() -> Settings {
    let mut settings = always();
    settings.clips.clip_seconds = 1;
    settings.capture.target = TargetMode::Display;
    settings.second.choice = SecondChoice {
        source: SecondSource::Monitor,
        monitor: "SMALL#2".into(),
        ..SecondChoice::default()
    };
    settings
}

async fn with_both(h: &Harness) {
    wait_for(&h.handle, "both pictures", |s| {
        s.second == SecondStatus::Recording && s.buffered > Duration::from_millis(500)
    })
    .await;
}

/// The end of the video in a clip of `FileMuxer`.
fn end_of(clip: &ClipRecord) -> u64 {
    let text = std::fs::read_to_string(&clip.path).unwrap();
    text.split_once(' ').unwrap().0.parse().unwrap()
}

/// The camera next to the test pattern of the game.
fn with_camera() -> Settings {
    let mut settings = always();
    settings.clips.clip_seconds = 1;
    settings.capture.target = TargetMode::TestPattern;
    settings.layers.camera.enabled = true;
    settings.layers.camera.device = "a private name".into();
    settings
}

fn films_of(clip: &ClipRecord) -> Vec<(PathBuf, i64)> {
    use medalcraft_core::layers::{Shown, folder_of};
    let folder = folder_of(&clip.path).unwrap();
    let layers = clip.edit.iter().flat_map(|e| &e.layers);
    let films = layers.filter_map(|l| match &l.what {
        Shown::Camera(films) => Some(films),
        Shown::Picture(_) => None,
    });
    let place = |f: &medalcraft_core::layers::Film| (folder.join(&f.file), f.offset_ms);
    films.flatten().map(place).collect()
}

async fn films_wait(h: &Harness) {
    wait_for(&h.handle, "the camera", |s| {
        s.camera == CameraStatus::Recording && s.buffered > Duration::from_millis(700)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_camera_is_a_layer_of_the_clip() {
    let h = harness(with_camera());
    let mut events = h.handle.events();
    films_wait(&h).await;
    // Never the real one next to a test picture.
    let pattern = CaptureTarget::Camera(medalcraft_core::video::Camera::PATTERN.into());
    assert_eq!(*h.camera.targets.lock().unwrap(), [pattern]);
    press(&h, HotkeyAction::SaveClip).await;
    let clip = saved(&mut events).await;
    let films = films_of(&clip);
    assert!(clip.second.is_none() && clip.pair.is_none());
    assert_eq!(films.len(), 1);
    assert!(films[0].0.is_file() && films[0].1.abs() < 700, "{films:?}");

    // It is unplugged: the game goes on and the user hears about it once.
    let starts = h.video.starts.load(Ordering::SeqCst);
    h.camera.fail_displays.store(true, Ordering::SeqCst);
    h.camera.running.store(false, Ordering::SeqCst);
    next_event(&mut events, |e| matches!(e, EngineEvent::CameraMissing(_))).await;
    let tries = h.camera.targets.lock().unwrap().len();
    eventually("more tries", || {
        h.camera.targets.lock().unwrap().len() > tries + 1
    })
    .await;
    assert!(h.handle.status().is_capturing());
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    press(&h, HotkeyAction::SaveClip).await;
    let without = saved(&mut events).await;
    assert!(without.edit.is_none(), "{:?}", without.edit);
    h.camera.fail_displays.store(false, Ordering::SeqCst);
    films_wait(&h).await;
    assert_eq!(h.video.starts.load(Ordering::SeqCst), starts);

    // Closed as soon as it is not wanted.
    h.handle
        .send(Command::ReloadSettings(Box::new(always())))
        .await
        .unwrap();
    eventually("a closed camera", || {
        !h.camera.running.load(Ordering::SeqCst)
    })
    .await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_recording_has_films_of_the_camera() {
    let h = harness(with_camera());
    let mut events = h.handle.events();
    films_wait(&h).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "a recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.seconds >= 1)
    })
    .await;
    // The camera breaks for a while: a second film.
    h.camera.fail_displays.store(true, Ordering::SeqCst);
    h.camera.running.store(false, Ordering::SeqCst);
    next_event(&mut events, |e| matches!(e, EngineEvent::CameraMissing(_))).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    h.camera.fail_displays.store(false, Ordering::SeqCst);
    films_wait(&h).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    let saved = |e: &EngineEvent| matches!(e, EngineEvent::RecordingSaved(_));
    let EngineEvent::RecordingSaved(record) = next_event(&mut events, saved).await else {
        unreachable!()
    };
    let films = films_of(&record);
    assert_eq!(films.len(), 2, "{:?}", record.edit);
    assert!(films.iter().all(|f| f.0.is_file()));
    assert!(films[0].1 < 700 && films[1].1 > 1_500, "{films:?}");
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn own_pictures_and_texts_come_with_new_clips() {
    let mut settings = with_camera();
    settings.layers.camera.enabled = false;
    settings.layers.text.enabled = true;
    settings.layers.text.text.text = "My channel".into();
    settings.layers.picture.enabled = true;
    // A picture that is gone does not stop the clip.
    settings.layers.picture.file = "C:/nothing/here.png".into();
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "a buffer", |s| {
        s.buffered > Duration::from_millis(500)
    })
    .await;
    assert!(h.camera.targets.lock().unwrap().is_empty(), "stays closed");
    press(&h, HotkeyAction::SaveClip).await;
    let clip = saved(&mut events).await;
    let edit = clip.edit.expect("the text");
    assert_eq!(edit.texts[0].text, "My channel");
    assert!(edit.layers.is_empty() && edit.has_only_layers(clip.duration_ms));
    finish(h).await;
}

async fn saved(events: &mut broadcast::Receiver<EngineEvent>) -> ClipRecord {
    match next_event(events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await {
        EngineEvent::ClipSaved { clip: record, .. } => record,
        _ => unreachable!(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_has_two_files_on_one_card() {
    let h = harness(two_pictures());
    let mut events = h.handle.events();
    with_both(&h).await;
    assert!(matches!(
        h.second.targets.lock().unwrap()[0],
        CaptureTarget::Monitor {
            handle: 2,
            area: Area { x: -1920, .. },
            part: None
        }
    ));
    press(&h, HotkeyAction::SaveClip).await;
    let clip = saved(&mut events).await;
    let second = clip.second.as_deref().expect("the second picture");
    assert!(clip.path.is_file() && second.path.is_file());
    assert_eq!(end_of(&clip), end_of(second), "the same interval");
    assert_eq!(second.offset_ms(), 0);
    let s = wait_for(&h.handle, "one card", |s| !s.clips.is_empty()).await;
    assert_eq!((s.clips.len(), s.clips[0].files().count()), (1, 2));

    // Copying: the viewed one, both, and one film of them.
    let send = |c| h.handle.send(c);
    send(Command::PrepareFile(second.id.clone())).await.unwrap();
    let ready = next_event(&mut events, |e| matches!(e, EngineEvent::FileReady { .. })).await;
    assert!(matches!(ready, EngineEvent::FileReady { clip_id, .. } if clip_id == second.id));
    let both = |megabytes| Command::PrepareBoth {
        id: clip.id.clone(),
        megabytes,
    };
    // An edited game needs a new file, and a second one for the limit.
    let edit = Some(ClipEdit::whole(9));
    let patch = ClipPatch::Edit(edit);
    let ids = vec![clip.id.clone()];
    send(Command::PatchClips { ids, patch }).await.unwrap();
    for megabytes in [0, 20] {
        send(both(megabytes)).await.unwrap();
        let ready = next_event(&mut events, |e| matches!(e, EngineEvent::BothReady { .. })).await;
        let EngineEvent::BothReady {
            game,
            second: other,
            megabytes: used,
            ..
        } = ready
        else {
            unreachable!()
        };
        assert_eq!(used, megabytes, "the message can name it");
        assert!(game != other && game.is_file() && other.is_file());
        let limited = game.to_string_lossy().ends_with("(20 MB).mp4");
        assert_eq!(limited, megabytes == 20);
        assert_eq!(other, second.path, "it is small enough");
    }
    // One of them cannot be small enough: nothing is copied and the message says which.
    let other = ClipPatch::Edit(Some(ClipEdit::whole(8)));
    let ids = vec![second.id.clone()];
    let patch = Command::PatchClips { ids, patch: other };
    send(patch).await.unwrap();
    for (is_second, megabytes, says) in [
        (false, 25, "cannot prepare the file with the game: "),
        (true, 50, "cannot prepare the file with the second screen: "),
    ] {
        *h.editor.too_long.lock().unwrap() = Some(is_second);
        send(both(megabytes)).await.unwrap();
        let ready =
            |e: &EngineEvent| matches!(e, EngineEvent::BothReady { .. } | EngineEvent::Warning(_));
        let EngineEvent::Warning(text) = next_event(&mut events, ready).await else {
            panic!("copied only one of them");
        };
        assert!(
            text.starts_with(says) && text.contains("too long"),
            "{text}"
        );
        wait_for(&h.handle, "the other one", |s| s.renders.is_empty()).await;
    }
    *h.editor.too_long.lock().unwrap() = None;
    // Both files again, for a drag: what is not there is made first, the next time at once.
    for made in [true, false] {
        let ids = vec![clip.id.clone()];
        send(Command::PrepareDrag(ids)).await.unwrap();
        let drag =
            |e: &EngineEvent| matches!(e, EngineEvent::DragPreparing | EngineEvent::DragReady(_));
        let mut event = next_event(&mut events, drag).await;
        if made {
            assert_eq!(event, EngineEvent::DragPreparing);
            event = next_event(&mut events, drag).await;
        }
        let EngineEvent::DragReady(files) = event else {
            panic!("{event:?}");
        };
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.is_file() && *f != second.path));
    }
    let film = Command::PrepareFilm {
        id: clip.id.clone(),
        layout: Layout::Stacked,
        megabytes: 25,
    };
    send(film).await.unwrap();
    let ready = next_event(&mut events, |e| matches!(e, EngineEvent::FilmReady { .. })).await;
    let EngineEvent::FilmReady { path, .. } = ready else {
        unreachable!()
    };
    assert!(path.to_string_lossy().contains("(25 MB)"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Stacked 25");

    // Both go into one file; without FFmpeg nothing from such a file is taken in unchecked.
    let path = h.dir.path().join("Clips.medalcraft");
    let ids = vec![clip.id.clone()];
    let export = Command::ExportClips {
        ids,
        path: path.clone(),
    };
    send(export).await.unwrap();
    let done = next_event(&mut events, |e| matches!(e, EngineEvent::ClipsExported(_))).await;
    assert_eq!(done, EngineEvent::ClipsExported(path.clone()));
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size > clip.size_bytes + second.size_bytes);
    // The sound goes the same way, with the saved edit.
    let sound = h.dir.path().join("sound.mp3");
    let id = second.id.clone();
    let save = Command::SaveSound {
        id: id.clone(),
        path: sound.clone(),
    };
    send(save).await.unwrap();
    wait_for(&h.handle, "the progress", |s| {
        s.renders.iter().any(|r| r.clip_id == id)
    })
    .await;
    let done = next_event(&mut events, |e| matches!(e, EngineEvent::ClipsExported(_))).await;
    assert_eq!(done, EngineEvent::ClipsExported(sound.clone()));
    assert_eq!(std::fs::read_to_string(sound).unwrap(), "0-8");
    assert!(h.handle.status().renders.is_empty());
    send(Command::ImportClips(vec![path])).await.unwrap();
    let done = next_event(&mut events, |e| matches!(e, EngineEvent::Warning(_))).await;
    let EngineEvent::Warning(text) = done else {
        unreachable!()
    };
    assert!(
        text.starts_with("cannot import \"Clips.medalcraft\": "),
        "{text}"
    );
    wait_for(&h.handle, "nothing in progress", |s| {
        s.making == 0 && s.renders.is_empty()
    })
    .await;

    send(Command::TrashClips(vec![clip.id.clone()]))
        .await
        .unwrap();
    wait_for(&h.handle, "no card", |s| s.clips.is_empty()).await;
    assert!(!clip.path.exists() && !second.path.exists());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hotkeys_save_one_of_the_pictures() {
    let mut settings = two_pictures();
    settings.hotkeys.game_only = "Alt+F8".into();
    settings.hotkeys.second_only = "Alt+F9".into();
    let h = harness(settings);
    let mut events = h.handle.events();
    with_both(&h).await;
    let keys = h.hotkeys.registered.lock().unwrap().clone();
    assert!(keys.contains(&"Alt+F8".into()) && keys.contains(&"Alt+F9".into()));
    press(&h, HotkeyAction::SaveGame).await;
    let game = saved(&mut events).await;
    assert!(game.pair.is_none() && game.second.is_none());
    press(&h, HotkeyAction::SaveSecond).await;
    let second = saved(&mut events).await;
    assert!(second.path.is_file() && second.second.is_none());
    let s = wait_for(&h.handle, "two cards", |s| s.clips.len() == 2).await;
    assert!(s.clips.iter().all(|c| c.second.is_none()));
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn problems_of_the_second_picture_do_not_touch_the_game() {
    let h = harness(two_pictures());
    let mut events = h.handle.events();
    with_both(&h).await;
    let starts = h.video.starts.load(Ordering::SeqCst);
    let monitors = std::mem::take(&mut *h.screens.monitors.lock().unwrap());
    let missing = next_event(&mut events, |e| matches!(e, EngineEvent::SecondMissing(_))).await;
    assert!(matches!(
        missing,
        EngineEvent::SecondMissing(NoSecond::Monitor)
    ));
    let s = h.handle.status();
    assert!(s.is_capturing());

    // The monitor is back in another socket.
    let mut back = monitors;
    back[1].id = "SMALL#9".into();
    *h.screens.monitors.lock().unwrap() = back;
    wait_for(&h.handle, "the monitor", |s| {
        s.second == SecondStatus::Recording
    })
    .await;
    // FFmpeg of the second picture dies and comes back.
    let before = h.second.starts.load(Ordering::SeqCst);
    h.second.running.store(false, Ordering::SeqCst);
    eventually("a restart", || {
        h.second.starts.load(Ordering::SeqCst) > before
    })
    .await;
    assert_eq!(h.video.starts.load(Ordering::SeqCst), starts);
    finish(h).await;
}

/// Under Wayland the desktop asks in a window over the game.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_does_not_share_the_second_screen_is_not_asked_again() {
    let mut settings = two_pictures();
    let h = harness(settings.clone());
    h.second.refuse.store(true, Ordering::SeqCst);
    let (questions, second) = (Arc::clone(&h.second.targets), Arc::clone(&h.second.running));
    let asked = move || questions.lock().unwrap().len();
    // It may have started before the refusal was set.
    second.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "the refusal", |s| {
        matches!(&s.second, SecondStatus::Missing(NoSecond::Failed(e)) if e.contains("not shared"))
    })
    .await;
    let before = asked();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(asked(), before);
    // Another choice is another question.
    h.second.refuse.store(false, Ordering::SeqCst);
    settings.second.choice.source = SecondSource::Region;
    settings.second.choice.region = Region {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    h.handle
        .send(Command::ReloadSettings(Box::new(settings)))
        .await
        .unwrap();
    wait_for(&h.handle, "the region", |s| {
        s.second == SecondStatus::Recording
    })
    .await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_screen_of_the_game_is_not_recorded_twice() {
    let mut settings = two_pictures();
    settings.second.choice.monitor = "BIG#1".into();
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    let missing = next_event(&mut events, |e| matches!(e, EngineEvent::SecondMissing(_))).await;
    assert!(matches!(
        missing,
        EngineEvent::SecondMissing(NoSecond::SameAsGame)
    ));
    // A part of it is something else.
    settings.second.choice.source = SecondSource::Region;
    settings.second.choice.region = Region {
        x: 100,
        y: 100,
        width: 640,
        height: 360,
    };
    h.handle
        .send(Command::ReloadSettings(Box::new(settings)))
        .await
        .unwrap();
    wait_for(&h.handle, "the region", |s| {
        s.second == SecondStatus::Recording
    })
    .await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_program_never_becomes_the_whole_screen() {
    let mut settings = two_pictures();
    settings.second.choice = SecondChoice {
        source: SecondSource::Window,
        program: "discord.exe".into(),
        monitor: "SMALL#2".into(),
        ..SecondChoice::default()
    };
    let h = harness(settings);
    wait_for(&h.handle, "no window", |s| {
        s.second == SecondStatus::Missing(NoSecond::Window)
    })
    .await;
    let window = |size| medalcraft_core::video::ProgramWindow { handle: 77, size };
    *h.screens.window.lock().unwrap() = Some(window(None));
    wait_for(&h.handle, "minimised", |s| {
        s.second == SecondStatus::Missing(NoSecond::Minimized)
    })
    .await;
    *h.screens.window.lock().unwrap() = Some(window(Some((800, 600))));
    wait_for(&h.handle, "the window", |s| {
        s.second == SecondStatus::Recording
    })
    .await;
    *h.screens.window.lock().unwrap() = None;
    wait_for(&h.handle, "closed", |s| {
        s.second == SecondStatus::Missing(NoSecond::Window)
    })
    .await;
    let targets = h.second.targets.lock().unwrap().clone();
    let windows = targets
        .iter()
        .all(|t| matches!(t, CaptureTarget::Window(_)));
    assert!(windows && !targets.is_empty(), "{targets:?}");
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_choice_nothing_more_runs() {
    let mut settings = two_pictures();
    settings
        .second
        .set_game("cichy.exe", Some(SecondChoice::default()));
    settings.detection.trigger = Trigger::Games;
    let h = harness(settings);
    let mut quiet = game(5, "Cichy");
    quiet.file = "cichy.exe".into();
    h.games.send(GameEvent::GameStarted(quiet)).await.unwrap();
    wait_for(&h.handle, "capture", |s| s.is_capturing()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.second.starts.load(Ordering::SeqCst), 0);
    assert_eq!(h.handle.status().second, SecondStatus::Off);
    finish(h).await;

    let h = harness(always());
    wait_for(&h.handle, "capture", |s| s.is_capturing()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.second.starts.load(Ordering::SeqCst), 0);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recording_has_both_pictures_and_their_marks() {
    let h = harness(two_pictures());
    let mut events = h.handle.events();
    with_both(&h).await;
    h.handle.send(Command::StartRecording).await.unwrap();
    wait_for(&h.handle, "recording", |s| s.recording.is_some()).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    press(&h, HotkeyAction::AddMark).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::MarkAdded { .. })).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    let s = wait_for(&h.handle, "both files", |s| {
        s.recording.is_none() && s.saving == 0 && s.clips.iter().any(|c| c.second.is_some())
    })
    .await;
    assert_eq!(s.clips.len(), 1);
    let clip = &s.clips[0];
    let second = clip.second.as_deref().unwrap();
    assert_eq!((clip.marks.len(), second.marks.len()), (1, 1));
    let same_moment = clip.marks[0].abs_diff(second.marks[0] + second.offset_ms());
    assert!(same_moment <= 5, "{same_moment}");
    let ends = [clip, second].map(|c| {
        let text = std::fs::read_to_string(&c.path).unwrap();
        let mut pictures = text.lines().filter(|l| !l.ends_with("sound"));
        pictures.next_back().unwrap().parse::<u64>().unwrap()
    });
    assert!(ends[0].abs_diff(ends[1]) < 20_000, "{ends:?}");
    finish(h).await;
}

/// A second file that cannot be written: the folder takes the first one only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_second_file_leaves_the_clip_and_can_be_saved_again() {
    let muxer = FileMuxer(Duration::ZERO, Arc::new(AtomicUsize::new(2)));
    let h = harness_with(two_pictures(), muxer);
    let mut events = h.handle.events();
    with_both(&h).await;
    press(&h, HotkeyAction::SaveClip).await;
    let clip = saved(&mut events).await;
    assert!(clip.path.is_file() && clip.second.is_none());
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::SecondNotSaved(_))).await;
    assert!(matches!(e, EngineEvent::SecondNotSaved(m) if m.contains("no room")));
    h.handle.send(Command::RetryClip).await.unwrap();
    let s = wait_for(&h.handle, "the pair", |s| {
        s.clips.first().is_some_and(|c| c.second.is_some())
    })
    .await;
    assert_eq!(s.clips.len(), 1);
    assert_eq!(s.clips[0].id, clip.id);
    finish(h).await;
}

fn shrinking() -> Settings {
    let mut settings = quiet();
    settings.sizes.shrink_mb = 20;
    settings
}

/// A library with clips of 30 MiB that wait to be made smaller since the last run.
fn waiting_clips(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in names {
        waiting_clip(dir.path(), name, "");
    }
    dir
}

fn waiting_clip(dir: &std::path::Path, name: &str, more: &str) {
    let sidecar = format!(r#","duration_ms":5000,"game":"Game","shrink":true{more}"#);
    old_clip(dir, name, 30, &sidecar);
}

fn begun(h: &Harness) -> usize {
    h.editor.begun.load(Ordering::SeqCst)
}

/// Longer than a few ticks of the engine.
async fn a_while() {
    tokio::time::sleep(Duration::from_millis(1600)).await;
}

const LARGE: u64 = 30 << 20;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_new_clips_wait_to_be_smaller_and_only_when_asked() {
    for on in [false, true] {
        let mut settings = two_pictures();
        settings.sizes.shrink_mb = if on { 20 } else { 0 };
        // Nothing begins during a game, so the notes stay.
        let h = harness(settings);
        let mut events = h.handle.events();
        h.games
            .send(GameEvent::GameStarted(game(7, "Hades")))
            .await
            .unwrap();
        with_both(&h).await;
        press(&h, HotkeyAction::SaveClip).await;
        let clip = saved(&mut events).await;
        assert_eq!(clip.files().filter(|c| c.shrink).count(), on as usize * 2);
        press(&h, HotkeyAction::TakeScreenshot).await;
        press(&h, HotkeyAction::ToggleRecording).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        press(&h, HotkeyAction::ToggleRecording).await;
        let recording = recorded(&mut events).await;
        assert!(recording.files().all(|c| !c.shrink));
        let s = wait_for(&h.handle, "all three", |s| s.clips.len() == 3).await;
        let waiting = s.clips.iter().flat_map(ClipRecord::files);
        assert_eq!(waiting.filter(|c| c.shrink).count(), on as usize * 2);
        a_while().await;
        assert_eq!(begun(&h), 0);

        // These files are far below the limit: they need no work.
        let identity = game(7, "Hades").identity;
        h.games.send(GameEvent::GameExited(identity)).await.unwrap();
        wait_for(&h.handle, "no notes", |s| {
            s.clips
                .iter()
                .flat_map(ClipRecord::files)
                .all(|c| !c.shrink)
        })
        .await;
        assert_eq!(begun(&h), 0);
        assert!(clip.files().all(|c| c.path.is_file()));
        finish(h).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_clips_get_smaller_one_after_another_after_the_game() {
    let dir = waiting_clips(&["a", "b"]);
    let pair =
        |second| format!(r#","favorite":true,"pair":{{"id":"p","second":{second},"offset_ms":0}}"#);
    waiting_clip(dir.path(), "c", &pair(false));
    waiting_clip(dir.path(), "c - second screen", &pair(true));
    let h = harness_in(dir, shrinking(), FileMuxer::default());
    let hades = game(7, "Hades");
    h.games
        .send(GameEvent::GameStarted(hades.clone()))
        .await
        .unwrap();
    let before = wait_for(&h.handle, "library", |s| s.library_ready).await;
    assert_eq!(before.clips.len(), 3);
    a_while().await;
    assert_eq!(begun(&h), 0, "a game runs");

    h.games
        .send(GameEvent::GameExited(hades.identity.clone()))
        .await
        .unwrap();
    let s = wait_for(&h.handle, "work", |s| s.shrinking.is_some()).await;
    assert!(s.shrinking.unwrap().percent <= 50);
    // The next game interrupts it, and it begins again later.
    h.games
        .send(GameEvent::GameStarted(hades.clone()))
        .await
        .unwrap();
    wait_for(&h.handle, "a break", |s| s.shrinking.is_none()).await;
    assert_eq!(h.editor.stopped.load(Ordering::SeqCst), 1);
    a_while().await;
    assert_eq!(begun(&h), 1);
    assert!(
        h.handle
            .status()
            .clips
            .iter()
            .all(|c| c.size_bytes == LARGE)
    );
    h.games
        .send(GameEvent::GameExited(hades.identity.clone()))
        .await
        .unwrap();
    wait_for(&h.handle, "work again", |s| s.shrinking.is_some()).await;
    a_while().await;
    assert_eq!(begun(&h), 2, "one at a time");

    h.editor.go.store(true, Ordering::SeqCst);
    let after = wait_for(&h.handle, "small clips", |s| {
        s.shrinking.is_none()
            && s.clips
                .iter()
                .flat_map(ClipRecord::files)
                .all(|c| !c.shrink)
    })
    .await;
    assert_eq!(begun(&h), 5);
    // Only the size is another one.
    let same = |c: &ClipRecord| ClipRecord {
        size_bytes: LARGE,
        shrink: true,
        second: c.second.as_deref().map(|s| {
            Box::new(ClipRecord {
                size_bytes: LARGE,
                shrink: true,
                ..s.clone()
            })
        }),
        ..c.clone()
    };
    for (now, was) in after.clips.iter().zip(&before.clips) {
        assert_eq!(&same(now), was);
        for file in now.files() {
            assert_eq!(std::fs::read_to_string(&file.path).unwrap(), "20 MB");
        }
    }
    let left = h.dir.path().join(".medalcraft/smaller");
    assert_eq!(std::fs::read_dir(left).unwrap().count(), 0);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_user_does_with_a_clip_goes_first() {
    let h = harness_in(waiting_clips(&["a"]), shrinking(), FileMuxer::default());
    let ids = || vec!["Game/a.mp4".to_owned()];
    let patch = |patch| Command::PatchClips { ids: ids(), patch };
    let whole = |s: &EngineStatus| {
        let c = &s.clips[0];
        assert_eq!((c.size_bytes, c.path.is_file()), (LARGE, true));
    };
    let working = async || wait_for(&h.handle, "work", |s| s.shrinking.is_some()).await;
    working().await;
    // To the trash and back: it is not lost and waits again.
    h.handle.send(Command::TrashClips(ids())).await.unwrap();
    let s = wait_for(&h.handle, "trash", |s| s.trash.len() == 1).await;
    assert_eq!(s.trash[0].size_bytes, LARGE);
    assert_eq!(h.editor.stopped.load(Ordering::SeqCst), 1);
    a_while().await;
    assert_eq!(begun(&h), 1, "nothing to do in the trash");
    h.handle.send(Command::RestoreClips(ids())).await.unwrap();
    whole(&working().await);
    // Another name.
    for title in ["b", "a"] {
        let id = h.handle.status().clips[0].id.clone();
        let rename = Command::RenameClip {
            id,
            title: title.into(),
        };
        h.handle.send(rename).await.unwrap();
        wait_for(&h.handle, "name", |s| {
            s.clips.first().is_some_and(|c| c.title == title)
        })
        .await;
        whole(&working().await);
    }

    // Open in the player, then with a draft: the ready file waits.
    let hold = |id: Option<&str>| Command::HoldClip(id.map(Into::into));
    h.handle.send(hold(Some("Game/a.mp4"))).await.unwrap();
    h.editor.go.store(true, Ordering::SeqCst);
    a_while().await;
    whole(&h.handle.status());
    let draft = ClipPatch::Draft(Some(ClipEdit::whole(4_000)));
    h.handle.send(patch(draft)).await.unwrap();
    h.handle.send(hold(None)).await.unwrap();
    a_while().await;
    whole(&h.handle.status());
    // A saved edit wants the full quality of the clip.
    let edit = ClipPatch::Edit(Some(ClipEdit::whole(4_000)));
    h.handle.send(patch(edit)).await.unwrap();
    let s = wait_for(&h.handle, "no work", |s| {
        s.shrinking.is_none() && !s.clips[0].shrink
    })
    .await;
    whole(&s);

    // Cancelled by the user.
    h.editor.go.store(false, Ordering::SeqCst);
    h.handle.send(patch(ClipPatch::Edit(None))).await.unwrap();
    h.handle.send(patch(ClipPatch::Shrink(true))).await.unwrap();
    working().await;
    h.handle
        .send(Command::KeepSize("Game/a.mp4".into()))
        .await
        .unwrap();
    let s = wait_for(&h.handle, "cancelled", |s| {
        s.shrinking.is_none() && !s.clips[0].shrink
    })
    .await;
    whole(&s);

    // Switched off in the settings.
    h.handle.send(patch(ClipPatch::Shrink(true))).await.unwrap();
    working().await;
    let off = Command::ReloadSettings(Box::new(quiet()));
    h.handle.send(off).await.unwrap();
    let s = wait_for(&h.handle, "off", |s| {
        s.shrinking.is_none() && !s.clips[0].shrink
    })
    .await;
    whole(&s);
    let left = h.dir.path().join(".medalcraft/smaller");
    assert_eq!(std::fs::read_dir(left).unwrap().count(), 0);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_on_its_way_to_the_cloud_is_not_replaced() {
    let mut settings = shrinking();
    settings.cloud.enabled = true;
    settings.cloud.client_id = SLOW.into();
    let h = harness_in(
        waiting_clips(&["a"]),
        settings.clone(),
        FileMuxer::default(),
    );
    wait_for(&h.handle, "work", |s| {
        s.shrinking.is_some() && s.cloud.available
    })
    .await;
    let upload = Command::UploadClip("Game/a.mp4".into());
    h.handle.send(upload).await.unwrap();
    wait_for(&h.handle, "upload", |s| !s.cloud.uploads.is_empty()).await;
    h.editor.go.store(true, Ordering::SeqCst);
    a_while().await;
    let clip = h.handle.status().clips[0].clone();
    assert_eq!((clip.size_bytes, clip.shrink), (LARGE, true));

    settings.cloud.enabled = false;
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    let s = wait_for(&h.handle, "a small clip", |s| !s.clips[0].shrink).await;
    assert!(s.clips[0].size_bytes < 100);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_that_cannot_be_smaller_stays_as_it_is() {
    let dir = waiting_clips(&["a"]);
    let path = dir.path().join("Game/a.mp4");
    let h = harness_in(dir, shrinking(), FileMuxer::default());
    let mut events = h.handle.events();
    let whole = || std::fs::metadata(&path).unwrap().len() == LARGE;
    let warning =
        async |events: &mut broadcast::Receiver<EngineEvent>| match next_event(events, |e| {
            matches!(e, EngineEvent::Warning(_))
        })
        .await
        {
            EngineEvent::Warning(text) => text,
            _ => unreachable!(),
        };
    let again = async || {
        let patch = ClipPatch::Shrink(true);
        let ids = vec!["Game/a.mp4".to_owned()];
        h.handle
            .send(Command::PatchClips { ids, patch })
            .await
            .unwrap();
        wait_for(&h.handle, "a note", |s| s.clips[0].shrink).await;
    };
    // A full disk: the clip waits, and nothing is written.
    h.free.store(1 << 20, Ordering::SeqCst);
    // The first look at the disk may come before that.
    h.editor
        .errors
        .lock()
        .unwrap()
        .extend((0..3).map(|_| Error::Storage("no room".into())));
    h.editor.go.store(true, Ordering::SeqCst);
    a_while().await;
    assert!(whole() && h.handle.status().clips[0].shrink);
    // An error on the way is tried again a few times and told once.
    h.free.store(100 << 30, Ordering::SeqCst);
    let text = warning(&mut events).await;
    assert!(text.starts_with("cannot make smaller \"a\": ") && text.contains("no room"));
    let s = wait_for(&h.handle, "the end", |s| !s.clips[0].shrink).await;
    assert!(whole() && s.shrinking.is_none());
    assert_eq!(begun(&h), 3);

    // Too long for the limit: no use in trying again.
    let long = Error::unsupported(medalcraft_capture::edit::fit::TOO_LONG);
    h.editor.errors.lock().unwrap().push(long);
    again().await;
    assert!(warning(&mut events).await.contains("too long"));
    wait_for(&h.handle, "the end", |s| !s.clips[0].shrink).await;
    assert!(whole());
    assert_eq!(begun(&h), 4);

    // Another program reads the clip and does not stop.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let mut open = std::fs::OpenOptions::new();
        let held = open.read(true).share_mode(1).open(&path).unwrap();
        again().await;
        warning(&mut events).await;
        assert!(whole());
        drop(held);
        wait_for(&h.handle, "the end", |s| !s.clips[0].shrink).await;
    }

    // Somebody replaces the file during the work: the new one is not overwritten.
    h.editor.go.store(false, Ordering::SeqCst);
    let count = begun(&h) + 1;
    again().await;
    eventually("work", || begun(&h) == count).await;
    std::fs::write(&path, vec![1; 25_000_000]).unwrap();
    h.editor.go.store(true, Ordering::SeqCst);
    wait_for(&h.handle, "the new file", |s| {
        s.clips[0].size_bytes < 100 && !s.clips[0].shrink
    })
    .await;
    assert_eq!(begun(&h), count + 1, "made of the new file");
    finish(h).await;
}

/// The whole way with real files. Runs only where FFmpeg is installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_files_of_a_pair_get_smaller_and_keep_their_sound() {
    use medalcraft_capture::{
        edit::{FfmpegClipEditor, inspect},
        ffmpeg::Ffmpeg,
    };
    let Ok(ffmpeg) = Ffmpeg::locate(None) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let names = ["c", "c - second screen"];
    for (name, second) in names.into_iter().zip([false, true]) {
        let more = format!(r#","pair":{{"id":"p","second":{second},"offset_ms":0}}"#);
        waiting_clip(dir.path(), name, &more);
        let command = "-loglevel error -y \
            -f lavfi -i testsrc2=s=640x360:r=30:d=6,noise=alls=50:allf=t \
            -f lavfi -i sine=440:r=48000:d=6 -f lavfi -i sine=880:r=48000:d=6 \
            -map 0 -map 1 -map 2 -pix_fmt yuv420p -c:v mpeg4 -q:v 5 -c:a aac \
            -metadata:s:a:0 handler_name=Game -metadata:s:a:1 handler_name=Microphone";
        let mut args: Vec<std::ffi::OsString> =
            command.split_whitespace().map(Into::into).collect();
        args.push(dir.path().join(format!("Game/{name}.mp4")).into());
        ffmpeg.run(args).unwrap();
    }
    let look = |name: &str, folder: &std::path::Path| {
        let path = folder.join(format!("Game/{name}.mp4"));
        let info = inspect(&ffmpeg, &path).unwrap();
        (std::fs::metadata(&path).unwrap().len(), info)
    };
    let before = names.map(|n| look(n, dir.path()));
    let mut settings = shrinking();
    settings.sizes.shrink_mb = 1;
    let h = harness_in(dir, settings, FileMuxer::default());
    *h.editor.real.lock().unwrap() = Some(Arc::new(FfmpegClipEditor::new(ffmpeg.clone())));
    h.editor.go.store(true, Ordering::SeqCst);
    let mut status = h.handle.watch();
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let s = status.borrow_and_update().clone();
            let mut files = s.clips.iter().flat_map(ClipRecord::files);
            if s.library_ready && files.all(|c| !c.shrink) {
                break;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .expect("both files in time");
    for (name, (bytes, was)) in names.into_iter().zip(before) {
        let (now, info) = look(name, h.dir.path());
        println!(
            "{name}: {bytes} B, {} ms -> {now} B, {} ms, {} tracks",
            was.duration_ms, info.duration_ms, info.audio_tracks
        );
        assert!(bytes > 1_000_000 && now <= 1_000_000);
        assert!(info.duration_ms.abs_diff(was.duration_ms) <= 100);
        assert_eq!((info.audio_tracks, &info.sounds), (2, &was.sounds));
    }
    let clips = h.handle.status().clips.clone();
    assert_eq!((clips.len(), clips[0].files().count()), (1, 2), "a pair");
    finish(h).await;
}

/// The first moment in the buffer of the game, as the length of what is there.
async fn reaches(h: &Harness, at_least: Duration) -> Duration {
    let s = wait_for(&h.handle, "a fuller buffer", |s| s.buffered >= at_least).await;
    s.buffered
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_length_during_the_recording_keeps_the_moments_before_it() {
    let mut settings = two_pictures();
    settings.replay.duration_seconds = 0;
    settings.clips.clip_seconds = 5;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    with_both(&h).await;
    reaches(&h, Duration::from_secs(5)).await;
    let change = |settings: &Settings| {
        let command = Command::ReloadSettings(Box::new(settings.clone()));
        h.handle.try_send(command).unwrap();
    };
    settings.clips.clip_seconds = 7;
    change(&settings);
    wait_for(&h.handle, "settings", |s| {
        s.settings.clips.clip_seconds == 7
    })
    .await;
    // Only possible with what was recorded before the change.
    let begun = Instant::now();
    reaches(&h, Duration::from_secs(7)).await;
    assert!(
        begun.elapsed() < Duration::from_secs(4),
        "{:?}",
        begun.elapsed()
    );
    press(&h, HotkeyAction::SaveClip).await;
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip, short } = e else {
        unreachable!()
    };
    assert!(
        !short && (7000..7300).contains(&clip.duration_ms),
        "{}",
        clip.duration_ms
    );
    let second = clip.second.as_deref().expect("the second picture");
    assert_eq!(end_of(&clip), end_of(second), "the same interval");
    assert_eq!(second.duration_ms, clip.duration_ms);

    // Shorter: what is too old goes, and the rest stays at once.
    settings.clips.clip_seconds = 5;
    change(&settings);
    let s = wait_for(&h.handle, "a smaller buffer", |s| {
        s.settings.clips.clip_seconds == 5 && s.buffered < Duration::from_millis(5300)
    })
    .await;
    assert!(s.buffered >= Duration::from_secs(5), "{:?}", s.buffered);
    let starts = |v: &VideoControl| v.starts.load(Ordering::SeqCst);
    assert_eq!(
        (starts(&h.video), starts(&h.second)),
        (1, 1),
        "one recording"
    );
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clip_waiting_for_its_sound_keeps_its_second_picture_when_the_length_changes() {
    let mut settings = two_pictures();
    settings.replay.duration_seconds = 60;
    settings.clips.clip_seconds = 20;
    let h = harness_that(settings.clone(), |sound| {
        sound.late.store(1500, Ordering::SeqCst);
    });
    let mut events = h.handle.events();
    with_both(&h).await;
    reaches(&h, Duration::from_secs(3)).await;
    // The same way as the settings, so that it comes before them.
    let save = Command::SaveClip { seconds: None };
    h.handle.send(save).await.unwrap();
    settings.replay.duration_seconds = 0;
    settings.clips.clip_seconds = 1;
    let command = Command::ReloadSettings(Box::new(settings));
    h.handle.send(command).await.unwrap();
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip, short } = e else {
        unreachable!()
    };
    assert!(short, "there were 3 seconds of the 20");
    assert!(
        (3000..8000).contains(&clip.duration_ms),
        "{}",
        clip.duration_ms
    );
    let second = clip.second.as_deref().expect("the second picture");
    assert_eq!(end_of(&clip), end_of(second));
    // Asked for once; the settings stay.
    let command = Command::SaveClip { seconds: Some(2) };
    h.handle.send(command).await.unwrap();
    let e = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    assert!(matches!(e, EngineEvent::ClipSaved { clip, short: false }
        if (2000..2300).contains(&clip.duration_ms)));
    assert_eq!(h.handle.status().settings.clips.clip_seconds, 1);
    finish(h).await;
}

fn on_big(part: Option<Region>) -> CaptureTarget {
    let area = medalcraft_core::video::Area {
        x: 0,
        y: 0,
        width: 3440,
        height: 1440,
    };
    CaptureTarget::Monitor {
        handle: 1,
        area,
        part,
    }
}

#[test]
fn what_is_recorded_besides_the_game_is_told() {
    let shared = |window, part| CaptureTarget::PortalSelection { window, part };
    for (target, shows) in [
        (CaptureTarget::Window("a.exe".into()), Shows::Game),
        (shared(true, None), Shows::Game),
        (CaptureTarget::Display("0".into()), Shows::Screen),
        (on_big(None), Shows::Screen),
        (shared(false, None), Shows::Screen),
        (on_big(Some(PART)), Shows::Part),
        (shared(false, Some(PART)), Shows::Part),
    ] {
        assert_eq!(Shows::of(&target), shows, "{target:?}");
    }
}

const PART: Region = Region {
    x: 101,
    y: 50,
    width: 801,
    height: 601,
};

async fn record_screen(h: &Harness, monitor: &str, region: Option<Region>) {
    let monitor = monitor.into();
    let command = Command::RecordScreen { monitor, region };
    h.handle.send(command).await.unwrap();
}

async fn recording_grows(h: &Harness) -> EngineStatus {
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 5000)
    })
    .await
}

fn last_target(h: &Harness) -> Option<CaptureTarget> {
    h.video.targets.lock().unwrap().last().cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_screen_is_recorded_without_a_game_and_a_new_game_waits() {
    let mut settings = Settings::default();
    settings.audio.game_audio = medalcraft_core::config::GameAudio::Application;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    record_screen(&h, "BIG#1", Some(PART)).await;
    let s = recording_grows(&h).await;
    assert!(s.recording.unwrap().screen);
    assert_eq!(s.settings, settings, "the settings stay as they are");
    // Even sides, and nobody plays, so the sound is the one of the computer.
    let even = Region {
        x: 101,
        y: 50,
        width: 800,
        height: 600,
    };
    assert_eq!(last_target(&h), Some(on_big(Some(even))));
    let heard = h.audio.routes.lock().unwrap()[0].source.clone();
    assert!(
        !matches!(heard, AudioSource::Application { .. }),
        "{heard:?}"
    );

    record_screen(&h, "SMALL#2", None).await;
    next_event(&mut events, |e| {
        matches!(e, EngineEvent::RecordingFailed(_))
    })
    .await;

    let playing = game(5, "Hades II");
    let start = GameEvent::GameStarted(playing.clone());
    h.games.send(start).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(h.video.starts.load(Ordering::SeqCst), 1, "untouched");
    // A clip made in the meantime is one of the screen too.
    let save = Command::SaveClip { seconds: Some(1) };
    h.handle.send(save).await.unwrap();
    let clip = next_event(&mut events, |e| matches!(e, EngineEvent::ClipSaved { .. })).await;
    let EngineEvent::ClipSaved { clip, .. } = clip else {
        unreachable!()
    };
    assert_eq!(clip.game.as_deref(), Some(SCREEN));

    press(&h, HotkeyAction::ToggleRecording).await;
    let record = recorded(&mut events).await;
    assert_eq!(record.game.as_deref(), Some(SCREEN));
    let folder = record.path.parent().unwrap().file_name().unwrap();
    assert_eq!(folder, "Screen");
    // Now it is the turn of the game.
    let window = CaptureTarget::Window("id:5".into());
    eventually("the game", || last_target(&h) == Some(window.clone())).await;
    let s = wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    assert_eq!(s.game.as_deref(), Some("Hades II"));
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_screen_takes_the_place_of_the_buffer_of_a_game_for_a_while() {
    let h = harness(Settings::default());
    let mut events = h.handle.events();
    let playing = game(5, "Hades II");
    let start = GameEvent::GameStarted(playing.clone());
    h.games.send(start).await.unwrap();
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    // To the left of the main monitor.
    record_screen(&h, "SMALL#2", None).await;
    recording_grows(&h).await;
    let CaptureTarget::Monitor { handle, area, part } = last_target(&h).unwrap() else {
        panic!("not a monitor")
    };
    assert_eq!((handle, area.x, part), (2, -1920, None));
    // The end of the game does not end it.
    let exit = GameEvent::GameExited(playing.identity);
    h.games.send(exit).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(h.handle.status().recording.is_some());
    h.handle.send(Command::StopRecording).await.unwrap();
    assert_eq!(recorded(&mut events).await.game.as_deref(), Some(SCREEN));
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    // Nothing of the screen is left to be saved as a clip of the game.
    h.handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    next_event(&mut events, |e| matches!(e, EngineEvent::SaveFailed(_))).await;
    // Stopping everything ends it as well, and nothing begins again.
    record_screen(&h, "", None).await;
    recording_grows(&h).await;
    assert_eq!(last_target(&h), Some(on_big(None)), "the main one");
    h.handle.send(Command::StopCapture).await.unwrap();
    recorded(&mut events).await;
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recorded_monitor_may_change_and_go_away() {
    let mut settings = always();
    settings.capture.target = medalcraft_core::config::TargetMode::Region;
    settings.capture.part = medalcraft_core::config::ScreenPart {
        monitor: "BIG#1".into(),
        region: PART,
    };
    let h = harness(settings);
    wait_for(&h.handle, "capturing", |s| s.is_capturing()).await;
    let starts = |n| h.video.starts.load(Ordering::SeqCst) == n;
    // Another place on the desk changes nothing.
    h.screens.monitors.lock().unwrap()[0].area.x = 500;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(starts(1));
    // Smaller now: what is left of the part, still even.
    {
        let area = &mut h.screens.monitors.lock().unwrap()[0].area;
        (area.width, area.height) = (800, 600);
    }
    eventually("another size", || starts(2)).await;
    let Some(CaptureTarget::Monitor {
        part: Some(part), ..
    }) = last_target(&h)
    else {
        panic!("not a part")
    };
    assert_eq!((part.width, part.height), (698, 550));

    let gone = h.screens.monitors.lock().unwrap().remove(0);
    eventually("the end of the picture", || {
        !h.video.running.load(Ordering::SeqCst)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(starts(2), "another monitor never takes its place");
    h.screens.monitors.lock().unwrap().insert(0, gone);
    eventually("back", || starts(3)).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_screen_is_picked_anew_and_a_refusal_changes_nothing() {
    let (h, screen, answer) = asking_harness(Settings::default());
    let mut events = h.handle.events();
    record_screen(&h, "", None).await;
    answer.send(false).await.unwrap();
    next_event(&mut events, |e| {
        matches!(e, EngineEvent::RecordingFailed(_))
    })
    .await;
    let s = wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    assert_eq!(s.consent, Consent::None, "a game may still ask");
    record_screen(&h, "", Some(PART)).await;
    answer.send(true).await.unwrap();
    recording_grows(&h).await;
    let target = CaptureTarget::PortalSelection {
        window: false,
        part: Some(PART),
    };
    assert_eq!(last_target(&h), Some(target));
    let asked: Vec<_> = {
        let asked = screen.asked.lock().unwrap();
        asked.iter().map(|r| (r.window, r.sharing)).collect()
    };
    assert_eq!(asked, [(false, Sharing::Anew), (false, Sharing::Again)]);
    h.handle.send(Command::StopRecording).await.unwrap();
    recorded(&mut events).await;
    wait_for(&h.handle, "idle", |s| s.state() == EngineState::Idle).await;
    finish(h).await;
}

async fn overwritten(events: &mut broadcast::Receiver<EngineEvent>) -> EngineEvent {
    let is = |e: &EngineEvent| {
        matches!(
            e,
            EngineEvent::Overwritten { .. } | EngineEvent::OverwriteFailed { .. }
        )
    };
    next_event(events, is).await
}

fn part_of_clip(start_ms: u64, end_ms: u64) -> ClipEdit {
    ClipEdit {
        start_ms,
        end_ms,
        ..ClipEdit::default()
    }
}

/// Work files that nobody needs any more.
fn left_of_work(h: &Harness) -> usize {
    let folder = h.dir.path().join(".medalcraft").join("smaller");
    std::fs::read_dir(folder).map_or(0, Iterator::count)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edited_clip_takes_the_place_of_its_original() {
    let h = harness(always());
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    let send = |c: Command| {
        let handle = h.handle.clone();
        async move { handle.send(c).await.unwrap() }
    };
    send(Command::SaveClip { seconds: None }).await;
    let clip = saved(&mut events).await;
    let before = std::fs::read_to_string(&clip.path).unwrap();
    let id = clip.id.clone();
    // It is open in the editor and has a draft.
    send(Command::HoldClip(Some(id.clone()))).await;
    for patch in [
        ClipPatch::Favorite(true),
        ClipPatch::Draft(Some(part_of_clip(5, 700))),
    ] {
        let ids = vec![id.clone()];
        send(Command::PatchClips { ids, patch }).await;
    }

    h.editor.waits.store(true, Ordering::SeqCst);
    let overwrite = || Command::Overwrite(vec![(id.clone(), part_of_clip(5, 700))]);
    send(overwrite()).await;
    wait_for(&h.handle, "the work", |s| {
        s.renders.len() == 1 && s.making == 1
    })
    .await;
    assert_eq!(std::fs::read_to_string(&clip.path).unwrap(), before);
    // Nothing else may touch the file now.
    send(Command::TrashClips(vec![id.clone()])).await;
    send(overwrite()).await;
    match overwritten(&mut events).await {
        EngineEvent::OverwriteFailed { why: Some(why), .. } => {
            assert!(why.contains("being prepared"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    h.editor.waits.store(false, Ordering::SeqCst);
    let EngineEvent::Overwritten { ids, clips } = overwritten(&mut events).await else {
        panic!("not overwritten");
    };
    assert_eq!((&ids[..], clips.len()), (&[id.clone()][..], 1));
    let s = wait_for(&h.handle, "the new version", |s| s.renders.is_empty()).await;
    assert_eq!((s.clips.len(), s.trash.len(), s.making), (1, 1, 0));
    let now = &s.clips[0];
    assert_eq!(now, &clips[0]);
    assert_eq!(
        (&now.id, &now.title, now.duration_ms),
        (&id, &clip.title, 695)
    );
    assert!(now.favorite && now.draft.is_none() && now.edit.is_none());
    assert_eq!(std::fs::read_to_string(&now.path).unwrap(), "5-700");
    assert_eq!(std::fs::read_to_string(&s.trash[0].path).unwrap(), before);
    assert_eq!(left_of_work(&h), 0);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_original_stays_when_the_new_version_fails() {
    let mut settings = always();
    settings.cloud.enabled = true;
    settings.cloud.client_id = SLOW.into();
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300) && s.cloud.available
    })
    .await;
    let send = |c: Command| {
        let handle = h.handle.clone();
        async move { handle.send(c).await.unwrap() }
    };
    send(Command::SaveClip { seconds: None }).await;
    let clip = saved(&mut events).await;
    let before = std::fs::read(&clip.path).unwrap();
    let id = clip.id.clone();
    let overwrite = || Command::Overwrite(vec![(id.clone(), part_of_clip(5, 700))]);
    let same = |what: &str| {
        let s = h.handle.status();
        assert_eq!((s.clips.len(), s.trash.len()), (1, 0), "{what}");
        assert_eq!(std::fs::read(&clip.path).unwrap(), before, "{what}");
        assert_eq!(left_of_work(&h), 0, "{what}");
        assert!(s.renders.is_empty(), "{what}");
    };
    let reason = |e| match e {
        EngineEvent::OverwriteFailed { why, .. } => why,
        other => panic!("{other:?}"),
    };

    // The encoder, the check, or a disk that got full on the way.
    let full = Error::Io(std::io::Error::other("full"));
    for e in [Error::format("the new file is not the same clip"), full] {
        let wanted = e.to_string();
        h.editor.errors.lock().unwrap().push(e);
        send(overwrite()).await;
        assert_eq!(reason(overwritten(&mut events).await), Some(wanted.clone()));
        wait_for(&h.handle, "the end", |s| s.renders.is_empty()).await;
        same(&wanted);
    }

    // Too little space is known before the work.
    h.free.store(1 << 20, Ordering::SeqCst);
    send(overwrite()).await;
    let why = reason(overwritten(&mut events).await).unwrap();
    assert!(why.contains("(os error"), "{why}");
    h.free.store(100 << 30, Ordering::SeqCst);
    same("no space");

    // The user changed their mind in the middle.
    h.editor.waits.store(true, Ordering::SeqCst);
    send(overwrite()).await;
    wait_for(&h.handle, "the work", |s| s.renders.len() == 1).await;
    send(Command::CancelTransfer(id.clone())).await;
    assert_eq!(reason(overwritten(&mut events).await), None);
    h.editor.waits.store(false, Ordering::SeqCst);
    wait_for(&h.handle, "the end", |s| s.renders.is_empty()).await;
    same("cancelled");

    // A player that does not let go.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let mut open = std::fs::OpenOptions::new();
        let held = open.read(true).share_mode(1).open(&clip.path).unwrap();
        send(overwrite()).await;
        let why = reason(overwritten(&mut events).await).unwrap();
        assert!(why.contains("(os error"), "{why}");
        drop(held);
        wait_for(&h.handle, "the end", |s| s.renders.is_empty()).await;
        same("open in a player");
    }

    // The queue of uploads points to this file.
    send(Command::UploadClip(id.clone())).await;
    wait_for(&h.handle, "uploading", |s| {
        s.cloud.uploads.iter().any(|u| u.is_active())
    })
    .await;
    send(overwrite()).await;
    assert!(reason(overwritten(&mut events).await).is_some());
    same("being uploaded");
    finish(h).await;
}

fn voice_sender(h: &Harness) -> mpsc::Sender<VoiceEvent> {
    h.voice.sender.lock().unwrap().clone().expect("it listens")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phrase_saves_its_own_length() {
    let mut settings = always();
    settings.clips.clip_seconds = 30;
    settings.voice.enabled = true;
    settings.voice.phrases = vec![Phrase::new("a"), Phrase::new("b")];
    settings.voice.phrases[1].seconds = 1;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    let far = |s: &EngineStatus| s.buffered > Duration::from_millis(4500);
    wait_for(&h.handle, "some seconds", far).await;
    let saves = |e: &EngineEvent| matches!(e, EngineEvent::SaveStarted { .. });
    let length = |e| match e {
        EngineEvent::SaveStarted { length, .. } => length,
        e => panic!("{e:?}"),
    };
    let voice = voice_sender(&h);
    voice.send(VoiceEvent::Heard(1)).await.unwrap();
    let short = length(next_event(&mut events, saves).await);
    voice.send(VoiceEvent::Heard(0)).await.unwrap();
    let long = length(next_event(&mut events, saves).await);
    assert!(short < Duration::from_secs(4), "{short:?}");
    assert!(long > Duration::from_secs(4), "{long:?}");
    // A place that is not on the list any more does nothing.
    voice.send(VoiceEvent::Heard(7)).await.unwrap();
    wait_for(&h.handle, "clips", |s| s.clips.len() == 2 && s.saving == 0).await;

    // Another length needs no new start, other words do.
    let reload = |s: &Settings| {
        h.handle
            .try_send(Command::ReloadSettings(Box::new(s.clone())))
    };
    settings.voice.phrases[0].seconds = 60;
    reload(&settings).unwrap();
    settings.voice.phrases[0].text = "c".into();
    reload(&settings).unwrap();
    let starts = || h.voice.started.lock().unwrap().clone();
    eventually("other words", || starts().len() == 2).await;
    assert_eq!(starts()[0].phrases, ["a", "b"]);
    assert_eq!(starts()[1].phrases, ["c", "b"]);
    assert_eq!(
        starts()[1].microphone,
        "default",
        "though clips are without it"
    );
    h.handle.send(Command::StopCapture).await.unwrap();
    let silent = || h.voice.sender.lock().unwrap().is_none();
    eventually("nobody listens", silent).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_listens_while_the_voice_is_off() {
    let h = harness(always());
    wait_for(&h.handle, "video", |s| s.buffer_bytes > 0).await;
    h.handle.send(Command::TestVoice(true)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(h.voice.started.lock().unwrap().is_empty());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_test_of_the_voice_saves_nothing() {
    let mut settings = always();
    settings.detection.trigger = Trigger::Manual;
    settings.voice.enabled = true;
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "library", |s| s.library_ready).await;
    assert!(
        h.voice.started.lock().unwrap().is_empty(),
        "nothing to save"
    );
    h.handle.send(Command::TestVoice(true)).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::VoiceReady).await;
    let voice = voice_sender(&h);
    voice.send(VoiceEvent::Level(0.5)).await.unwrap();
    voice.send(VoiceEvent::Heard(2)).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::VoiceLevel(0.5)).await;
    next_event(&mut events, |e| *e == EngineEvent::VoiceHeard(2)).await;
    // With an error the test ends; the next one tries again.
    voice.send(VoiceEvent::Failed("why".into())).await.unwrap();
    next_event(&mut events, |e| {
        *e == EngineEvent::VoiceFailed("why".into())
    })
    .await;
    h.handle.send(Command::StartCapture).await.unwrap();
    h.handle.send(Command::TestVoice(true)).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::VoiceReady).await;
    wait_for(&h.handle, "video", |s| s.buffer_bytes > 0).await;
    let voice = voice_sender(&h);
    voice.send(VoiceEvent::Heard(0)).await.unwrap();
    let saves = |e: &EngineEvent| matches!(e, EngineEvent::SaveStarted { .. });
    let first = |e: &EngineEvent| saves(e) || *e == EngineEvent::VoiceHeard(0);
    assert!(!saves(&next_event(&mut events, first).await));
    h.handle.send(Command::TestVoice(false)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The same listener goes on, now for clips.
    voice.send(VoiceEvent::Heard(0)).await.unwrap();
    assert_eq!(story(&mut events, 2).await, ["started", "saved"]);
    finish(h).await;
}

/// A game that is listened to, with a sender of its events.
async fn heard(h: &Harness, file: &str) -> mpsc::Sender<GameNews> {
    h.games
        .send(GameEvent::GameStarted(game(9, file)))
        .await
        .unwrap();
    let playing = || {
        h.says
            .followed
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .playing
            .len()
    };
    eventually("the game", || playing() == 1).await;
    h.says.news.lock().unwrap().clone().unwrap()
}

fn kill(row: u64) -> GameNews {
    happened(Happened::Kill { headshot: false }, row)
}

fn happened(what: Happened, row: u64) -> GameNews {
    GameNews::Happened(Happening {
        game: EventGame::Cs2,
        at: SessionClock::now(),
        what,
        place: Some("Mirage".into()),
        row,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn games_name_and_mark_clips_and_recordings() {
    let mut settings = always();
    settings.events.cs2.enabled = true;
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    let news = heard(&h, "cs2").await;
    news.send(GameNews::Link(EventGame::Cs2, Link::Heard))
        .await
        .unwrap();
    wait_for(&h.handle, "the link", |s| {
        s.links.get(&EventGame::Cs2) == Some(&Link::Heard)
    })
    .await;
    press(&h, HotkeyAction::ToggleRecording).await;
    wait_for(&h.handle, "recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.bytes > 5000)
    })
    .await;
    for _ in 0..3 {
        news.send(kill(1)).await.unwrap();
    }
    news.send(happened(Happened::Death, 1)).await.unwrap();
    news.send(kill(2)).await.unwrap();
    // A game that is off is not believed.
    let GameNews::Happened(mut other) = kill(3) else {
        panic!()
    };
    other.game = EventGame::Dota2;
    news.send(GameNews::Happened(other)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    press(&h, HotkeyAction::AddMark).await;
    next_event(&mut events, |e| matches!(e, EngineEvent::MarkAdded { .. })).await;
    // Only those of the player are counted.
    wait_for(&h.handle, "one mark", |s| {
        s.recording.as_ref().is_some_and(|r| r.marks == 1)
    })
    .await;

    press(&h, HotkeyAction::SaveClip).await;
    let clip = saved(&mut events).await;
    assert_eq!(clip.title, "3 kills on Mirage");
    assert!(!clip.automatic);
    use MarkKind::*;
    let kinds = |c: &ClipRecord| c.marked().map(|m| m.1).collect::<Vec<_>>();
    assert_eq!(kinds(&clip), [Kill, Kill, Kill, Death, Kill]);
    press(&h, HotkeyAction::ToggleRecording).await;
    let record = recorded(&mut events).await;
    assert_eq!(kinds(&record), [Kill, Kill, Kill, Death, Kill, Hand]);
    assert!(!record.title.contains("kills"), "{}", record.title);
    assert!(record.marks.is_sorted());

    // The next clips have what is in them, and what the user types stays.
    let rename = Command::RenameClip {
        id: clip.id,
        title: "Mine".into(),
    };
    h.handle.send(rename).await.unwrap();
    wait_for(&h.handle, "the name", |s| {
        s.clips.iter().any(|c| c.title == "Mine")
    })
    .await;
    h.handle.send(Command::StopCapture).await.unwrap();
    let quiet = || {
        h.says
            .followed
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .playing
            .is_empty()
    };
    eventually("nobody listens", quiet).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clips_are_saved_by_themselves_up_to_a_limit() {
    let mut settings = always();
    settings.events.cs2.enabled = true;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    let news = heard(&h, "cs2").await;
    for _ in 0..3 {
        news.send(kill(1)).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(h.handle.status().clips.is_empty(), "nothing was chosen");

    settings.events.cs2.clips = vec![AutoClip::ThreeKills, AutoClip::Win];
    settings.events.daily_limit = 2;
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    wait_for(&h.handle, "settings", |s| {
        s.settings.events.daily_limit == 2
    })
    .await;
    for _ in 0..4 {
        news.send(kill(2)).await.unwrap();
    }
    let won = happened(Happened::MatchEnd { won: Some(true) }, 2);
    news.send(won.clone()).await.unwrap();
    let clip = saved(&mut events).await;
    assert_eq!(clip.title, "4 kills on Mirage");
    assert!(clip.automatic);
    assert_eq!(clip.marks.len(), 8);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        h.handle.status().clips.len(),
        1,
        "close events are one clip"
    );

    news.send(won.clone()).await.unwrap();
    assert!(saved(&mut events).await.automatic);
    news.send(won.clone()).await.unwrap();
    let full = |e: &EngineEvent| matches!(e, EngineEvent::Warning(_));
    let EngineEvent::Warning(why) = next_event(&mut events, full).await else {
        panic!()
    };
    assert_eq!(why, "clips are not saved by themselves until tomorrow: 2");
    // One's own key still works.
    press(&h, HotkeyAction::SaveClip).await;
    assert!(!saved(&mut events).await.automatic);
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_disk_gets_no_clips_by_themselves() {
    let mut settings = always();
    settings.events.cs2.enabled = true;
    settings.events.cs2.clips = vec![AutoClip::Ace];
    let h = harness(settings);
    let mut events = h.handle.events();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(300)
    })
    .await;
    let news = heard(&h, "cs2").await;
    h.free.store(2 << 30, Ordering::SeqCst);
    news.send(happened(Happened::Ace, 1)).await.unwrap();
    let why = |e: &EngineEvent| *e == EngineEvent::Warning(events::NO_ROOM.into());
    next_event(&mut events, why).await;
    assert!(h.handle.status().clips.is_empty());
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_game_is_listened_to_by_default() {
    let h = harness(always());
    h.games
        .send(GameEvent::GameStarted(game(9, "cs2")))
        .await
        .unwrap();
    wait_for(&h.handle, "game", |s| s.game.is_some() && s.is_capturing()).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(*h.says.followed.lock().unwrap(), [Followed::default()]);
    finish(h).await;
}
