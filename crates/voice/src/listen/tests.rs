//! With the real VOSK. The first test downloads it, so they run only when asked for:
//! `MEDALCRAFT_TEST_VOICE=<folder> cargo test -p medalcraft-voice -- --ignored --nocapture`.
//! Speech is made by Windows straight into files; nothing is played or recorded.
// The speech for them is made by Windows.
#![cfg_attr(not(windows), allow(dead_code))]
use super::*;
use medalcraft_core::audio::{AudioCapabilities, AudioStream};
use std::time::Instant;

const PHRASES: [&str; 3] = ["Medal clip that", "Medal clip it", "Medal clip at"];

fn folder() -> PathBuf {
    std::env::var_os("MEDALCRAFT_TEST_VOICE")
        .expect("a folder in MEDALCRAFT_TEST_VOICE")
        .into()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Runtime::new().unwrap()
}

fn installed() -> PathBuf {
    let folder = folder();
    let (cancel, last) = (CancellationToken::new(), std::sync::Mutex::new((0, 0)));
    let progress = |done, all| *last.lock().unwrap() = (done, all);
    let begun = Instant::now();
    runtime()
        .block_on(files::install(&folder, true, &progress, &cancel))
        .unwrap();
    let (done, all) = *last.lock().unwrap();
    assert_eq!(done, all);
    println!("downloaded {all} bytes in {:?}", begun.elapsed());
    folder
}

/// (name, 16 kHz mono) of each text said by every voice of the language, slowly and fast.
fn speech(language: &str, texts: &[&str]) -> Vec<(String, Vec<i16>)> {
    const SCRIPT: &str = r"
        Add-Type -AssemblyName System.Speech
        $format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, 'Sixteen', 'Mono')
        $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
        $s.SetOutputToNull()
        $texts = [IO.File]::ReadAllLines(($env:SPEECH + '\texts.txt'))
        $n = 0
        foreach ($v in $s.GetInstalledVoices() | ? { $_.VoiceInfo.Culture.Name -like ($env:LANGUAGE + '*') }) {
            foreach ($rate in 0, 3) { for ($i = 0; $i -lt $texts.Count; $i++) {
                $s.SelectVoice($v.VoiceInfo.Name); $s.Rate = $rate
                $s.SetOutputToWaveFile(($env:SPEECH + '\' + $i + '-' + $n + '.wav'), $format)
                $s.Speak($texts[$i]); $s.SetOutputToNull(); $n++
            } }
        }";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("texts.txt"), texts.join("\r\n")).unwrap();
    let made = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("SPEECH", dir.path())
        .env("LANGUAGE", language)
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let files = std::fs::read_dir(dir.path()).unwrap().flatten();
    let mut out: Vec<_> = files
        .filter(|f| f.path().extension().is_some_and(|e| e == "wav"))
        .map(|f| {
            let bytes = std::fs::read(f.path()).unwrap();
            let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            let samples = bytes[data..].as_chunks::<2>().0.iter();
            let name = f.file_name().into_string().unwrap();
            (name, samples.map(|b| i16::from_le_bytes(*b)).collect())
        })
        .collect();
    out.sort();
    assert!(!out.is_empty(), "no voice: {language}");
    out
}

fn text_of<'a>(name: &str, texts: &[&'a str]) -> &'a str {
    texts[name.split('-').next().unwrap().parse::<usize>().unwrap()]
}

/// As a microphone gives it: 48 kHz, two channels, 10 ms at a time, then a second of silence.
fn packets(speech: &[i16]) -> Vec<AudioPacket> {
    let mut samples = Vec::new();
    let silence = [0; 16_000];
    let all: Vec<i16> = speech.iter().chain(&silence).copied().collect();
    for pair in all.windows(2) {
        for step in 0..3 {
            let (a, b) = (f32::from(pair[0]), f32::from(pair[1]));
            let sample = (a + (b - a) * step as f32 / 3.0) / 32768.0;
            samples.extend([sample, sample]);
        }
    }
    let packet = |samples: &[f32]| AudioPacket {
        track: TrackId::MICROPHONE,
        pts: Duration::ZERO,
        sample_rate: 48_000,
        channels: 2,
        samples: samples.into(),
    };
    samples.chunks(960).map(packet).collect()
}

/// Phrases with the time of the sound when they were heard.
fn heard(folder: &Path, phrases: &[&str], speech: &[i16]) -> Vec<(usize, Duration)> {
    let phrases: Vec<_> = phrases.iter().map(|p| (*p).to_owned()).collect();
    let mut ear = Ear::new(folder, &phrases).unwrap();
    let mut out = Vec::new();
    for packet in packets(speech) {
        for event in ear.take(&packet).unwrap() {
            if let VoiceEvent::Heard(place) = event {
                out.push((place, ear.now));
            }
        }
    }
    out
}

#[cfg(windows)]
fn memory() -> (u64, u64) {
    use windows::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut c = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: the structure and its size belong together.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size_of_val(&c) as u32) }.unwrap();
    (
        c.WorkingSetSize as u64 / 1_000_000,
        c.PagefileUsage as u64 / 1_000_000,
    )
}

#[cfg(windows)]
#[test]
#[ignore = "downloads VOSK and needs the voices of Windows"]
fn hears_the_phrases_and_nothing_else() {
    let folder = installed();
    let before = memory();
    let begun = Instant::now();
    let model = Model::load(&folder, Language::English).unwrap();
    println!("the model loads in {:?}", begun.elapsed());

    let wanted = [
        "Medal clip that",
        "Medal clip it",
        "Medal clip at",
        "Oh my god, that was insane. Medal clip that. Did you see it?",
        "medal clip that please",
    ];
    let mut missed = 0;
    for (name, sound) in speech("en", &wanted) {
        let heard = heard(&folder, &PHRASES, &sound);
        println!(
            "{}: {heard:?} of {} ms",
            text_of(&name, &wanted),
            sound.len() / 16
        );
        missed += usize::from(heard.len() != 1);
    }
    let others = [
        "Watch out, there is one on the left behind the door.",
        "I need to change my settings and restart the game.",
        "Can you clip that for me, I want to see it later.",
        "He got a gold medal at the olympics last year.",
        "The metal clip on that bag is broken, so I need a new one.",
        "Middle lane is missing, be careful, they have the ultimate ready.",
        "Let us go to the shop, buy a paper clip and a hat.",
        "Yes. No. Okay. Hello. Nice shot. Thank you very much, that was a good round.",
        "The quick brown fox jumps over the lazy dog while the band plays old songs.",
        "That is a really good clip, it should get a medal.",
        "Stop it. Drop that. Pick it up. Medic, heal me. Flip it at that wall.",
    ];
    let (mut wrong, mut seconds) = (0, 0.0);
    let sounds = speech("en", &others);
    let begun = Instant::now();
    for (name, sound) in &sounds {
        let heard = heard(&folder, &PHRASES, sound);
        seconds += sound.len() as f64 / 16_000.0 + 1.0;
        if !heard.is_empty() {
            println!("wrongly in {:?}: {heard:?}", text_of(name, &others));
            wrong += 1;
        }
    }
    let part = begun.elapsed().as_secs_f64() / seconds * 100.0;
    let working = memory();
    drop(model);
    println!("{seconds:.0} s of sound, {part:.1} % of one core, with loading each time");
    println!(
        "MB (working set, private): {before:?}, working {working:?}, after {:?}",
        memory()
    );
    assert_eq!((missed, wrong), (0, 0));
}

#[cfg(windows)]
#[test]
#[ignore = "downloads VOSK and needs the voices of Windows"]
fn hears_polish_and_english_together() {
    let folder = installed();
    let phrases = [
        "Medal clip that",
        "Absolutne kino",
        "klipuj to",
        "Nagrywaj!",
        "zapisz klip",
        "ale akcja",
        "sklipuj to",
    ];
    let before = memory();
    let mut missed = 0;
    for (language, places) in [("en", 0..1), ("pl", 1..phrases.len())] {
        let own = &phrases[places.clone()];
        for (name, sound) in speech(language, own) {
            let heard = heard(&folder, &phrases, &sound);
            let text = text_of(&name, own);
            println!("{text}: {heard:?} of {} ms", sound.len() / 16);
            // "klipuj" and "sklipuj" sound the same to it, and save the same moment.
            let place = |at: usize| phrases[at].trim_start_matches('s');
            let right = heard.len() == 1 && place(heard[0].0) == text.trim_start_matches('s');
            missed += usize::from(!right);
        }
    }
    let others = [
        "Uwaga, jeden jest po lewej stronie za drzwiami.",
        "Muszę zmienić ustawienia i uruchomić grę jeszcze raz.",
        "Byliśmy wczoraj w kinie na bardzo dobrym filmie.",
        "To jest absolutnie najlepsza runda w tym tygodniu.",
        "Zapisz się na ten turniej, bo zaraz nie będzie miejsc.",
        "Ale mi się nudzi, chodźmy na środek mapy.",
        "Klip z wczoraj był całkiem śmieszny, pokaż go jeszcze komuś.",
        "Dobra, dzięki. Nie, tak, czekaj. Idę do sklepu po amunicję.",
    ];
    let mut wrong = 0;
    for (name, sound) in speech("pl", &others) {
        let heard = heard(&folder, &phrases, &sound);
        if !heard.is_empty() {
            println!("wrongly in {:?}: {heard:?}", text_of(&name, &others));
            wrong += 1;
        }
    }
    let texts = phrases.map(Into::into);
    let begun = Instant::now();
    let mut ear = Ear::new(&folder, &texts).unwrap();
    println!("both load in {:?}", begun.elapsed());
    let sound = packets(&speech("pl", &others[..1])[0].1);
    let (begun, count) = (Instant::now(), sound.len());
    for packet in sound {
        ear.take(&packet).unwrap();
    }
    let part = begun.elapsed().as_secs_f64() / (count as f64 / 100.0) * 100.0;
    println!("{part:.1} % of one core, MB: {before:?}, {:?}", memory());
    assert_eq!((missed, wrong), (0, 0));
}

/// Gives the sound of a file, however often it is opened.
struct Recording(Vec<AudioPacket>);

#[async_trait::async_trait]
impl AudioCapturer for Recording {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        Err(Error::NotImplemented("test"))
    }
    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        Ok(Vec::new())
    }
    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()> {
        let microphone = AudioSource::Microphone("default".into());
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].source, microphone);
        Ok(())
    }
    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let sound = std::mem::take(&mut self.0);
        if sound.is_empty() {
            return Err(Error::backend("no microphone"));
        }
        tokio::spawn(async move {
            for packet in sound {
                let _ = packets.send(packet).await;
            }
            cancel.cancelled().await;
        });
        Ok(())
    }
    async fn stop(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
#[test]
#[ignore = "downloads VOSK and needs the voices of Windows"]
fn the_listener_waits_for_the_microphone_and_frees_the_model() {
    // Letters that the page of the system does not have, too.
    let odd = tempfile::Builder::new()
        .prefix("Żółć 日本")
        .tempdir()
        .unwrap();
    copy(&installed(), odd.path());
    let sound = packets(&speech("en", &["Medal clip it"])[0].1);
    let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&tries);
    let microphone: Microphone = Arc::new(move || {
        let first = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
        Box::new(Recording(if first { Vec::new() } else { sound.clone() }))
    });
    let mut listener = VoskListener::new(odd.path().into(), microphone);
    let (tx, mut rx) = mpsc::channel(32);
    let wanted = Wanted {
        microphone: "default".into(),
        phrases: ["Medalcraft clip", "medal clip it"].map(Into::into).into(),
    };
    listener.start(wanted, tx).unwrap();
    let mut levels = 0;
    loop {
        match rx.blocking_recv().expect("it goes on") {
            VoiceEvent::Level(l) => levels += usize::from(l > 0.3),
            VoiceEvent::Heard(place) => break assert_eq!(place, 1),
            VoiceEvent::Ready => println!("ready"),
            VoiceEvent::Failed(e) => panic!("{e}"),
        }
    }
    assert!(levels > 5, "{levels}");
    assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 2);
    listener.stop();
    // The thread drops its sender last of all.
    while rx.blocking_recv().is_some() {}
}

#[test]
#[ignore = "downloads VOSK"]
fn both_lists_of_words_agree() {
    let folder = installed();
    let phrases = ["Medal clip that", "absolutne kino", "klipuj", "Hmpf qxz"];
    let plan = files::plan(&folder, &phrases.map(Into::into)).unwrap();
    println!("{plan:?}");
    assert!(!plan.polish_missing);
    assert_eq!(plan.unknown[..3], [const { Vec::<String>::new() }; 3]);
    assert!(!plan.unknown[3].is_empty() && plan.spoken[3].is_empty());
    assert_eq!(plan.spoken[0][0].0, Language::English);
    assert_eq!(plan.spoken[0].len(), 1);
    for (language, words) in plan.spoken.iter().flatten() {
        let model = Model::load(&folder, *language).unwrap();
        assert!(words.iter().all(|w| model.knows(w)), "{words:?}");
    }
}

#[test]
fn without_the_files_it_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let microphone: Microphone = Arc::new(|| panic!("the microphone is not opened"));
    let mut listener = VoskListener::new(dir.path().into(), microphone);
    let wanted = Wanted {
        microphone: "default".into(),
        phrases: Vec::new(),
    };
    let (tx, _rx) = mpsc::channel(1);
    assert!(matches!(
        listener.start(wanted, tx),
        Err(Error::NotFound(_))
    ));
}

#[cfg(windows)]
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}
