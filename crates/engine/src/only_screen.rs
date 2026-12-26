//! A recording of a monitor or of a part of it, without a game. For its time it takes the place
//! of what is recorded otherwise; the settings do not change and come back with its end.
use crate::{
    Engine, EngineEvent, journal,
    second::{LOOK_EVERY, on_monitor},
};
use medalcraft_core::{
    Error, Result,
    clock::SessionClock,
    config::{Region, TargetMode},
    media::EncodedPacket,
    video::{CaptureTarget, Monitor, Sharing},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Longest way of a picture from the screen to the engine.
const ON_THE_WAY: Duration = Duration::from_secs(1);

pub(crate) struct OnlyScreen {
    /// Identity of the monitor; empty = the main one.
    pub monitor: String,
    pub region: Option<Region>,
}

/// The main monitor is where the virtual screen begins.
fn main_monitor(monitors: &[Monitor]) -> Option<&Monitor> {
    let begins = |m: &&Monitor| (m.area.x, m.area.y) == (0, 0);
    monitors.iter().find(begins).or(monitors.first())
}

fn place(monitors: &[Monitor], id: &str, region: Option<Region>) -> Result<CaptureTarget> {
    let id = match id {
        "" => main_monitor(monitors).map_or("", |m| m.id.as_str()),
        id => id,
    };
    on_monitor(monitors, id, region).map_err(|why| Error::backend(journal::no_second(&why)))
}

/// Whether the source gives the same pictures. A monitor with a handle may move.
fn same_place(a: &CaptureTarget, b: &CaptureTarget) -> bool {
    let key = |t: &CaptureTarget| match t {
        CaptureTarget::Monitor { handle, area, part } if *handle != 0 => {
            Some((*handle, area.width, area.height, *part))
        }
        _ => None,
    };
    a == b || key(a).is_some_and(|k| key(b) == Some(k))
}

impl Engine {
    /// What is recorded now, or would be.
    pub(crate) fn source(&self) -> Result<CaptureTarget> {
        let c = &self.settings.capture;
        let portal = self.screen.is_needed();
        let (monitor, region) = match &self.only_screen {
            _ if c.target == TargetMode::TestPattern => return Ok(CaptureTarget::TestPattern),
            Some(s) => (s.monitor.as_str(), s.region),
            None if c.target == TargetMode::Region => {
                (c.part.monitor.as_str(), Some(c.part.region))
            }
            None => {
                let game = self.current_game();
                return Ok(crate::policy::video_target(&self.settings, game, portal));
            }
        };
        if portal {
            return Ok(CaptureTarget::PortalSelection {
                window: false,
                part: region,
            });
        }
        let screens = self.second.as_ref().map(|s| s.screens.monitors());
        place(&screens.unwrap_or_default(), monitor, region)
    }

    pub(crate) fn sharing(&self) -> Sharing {
        match &self.only_screen {
            None => Sharing::Usual,
            // The part was drawn on a picture of the monitor that was picked then.
            Some(OnlyScreen {
                region: Some(_), ..
            }) => Sharing::Again,
            Some(_) => Sharing::Anew,
        }
    }

    pub(crate) async fn record_screen(&mut self, monitor: String, region: Option<Region>) {
        if self.recording.is_some() || self.screen.recording_waits() {
            return self.recording_failed("another recording is in progress".into());
        }
        self.only_screen = Some(OnlyScreen { monitor, region });
        if let Err(e) = self.source() {
            self.only_screen = None;
            return self.recording_failed(e.to_string());
        }
        // The buffer must not have a game and the screen in one clip.
        self.stop_capture("the screen is recorded now").await;
        self.start_recording().await;
    }

    /// Capturing that was started or changed only for a recording ends with it.
    pub(crate) async fn give_back_capture(&mut self, borrowed: Option<Option<bool>>) {
        let screen = self.only_screen.take().is_some();
        if let Some(manual) = borrowed {
            self.manual = manual;
        }
        if screen && self.wants_capture() {
            self.stop_capture("the recording of the screen ended").await;
        }
        if screen || borrowed.is_some() {
            self.reconcile().await;
        }
        if screen && self.session.is_none() {
            // It would be saved as a clip of the last game.
            self.video.replay_buffer().clear();
        }
    }

    /// The last pictures and sounds. A screen gives a picture only when something changes, so
    /// the last one lasts until now.
    pub(crate) fn last_moments(&mut self, length: Duration) -> Result<Vec<EncodedPacket>> {
        self.moments(length, Duration::ZERO)
    }

    /// Those that a recording begins with; the next ones are still on their way.
    pub(crate) fn first_moments(&mut self) -> Result<Vec<EncodedPacket>> {
        self.moments(Duration::ZERO, ON_THE_WAY)
    }

    fn moments(&mut self, length: Duration, late: Duration) -> Result<Vec<EncodedPacket>> {
        let lasts = |s: &crate::Session| s.video.sparse && s.lost.is_none();
        let lasts = self.session.as_ref().is_some_and(lasts);
        let buffer = self.video.replay_buffer();
        let usual = buffer.snapshot(length)?;
        if !lasts {
            return Ok(usual);
        }
        let all = buffer.video_between(Duration::ZERO, Duration::MAX);
        let first = all.first().map_or(Duration::ZERO, |p| p.pts);
        let newest = all.last().map_or(first, EncodedPacket::end);
        let end = SessionClock::now().saturating_sub(late).max(newest);
        let start = end.saturating_sub(length).max(first);
        let pictures = buffer.video_between(start, end);
        let mut packets = crate::second::fit(pictures, start, end);
        let sound = buffer.sound_from(start).into_iter();
        packets.extend(sound.filter(|p| p.pts < end));
        packets.sort_by_key(|p| p.dts);
        Ok(packets)
    }

    /// A monitor may be unplugged or change its size on the way. A part keeps its place on it.
    pub(crate) async fn follow_monitor(&mut self) {
        let Some(session) = &self.session else { return };
        let old = session.video.target.clone();
        if !matches!(old, CaptureTarget::Monitor { .. }) || self.monitors_at > Instant::now() {
            return;
        }
        self.monitors_at = Instant::now() + LOOK_EVERY;
        match self.source() {
            Ok(new) if !same_place(&old, &new) => {
                if let Err(e) = self.switch_video(new).await {
                    tracing::warn!(error = %e, "the monitor has changed and is not back yet");
                }
            }
            Ok(_) => {}
            Err(e) => {
                tracing::info!(error = %e, "the recorded monitor is gone");
                // Its last picture would stay for good. The next look at the health finds it.
                if let Err(e) = self.video.stop().await {
                    tracing::warn!(error = %e, "video stop");
                }
            }
        }
    }

    /// A picture of the shared screen, to choose a part of it. Only where the desktop decides
    /// what the application sees.
    pub(crate) fn look_at_screen(&mut self, anew: bool) {
        let target = match self.settings.capture.target {
            // Trials never see the real screen.
            TargetMode::TestPattern => CaptureTarget::TestPattern,
            _ => CaptureTarget::PortalSelection {
                window: false,
                part: None,
            },
        };
        let sharing = if anew { Sharing::Anew } else { Sharing::Usual };
        let consent = self.screen.for_a_moment(&self.settings, &target, sharing);
        let (grabber, tx) = (Arc::clone(&self.grabber), self.events_tx.clone());
        tokio::spawn(async move {
            let seen = async {
                let _permit = consent.await?;
                grabber.look(target).await
            };
            let seen = seen.await.map(Arc::new).map_err(|e| e.to_string());
            let _ = tx.send(EngineEvent::ScreenSeen(seen));
        });
    }
}
