//! What the message above the game says, and when.
use super::{Gui, text};
use medalcraft_core::{
    config::{Settings, Trigger},
    hotkey::HotkeyAction,
};
use medalcraft_engine::{EngineEvent, EngineStatus, StopReason};
use medalcraft_platform::overlay::{Message, Overlay, SUPPORTED, Tone};
use std::time::Duration;

const SHOWN: Duration = Duration::from_secs(3);
/// There is more to read when a game starts: its name and the key.
const SHOWN_GAME: Duration = Duration::from_secs(6);

/// What the messages need to know about the application.
struct Situation<'a> {
    settings: &'a Settings,
    status: &'a EngineStatus,
    /// The game was found a moment ago and its recording has not been announced yet.
    new_game: bool,
}

/// Short, because the player only glances at it.
fn message(event: &EngineEvent, now: &Situation) -> Option<Message> {
    use EngineEvent as E;
    let say = |tone, title: &str, detail: &str| Message {
        title: title.into(),
        detail: detail.into(),
        key: None,
        tone,
        place: now.settings.ui.overlay_place,
        picture: None,
        shown: SHOWN,
    };
    let bad = |title| say(Tone::Bad, title, "Szczegóły są w MedalCraft");
    // „F8 zapisuje ostatnie 30 s”, or only the state when there is no such key.
    let recording = |title: &str, state: &str| {
        let key = now.status.key(HotkeyAction::SaveClip);
        let seconds = now.settings.clips.clip_seconds;
        let detail = match key {
            Some(_) => format!("zapisuje ostatnie {seconds} s"),
            None => state.to_owned(),
        };
        Message {
            key: key.map(Into::into),
            shown: SHOWN_GAME,
            ..say(Tone::Recording, title, &detail)
        }
    };
    Some(match event {
        E::GameDetected(game) => {
            let title = format!("Wykryto grę: {game}");
            let manual = now.settings.detection.trigger == Trigger::Manual;
            let mut m = if now.status.is_capturing() {
                recording(&title, "Nagrywam")
            } else if manual {
                say(Tone::Bad, &title, "Nagrywanie jest wyłączone")
            } else {
                say(Tone::Recording, &title, "Zaczynam nagrywać…")
            };
            m.shown = SHOWN_GAME;
            m
        }
        E::CaptureStarted {
            game, whole_screen, ..
        } => {
            let title = match game {
                Some(game) if now.new_game => format!("Wykryto grę: {game}"),
                Some(game) => format!("Nagrywam: {game}"),
                None => "Nagrywanie włączone".into(),
            };
            let mut m = recording(
                &title,
                if *whole_screen {
                    "Cały ekran"
                } else {
                    "Nagrywam grę"
                },
            );
            // The player should know that everything else is recorded too.
            if *whole_screen && m.key.is_some() {
                m.detail.push_str(" całego ekranu");
            }
            m
        }
        E::CaptureFailed(_) => bad("Nagrywanie nie działa"),
        E::ClipSaved(c) => Message {
            picture: c.thumbnail.clone(),
            ..say(
                Tone::Good,
                &format!("Zapisano klip, {}", text::duration(c.duration_ms)),
                c.game.as_deref().unwrap_or("Jest w Bibliotece"),
            )
        },
        E::SaveFailed(_) => bad("Nie zapisano klipu"),
        E::RecordingStarted => {
            let mut m = say(
                Tone::Recording,
                "Długie nagranie trwa",
                "Zakończysz je w MedalCraft",
            );
            if let Some(key) = now.status.key(HotkeyAction::ToggleRecording) {
                m.key = Some(key.into());
                m.detail = "kończy nagranie".into();
            }
            m
        }
        E::RecordingStopped(StopReason::User | StopReason::GameEnded) => say(
            Tone::Good,
            "Koniec długiego nagrania",
            "Będzie w Bibliotece",
        ),
        E::RecordingStopped(_) => bad("Długie nagranie przerwane"),
        E::MarkAdded { seconds } => say(Tone::Good, "Dodano znacznik", &text::minutes(*seconds)),
        E::NothingToMark => say(
            Tone::Bad,
            "Nie dodano znacznika",
            "Najpierw zacznij długie nagranie",
        ),
        E::RecordingFailed(_) => bad("Długie nagranie nie działa"),
        E::ScreenshotSaved(c) => Message {
            picture: c.thumbnail.clone(),
            ..say(
                Tone::Good,
                "Zapisano zrzut ekranu",
                c.game.as_deref().unwrap_or("Jest w Bibliotece"),
            )
        },
        E::ScreenshotFailed(_) => bad("Nie zapisano zrzutu ekranu"),
        // Answered later, in the window of the application: the program keeps the focus.
        E::GameUnsure(program) => say(
            Tone::Good,
            &format!("Czy to gra? {}", program.name),
            "Odpowiedz w MedalCraft",
        ),
        E::LowSpace(_) => bad("Kończy się miejsce na dysku"),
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
    pub(super) fn show_overlay(&mut self, event: &EngineEvent) -> bool {
        let new_game = self.new_game;
        match event {
            EngineEvent::GameDetected(_) => self.new_game = true,
            EngineEvent::GameExited(_) | EngineEvent::CaptureStarted { .. } => {
                self.new_game = false
            }
            _ => {}
        }
        let Some(overlay) = self.overlay.as_ref().filter(|_| !in_front()) else {
            return false;
        };
        let now = Situation {
            settings: &self.settings,
            status: &self.status,
            new_game,
        };
        let Some(message) = message(event, &now) else {
            return false;
        };
        overlay.show(message);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::library::ClipRecord;
    use medalcraft_engine::EngineState;

    fn started(whole_screen: bool) -> EngineEvent {
        EngineEvent::CaptureStarted {
            pipeline: String::new(),
            game: Some("Żółw".into()),
            whole_screen,
        }
    }

    #[test]
    fn tells_the_game_and_the_key() {
        let mut settings = Settings::default();
        let mut status = EngineStatus {
            keys: vec![(HotkeyAction::SaveClip, "F9".into())],
            ..EngineStatus::default()
        };
        let say = |event: &EngineEvent, settings: &Settings, status: &EngineStatus, new_game| {
            let now = Situation {
                settings,
                status,
                new_game,
            };
            message(event, &now).map(|m| (m.title, m.key, m.detail))
        };
        let detected = EngineEvent::GameDetected("Żółw".into());
        let (title, _, detail) = say(&detected, &settings, &status, false).unwrap();
        assert_eq!(
            (&*title, &*detail),
            ("Wykryto grę: Żółw", "Zaczynam nagrywać…")
        );
        let (title, key, detail) = say(&started(false), &settings, &status, true).unwrap();
        assert_eq!((&*title, key.as_deref()), ("Wykryto grę: Żółw", Some("F9")));
        assert_eq!(detail, "zapisuje ostatnie 30 s");
        // Started again after a fault: the game is not new.
        let (title, _, detail) = say(&started(true), &settings, &status, false).unwrap();
        assert_eq!(title, "Nagrywam: Żółw");
        assert!(detail.ends_with("całego ekranu"));
        settings.detection.trigger = Trigger::Manual;
        let (_, _, detail) = say(&detected, &settings, &status, false).unwrap();
        assert_eq!(detail, "Nagrywanie jest wyłączone");
        status.state = Some(EngineState::Capturing);
        let (_, key, _) = say(&detected, &settings, &status, false).unwrap();
        assert!(key.is_some());
        // Without a working key it does not promise one.
        status.keys.clear();
        let (_, key, detail) = say(&started(false), &settings, &status, true).unwrap();
        assert_eq!((key, &*detail), (None, "Nagrywam grę"));
    }

    #[test]
    fn tells_results_and_stays_quiet_about_the_rest() {
        let (settings, status) = (Settings::default(), EngineStatus::default());
        let now = Situation {
            settings: &settings,
            status: &status,
            new_game: false,
        };
        let clip = ClipRecord {
            duration_ms: 30_000,
            thumbnail: Some("a.jpg".into()),
            ..ClipRecord::default()
        };
        let saved = message(&EngineEvent::ClipSaved(clip), &now).unwrap();
        assert_eq!(
            (saved.tone, &*saved.title),
            (Tone::Good, "Zapisano klip, 0:30")
        );
        assert!(saved.picture.is_some());
        let lost = EngineEvent::RecordingStopped(StopReason::LowSpace);
        assert_eq!(message(&lost, &now).unwrap().tone, Tone::Bad);
        assert_eq!(message(&EngineEvent::Warning("x".into()), &now), None);
        assert_eq!(message(&EngineEvent::CaptureStopped, &now), None);
    }
}
