//! The live stream: it gets the packets that the buffer and the recordings get, and only those
//! pictures that the user would expect to be seen by everybody.
use crate::{Engine, EngineEvent, jobs::Job};
use medalcraft_core::{
    clock::SessionClock,
    config::{Settings, TargetMode},
    label,
    live::{LiveEnd, LiveLink, LiveService, LiveSource, LiveStatus, LiveStream, LiveStreamer},
    media::{Codec, EncodedPacket},
    video::{CaptureTarget, select_recording},
};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// A stream ends when nothing could be shown for this long, before the first game too: nobody
/// remembers after an hour that the next game would go out.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 600 });
/// The longest wait at the end of the program.
const GOODBYE: Duration = Duration::from_secs(8);

/// For `Job`, which has to be shown in messages.
pub(crate) struct Started(Box<dyn LiveStream>);

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Started")
    }
}

pub(crate) struct Live {
    /// Of its start; a late answer to an older one is not wanted any more.
    id: u64,
    /// Missing while the keys are read.
    stream: Option<Box<dyn LiveStream>>,
    started: Instant,
    /// Pictures and sound from this moment on may go out.
    from: Option<Duration>,
    dark: Instant,
    /// Destinations that the user was told about.
    lost: HashSet<LiveService>,
}

#[derive(Default)]
pub(crate) struct Streaming {
    streamer: Option<Arc<dyn LiveStreamer>>,
    pub live: Option<Live>,
    count: u64,
}

impl Streaming {
    pub fn new(streamer: Option<Arc<dyn LiveStreamer>>) -> Self {
        Self {
            streamer,
            ..Self::default()
        }
    }
}

/// Whoever records the window of the game does not want to show the desktop when the game ends
/// or when its window cannot be captured.
fn may_go_out(settings: &Settings, target: &CaptureTarget) -> bool {
    settings.capture.target != TargetMode::GameWindow
        || !matches!(target, CaptureTarget::Display(_))
}

impl Engine {
    /// Something has to be captured for the stream.
    pub(crate) fn live_wants_capture(&self) -> bool {
        self.streaming.live.is_some()
            && (self.settings.capture.target != TargetMode::GameWindow || !self.games.is_empty())
    }

    pub(crate) async fn toggle_live(&mut self) {
        if self.streaming.live.is_some() {
            self.end_live(LiveEnd::User).await;
        } else if self.settings.live.confirmed {
            self.start_live().await;
        } else {
            // A key pressed by mistake must not show anything to anybody.
            self.emit(EngineEvent::LiveAsked);
        }
    }

    pub(crate) async fn start_live(&mut self) {
        if self.streaming.live.is_some() {
            return;
        }
        let Some(streamer) = self.streaming.streamer.clone() else {
            return self.live_failed("unsupported capability: live streaming".into());
        };
        self.streaming.count += 1;
        let id = self.streaming.count;
        self.streaming.live = Some(Live {
            id,
            stream: None,
            started: Instant::now(),
            from: None,
            dark: Instant::now(),
            lost: HashSet::new(),
        });
        let (settings, tx) = (self.settings.live.clone(), self.jobs_tx.clone());
        // The keyring may be locked and ask the user.
        tokio::task::spawn_blocking(move || {
            let started = streamer.start(&settings).map(Started);
            let _ = tx.blocking_send(Job::Live(id, started));
        });
        self.restart_at = None;
        self.reconcile().await;
        self.show_live();
    }

    pub(crate) async fn on_live_started(
        &mut self,
        id: u64,
        started: medalcraft_core::Result<Started>,
    ) {
        let wanted = self.streaming.live.as_mut().filter(|l| l.id == id);
        match (wanted, started) {
            (Some(live), Ok(Started(stream))) => {
                live.stream = Some(stream);
                live.started = Instant::now();
                live.dark = Instant::now();
                let services = self.settings.live.enabled();
                tracing::info!(?services, "the live stream started");
                self.emit(EngineEvent::LiveStarted);
                self.follow_live();
            }
            (Some(_), Err(e)) => {
                self.streaming.live = None;
                self.live_failed(e.to_string());
                self.reconcile().await;
            }
            (None, Ok(Started(stream))) => {
                tokio::task::spawn_blocking(move || stream.stop());
            }
            (None, Err(_)) => {}
        }
        self.show_live();
        self.publish();
    }

    fn live_failed(&mut self, message: String) {
        tracing::error!(message = %label::without_names(&message), "no live stream");
        self.emit(EngineEvent::LiveFailed(message));
    }

    /// Another source of the picture, or none. What was recorded before it stays out.
    pub(crate) fn follow_live(&mut self) {
        let shown = self
            .session
            .as_ref()
            .filter(|s| self.only_screen.is_none() && may_go_out(&self.settings, &s.video.target));
        let Some(live) = &mut self.streaming.live else {
            return;
        };
        let (Some(session), Some(stream)) = (shown, &mut live.stream) else {
            if live.from.take().is_some() {
                live.dark = Instant::now();
            }
            return self.show_live();
        };
        let c = &self.settings.capture;
        let caps = self.encoder_caps.as_deref().unwrap_or_default();
        let encoder = select_recording(c.encoder, Codec::H264, c.allow_software_fallback, caps);
        stream.source(LiveSource {
            encoder: encoder.map_or(session.video.encoder.backend, |(backend, _)| backend),
            video: session.video.clone(),
            tracks: session.audio.clone(),
            programs: self.audio.programs(),
        });
        live.from = Some(SessionClock::now());
        self.show_live();
    }

    pub(crate) fn push_live(&mut self, packet: &EncodedPacket) {
        if let Some(live) = &mut self.streaming.live
            && let Some(stream) = &mut live.stream
            // Packets of the source before may still be on their way.
            && live.from.is_some_and(|from| packet.pts >= from)
        {
            stream.push(packet);
        }
    }

    pub(crate) fn live_settings_changed(&mut self, old: &Settings) {
        if let Some(stream) = self.streaming.live.as_mut().and_then(|l| l.stream.as_mut())
            && old.live.sounds != self.settings.live.sounds
        {
            stream.sounds(self.settings.live.sounds);
        }
    }

    pub(crate) async fn watch_live(&mut self) {
        let Some(live) = &self.streaming.live else {
            return;
        };
        if live.from.is_none() && live.dark.elapsed() > PATIENCE {
            self.end_live(LiveEnd::NoPicture).await;
            return;
        }
        self.show_live();
        let links = self.status.live.iter().flat_map(|s| s.links.clone());
        let links: Vec<_> = links.collect();
        let Some(live) = &mut self.streaming.live else {
            return;
        };
        let mut news = Vec::new();
        for l in links {
            match (l.link, l.problem) {
                (LiveLink::Live, _) if live.lost.remove(&l.service) => {
                    news.push(EngineEvent::LiveBack(l.service));
                }
                (LiveLink::Live, _) => {}
                (_, Some(why)) if live.lost.insert(l.service) => {
                    news.push(EngineEvent::LiveLost(l.service, why));
                }
                _ => {}
            }
        }
        for event in news {
            self.emit(event);
        }
    }

    pub(crate) fn show_live(&mut self) {
        self.status.live = self.streaming.live.as_ref().map(|live| {
            let status = live.stream.as_ref().map(|s| s.status());
            LiveStatus {
                seconds: live.started.elapsed().as_secs(),
                waiting: live.from.is_none(),
                ..status.unwrap_or_default()
            }
        });
    }

    pub(crate) async fn end_live(&mut self, why: LiveEnd) {
        if let Some(stream) = self.take_live(why) {
            tokio::task::spawn_blocking(move || stream.stop());
        }
        self.reconcile().await;
    }

    fn take_live(&mut self, why: LiveEnd) -> Option<Box<dyn LiveStream>> {
        let live = self.streaming.live.take()?;
        let status = live.stream.as_ref().map(|s| s.status()).unwrap_or_default();
        tracing::info!(
            ?why,
            seconds = live.started.elapsed().as_secs(),
            dropped = status.all_dropped(),
            "the live stream ends"
        );
        self.status.live = None;
        self.emit(EngineEvent::LiveStopped(why));
        live.stream
    }

    /// The program ends: the servers still have to hear it.
    pub(crate) async fn end_live_for_good(&mut self) {
        if let Some(stream) = self.take_live(LiveEnd::User) {
            let stopped = tokio::task::spawn_blocking(move || stream.stop());
            let _ = tokio::time::timeout(GOODBYE, stopped).await;
        }
    }
}
