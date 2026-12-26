//! The consent to see the screen on desktops that ask for it. The question may stay open for
//! as long as the user likes, so it does not hold up the engine.
use crate::Engine;
use medalcraft_core::{
    Error, Result,
    config::Settings,
    video::{CaptureTarget, ScreenAccess, ScreenPermit, ScreenRequest, Sharing},
};
use std::{future::Future, sync::Arc};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consent {
    /// Given, or nobody has to be asked.
    #[default]
    None,
    /// The desktop shows the question.
    Asked,
    /// The user refused or took the consent back. Nothing asks again until the next game or
    /// until recording is started by hand.
    Refused,
}

pub(crate) type Answer = Result<Arc<dyn ScreenPermit>>;

pub(crate) struct Screen {
    access: Option<Arc<dyn ScreenAccess>>,
    permit: Option<(ScreenRequest, Arc<dyn ScreenPermit>)>,
    asking: Option<(ScreenRequest, JoinHandle<Answer>)>,
    /// A long recording that starts once the consent is there, with the manual switch to
    /// bring back after it.
    recording: Option<Option<bool>>,
    closing: CancellationToken,
    /// The sharing without pictures was already opened again.
    reopened: bool,
}

fn request(settings: &Settings, target: &CaptureTarget, sharing: Sharing) -> Option<ScreenRequest> {
    match target {
        CaptureTarget::PortalSelection { window, .. } => Some(ScreenRequest {
            window: *window,
            sharing,
            cursor: settings.capture.draw_cursor,
            fps: settings.capture.fps,
        }),
        _ => None,
    }
}

impl Screen {
    pub fn new(access: Option<Arc<dyn ScreenAccess>>) -> Self {
        Self {
            access,
            permit: None,
            asking: None,
            recording: None,
            closing: CancellationToken::new(),
            reopened: false,
        }
    }

    /// Whether the desktop decides what the source is.
    pub fn is_needed(&self) -> bool {
        self.access.is_some()
    }

    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    pub fn is_shared(&self) -> bool {
        self.permit.as_ref().is_some_and(|(_, p)| p.is_alive())
    }

    /// Waits forever when nothing was asked. May be dropped and called again.
    pub async fn answer(&mut self) -> Answer {
        let Some((request, task)) = &mut self.asking else {
            return std::future::pending().await;
        };
        let request = *request;
        let answer = task.await;
        self.asking = None;
        let permit = answer.map_err(|e| Error::backend(format!("consent task: {e}")))??;
        self.permit = Some((request, Arc::clone(&permit)));
        Ok(permit)
    }

    /// The consent for one picture, shared with a running capture.
    pub fn for_a_moment(
        &self,
        settings: &Settings,
        target: &CaptureTarget,
        sharing: Sharing,
    ) -> impl Future<Output = Result<Option<Arc<dyn ScreenPermit>>>> + Send + use<> {
        let wanted = self.access.clone().zip(request(settings, target, sharing));
        let closing = self.closing.clone();
        async move {
            let Some((access, request)) = wanted else {
                return Ok(None);
            };
            tokio::select! {
                permit = access.ask(request) => permit.map(Some),
                () = closing.cancelled() => Err(Error::Cancelled),
            }
        }
    }

    /// No pictures came: now and then a desktop shares a source that stays silent. Another
    /// session helps; only once, because it may ask the user again.
    pub fn reopen_next_time(&mut self) {
        if self.is_shared() && !self.reopened {
            tracing::info!("sharing the screen again");
            self.permit = None;
            self.reopened = true;
        }
    }

    pub fn close(&mut self) {
        self.reopened = false;
        self.permit = None;
        self.recording = None;
        if let Some((_, task)) = self.asking.take() {
            task.abort();
        }
    }

    /// The engine ends; questions of screenshots too.
    pub fn close_for_good(&mut self) {
        self.close();
        self.closing.cancel();
    }

    pub fn record_later(&mut self, manual: Option<bool>) {
        self.recording = Some(manual);
    }

    pub fn recording_waits(&self) -> bool {
        self.recording.is_some()
    }

    pub fn waiting_recording(&mut self) -> Option<Option<bool>> {
        self.recording.take()
    }
}

impl Engine {
    /// True when capturing can start now. Otherwise the desktop has been asked and the
    /// answer starts it.
    pub(crate) fn may_see_the_screen(&mut self) -> bool {
        let target = self.source().ok();
        let wanted = target.and_then(|t| request(&self.settings, &t, self.sharing()));
        let Some((access, wanted)) = self.screen.access.clone().zip(wanted) else {
            return true;
        };
        if self.screen.is_shared()
            && self
                .screen
                .permit
                .as_ref()
                .is_some_and(|(r, _)| *r == wanted)
        {
            return true;
        }
        self.screen.permit = None;
        match &self.screen.asking {
            Some((known, _)) if *known == wanted => return false,
            Some((_, old)) => old.abort(),
            None => {}
        }
        let task = tokio::spawn(async move { access.ask(wanted).await });
        self.screen.asking = Some((wanted, task));
        self.status.consent = Consent::Asked;
        false
    }

    pub(crate) fn give_back_the_screen(&mut self) {
        self.screen.close();
        if self.status.consent == Consent::Asked {
            self.status.consent = Consent::None;
        }
    }

    pub(crate) async fn on_consent(&mut self, answer: Answer) {
        self.status.consent = Consent::None;
        match answer {
            Ok(_) if self.screen.recording_waits() => self.start_recording().await,
            Ok(_) => self.reconcile().await,
            Err(e @ Error::PermissionDenied(_)) => self.refused(e.to_string()).await,
            Err(e) => {
                // No point in trying again and again without the user.
                let message = e.to_string();
                if matches!(e, Error::Unsupported(_)) {
                    self.refused(message).await;
                } else {
                    self.fault(message).await;
                }
            }
        }
        self.refresh_state();
        self.publish();
    }

    async fn refused(&mut self, message: String) {
        // Only the recording of the screen was refused; everything else goes on as before.
        if self.only_screen.is_some() {
            let manual = self.screen.waiting_recording().unwrap_or(self.manual);
            self.give_back_capture(Some(manual)).await;
            self.recording_failed(message);
            return;
        }
        self.manual = Some(false);
        self.reconcile().await;
        self.status.consent = Consent::Refused;
        self.warn(message);
        self.refresh_state();
        self.publish();
    }

    /// The desktop or the user ended it during a recording.
    pub(crate) async fn sharing_ended(&mut self) {
        if self.only_screen.is_some() {
            return self.end_recording(crate::StopReason::CaptureLost).await;
        }
        // Otherwise the end of the recording would ask again at once.
        if let Some(r) = &mut self.recording {
            r.borrowed = None;
        }
        self.refused("permission denied: the desktop ended the sharing".into())
            .await;
        self.end_recording(crate::StopReason::CaptureLost).await;
    }

    /// The user no longer wants the recording that waits for the consent.
    pub(crate) async fn forget_waiting_recording(&mut self) {
        if let Some(manual) = self.screen.waiting_recording() {
            self.give_back_capture(Some(manual)).await;
        }
    }
}
