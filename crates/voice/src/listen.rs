//! From the microphone to the phrase, in a thread of its own that gives way to the game.
use crate::{
    files,
    vosk::{Model, Recognizer},
};
use medalcraft_core::{
    Error, Result,
    audio::{AudioCapturer, AudioPacket, AudioSource, TrackRoute},
    media::TrackId,
    voice::{Spotter, VoiceEvent, VoiceListener, Wanted, loudness, words},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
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
                let result = Model::load(&folder)
                    .and_then(|model| run(Arc::new(model), &wanted, &microphone, &events, &stop));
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
    model: Arc<Model>,
    wanted: &Wanted,
    microphone: &Microphone,
    events: &mpsc::Sender<VoiceEvent>,
    stop: &CancellationToken,
) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut ear = Ear::new(model, &wanted.phrases);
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
    model: Arc<Model>,
    phrases: Vec<String>,
    spotter: Spotter,
    /// With the rate it was made for.
    recognizer: Option<(u32, Recognizer)>,
    waiting: Vec<i16>,
    /// Of the sound that went through.
    now: Duration,
}

impl Ear {
    fn new(model: Arc<Model>, phrases: &[String]) -> Self {
        let mut known = Vec::new();
        for (place, phrase) in phrases.iter().enumerate() {
            let words = words(phrase);
            // An unknown word can never be heard, and without it this is another phrase.
            if !words.is_empty() && words.iter().all(|w| model.knows(w)) {
                known.push((place, words));
            }
        }
        tracing::info!(phrases = known.len(), of = phrases.len(), "phrases to hear");
        Self {
            model,
            phrases: known.iter().map(|(_, words)| words.join(" ")).collect(),
            spotter: Spotter::new(known),
            recognizer: None,
            waiting: Vec::new(),
            now: Duration::ZERO,
        }
    }

    fn take(&mut self, packet: &AudioPacket) -> Result<Vec<VoiceEvent>> {
        let channels = usize::from(packet.channels.max(1));
        let rate = packet.sample_rate.max(1);
        let recognizer = match &mut self.recognizer {
            Some((of, r)) if *of == rate => r,
            other => {
                self.waiting.clear();
                let new = Recognizer::new(Arc::clone(&self.model), rate, &self.phrases)?;
                &mut other.insert((rate, new)).1
            }
        };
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
            let said = if recognizer.accept(piece) {
                recognizer.result()
            } else if self.spotter.partial(&recognizer.partial(), self.now) {
                recognizer.finish()
            } else {
                continue;
            };
            if let Some(place) = self.spotter.whole(&said, self.now) {
                events.push(VoiceEvent::Heard(place));
            }
        }
        self.waiting.drain(..whole);
        Ok(events)
    }
}

#[cfg(test)]
mod tests;
