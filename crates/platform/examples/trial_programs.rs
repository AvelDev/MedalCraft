//! Whether real programs get their own tracks: three copies of this program play very quiet
//! tones, and the real recorder has to find each of them, on time, on one track only.
//!   cargo build -p medalcraft-platform --features windows-native --example trial_programs
//!   target\debug\examples\trial_programs.exe --yes
//!
//! ONLY with the consent of the person at the computer and never while they play: a game would
//! be recorded too. About 30 seconds. They notice nothing: there are no windows, and the tones
//! are 66 dB below the full volume (a very good headset turned up may let them through).
//! Other programs are not recorded: the rules here allow only the three copies. The sound
//! stays in the memory and is gone when the program ends. No screen, no graphics card, no
//! microphone, no FFmpeg, no settings and no files besides the copies in a temporary folder.
//! Without `--yes` it only prints this.

#[cfg(all(windows, feature = "windows-native"))]
mod trial {
    use medalcraft_core::{
        audio::{AudioCapturer, AudioPacket, AudioSource, TrackRoute},
        clock::SessionClock,
        config::{ProgramAudio, ProgramRule, ProgramSounds, VoiceAudio},
        media::TrackId,
    };
    use medalcraft_platform::windows::wasapi::WasapiAudioCapturer;
    use std::{
        os::windows::process::CommandExt,
        path::Path,
        process::{Child, Command},
        time::{Duration, Instant},
    };
    use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat, initialize_mta};

    const NO_WINDOW: u32 = 0x0800_0000;
    const QUIET: f32 = 0.0005;
    const RATE: usize = 48_000;
    /// A tenth of a second.
    const PIECE: usize = RATE / 10;

    /// Name, tone and when it plays, in seconds from the start of the recording.
    const PLAN: [(&str, f32, f32, f32); 3] = [
        ("mc_tone_first.exe", 500.0, -2.0, 4.0),
        ("mc_tone_middle.exe", 900.0, 2.0, 12.0),
        // Started by the first one, as a launcher does it with a game. A launcher that played
        // in the last 10 seconds would share its track.
        ("mc_tone_child.exe", 1_500.0, 16.0, 20.0),
    ];

    type Failure = Box<dyn std::error::Error>;

    pub fn play(hz: f32, seconds: f32) -> Result<(), Failure> {
        let _ = initialize_mta();
        let device = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
        let mut client = device.get_iaudioclient()?;
        let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
        let (_, period) = client.get_device_period()?;
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: period.max(400_000),
        };
        client.initialize_client(&format, Direction::Render, mode, None)?;
        let event = client.set_get_eventhandle()?;
        let render = client.get_audiorenderclient()?;
        let end = (seconds * RATE as f32) as usize;
        let mut at = 0;
        client.start_stream()?;
        while at < end {
            let frames = client.get_available_space_in_frames()? as usize;
            let sample = |n: usize| {
                let turn = (at + n) as f32 / RATE as f32 * hz % 1.0;
                (turn * std::f32::consts::TAU).sin() * QUIET
            };
            let bytes: Vec<u8> = (0..frames)
                .flat_map(|n| [sample(n).to_le_bytes(); 2].concat())
                .collect();
            render.write_to_device(&bytes, None)?;
            at += frames;
            event.wait_for_event(1_000)?;
        }
        client.stop_stream()?;
        Ok(())
    }

    fn start(folder: &Path, n: usize) -> Result<Child, Failure> {
        let (name, hz, from, to) = PLAN[n];
        let copy = folder.join(name);
        std::fs::copy(std::env::current_exe()?, &copy)?;
        let mut command = Command::new(&copy);
        command.args(["tone", &hz.to_string(), &(to - from).to_string()]);
        if n == 0 {
            // It starts the third one after a while.
            let (name, hz, from, to) = PLAN[2];
            let child = folder.join(name);
            std::fs::copy(std::env::current_exe()?, &child)?;
            let wait = from - PLAN[0].3;
            command
                .arg(child)
                .args([wait, hz, to - from].map(|v| v.to_string()));
        }
        Ok(command.creation_flags(NO_WINDOW).spawn()?)
    }

    pub fn start_later(program: &str, wait: f32, hz: &str, seconds: &str) {
        std::thread::sleep(Duration::from_secs_f32(wait));
        let mut command = Command::new(program);
        let _ = command
            .args(["tone", hz, seconds])
            .creation_flags(NO_WINDOW)
            .status();
    }

    /// Loudness of a tone in a piece of one channel.
    fn tone(piece: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in piece.iter().enumerate() {
            let turn = std::f32::consts::TAU * hz * i as f32 / RATE as f32;
            re += s * turn.cos();
            im += s * turn.sin();
        }
        2.0 * f32::hypot(re, im) / piece.len() as f32
    }

    pub async fn run() -> Result<bool, Failure> {
        let folder =
            std::env::temp_dir().join(format!("medalcraft-programs-{}", std::process::id()));
        std::fs::create_dir(&folder)?;
        let own = PLAN.map(|p| (p.0.to_owned(), ProgramRule::Separate));
        let sounds = ProgramSounds {
            voice: VoiceAudio::Off,
            voice_programs: Vec::new(),
            rules: ProgramAudio {
                separate: true,
                music: ProgramRule::Off,
                browsers: ProgramRule::Off,
                others: ProgramRule::Off,
                own: own.into(),
            },
        };
        let mut recorder = WasapiAudioCapturer::default();
        recorder.separate_tracks(vec![TrackRoute {
            source: AudioSource::EveryProgram(sounds),
            track: TrackId::PROGRAMS,
        }])?;
        let (tx, mut rx) = tokio::sync::mpsc::channel::<AudioPacket>(1_000);
        let mut programs = vec![start(&folder, 0)?];
        tokio::time::sleep(Duration::from_secs(2)).await;
        let began = SessionClock::now();
        let clock = Instant::now();
        recorder.capture_app_audio(tx, Default::default()).await?;
        let mut heard: Vec<Vec<f32>> = Vec::new();
        while clock.elapsed() < Duration::from_secs(23) {
            if programs.len() == 1 && clock.elapsed().as_secs_f32() >= PLAN[1].2 {
                programs.push(start(&folder, 1)?);
            }
            let next = tokio::time::timeout(Duration::from_millis(100), rx.recv()).await;
            let Ok(Some(packet)) = next else { continue };
            let width = usize::from(packet.channels);
            heard.resize_with(width / 2, Vec::new);
            let at = packet.pts.saturating_sub(began).as_secs_f64() * RATE as f64;
            for (track, sound) in heard.iter_mut().enumerate() {
                sound.resize((at as usize).max(sound.len()), 0.0);
                sound.extend(packet.samples.chunks(width).map(|f| f[track * 2]));
            }
        }
        recorder.stop().await?;
        for program in &mut programs {
            let _ = program.kill();
            let _ = program.wait();
        }
        let _ = std::fs::remove_dir_all(&folder);

        let mut good = true;
        let mut say = |fine: bool, text: String| {
            println!("{} {text}", if fine { "ok  " } else { "FAIL" });
            good &= fine;
        };
        if let Some(problem) = recorder.problem() {
            say(false, format!("the recorder says: {problem}"));
        }
        let names = recorder.programs().all();
        for (name, hz, from, to) in PLAN {
            let plays = |sound: &Vec<f32>| -> Vec<usize> {
                let loud = |p: &[f32]| tone(p, hz) > QUIET / 2.0;
                let pieces = sound.as_chunks::<PIECE>().0.iter().enumerate();
                pieces
                    .filter(|(_, p)| loud(&p[..]))
                    .map(|(i, _)| i)
                    .collect()
            };
            let on: Vec<(usize, Vec<usize>)> = heard.iter().map(plays).enumerate().collect();
            let on: Vec<_> = on.into_iter().filter(|(_, p)| !p.is_empty()).collect();
            let [(track, pieces)] = &on[..] else {
                say(
                    false,
                    format!("{name}: on {} tracks instead of one", on.len()),
                );
                continue;
            };
            let owner = names.get(&(*track as u8)).map(|h| h.program.file.clone());
            say(
                owner.as_deref() == Some(name),
                format!("{name}: alone on track {track}, which belongs to {owner:?}"),
            );
            let (first, last) = (pieces[0], pieces[pieces.len() - 1]);
            let gaps = last + 1 - first - pieces.len();
            let (first, last) = (first as f32 / 10.0, (last + 1) as f32 / 10.0);
            // A new process needs a moment to start, and the first sound may be lost for 0.2 s.
            let on_time = first - from.max(0.0) < 1.5 && (last - to).abs() < 1.5;
            say(
                on_time && gaps == 0,
                format!("{name}: heard {first:.1}–{last:.1} s of {from:.1}–{to:.1} s, {gaps} gaps"),
            );
        }
        Ok(good)
    }
}

#[cfg(all(windows, feature = "windows-native"))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["tone", hz, seconds, ref later @ ..] => {
            let (hz, seconds) = (
                hz.parse().expect("a tone"),
                seconds.parse().expect("seconds"),
            );
            trial::play(hz, seconds).expect("plays");
            if let [program, wait, hz, seconds] = *later {
                trial::start_later(program, wait.parse().unwrap_or(0.0), hz, seconds);
            }
        }
        ["--yes"] => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build();
            match runtime.expect("a runtime").block_on(trial::run()) {
                Ok(true) => println!("everything is right"),
                Ok(false) => std::process::exit(1),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        _ => println!(
            "Plays three very quiet tones for 25 s and records only them. Read the beginning of \
             trial_programs.rs, ask the person at the computer, then add --yes."
        ),
    }
}

#[cfg(not(all(windows, feature = "windows-native")))]
fn main() {
    println!("only for Windows, with the feature windows-native");
}
