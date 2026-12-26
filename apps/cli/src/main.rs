//! MedalCraft CLI: headless recorder and diagnostics. Composition happens in
//! `medalcraft-runtime`; this binary only parses arguments and prints events.
use medalcraft_core::{
    Error, Result,
    config::{EncoderChoice, Region, Settings, TargetMode, Trigger},
    library::{ClipKind, ClipLibrary},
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
MedalCraft — otwarty rejestrator klipów z gier

UŻYCIE:
    medalcraft-cli [OPCJE] [POLECENIE]

POLECENIA:
    run                 Nagrywaj w tle (domyślne). Skrót zapisuje klip; w konsoli:
                        s = zapisz klip, s 90 = ostatnie 90 sekund, shot = zrzut ekranu,
                        rec = zacznij lub zakończ długie nagranie, start/stop, status, q = wyjście;
                        screen 0 = nagraj sam monitor 0, screen 0 100,100,1280,720 = jego fragment
                        (x,y,szerokość,wysokość), rec kończy;
                        chmura: login, logout, upload (wysyła najnowszy klip)
    probe               Sprawdź FFmpeg, enkodery sprzętowe, monitory i audio
    clips               Lista zapisanych klipów
    displays            Lista monitorów
    config path         Ścieżka pliku konfiguracji
    config show         Efektywna konfiguracja (TOML)
    config init         Zapisz domyślną konfigurację, jeśli plik nie istnieje
    help                Ta pomoc

OPCJE (dla run):
    --config <PLIK>     Inny plik konfiguracji (lub MEDALCRAFT_CONFIG)
    --always            Nagrywaj od startu, bez czekania na grę
    --manual            Nagrywaj tylko po poleceniu start
    --test-pattern      Syntetyczny obraz i dźwięk (bez uprawnień i urządzeń)
    --software          Dopuść enkoder programowy (CPU)
    --clip-seconds <N>  Długość klipu zapisywanego skrótem, od 1 do 3600 sekund.
                        Pamięć na te sekundy dobiera się sama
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
        EngineState::Idle => "bezczynny".into(),
        EngineState::AwaitingPermission => "uruchamianie".into(),
        EngineState::Capturing => "nagrywanie".into(),
        EngineState::Saving => "zapisywanie klipu".into(),
        EngineState::Stopping => "zatrzymywanie".into(),
        EngineState::Faulted(m) => format!("błąd: {m}"),
    }
}

fn describe_stop(reason: StopReason) -> &'static str {
    match reason {
        StopReason::User => "na żądanie",
        StopReason::GameEnded => "gra się skończyła",
        StopReason::LowSpace => "kończy się miejsce na dysku",
        StopReason::CaptureLost => "obraz nie wrócił",
    }
}

fn describe_upload(phase: &UploadPhase) -> String {
    match phase {
        UploadPhase::Queued => "w kolejce".into(),
        UploadPhase::Uploading => "wysyłanie".into(),
        UploadPhase::Retrying { in_seconds } => format!("ponowienie za {in_seconds} s"),
        UploadPhase::Done { .. } => "wysłano".into(),
        UploadPhase::Failed(e) => format!("błąd: {e}"),
        UploadPhase::Cancelled => "anulowano".into(),
    }
}

fn print_status(handle: &EngineHandle) {
    let s = handle.status();
    println!(
        "stan: {} | gra: {} | bufor: {:.0} s ({}) | potok: {}",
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
    if s.cloud.available {
        println!(
            "chmura: {} | {}",
            s.cloud.provider,
            if s.cloud.signed_in {
                "zalogowano"
            } else {
                "nie zalogowano (login)"
            }
        );
        for u in s.cloud.uploads.iter().rev().take(5) {
            println!(
                "  {}: {} / {} — {}",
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
    println!("MedalCraft działa. Klipy: {}", clip_dir.display());
    match trigger {
        Trigger::Games => println!("Czekam na uruchomienie gry (tryb: gry)."),
        Trigger::Always => println!("Nagrywanie ciągłe (tryb: zawsze)."),
        Trigger::Manual => println!("Tryb ręczny: wpisz 'start', aby nagrywać."),
    }

    let mut events = handle.events();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            match event {
                EngineEvent::CaptureStarted { pipeline, .. } => {
                    println!("▶ nagrywanie: {pipeline}")
                }
                EngineEvent::CaptureStopped => println!("■ nagrywanie zatrzymane"),
                EngineEvent::CaptureFailed(m) => eprintln!("✖ błąd przechwytywania: {m}"),
                EngineEvent::SecondMissing(why) => {
                    eprintln!("⚠ drugi ekran nie jest nagrywany: {why:?}");
                }
                EngineEvent::SecondNotSaved(m) => {
                    eprintln!("✖ nie zapisano drugiego ekranu (klip gry jest): {m}");
                }
                EngineEvent::GameDetected(g) => println!("🎮 wykryto grę: {g}"),
                EngineEvent::GameExited(g) => println!("🎮 zamknięto grę: {g}"),
                EngineEvent::GameUnsure(u) => println!(
                    "? {} wygląda jak gra. Jeśli nią jest, dopisz \"{}\" do detection.extra_games, a jeśli nie, do detection.ignored",
                    u.name, u.file
                ),
                EngineEvent::ClipSaved { clip: r, short } => println!(
                    "✔ zapisano klip ({:.1} s{}, {}): {}",
                    r.duration_ms as f64 / 1000.0,
                    if short {
                        ", wcześniej nic nie było nagrane"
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
                EngineEvent::SaveBusy => println!("… ten klip właśnie się zapisuje"),
                EngineEvent::SaveFailed(m) => eprintln!("✖ nie zapisano klipu: {m}"),
                EngineEvent::ScreenshotSaved(r) => {
                    println!("✔ zapisano zrzut ekranu: {}", r.path.display());
                }
                EngineEvent::ScreenshotFailed(m) => eprintln!("✖ nie zapisano zrzutu ekranu: {m}"),
                EngineEvent::RecordingStarted => println!("● długie nagranie: start"),
                EngineEvent::RecordingStopped(reason) => {
                    println!("● długie nagranie: koniec ({})", describe_stop(reason));
                }
                EngineEvent::RecordingSaved(r) | EngineEvent::RecordingRecovered(r) => println!(
                    "✔ zapisano nagranie ({:.1} s, {}): {}",
                    r.duration_ms as f64 / 1000.0,
                    human_size(r.size_bytes),
                    r.path.display()
                ),
                EngineEvent::LowSpace(free) => {
                    eprintln!("! na dysku zostało {} MB", free >> 20);
                }
                EngineEvent::OverLimit { used, limit } => {
                    eprintln!(
                        "! klipy zajmują {} MB, limit {} MB",
                        used >> 20,
                        limit >> 20
                    );
                }
                EngineEvent::CleanedUp { trashed, purged } => {
                    println!("sprzątanie: do kosza {trashed}, z kosza na zawsze {purged}");
                }
                EngineEvent::RecordingFailed(m) => eprintln!("✖ długie nagranie: {m}"),
                EngineEvent::Warning(m) => eprintln!("⚠ {m}"),
                // Answers to library commands that the CLI does not send.
                EngineEvent::ScreenSeen(_)
                | EngineEvent::Trashed(_)
                | EngineEvent::ClipImported(_)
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
                (Some(h), _) => println!("Skrót zapisu klipu: {h} (lub wpisz 's' + Enter)"),
                (None, Some(e)) => println!("Skrót globalny niedostępny ({e}); wpisz 's' + Enter"),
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
                        None => eprintln!("podaj liczbę sekund od 1 do {FAR}, np. s 90"),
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
                    s if s == "screen" || s.starts_with("screen ") => match screen(&s[6..]) {
                        Some(command) => handle.send(command).await?,
                        None => eprintln!("podaj numer monitora i ewentualnie fragment, np. screen 0 100,100,1280,720"),
                    },
                    "status" => print_status(&handle),
                    "login" => handle.send(Command::CloudSignIn).await?,
                    "logout" => handle.send(Command::CloudSignOut).await?,
                    "upload" => {
                        let s = handle.status();
                        let videos = s.clips.iter().filter(|c| c.kind != ClipKind::Screenshot);
                        match videos.max_by_key(|c| c.created_unix_ms) {
                            Some(c) => handle.send(Command::UploadClip(c.id.clone())).await?,
                            None => println!("brak klipów do wysłania"),
                        }
                    }
                    "q" | "quit" | "exit" => break,
                    "" => {}
                    other => println!("nieznane polecenie '{other}' (s, shot, rec, screen, start, stop, status, login, logout, upload, q)"),
                }
            }
        }
    }
    println!("Zamykanie…");
    handle.send(Command::Shutdown).await?;
    let _ = tokio::time::timeout(Duration::from_secs(10), task).await;
    Ok(())
}

fn probe(settings: &Settings) {
    let r = medalcraft_runtime::probe(settings);
    match &r.ffmpeg {
        Ok(v) => println!("FFmpeg: {v}"),
        Err(e) => println!("FFmpeg: NIEDOSTĘPNY — {e}"),
    }
    if r.encoders.is_empty() {
        println!(
            "Enkodery: brak działających (włącz allow_software_fallback lub zainstaluj sterowniki)"
        );
    }
    for (backend, names, zero_copy) in &r.encoders {
        println!(
            "Enkoder {backend:?}: {}{}",
            names.join(", "),
            if *zero_copy {
                " (bez kopii przez CPU)"
            } else {
                ""
            }
        );
    }
    if r.displays.is_empty() {
        println!("Monitory: brak informacji na tej platformie");
    }
    for d in &r.displays {
        println!(
            "Monitor {}: {} {}x{}{}",
            d.index,
            d.name,
            d.width,
            d.height,
            if d.primary { " (główny)" } else { "" }
        );
    }
    println!(
        "Audio aplikacji (per-process): {}",
        if r.per_application_audio {
            "tak"
        } else {
            "nie"
        }
    );
    println!(
        "Rozmowa na osobnej ścieżce: {}",
        if r.voice_apart { "tak" } else { "nie" }
    );
    for (id, name) in &r.microphones {
        println!("Mikrofon: {name}  [{id}]");
    }
}

async fn list_clips(settings: &Settings) -> Result<()> {
    let ffmpeg = medalcraft_runtime::locate_ffmpeg(settings).ok();
    let root = settings_io::clip_directory(settings);
    let library = medalcraft_capture::library::FsClipLibrary::new(&root, ffmpeg)?;
    let clips = library.list().await?;
    println!("{} klip(ów) w {}", clips.len(), root.display());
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
                println!("Plik już istnieje: {}", path.display());
            } else {
                settings_io::save(path, &Settings::default())?;
                println!("Zapisano domyślną konfigurację: {}", path.display());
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
        eprintln!("Błąd: {e}");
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
