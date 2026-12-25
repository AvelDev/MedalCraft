//! What the message above the game says, and when.
use super::{Gui, text};
use medalcraft_engine::{EngineEvent, StopReason};
use medalcraft_platform::overlay::{Message, Overlay, SUPPORTED, Tone};

/// Short, because the player only glances at it.
fn message(event: &EngineEvent) -> Option<(Tone, String)> {
    use EngineEvent as E;
    Some(match event {
        E::CaptureStarted { .. } => (Tone::Recording, "Nagrywanie włączone".into()),
        E::CaptureFailed(_) => (Tone::Bad, "Nagrywanie nie działa".into()),
        E::ClipSaved(c) => {
            let length = text::duration(c.duration_ms);
            (Tone::Good, format!("Zapisano klip, {length}"))
        }
        E::SaveFailed(_) => (Tone::Bad, "Nie zapisano klipu".into()),
        E::RecordingStarted => (Tone::Recording, "Długie nagranie trwa".into()),
        E::RecordingStopped(StopReason::User | StopReason::GameEnded) => {
            (Tone::Good, "Koniec długiego nagrania".into())
        }
        E::RecordingStopped(_) => (Tone::Bad, "Długie nagranie przerwane".into()),
        E::MarkAdded { seconds } => {
            let at = text::minutes(*seconds);
            (Tone::Good, format!("Znacznik, {at}"))
        }
        E::NothingToMark => (Tone::Bad, "Znacznik wymaga długiego nagrania".into()),
        E::RecordingFailed(_) => (Tone::Bad, "Długie nagranie nie działa".into()),
        E::ScreenshotSaved(_) => (Tone::Good, "Zapisano zrzut ekranu".into()),
        E::ScreenshotFailed(_) => (Tone::Bad, "Nie zapisano zrzutu ekranu".into()),
        // Answered later, in the window of the application: the program keeps the focus.
        E::GameUnsure(_) => (Tone::Good, "Czy to gra? Odpowiedz w MedalCraft".into()),
        E::LowSpace(_) => (Tone::Bad, "Kończy się miejsce na dysku".into()),
        _ => return None,
    })
}

/// The application's own window shows the same in its corner.
fn in_front() -> bool {
    #[cfg(windows)]
    {
        medalcraft_platform::windows::foreground_pid() == Some(std::process::id())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

impl Gui {
    /// The window exists only while the overlay is on.
    pub(super) fn follow_overlay(&mut self) {
        if !SUPPORTED || !self.settings.ui.overlay {
            self.overlay = None;
        } else if self.overlay.is_none() {
            match Overlay::start() {
                Ok(overlay) => self.overlay = Some(overlay),
                Err(e) => tracing::warn!(error = %e, "overlay unavailable"),
            }
        }
    }

    /// True when the player was told.
    pub(super) fn show_overlay(&self, event: &EngineEvent) -> bool {
        let Some(overlay) = &self.overlay else {
            return false;
        };
        let Some((tone, text)) = message(event).filter(|_| !in_front()) else {
            return false;
        };
        let place = self.settings.ui.overlay_place;
        overlay.show(Message { text, tone, place });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::library::ClipRecord;

    #[test]
    fn tells_results_and_stays_quiet_about_the_rest() {
        let clip = ClipRecord {
            duration_ms: 30_000,
            ..ClipRecord::default()
        };
        assert_eq!(
            message(&EngineEvent::ClipSaved(clip)),
            Some((Tone::Good, "Zapisano klip, 0:30".into()))
        );
        let lost = EngineEvent::RecordingStopped(StopReason::LowSpace);
        assert_eq!(message(&lost).unwrap().0, Tone::Bad);
        assert_eq!(message(&EngineEvent::Warning("x".into())), None);
        assert_eq!(message(&EngineEvent::CaptureStopped), None);
    }
}
