use super::*;
use medalcraft_capture::{
    audio::{FfmpegAudioEncoder, TestToneAudioCapturer},
    ffmpeg::Ffmpeg,
    live::FfmpegLiveStreamer,
    mux::FfmpegClipMuxer,
    record::FfmpegRecorder,
    video::FfmpegVideoCapturer,
};
use medalcraft_core::{
    config::{CodecChoice, EncoderChoice},
    hotkey::NoHotkeys,
    live::{LiveLink, LiveLinkStatus, LiveSettings, LiveSounds, LiveSource, LiveStream},
};
use std::process::{Command as Program, Stdio};

/// What a stream got, and what it says.
#[derive(Clone, Default)]
pub struct Control {
    started: Arc<AtomicUsize>,
    stopped: Arc<AtomicUsize>,
    refuse: Arc<AtomicBool>,
    sources: Arc<Mutex<Vec<LiveSource>>>,
    pictures: Arc<AtomicUsize>,
    sounds: Arc<Mutex<Vec<LiveSounds>>>,
    lost: Arc<AtomicBool>,
}

impl LiveStreamer for Control {
    fn start(&self, _: &LiveSettings) -> Result<Box<dyn LiveStream>> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(Error::config("the stream key is missing"));
        }
        self.started.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(self.clone()))
    }
}

impl LiveStream for Control {
    fn source(&mut self, source: LiveSource) {
        self.sources.lock().unwrap().push(source);
    }
    fn push(&mut self, packet: &EncodedPacket) {
        let video = usize::from(packet.codec.is_video());
        self.pictures.fetch_add(video, Ordering::SeqCst);
    }
    fn sounds(&mut self, sounds: LiveSounds) {
        self.sounds.lock().unwrap().push(sounds);
    }
    fn status(&self) -> LiveStatus {
        let lost = self.lost.load(Ordering::SeqCst);
        LiveStatus {
            links: vec![LiveLinkStatus {
                service: LiveService::Kick,
                link: if lost {
                    LiveLink::Waiting(2)
                } else {
                    LiveLink::Live
                },
                dropped: 3,
                kbps: 6000,
                problem: lost.then(|| "gone".into()),
            }],
            ..LiveStatus::default()
        }
    }
    fn stop(self: Box<Self>) {
        self.stopped.fetch_add(1, Ordering::SeqCst);
    }
}

fn pictures(h: &Harness) -> usize {
    h.live.pictures.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_shows_the_game_and_never_the_desktop() {
    let mut settings = Settings::default();
    settings.capture.target = TargetMode::GameWindow;
    settings.live.kick.enabled = true;
    let h = harness(settings.clone());
    let mut events = h.handle.events();
    wait_for(&h.handle, "library", |s| s.library_ready).await;
    // The key alone does not show anything before the user has agreed once.
    let press = Command::Press(HotkeyAction::ToggleLive);
    h.handle.send(press.clone()).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::LiveAsked).await;
    assert_eq!(h.live.started.load(Ordering::SeqCst), 0);

    settings.live.confirmed = true;
    let reload = Command::ReloadSettings(Box::new(settings.clone()));
    h.handle.send(reload).await.unwrap();
    h.handle.send(press.clone()).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::LiveStarted).await;
    let s = wait_for(&h.handle, "a stream", |s| s.live.is_some()).await;
    assert!(
        s.live.as_ref().unwrap().waiting && !s.is_capturing(),
        "no game yet"
    );
    // Capturing by hand records the desktop for the buffer, and only for it.
    h.handle.send(Command::StartCapture).await.unwrap();
    wait_for(&h.handle, "buffer", |s| {
        s.buffered > Duration::from_millis(200)
    })
    .await;
    assert_eq!(pictures(&h), 0);

    let one = game(7, "Hades II");
    h.games
        .send(GameEvent::GameStarted(one.clone()))
        .await
        .unwrap();
    eventually("pictures of the game", || pictures(&h) > 20).await;
    let shown = |s: &EngineStatus| s.live.as_ref().is_some_and(|l| !l.waiting);
    let s = wait_for(&h.handle, "the game on air", shown).await;
    assert_eq!(s.live.unwrap().kbps(), 6000);
    {
        let sources = h.live.sources.lock().unwrap();
        assert_eq!(sources.len(), 1);
        assert!(matches!(sources[0].video.target, CaptureTarget::Window(_)));
        assert_eq!(sources[0].encoder, EncoderBackend::Nvenc);
        assert!(!sources[0].tracks.is_empty());
    }
    // Another sound at once, without another start.
    settings.live.sounds.voice = true;
    let reload = Command::ReloadSettings(Box::new(settings));
    h.handle.send(reload).await.unwrap();
    eventually("sounds", || h.live.sounds.lock().unwrap().len() == 1).await;
    assert!(h.live.sounds.lock().unwrap()[0].voice);

    let gone = GameEvent::GameExited(one.identity);
    h.games.send(gone).await.unwrap();
    wait_for(&h.handle, "darkness", |s| {
        s.live.as_ref().is_some_and(|l| l.waiting)
    })
    .await;
    let before = pictures(&h);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pictures(&h), before, "the desktop stays out");
    let end = next_event(&mut events, |e| matches!(e, EngineEvent::LiveStopped(_))).await;
    assert_eq!(end, EngineEvent::LiveStopped(LiveEnd::NoPicture));
    eventually("the end", || h.live.stopped.load(Ordering::SeqCst) == 1).await;
    finish(h).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_captures_what_it_needs_and_gives_it_back() {
    let mut settings = always();
    settings.detection.trigger = Trigger::Manual;
    settings.capture.target = TargetMode::Display;
    settings.live.kick.enabled = true;
    let h = harness(settings);
    let mut events = h.handle.events();
    h.live.refuse.store(true, Ordering::SeqCst);
    h.handle.send(Command::StartLive).await.unwrap();
    let failed = next_event(&mut events, |e| matches!(e, EngineEvent::LiveFailed(_))).await;
    assert!(matches!(failed, EngineEvent::LiveFailed(why) if why.contains("key")));
    wait_for(&h.handle, "nothing", |s| {
        !s.is_capturing() && s.live.is_none()
    })
    .await;

    h.live.refuse.store(false, Ordering::SeqCst);
    h.handle.send(Command::StartLive).await.unwrap();
    eventually("pictures", || pictures(&h) > 5).await;
    // A recording that ends does not take the picture away.
    h.handle.send(Command::StartRecording).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::RecordingStarted).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.handle.send(Command::StopRecording).await.unwrap();
    next_event(&mut events, |e| matches!(e, EngineEvent::RecordingSaved(_))).await;
    let before = pictures(&h);
    eventually("more pictures", || pictures(&h) > before + 20).await;

    h.live.lost.store(true, Ordering::SeqCst);
    let lost = next_event(&mut events, |e| matches!(e, EngineEvent::LiveLost(..))).await;
    assert_eq!(
        lost,
        EngineEvent::LiveLost(LiveService::Kick, "gone".into())
    );
    h.live.lost.store(false, Ordering::SeqCst);
    next_event(&mut events, |e| {
        *e == EngineEvent::LiveBack(LiveService::Kick)
    })
    .await;

    h.handle.send(Command::StopLive).await.unwrap();
    let end = next_event(&mut events, |e| matches!(e, EngineEvent::LiveStopped(_))).await;
    assert_eq!(end, EngineEvent::LiveStopped(LiveEnd::User));
    wait_for(&h.handle, "the end of capturing", |s| !s.is_capturing()).await;
    // The end of the program ends the stream too.
    h.handle.send(Command::StartLive).await.unwrap();
    next_event(&mut events, |e| *e == EngineEvent::LiveStarted).await;
    let live = h.live.clone();
    finish(h).await;
    assert_eq!(live.stopped.load(Ordering::SeqCst), 2);
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// With the real FFmpeg: a clip saved during a stream has everything, although one destination
/// is not there and another one takes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clip_saved_during_a_stream_is_whole() {
    let Ok(ffmpeg) = Ffmpeg::locate(None) else {
        eprintln!("skipping: no ffmpeg");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("live.flv");
    let port = free_port();
    let mut server = Program::new(ffmpeg.path())
        .args([
            "-loglevel",
            "quiet",
            "-nostdin",
            "-listen",
            "1",
            "-timeout",
            "60",
            "-i",
        ])
        .arg(format!("rtmp://127.0.0.1:{port}/live/a-key"))
        .args(["-c", "copy", "-y"])
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    // It accepts and never says a word.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut settings = Settings::default();
    settings.capture.target = TargetMode::TestPattern;
    settings.capture.codec = CodecChoice::H264;
    settings.capture.encoder = EncoderChoice::Software;
    (settings.capture.width, settings.capture.height) = (640, 360);
    settings.capture.fps = 30;
    settings.capture.bitrate = 2_000_000;
    settings.detection.trigger = Trigger::Always;
    settings.clips.clip_seconds = 5;
    let live = &mut settings.live;
    (live.width, live.height, live.fps, live.bitrate) = (426, 240, 30, 1_000_000);
    let addresses = [
        (LiveService::Twitch, port),
        (LiveService::Youtube, silent.local_addr().unwrap().port()),
        (LiveService::Kick, free_port()),
    ];
    for (service, port) in addresses {
        let to = live.destination_mut(service);
        (to.enabled, to.server) = (true, format!("rtmp://127.0.0.1:{port}/live"));
    }
    settings.validate().unwrap();
    let library = FsClipLibrary::new(dir.path().join("clips"), Some(ffmpeg.clone())).unwrap();
    let sound = ffmpeg.clone();
    let services = EngineServices {
        camera: None,
        events: None,
        video: Box::new(FfmpegVideoCapturer::new(ffmpeg.clone())),
        second: None,
        audio: Box::new(TestToneAudioCapturer::default()),
        audio_encoder: Box::new(move |_| Box::new(FfmpegAudioEncoder::new(sound.clone(), 128_000))),
        detector: Box::new(|s| {
            let nothing = Arc::new(Mutex::new(None));
            Ok(Box::new(ScriptedDetector(nothing, s.detection.clone())))
        }),
        muxer: Arc::new(FfmpegClipMuxer::new(ffmpeg.clone())),
        recorder: Arc::new(FfmpegRecorder::new(ffmpeg.clone())),
        grabber: Arc::new(NoteGrabber),
        screen: None,
        library: Arc::new(library),
        icons: None,
        editor: Arc::new(CopyEditor(EditorControl::default())),
        hotkeys: Box::new(NoHotkeys),
        uploads: None,
        voice: None,
        live: Some(Arc::new(FfmpegLiveStreamer::new(
            ffmpeg.clone(),
            Arc::new(|_| Ok(Some("a-key".into()))),
        ))),
        memory: None,
    };
    let (handle, task) = spawn(services, settings);
    let mut events = handle.events();
    let long = Duration::from_secs(30);
    let wait = |what: &'static str, f: fn(&EngineStatus) -> bool| {
        let mut rx = handle.watch();
        async move {
            let found = tokio::time::timeout(long, rx.wait_for(f)).await;
            found
                .unwrap_or_else(|_| panic!("no {what}"))
                .unwrap()
                .clone()
        }
    };
    wait("capture", |s| s.buffered > Duration::from_secs(1)).await;
    handle.send(Command::StartLive).await.unwrap();
    wait("stream", |s| s.live.as_ref().is_some_and(|l| l.is_on_air())).await;
    tokio::time::sleep(Duration::from_secs(8)).await;
    handle
        .send(Command::SaveClip { seconds: None })
        .await
        .unwrap();
    let saved = async {
        loop {
            match events.recv().await.unwrap() {
                EngineEvent::ClipSaved { clip, short } => return (clip, short),
                EngineEvent::SaveFailed(e) => panic!("{e}"),
                _ => {}
            }
        }
    };
    let (clip, short) = tokio::time::timeout(long, saved).await.unwrap();
    let s = handle.status();
    let links = s.live.unwrap().links;
    assert_eq!(
        (&links[0].link, links[0].dropped),
        (&LiveLink::Live, 0),
        "{links:?}"
    );
    assert!(
        links[1..].iter().all(|l| l.link != LiveLink::Live),
        "{links:?}"
    );
    assert_eq!(s.dropped_packets, 0);
    handle.send(Command::Shutdown).await.unwrap();
    task.await.unwrap();
    for _ in 0..50 {
        if server.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = server.kill();
    let _ = server.wait();

    assert!(
        !short && clip.duration_ms >= 4900,
        "{} ms",
        clip.duration_ms
    );
    let look = |file: &std::path::Path| {
        let out = Program::new(ffmpeg.path())
            .args(["-hide_banner", "-v", "error", "-stats", "-i"])
            .arg(file)
            .args(["-map", "0:v", "-map", "0:a", "-f", "null", "-"])
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stderr).replace('\r', "\n");
        let lines: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        // Only the progress: every picture and every frame of sound could be read.
        assert!(lines.iter().all(|l| l.starts_with("frame=")), "{text}");
        let frames = lines.last().unwrap()["frame=".len()..].trim_start();
        frames.split(' ').next().unwrap().parse::<u32>().unwrap()
    };
    let frames = look(&clip.path);
    let wanted = clip.duration_ms as f64 * 0.03;
    assert!(
        (f64::from(frames) - wanted).abs() < 4.0,
        "{frames} of {wanted}"
    );
    assert!(look(&out) > 150);
}
