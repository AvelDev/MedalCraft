//! The second picture under Wayland. The desktop shares it like the picture of the game, but
//! with a consent of its own.
use super::screen::ScreenPortal;
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    media::EncodedPacket,
    video::{
        CaptureHealth, CaptureTarget, HardwareEncoder, Picture, Pictures, ReplayBuffer,
        ScreenPermit, ScreenRequest, Sharing, VideoCapturer, VideoConfig,
    },
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Asks before the capturer inside starts, and gives the consent back when it ends.
pub struct SharedCapturer {
    inside: Box<dyn VideoCapturer>,
    portal: Arc<ScreenPortal>,
    permit: Option<Arc<dyn ScreenPermit>>,
}

impl SharedCapturer {
    /// `inside` takes its pictures from the portal.
    pub fn new(inside: Box<dyn VideoCapturer>, portal: Arc<ScreenPortal>) -> Self {
        Self {
            inside,
            portal,
            permit: None,
        }
    }
}

/// The source that the desktop is asked for; `None` where nothing is shared.
fn wanted(config: &VideoConfig) -> Option<(ScreenRequest, Option<(i32, i32)>)> {
    let (window, place) = match &config.target {
        CaptureTarget::Monitor { area, .. } => (false, Some((area.x, area.y))),
        CaptureTarget::Window(_) => (true, None),
        _ => return None,
    };
    let request = ScreenRequest {
        window,
        sharing: Sharing::Usual,
        cursor: config.draw_cursor,
        fps: config.fps,
    };
    Some((request, place))
}

#[async_trait]
impl VideoCapturer for SharedCapturer {
    async fn start(
        &mut self,
        config: VideoConfig,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if let Some((request, place)) = wanted(&config) {
            let permit = tokio::select! {
                () = cancel.cancelled() => return Err(Error::InvalidState("not needed any more")),
                permit = self.portal.share(request, place) => permit?,
            };
            self.permit = Some(permit);
        }
        let result = self.inside.start(config, packets, cancel).await;
        if result.is_err() {
            self.permit = None;
        }
        result
    }

    async fn stop(&mut self) -> Result<()> {
        let result = self.inside.stop().await;
        self.permit = None;
        result
    }

    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer {
        self.inside.replay_buffer()
    }

    fn hardware_encoder(&self) -> &dyn HardwareEncoder {
        self.inside.hardware_encoder()
    }

    fn health(&self) -> CaptureHealth {
        let mut health = self.inside.health();
        // Whoever ended the sharing is not to see it start again by itself.
        if self.permit.as_ref().is_some_and(|p| !p.is_alive()) {
            let ended = Error::PermissionDenied("the desktop ended the sharing".into());
            health.last_error = Some(ended.to_string());
        }
        health
    }
}

/// One picture of the monitor with this corner, to draw a region on it.
pub async fn look(profile: Option<&str>, place: (i32, i32)) -> Result<Picture> {
    let portal = Arc::new(ScreenPortal::for_second(profile));
    let request = ScreenRequest {
        window: false,
        sharing: Sharing::Usual,
        cursor: false,
        fps: 30,
    };
    let _permit = portal.share(request, Some(place)).await?;
    let pictures = Arc::clone(&portal);
    tokio::task::spawn_blocking(move || pictures.next(0, Duration::from_secs(8)))
        .await
        .map_err(|e| Error::backend(format!("a picture of the monitor: {e}")))??
        .ok_or_else(|| Error::backend("no picture of the monitor"))
}
