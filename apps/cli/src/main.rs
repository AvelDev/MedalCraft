//! MedalCraft CLI: headless recorder and diagnostics. Composition happens in
//! `medalcraft-runtime`; this binary only parses arguments and prints events.
use medalcraft_core::{
    Error, Result,
    config::{EncoderChoice, Region, Settings, TargetMode, Trigger},
    library::{ClipKind, ClipLibrary},
    live::{LiveEnd, LiveLink, LiveService},
    memory::FAR,
};
use medalcraft_runtime::engine::{
    Command, EngineEvent, EngineHandle, EngineState, StopReason, config as settings_io,
    uploads::UploadPhase,
};
use std::{
    io::BufRead,
    path::{Path, PathBuf},
    time::Duration,
};

const HELP: &str = "\
MedalCraft: an open recorder of game clips

USAGE:
    medalcraft-cli [OPTIONS] [COMMAND]

COMMANDS:
    run                 Record in the background (default). The hotkey saves a clip. In the console:
                        s = save a clip, s 90 = the last 90 seconds, shot = screenshot,
                        rec = start or finish a long recording, start/stop, status, q = quit;
                        screen 0 = record only monitor 0, screen 0 100,100,1280,720 = a part of it
                        (x,y,width,height), rec finishes it;
                        live = start or end the live stream to the services of [live] in the settings;
                        cloud: login, logout, upload (sends the newest clip)
    live key <SERVICE>  Read a stream key from the standard input and keep it in the keyring of
                        the system; an empty line removes it. Services: twitch, youtube, kick,
                        server
    probe               Check FFmpeg, hardware encoders, monitors and audio
    clips               List the saved clips
    displays            List the monitors
    config path         Path of the settings file
    config show         Settings in effect (TOML)
    config init         Write the default settings if the file does not exist
    help                This help

OPTIONS (for run):
    --config <FILE>     Another settings file (or MEDALCRAFT_CONFIG)
    --always            Record from the start, without waiting for a game
    --manual            Record only after the start command
    --test-pattern      Synthetic picture and sound (needs no permissions or devices)
    --software          Allow the software encoder (CPU)
    --clip-seconds <N>  Length of the clip saved by the hotkey, from 1 to 3600 seconds.
                        The memory for it is chosen automatically
";

#[derive(Default)]
struct Options {
    config: Option<PathBuf>,
    command: Vec<String>,
    always: bool,
    manual: bool,
    test_pattern: bool,
    software: bool,
    clip_seconds: Option<u32>,
}

fn seconds(text: &str) -> Option<u32> {
    let n = text.trim().parse().ok()?;
    (1..=FAR).contains(&n).then_some(n)
}

/// `[monitor] [x,y,width,height]`
fn screen(text: &str) -> Option<Command> {
    let mut words = text.split_whitespace();
    let index: usize = words.next().unwrap_or("0").parse().ok()?;
    let region = match words.next() {
        None => None,
        Some(numbers) => {
            let numbers: Vec<u32> = numbers.split(',').map_while(|n| n.parse().ok()).collect();
            let [x, y, width, height] = numbers[..] else {
                return None;
            };
            Some(Region {
                x,
                y,
                width,
                height,
            })
        }
    };
    let displays = medalcraft_platform::displays::list_displays();
    let monitor = displays.get(index)?.id.clone();
    Some(Command::RecordScreen { monitor, region })
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options> {
    let mut o = Options::default();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                o.config = Some(PathBuf::from(
                    args.next()
                        .ok_or_else(|| Error::config("--config requires a path"))?,
                ));
            }
            "--always" => o.always = true,
            "--manual" => o.manual = true,
            "--test-pattern" => o.test_pattern = true,
            "--software" => o.software = true,
            "--clip-seconds" => {
                let v = args
                    .next()
                    .ok_or_else(|| Error::config("--clip-seconds requires a number"))?;
                o.clip_seconds = Some(seconds(&v).ok_or_else(|| {
                    Error::config(format!("--clip-seconds must be in 1..={FAR}, not {v}"))
                })?);
            }
            "-h" | "--help" => o.command = vec!["help".into()],
            "-V" | "--version" => o.command = vec!["version".into()],
            flag if flag.starts_with('-') => {
                return Err(Error::config(format!("unknown option {flag}")));
            }
            _ => o.command.push(arg),
        }
    }
    if o.always && o.manual {
        return Err(Error::config("--always and --manual are exclusive"));
    }
    Ok(o)
}

fn apply_overrides(settings: &mut Settings, o: &Options) {
    if o.always {
        settings.detection.trigger = Trigger::Always;
    }
    if o.manual {
        settings.detection.trigger = Trigger::Manual;
    }
    if o.test_pattern {
        settings.capture.target = TargetMode::TestPattern;
    }
    if o.software {
        settings.capture.allow_software_fallback = true;
        if o.test_pattern {
            settings.capture.encoder = EncoderChoice::Software;
        }
    }
    if let Some(n) = o.clip_seconds {
        settings.clips.clip_seconds = n;
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    format!("{v:.1} {}", UNITS[unit])
}

fn describe_state(state: &EngineState) -> String {
    match state {
        EngineState::Idle => "idle".into(),
        EngineState::AwaitingPermission => "starting".into(),
        EngineState::Capturing => "recording".into(),
        EngineState::Saving => "saving a clip".into(),
        EngineState::Stopping => "stopping".into(),
        EngineState::Faulted(m) => format!("error: {m}"),
    }
}

fn describe_stop(reason: StopReason) -> &'static str {
    match reason {
        StopReason::User => "on request",
        StopReason::GameEnded => "the game ended",
        StopReason::LowSpace => "the disk is running out of space",
        StopReason::CaptureLost => "the picture did not come back",
    }
}

fn describe_upload(phase: &UploadPhase) -> String {
    match phase {
        UploadPhase::Queued => "queued".into(),
        UploadPhase::Uploading => "uploading".into(),
        UploadPhase::Retrying { in_seconds } => format!("next try in {in_seconds} s"),
        UploadPhase::Done { .. } => "uploaded".into(),
        UploadPhase::Failed(e) => format!("error: {e}"),
        UploadPhase::Cancelled => "cancelled".into(),
    }
}

fn print_status(handle: &EngineHandle) {
    let s = handle.status();
    println!(
        "state: {} | game: {} | buffer: {:.0} s ({}) | pipeline: {}",
        describe_state(&s.state()),
        s.game.as_deref().unwrap_or("—"),
        s.buffered.as_secs_f64(),
        human_size(s.buffer_bytes as u64),
        if s.pipeline.is_empty() {
            "—"
        } else {
            &s.pipeline
        }
    );
    if let Some(live) = &s.live {
        println!(
            "live: {} s | {} kbit/s | dropped frames: {}{}",
            live.seconds,
            live.kbps(),
            live.all_dropped(),
            if live.waiting {
                " | waiting for a picture"
            } else {
                ""
            }
        );
        for l in &live.links {
            let state = match l.link {
                LiveLink::Ready => "ready".into(),
                LiveLink::Connecting => "connecting".into(),
                LiveLink::Live => "live".into(),
                LiveLink::Waiting(n) => format!("next try in {n} s"),
            };
            let problem = l.problem.as_deref().map(|p| format!(", {p}"));
            println!(
                "  {}: {state}{}",
                l.service.name(),
                problem.unwrap_or_default()
            );
        }
    }
    if s.cloud.available {
        println!(
            "cloud: {} | {}",
            s.cloud.provider,
            if s.cloud.signed_in {
                "signed in"
            } else {
                "not signed in (login)"
            }
        );
        for u in s.cloud.uploads.iter().rev().take(5) {
            println!(
                "  {}: {} / {}, {}",
                u.title,
                human_size(u.confirmed_bytes),
                human_size(u.total_bytes),
                describe_upload(&u.phase)
            );
        }
    }
}

async fn run(settings: Settings, config: &Path) -> Result<()> {
    let services = medalcraft_runtime::build(&settings, config)?;
    let clip_dir = settings_io::clip_directory(&settings);
    let trigger = settings.detection.trigger;
    let (handle, task) = medalcraft_runtime::engine::spawn(services, settings);
    println!("MedalCraft is running. Clips: {}", clip_dir.display());
    match trigger {
        Trigger::Games => println!("Waiting for a game to start (mode: games)."),
        Trigger::Always => println!("Recording all the time (mode: always)."),
        Trigger::Manual => println!("Manual mode: type 'start' to record."),
    }

    let mut events = handle.events();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            match event {
                EngineEvent::CaptureStarted { pipeline, .. } => {
                    println!("▶ recording: {pipeline}")
                }
                EngineEvent::CaptureStopped => println!("■ recording stopped"),
                EngineEvent::CaptureFailed(m) => eprintln!("✖ capture error: {m}"),
                EngineEvent::SecondMissing(why) => {
                    eprintln!("⚠ the second screen is not recorded: {why:?}");
                }
                EngineEvent::CameraMissing(why) => {
                    eprintln!("⚠ the camera is not recorded: {why:?}");
                }
                EngineEvent::SecondNotSaved(m) => {
                    eprintln!("✖ the second screen was not saved (the clip of the game was): {m}");
                }
                EngineEvent::GameDetected(g) => println!("🎮 game detected: {g}"),
                EngineEvent::GameExited(g) => println!("🎮 game closed: {g}"),
                EngineEvent::GameUnsure(u) => println!(
                    "? {} looks like a game. If it is one, add \"{}\" to detection.extra_games, otherwise to detection.ignored",
                    u.name, u.file
                ),
                EngineEvent::ClipSaved { clip: r, short } => println!(
                    "✔ clip saved ({:.1} s{}, {}): {}",
                    r.duration_ms as f64 / 1000.0,
                    if short {
                        ", nothing was recorded before that"
                    } else {
                        ""
                    },
                    human_size(r.bytes()),
                    r.files()
                        .map(|f| f.path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(" + ")
                ),
                // Only the file counts here.
                EngineEvent::SaveStarted { .. } | EngineEvent::SaveUndone => {}
                EngineEvent::SaveBusy => println!("… this clip is being saved right now"),
                EngineEvent::SaveFailed(m) => eprintln!("✖ clip not saved: {m}"),
                EngineEvent::ScreenshotSaved(r) => {
                    println!("✔ screenshot saved: {}", r.path.display());
                }
                EngineEvent::ScreenshotFailed(m) => eprintln!("✖ screenshot not saved: {m}"),
                EngineEvent::RecordingStarted => println!("● long recording: started"),
                EngineEvent::RecordingStopped(reason) => {
                    println!("● long recording: finished ({})", describe_stop(reason));
                }
                EngineEvent::RecordingSaved(r) | EngineEvent::RecordingRecovered(r) => println!(
                    "✔ recording saved ({:.1} s, {}): {}",
                    r.duration_ms as f64 / 1000.0,
                    human_size(r.size_bytes),
                    r.path.display()
                ),
                EngineEvent::LowSpace(free) => {
                    eprintln!("! {} MB left on the disk", free >> 20);
                }
                EngineEvent::OverLimit { used, limit } => {
                    eprintln!(
                        "! the clips take {} MB, the limit is {} MB",
                        used >> 20,
                        limit >> 20
                    );
                }
                EngineEvent::CleanedUp { trashed, purged } => {
                    println!(
                        "cleanup: moved to the trash: {trashed}, deleted from the trash: {purged}"
                    );
                }
                EngineEvent::RecordingFailed(m) => eprintln!("✖ long recording: {m}"),
                EngineEvent::LiveStarted => println!("◉ live: started"),
                EngineEvent::LiveStopped(LiveEnd::User) => println!("◉ live: ended"),
                EngineEvent::LiveStopped(LiveEnd::NoPicture) => {
                    println!("◉ live: ended, there was no picture for 10 minutes");
                }
                EngineEvent::LiveFailed(m) => eprintln!("✖ no live stream: {m}"),
                EngineEvent::LiveLost(to, m) => {
                    eprintln!("⚠ {} does not get the stream: {m}", to.name());
                }
                EngineEvent::LiveBack(to) => println!("✔ {} gets the stream again", to.name()),
                EngineEvent::LiveAsked => {
                    println!(
                        "? type 'live' to go live; the hotkey works after live.confirmed = true"
                    );
                }
                EngineEvent::Warning(m) => eprintln!("⚠ {m}"),
                // Answers to library commands that the CLI does not send.
                EngineEvent::ScreenSeen(_)
                | EngineEvent::Trashed(_)
                | EngineEvent::ClipImported(_)
                | EngineEvent::ClipsImported(_)
                | EngineEvent::ClipsExported(_)
                | EngineEvent::DragPreparing
                | EngineEvent::DragReady(_)
                | EngineEvent::CopySaved(_)
                | EngineEvent::FileReady { .. }
                | EngineEvent::BothReady { .. }
                | EngineEvent::FilmReady { .. }
                | EngineEvent::LinkReady { .. }
                | EngineEvent::MarkAdded { .. }
                | EngineEvent::NothingToMark
                | EngineEvent::OverlayAsked
                | EngineEvent::VoiceReady
                | EngineEvent::VoiceLevel(_)
                | EngineEvent::VoiceHeard(_)
                | EngineEvent::VoiceFailed(_)
                | EngineEvent::Overwritten { .. }
                | EngineEvent::OverwriteFailed { .. } => {}
            }
        }
    });
    {
        let handle = handle.clone();
        let status = handle.watch();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let s = status.borrow().clone();
            match (&s.hotkey, &s.hotkey_error) {
                (Some(h), _) => println!("Hotkey that saves a clip: {h} (or type 's' + Enter)"),
                (None, Some(e)) => {
                    println!("The global hotkey is not available ({e}); type 's' + Enter")
                }
                _ => {}
            }
        });
    }

    // Console commands from a blocking reader thread.
    let (line_tx, mut line_rx) = tokio::sync::mpsc::channel::<String>(8);
    std::thread::spawn(move || {
        for line in std::io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if line_tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            line = line_rx.recv() => {
                let Some(line) = line else {
                    // stdin closed (e.g. running as a service): wait for Ctrl+C only.
                    let _ = tokio::signal::ctrl_c().await;
                    break;
                };
                match line.trim() {
                    "s" | "save" => handle.send(Command::SaveClip { seconds: None }).await?,
                    s if s.starts_with("s ") => match seconds(&s[2..]) {
                        Some(n) => handle.send(Command::SaveClip { seconds: Some(n) }).await?,
                        None => eprintln!("give a number of seconds from 1 to {FAR}, for example s 90"),
                    },
                    "start" => handle.send(Command::StartCapture).await?,
                    "stop" => handle.send(Command::StopCapture).await?,
                    "shot" => handle.send(Command::TakeScreenshot).await?,
                    "rec" => {
                        let running = handle.status().recording.is_some();
                        handle
                            .send(if running {
                                Command::StopRecording
                            } else {
                                Command::StartRecording
                            })
                            .await?;
                    }
                    "live" => {
                        let on = handle.status().live.is_some();
                        let command = if on { Command::StopLive } else { Command::StartLive };
                        handle.send(command).await?;
                    }
                    s if s == "screen" || s.starts_with("screen ") => match screen(&s[6..]) {
                        Some(command) => handle.send(command).await?,
                        None => eprintln!("give the number of a monitor and optionally a part of it, for example screen 0 100,100,1280,720"),
                    },
                    "status" => print_status(&handle),
                    "login" => handle.send(Command::CloudSignIn).await?,
                    "logout" => handle.send(Command::CloudSignOut).await?,
                    "upload" => {
                        let s = handle.status();
                        let videos = s.clips.iter().filter(|c| c.kind != ClipKind::Screenshot);
                        match videos.max_by_key(|c| c.created_unix_ms) {
                            Some(c) => handle.send(Command::UploadClip(c.id.clone())).await?,
                            None => println!("no clips to upload"),
                        }
                    }
                    "q" | "quit" | "exit" => break,
                    "" => {}
                    other => println!("unknown command '{other}' (s, shot, rec, live, screen, start, stop, status, login, logout, upload, q)"),
                }
            }
        }
    }
    println!("Closing…");
    handle.send(Command::Shutdown).await?;
    let _ = tokio::time::timeout(Duration::from_secs(10), task).await;
    Ok(())
}

fn probe(settings: &Settings) {
    let r = medalcraft_runtime::probe(settings);
    match &r.ffmpeg {
        Ok(v) => println!("FFmpeg: {v}"),
        Err(e) => println!("FFmpeg: NOT AVAILABLE: {e}"),
    }
    if r.encoders.is_empty() {
        println!("Encoders: none works (turn on allow_software_fallback or install the drivers)");
    }
    for (backend, names, zero_copy) in &r.encoders {
        println!(
            "Encoder {backend:?}: {}{}",
            names.join(", "),
            if *zero_copy {
                " (without a copy through the CPU)"
            } else {
                ""
            }
        );
    }
    if let Some(fps) = r.fastest {
        println!("The chosen encoder makes up to {fps} pictures in a second");
    }
    if r.displays.is_empty() {
        println!("Monitors: no information on this platform");
    }
    for d in &r.displays {
        println!(
            "Monitor {}: {} {}x{}, {} Hz{}{}",
            d.index,
            d.name,
            d.width,
            d.height,
            d.hz,
            if d.hdr { ", HDR" } else { "" },
            if d.primary { " (primary)" } else { "" }
        );
    }
    println!(
        "Audio of single applications (per process): {}",
        if r.per_application_audio { "yes" } else { "no" }
    );
    println!(
        "Voice chat on its own track: {}",
        if r.voice_apart { "yes" } else { "no" }
    );
    for (id, name) in &r.microphones {
        println!("Microphone: {name}  [{id}]");
    }
}

/// The key comes from the standard input, because arguments can be read by other programs.
fn live_key(config: &Path, service: &str) -> Result<()> {
    let service = LiveService::from_id(service)
        .ok_or_else(|| Error::config("the service has to be twitch, youtube, kick or server"))?;
    eprintln!(
        "Stream key for {} (it will be visible here):",
        service.name()
    );
    let mut key = String::new();
    std::io::stdin().lock().read_line(&mut key)?;
    medalcraft_runtime::live::StreamKeys::new(config).set(service, &key)?;
    println!(
        "{}",
        if key.trim().is_empty() {
            "Removed."
        } else {
            "Saved."
        }
    );
    Ok(())
}

async fn list_clips(settings: &Settings) -> Result<()> {
    let ffmpeg = medalcraft_runtime::locate_ffmpeg(settings).ok();
    let root = settings_io::clip_directory(settings);
    let library = medalcraft_capture::library::FsClipLibrary::new(&root, ffmpeg)?;
    let clips = library.list().await?;
    println!("Clips: {} in {}", clips.len(), root.display());
    for c in clips {
        println!(
            "{:>7.1} s  {:>9}  {:<18}  {}",
            c.duration_ms as f64 / 1000.0,
            human_size(c.size_bytes),
            c.game.as_deref().unwrap_or("—"),
            c.id
        );
    }
    Ok(())
}

fn config_command(path: &Path, settings: &Settings, sub: &str) -> Result<()> {
    match sub {
        "show" => print!("{}", toml_string(settings)?),
        "init" => {
            if path.exists() {
                println!("The file already exists: {}", path.display());
            } else {
                settings_io::save(path, &Settings::default())?;
                println!("Default settings written: {}", path.display());
            }
        }
        other => return Err(Error::config(format!("unknown config command {other}"))),
    }
    Ok(())
}

fn toml_string(settings: &Settings) -> Result<String> {
    let dir = std::env::temp_dir().join(format!("medalcraft-show-{}", std::process::id()));
    let path = dir.join("config.toml");
    settings_io::save(&path, settings)?;
    let text = std::fs::read_to_string(&path)?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(text)
}

fn main() {
    // Only on the terminal; files are for the desktop application.
    let about = concat!("medalcraft-cli ", env!("CARGO_PKG_VERSION"));
    medalcraft_logs::start(medalcraft_logs::Terminal::Errors, about);
    let done = real_main();
    medalcraft_logs::finish();
    if let Err(e) = done {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let options = parse_args(std::env::args().skip(1))?;
    let path = options
        .config
        .clone()
        .unwrap_or_else(settings_io::default_config_path);
    // The way to find a file that has to be repaired works without reading it.
    if matches!(&options.command[..], [c] if c == "config")
        || matches!(&options.command[..], [c, p] if c == "config" && p == "path")
    {
        println!("{}", path.display());
        return Ok(());
    }
    let mut settings =
        settings_io::load(&path).map_err(|r| medalcraft_runtime::broken::describe(&r))?;
    apply_overrides(&mut settings, &options);
    settings.validate()?;
    let command: Vec<&str> = options.command.iter().map(String::as_str).collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match command.as_slice() {
        [] | ["run"] => Ok(runtime.block_on(run(settings, &path))?),
        ["live", "key", service] => Ok(live_key(&path, service)?),
        ["probe"] => {
            probe(&settings);
            Ok(())
        }
        ["clips"] | ["clips", "list"] => Ok(runtime.block_on(list_clips(&settings))?),
        ["displays"] => {
            for d in medalcraft_platform::displays::list_displays() {
                println!(
                    "{}: {} {}x{} ({}, {}) {}",
                    d.index, d.name, d.width, d.height, d.x, d.y, d.id
                );
            }
            Ok(())
        }
        ["config", sub, ..] => Ok(config_command(&path, &settings, sub)?),
        ["help"] => {
            print!("{HELP}");
            Ok(())
        }
        ["version"] => {
            println!("medalcraft-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(Error::config(format!(
            "unknown command '{}'; see `medalcraft-cli help`",
            other.join(" ")
        ))
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(args: &[&str]) -> Result<Options> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_flags_and_commands() {
        let o = opts(&["--always", "--clip-seconds", "15", "run"]).unwrap();
        assert!(o.always);
        assert_eq!(o.clip_seconds, Some(15));
        assert_eq!(o.command, vec!["run"]);
        assert!(opts(&["--always", "--manual"]).is_err());
        assert!(opts(&["--bogus"]).is_err());
        for wrong in ["0", "3601", "-5", "1:30", ""] {
            assert!(opts(&["--clip-seconds", wrong]).is_err(), "{wrong}");
        }
        assert!(opts(&["--config"]).is_err());
    }

    #[test]
    fn overrides_apply_to_settings() {
        let mut s = Settings::default();
        apply_overrides(
            &mut s,
            &opts(&["--test-pattern", "--software", "--clip-seconds", "999"]).unwrap(),
        );
        assert_eq!(s.capture.target, TargetMode::TestPattern);
        assert_eq!(s.capture.encoder, EncoderChoice::Software);
        assert_eq!((s.clips.clip_seconds, s.reach_seconds()), (999, 999));
        s.validate().unwrap();
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(human_size(512), "512.0 B");
        assert_eq!(human_size(3 * 1024 * 1024), "3.0 MiB");
    }
}
