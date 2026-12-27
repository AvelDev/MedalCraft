//! The whole way of a clip with the real FFmpeg, with a marker in everything that the user can
//! name. Neither the logs nor the report may contain it. Headless.
use async_trait::async_trait;
use medalcraft_core::{
    Result,
    config::{EncoderChoice, Settings, TargetMode, Trigger},
    detection::{Evidence, GameDetector, GameEvent, GraphicsApi, ProcessInfo, Runtime, Unsure},
    edit::{ClipEdit, TextOverlay},
    hotkey::NoHotkeys,
    library::{ClipPatch, ClipRecord},
    media::ProcessIdentity,
};
use medalcraft_runtime::{
    engine::{self, Command, EngineEvent, EngineHandle, config},
    report,
};
use std::{fs, path::Path, time::Duration};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

/// With a space and Polish letters: both are where a filter could stop too early.
const MARK: &str = "Tajna Żaba";

struct OneGame;

#[async_trait]
impl GameDetector for OneGame {
    async fn get_process_info(&self, _: &ProcessIdentity) -> Result<Option<ProcessInfo>> {
        Ok(None)
    }

    async fn snapshot(&self) -> Result<Vec<ProcessInfo>> {
        Ok(vec![ProcessInfo {
            identity: ProcessIdentity {
                pid: std::process::id(),
                started_at_unix_ms: 1,
            },
            name: format!("{MARK} 2"),
            executable: format!("C:/Games/{MARK}/{MARK}.exe").into(),
            file: format!("{MARK}.exe"),
            parent: None,
            why: Evidence::Added,
            runtime: Runtime::Native,
            graphics: GraphicsApi::Unknown,
            steam_app_id: None,
            window: None,
        }])
    }

    async fn watch(
        &mut self,
        _: Vec<ProcessInfo>,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let unsure = Unsure {
            file: format!("{MARK} editor.exe"),
            name: format!("{MARK} editor"),
        };
        let _ = events.send(GameEvent::Unsure(vec![unsure])).await;
        for game in self.snapshot().await? {
            let _ = events.send(GameEvent::GameStarted(game)).await;
        }
        cancel.cancelled().await;
        Ok(())
    }
}

fn settings(home: &Path) -> Settings {
    let mut s = Settings::default();
    s.capture.target = TargetMode::TestPattern;
    s.capture.encoder = EncoderChoice::Software;
    s.capture.width = 320;
    s.capture.height = 180;
    s.capture.fps = 30;
    s.capture.bitrate = 1_000_000;
    s.capture.keyframe_interval_seconds = 1;
    s.audio.microphone = format!("Mikrofon {MARK}");
    s.audio.voice_programs = vec![format!("{MARK} talk.exe")];
    let rule = medalcraft_core::config::ProgramRule::Off;
    s.audio
        .programs
        .set_own(&format!("{MARK} music.exe"), Some(rule));
    s.detection.trigger = Trigger::Always;
    s.detection.extra_games = vec![format!("{MARK}.exe")];
    s.detection.ignored = vec![format!("{MARK} other.exe")];
    s.clips.directory = home.join("My clips");
    s.clips.clip_seconds = 1;
    s
}

struct App {
    handle: EngineHandle,
    events: broadcast::Receiver<EngineEvent>,
}

impl App {
    async fn send(&self, command: Command) {
        self.handle.send(command).await.unwrap();
    }

    /// Until an event for which `wanted` has an answer.
    async fn wait<T>(&mut self, what: &str, wanted: impl Fn(&EngineEvent) -> Option<T>) -> T {
        let events = async {
            loop {
                match self.events.recv().await {
                    Ok(e) => {
                        if let Some(found) = wanted(&e) {
                            return found;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(e) => panic!("{what}: {e}"),
                }
            }
        };
        let done = tokio::time::timeout(Duration::from_secs(60), events).await;
        done.unwrap_or_else(|_| panic!("no event: {what}"))
    }

    async fn trouble(&mut self, what: &str) {
        self.wait(what, |e| match e {
            EngineEvent::Warning(_)
            | EngineEvent::SaveFailed(_)
            | EngineEvent::CaptureFailed(_)
            | EngineEvent::ScreenshotFailed(_)
            | EngineEvent::RecordingFailed(_) => Some(()),
            _ => None,
        })
        .await;
    }

    async fn until(&self, what: &str, ready: impl Fn(&engine::EngineStatus) -> bool) {
        let mut status = self.handle.watch();
        let ready = status.wait_for(|s| ready(s));
        let done = tokio::time::timeout(Duration::from_secs(60), ready).await;
        done.unwrap_or_else(|_| panic!("never: {what}")).unwrap();
    }
}

fn saved(e: &EngineEvent) -> Option<ClipRecord> {
    match e {
        EngineEvent::ClipSaved { clip: r, .. } => Some(r.clone()),
        EngineEvent::SaveFailed(m) => panic!("not saved: {m}"),
        _ => None,
    }
}

/// Words that would tell who or what; compared in lower case.
fn forbidden(home: &Path) -> Vec<String> {
    let mut words: Vec<String> = ["tajna", "żaba", "zaba", "my clips", ":\\", ":/", "/tmp"]
        .map(str::to_owned)
        .into();
    let temporary = home.parent().unwrap().file_name().unwrap();
    words.push(temporary.to_string_lossy().to_lowercase());
    for name in ["USERNAME", "USER", "COMPUTERNAME", "HOSTNAME"] {
        let value = std::env::var(name).unwrap_or_default().to_lowercase();
        // In a container the user is "root", which is also a usual word.
        if value.len() > 3 && value != "root" {
            words.push(value);
        }
    }
    words
}

fn check(name: &str, text: &str, words: &[String]) {
    for line in text.lines() {
        let low = line.to_lowercase();
        for word in words {
            assert!(!low.contains(word), "{name} contains {word:?}: {line}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_private_reaches_the_logs_and_the_report() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join(MARK);
    fs::create_dir(&home).unwrap();
    let config_path = home.join(format!("ustawienia {MARK}.toml"));
    let settings = settings(&home);
    config::save(&config_path, &settings).unwrap();
    let mut services = match medalcraft_runtime::build(&settings, &config_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipping: {e}");
            return;
        }
    };
    services.detector = Box::new(|_| Ok(Box::new(OneGame)));
    services.hotkeys = Box::new(NoHotkeys);

    medalcraft_logs::start(medalcraft_logs::Terminal::Errors, "MedalCraft test");
    let folder = config::logs_path(&config_path);
    assert!(folder.starts_with(&home), "next to its settings");
    assert_eq!(medalcraft_logs::open(&folder), None);

    let (handle, task) = engine::spawn(services, settings.clone());
    let events = handle.events();
    let mut app = App { handle, events };
    app.until("buffer", |s| s.buffered >= Duration::from_secs(2))
        .await;
    app.until("game", |s| s.game.is_some()).await;

    app.send(Command::SaveClip { seconds: None }).await;
    let clip = app.wait("clip", saved).await;
    assert!(clip.id.contains(MARK), "{}", clip.id);
    app.send(Command::TakeScreenshot).await;
    app.wait("screenshot", |e| {
        matches!(e, EngineEvent::ScreenshotSaved(_)).then_some(())
    })
    .await;
    app.send(Command::StartRecording).await;
    app.until("recording", |s| {
        s.recording.as_ref().is_some_and(|r| r.seconds >= 2)
    })
    .await;
    app.send(Command::StopRecording).await;
    app.wait("recording", |e| {
        matches!(e, EngineEvent::RecordingSaved(_)).then_some(())
    })
    .await;

    // The names that the user gives.
    let title = format!("{MARK} and friends");
    app.send(Command::RenameClip {
        id: clip.id.clone(),
        title: title.clone(),
    })
    .await;
    app.until("new name", |s| s.clips.iter().any(|c| c.title == title))
        .await;
    let status = app.handle.status();
    let id = status.clips.iter().find(|c| c.title == title).unwrap();
    let id = id.id.clone();
    let album = format!("Album {MARK}");
    app.send(Command::CreateAlbum(album.clone())).await;
    app.send(Command::PatchClips {
        ids: vec![id.clone()],
        patch: ClipPatch::Album {
            name: album.clone(),
            member: true,
        },
    })
    .await;
    let edit = ClipEdit {
        end_ms: 700,
        texts: vec![TextOverlay {
            text: format!("Text {MARK}"),
            ..TextOverlay::default()
        }],
        ..ClipEdit::default()
    };
    app.send(Command::SaveCopy {
        id: id.clone(),
        edit: Box::new(edit.clone()),
    })
    .await;
    app.wait("copy", |e| match e {
        EngineEvent::CopySaved(_) => Some(()),
        EngineEvent::Warning(m) => panic!("no copy: {m}"),
        _ => None,
    })
    .await;
    app.send(Command::PatchClips {
        ids: vec![id.clone()],
        patch: ClipPatch::Edit(Some(edit)),
    })
    .await;
    app.send(Command::PrepareFile(id.clone())).await;
    app.wait("file", |e| {
        matches!(e, EngineEvent::FileReady { .. }).then_some(())
    })
    .await;

    // What goes wrong tells about files.
    let video = home.join(format!("film {MARK}.mp4"));
    fs::write(&video, format!("{MARK} is not a video")).unwrap();
    for path in [&video, &home.join("I am not here.mp4")] {
        app.send(Command::ImportClips(vec![path.clone()])).await;
        app.trouble("import").await;
    }
    let copy = app
        .handle
        .status()
        .clips
        .iter()
        .find(|c| c.id == id)
        .cloned();
    fs::write(copy.unwrap().path, format!("{MARK} broken")).unwrap();
    app.send(Command::SaveCopy {
        id: id.clone(),
        edit: Box::new(ClipEdit {
            end_ms: 500,
            ..ClipEdit::default()
        }),
    })
    .await;
    app.trouble("a damaged clip").await;

    app.send(Command::DeleteAlbum(album)).await;
    app.send(Command::TrashClips(vec![id])).await;
    app.until("trash", |s| !s.trash.is_empty()).await;
    app.send(Command::EmptyTrash).await;
    app.until("empty trash", |s| s.trash.is_empty()).await;

    // Another folder that cannot be used, and more names in the settings.
    let mut changed = settings.clone();
    let blocked = home.join("Zajęte");
    fs::write(&blocked, "").unwrap();
    changed.clips.directory = blocked;
    changed.detection.extra_games.push(format!("{MARK} 3.exe"));
    changed.ffmpeg.path = home.join("ffmpeg not this one.exe");
    changed.clips.clip_seconds = 2;
    app.send(Command::ReloadSettings(Box::new(changed.clone())))
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let status = app.handle.status();
    app.send(Command::Shutdown).await;
    task.await.unwrap();
    // As a library would say it, with a path and an account.
    tracing::error!(
        path = %config_path.display(),
        "cannot open {}: Access is denied. (os error 5)",
        config_path.display()
    );
    let broken = home.clone();
    let panicked = std::thread::spawn(move || panic!("cannot read {}", broken.display()));
    assert!(panicked.join().is_err());

    let parts = tokio::task::spawn_blocking({
        let config_path = config_path.clone();
        let said = format!("Broken file {}", video.display());
        move || {
            report::collect(
                "MedalCraft test",
                &said,
                &changed,
                &config_path,
                &status,
                None,
            )
        }
    })
    .await
    .unwrap();
    let file = report::save(&config_path, &parts).unwrap();
    // The chosen place may have a name; the log must not tell it.
    let chosen = home.join("mój report.zip");
    report::save_to(&chosen, &parts).unwrap();
    medalcraft_logs::finish();

    let words = forbidden(&home);
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names[..4],
        ["description.txt", "system.txt", "settings.txt", "state.txt"]
    );
    assert!(names.len() > 4, "no logs in the report");
    for part in &parts {
        check(&part.name, &part.name, &words);
        check(&part.name, &part.text, &words);
    }
    check("the text", &report::as_text(&parts), &words);
    assert!(
        parts[0].text.starts_with("Broken file"),
        "the description is a file"
    );
    assert!(!file.file_name().unwrap().to_string_lossy().contains(MARK));
    // Names in the ZIP are not packed.
    let packed = String::from_utf8_lossy(&fs::read(&file).unwrap()).into_owned();
    assert!(!packed.contains(MARK) && !packed.contains("My clips"));
    for name in names {
        assert_eq!(packed.matches(name).count(), 2, "{name}");
    }
    assert_eq!(fs::read(&chosen).unwrap()[..4], *b"PK\x03\x04");
    let mut all = String::new();
    for entry in fs::read_dir(&folder).unwrap().flatten() {
        if entry.path().extension().is_some_and(|e| e == "log") {
            let text = fs::read_to_string(entry.path()).unwrap();
            check("a log", &text, &words);
            all += &text;
        }
    }
    // It was not quiet: the way can be followed without the names.
    for sign in ["clip #1", "game #1", "(os error 5)", "panic", "report"] {
        assert!(all.contains(sign), "no {sign:?} in:\n{all}");
    }
    // FFmpeg ends by itself when asked, so nothing has to be killed.
    assert!(!all.contains("code=1 asked=true"), "{all}");
    if let Ok(to) = std::env::var("MEDALCRAFT_TEST_KEEP_LOG") {
        fs::write(to, all).unwrap();
    }
}
