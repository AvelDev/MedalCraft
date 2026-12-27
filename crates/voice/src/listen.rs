//! From the microphone to the phrase, in a thread of its own that gives way to the game.
use crate::{
    files::{self, Language},
    vosk::{Model, Recognizer},
};
use medalcraft_core::{
    Error, Result,
    audio::{AudioCapturer, AudioPacket, AudioSource, TrackRoute},
    media::TrackId,
    voice::{COOLDOWN, Spotter, VoiceEvent, VoiceListener, Wanted, loudness},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Makes a source of sound that can record a microphone.
pub type Microphone = Arc<dyn Fn() -> Box<dyn AudioCapturer> + Send + Sync>;

/// Between attempts to open a microphone that is missing.
const RETRY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });
/// A microphone sends silence too, so without any sound something is wrong with it.
const DEAF: Duration = Duration::from_secs(10);
/// So much sound goes to the recogniser and to the meter at once.
const PIECE: Duration = Duration::from_millis(50);

pub struct VoskListener {
    folder: PathBuf,
    microphone: Microphone,
    stop: CancellationToken,
}

impl VoskListener {
    /// `folder` of `files::install`.
    pub fn new(folder: PathBuf, microphone: Microphone) -> Self {
        Self {
            folder,
            microphone,
            stop: CancellationToken::new(),
        }
    }
}

impl VoiceListener for VoskListener {
    fn start(&mut self, wanted: Wanted, events: mpsc::Sender<VoiceEvent>) -> Result<()> {
        self.stop();
        self.stop = CancellationToken::new();
        if !files::installed(&self.folder) {
            return Err(Error::NotFound(
                "speech recognition is not downloaded".into(),
            ));
        }
        let (folder, microphone) = (self.folder.clone(), Arc::clone(&self.microphone));
        let stop = self.stop.clone();
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || {
                give_way();
                let result = Ear::new(&folder, &wanted.phrases)
                    .and_then(|ear| run(ear, &wanted, &microphone, &events, &stop));
                if let Err(e) = result {
                    let _ = events.blocking_send(VoiceEvent::Failed(e.to_string()));
                }
            })?;
        Ok(())
    }

    /// The thread ends by itself soon and frees the memory.
    fn stop(&mut self) {
        self.stop.cancel();
    }
}

impl Drop for VoskListener {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn give_way() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: the handle always means the calling thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

#[cfg(not(windows))]
fn give_way() {}

/// Until it is stopped. An error means that trying again would not help.
fn run(
    mut ear: Ear,
    wanted: &Wanted,
    microphone: &Microphone,
    events: &mpsc::Sender<VoiceEvent>,
    stop: &CancellationToken,
) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        while !stop.is_cancelled() && !events.is_closed() {
            let mut capturer = microphone();
            let cancel = stop.child_token();
            let result = hear(&mut *capturer, wanted, &mut ear, events, &cancel).await;
            cancel.cancel();
            let _ = capturer.stop().await;
            match result {
                Ok(()) => {}
                // The device; its name could be in the message.
                Err(Heard::NoSound) => tracing::debug!("the microphone is not available"),
                Err(Heard::Broken(e)) => return Err(e),
            }
            tokio::select! {
                () = stop.cancelled() => {}
                () = tokio::time::sleep(RETRY) => {}
            }
        }
        Ok(())
    })
}

enum Heard {
    /// The microphone does not work now.
    NoSound,
    Broken(Error),
}

/// One opened microphone, until it goes away.
async fn hear(
    capturer: &mut dyn AudioCapturer,
    wanted: &Wanted,
    ear: &mut Ear,
    events: &mpsc::Sender<VoiceEvent>,
    cancel: &CancellationToken,
) -> std::result::Result<(), Heard> {
    let route = TrackRoute {
        source: AudioSource::Microphone(wanted.microphone.clone()),
        track: TrackId::MICROPHONE,
    };
    capturer
        .separate_tracks(vec![route])
        .map_err(|_| Heard::NoSound)?;
    let (tx, mut packets) = mpsc::channel(1024);
    let started = capturer.capture_app_audio(tx, cancel.clone()).await;
    started.map_err(|_| Heard::NoSound)?;
    let mut ready = false;
    loop {
        let packet = tokio::select! {
            () = cancel.cancelled() => return Ok(()),
            p = tokio::time::timeout(DEAF, packets.recv()) => p,
        };
        let Ok(Some(packet)) = packet else {
            return Ok(());
        };
        if !std::mem::replace(&mut ready, true) {
            let _ = events.send(VoiceEvent::Ready).await;
        }
        for event in ear.take(&packet).map_err(Heard::Broken)? {
            let lasting = !matches!(event, VoiceEvent::Level(_));
            if let Err(mpsc::error::TrySendError::Full(event)) = events.try_send(event)
                && lasting
            {
                let _ = events.send(event).await;
            }
        }
    }
}

/// Turns the sound into events.
struct Ear {
    voices: Vec<Voice>,
    /// Two languages may hear the same phrase.
    quiet_until: Duration,
    rate: u32,
    waiting: Vec<i16>,
    /// Of the sound that went through.
    now: Duration,
}

/// The phrases of one language.
struct Voice {
    model: Arc<Model>,
    phrases: Vec<String>,
    spotter: Spotter,
    recognizer: Option<Recognizer>,
}

impl Ear {
    /// Loads only the languages that some phrase has.
    fn new(folder: &Path, phrases: &[String]) -> Result<Self> {
        let plan = files::plan(folder, phrases)?;
        let mut voices = Vec::new();
        for language in Language::ALL {
            let mut own = Vec::new();
            for (place, spoken) in plan.spoken.iter().enumerate() {
                let words = spoken.iter().find(|(l, _)| *l == language);
                own.extend(words.map(|(_, words)| (place, words.clone())));
            }
            if own.is_empty() {
                continue;
            }
            tracing::info!(?language, phrases = own.len(), "phrases to hear");
            voices.push(Voice {
                model: Arc::new(Model::load(folder, language)?),
                phrases: own.iter().map(|(_, words)| words.join(" ")).collect(),
                spotter: Spotter::new(own),
                recognizer: None,
            });
        }
        Ok(Self {
            voices,
            quiet_until: Duration::ZERO,
            rate: 0,
            waiting: Vec::new(),
            now: Duration::ZERO,
        })
    }

    fn take(&mut self, packet: &AudioPacket) -> Result<Vec<VoiceEvent>> {
        let channels = usize::from(packet.channels.max(1));
        let rate = packet.sample_rate.max(1);
        if rate != self.rate {
            self.waiting.clear();
            for v in &mut self.voices {
                v.recognizer = Some(Recognizer::new(Arc::clone(&v.model), rate, &v.phrases)?);
            }
            self.rate = rate;
        }
        let mono = packet.samples.chunks_exact(channels).map(|frame| {
            let sample = frame.iter().sum::<f32>() / channels as f32;
            (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        });
        self.waiting.extend(mono);
        let size = (PIECE.as_secs_f64() * f64::from(rate)).max(1.0) as usize;
        let mut events = Vec::new();
        let whole = self.waiting.len() / size * size;
        for piece in self.waiting[..whole].chunks_exact(size) {
            self.now += PIECE;
            let floats = piece.iter().map(|s| f32::from(*s) / f32::from(i16::MAX));
            events.push(VoiceEvent::Level(loudness(floats)));
            for voice in &mut self.voices {
                if let Some(place) = voice.hear(piece, self.now)
                    && self.now >= self.quiet_until
                {
                    self.quiet_until = self.now + COOLDOWN;
                    events.push(VoiceEvent::Heard(place));
                }
            }
        }
        self.waiting.drain(..whole);
        Ok(events)
    }
}

impl Voice {
    fn hear(&mut self, piece: &[i16], now: Duration) -> Option<usize> {
        let recognizer = self.recognizer.as_mut()?;
        let said = if recognizer.accept(piece) {
            recognizer.result()
        } else if self.spotter.partial(&recognizer.partial(), now) {
            recognizer.finish()
        } else {
            return None;
        };
        self.spotter.whole(&said, now)
    }
}

#[cfg(test)]
mod tests;
