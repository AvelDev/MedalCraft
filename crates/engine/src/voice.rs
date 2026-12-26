//! Clips saved with a spoken phrase. The listener works only while there is something to save,
//! or while the user tries it out.
use crate::{Engine, EngineEvent};
use medalcraft_core::{
    config::Settings,
    voice::{VoiceEvent, VoiceListener, Wanted},
};
use tokio::sync::mpsc;

/// More than the loudness of a second.
const QUEUE: usize = 32;

pub(crate) struct Voice {
    listener: Option<Box<dyn VoiceListener>>,
    /// What it listens to now, with its events. A failed one stays: it starts again with a
    /// change of the settings, the next recording or a test.
    running: Option<(Wanted, mpsc::Receiver<VoiceEvent>)>,
    ready: bool,
    failed: bool,
    /// Phrases are shown and save nothing.
    pub testing: bool,
    told: bool,
}

impl Voice {
    pub fn new(listener: Option<Box<dyn VoiceListener>>) -> Self {
        Self {
            listener,
            running: None,
            ready: false,
            failed: false,
            testing: false,
            told: false,
        }
    }

    pub async fn next(&mut self) -> VoiceEvent {
        if let Some((_, events)) = &mut self.running
            && let Some(event) = events.recv().await
        {
            return event;
        }
        std::future::pending().await
    }

    pub fn stop(&mut self) {
        if self.running.take().is_some()
            && let Some(listener) = &mut self.listener
        {
            listener.stop();
            tracing::info!("the voice is not listened to any more");
        }
        (self.ready, self.failed) = (false, false);
    }
}

fn wanted(s: &Settings) -> Wanted {
    Wanted {
        microphone: match s.audio.microphone_enabled() {
            true => s.audio.microphone.trim().to_owned(),
            false => "default".into(),
        },
        phrases: s.voice.phrases.iter().map(|p| p.text.clone()).collect(),
    }
}

impl Engine {
    /// Starts and stops the listener after a change of the recording or of the settings.
    pub(crate) fn follow_voice(&mut self) {
        self.voice.testing &= self.settings.voice.enabled;
        let needed = self.settings.voice.enabled && (self.session.is_some() || self.voice.testing);
        if !needed {
            self.voice.stop();
        } else if self.voice.listener.is_none() {
            if std::mem::take(&mut self.voice.testing) {
                self.emit(EngineEvent::VoiceFailed("not in this system".into()));
            }
        } else {
            let wanted = wanted(&self.settings);
            let again = self.voice.failed && self.voice.testing;
            if again || self.voice.running.as_ref().is_none_or(|r| r.0 != wanted) {
                self.start_voice(wanted);
            }
        }
        // It could have been ready before the test began.
        let told = std::mem::replace(&mut self.voice.told, self.voice.testing && self.voice.ready);
        if self.voice.told && !told {
            self.emit(EngineEvent::VoiceReady);
        }
    }

    fn start_voice(&mut self, wanted: Wanted) {
        self.voice.stop();
        let Some(listener) = &mut self.voice.listener else {
            return;
        };
        tracing::info!(phrases = wanted.phrases.len(), "listening to the voice");
        let (tx, rx) = mpsc::channel(QUEUE);
        let started = listener.start(wanted.clone(), tx);
        self.voice.running = Some((wanted, rx));
        if let Err(e) = started {
            self.on_voice(VoiceEvent::Failed(e.to_string()));
        }
    }

    pub(crate) fn on_voice(&mut self, event: VoiceEvent) {
        let testing = self.voice.testing;
        match event {
            VoiceEvent::Ready => {
                self.voice.ready = true;
                self.follow_voice();
            }
            VoiceEvent::Level(level) if testing => self.emit(EngineEvent::VoiceLevel(level)),
            VoiceEvent::Level(_) => {}
            VoiceEvent::Heard(at) if testing => self.emit(EngineEvent::VoiceHeard(at)),
            VoiceEvent::Heard(at) => {
                // Never the phrase itself.
                tracing::info!("a phrase was heard");
                let phrase = self.settings.voice.phrases.get(at);
                if let Some(seconds) = phrase.map(|p| p.seconds) {
                    self.save_clip(Some(seconds), None);
                    self.refresh_state();
                    self.publish();
                }
            }
            VoiceEvent::Failed(why) => {
                tracing::warn!(error = %why, "the voice cannot be listened to");
                self.voice.failed = true;
                if std::mem::take(&mut self.voice.testing) {
                    self.emit(EngineEvent::VoiceFailed(why));
                }
            }
        }
    }
}
