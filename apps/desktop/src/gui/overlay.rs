//! What the message above the game says, and when.
use super::{Gui, lang::tr, live, shelf, text};
use medalcraft_core::{
    config::{Settings, TargetMode, Trigger},
    hotkey::HotkeyAction,
    library::{ClipRecord, SCREEN},
    live::LiveEnd,
};
use medalcraft_engine::{EngineEvent, EngineStatus, Shows, StopReason};
use medalcraft_platform::{
    emblem::Emblem,
    overlay::{Message, Overlay, SUPPORTED, Tone},
};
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
        logo: Emblem::default(),
        picture: None,
        shown: SHOWN,
    };
    let bad = |title| say(Tone::Bad, title, tr!("See the details in MedalCraft"));
    // “F8 saves the last 30 s”, or only the state when there is no such key.
    let recording = |title: &str, state: &str, shows: Shows| {
        let key = now.status.key(HotkeyAction::SaveClip);
        let own = key.and_then(|k| k.shortcut.seconds);
        let time = text::length(own.unwrap_or(now.settings.clips.clip_seconds));
        // The player should know that everything else is recorded too.
        let detail = match (key.map(|k| k.held), shows) {
            (None, _) => state.to_owned(),
            (Some(true), Shows::Screen) => tr!(
                "held down saves the last {time} of the whole screen",
                time = time
            ),
            (Some(true), Shows::Part) => tr!(
                "held down saves the last {time} of everything in the area",
                time = time
            ),
            (Some(true), Shows::Game) => tr!("held down saves the last {time}", time = time),
            (Some(false), Shows::Screen) => {
                tr!("saves the last {time} of the whole screen", time = time)
            }
            (Some(false), Shows::Part) => tr!(
                "saves the last {time} of everything in the area",
                time = time
            ),
            (Some(false), Shows::Game) => tr!("saves the last {time}", time = time),
        };
        Message {
            key: key.map(|k| k.keys.clone()),
            shown: SHOWN_GAME,
            ..say(Tone::Recording, title, &detail)
        }
    };
    Some(match event {
        E::GameDetected(game) => {
            let title = tr!("Game detected: {game}", game = game);
            let manual = now.settings.detection.trigger == Trigger::Manual;
            let mut m = if now.status.is_capturing() {
                // A window is followed by `CaptureStarted`; the others were recorded before.
                let shows = match now.settings.capture.target {
                    TargetMode::Display => Shows::Screen,
                    TargetMode::Region => Shows::Part,
                    _ => Shows::Game,
                };
                recording(&title, tr!("state" => "Recording"), shows)
            } else if manual {
                say(Tone::Bad, &title, tr!("Recording is off"))
            } else {
                say(Tone::Recording, &title, tr!("Starting the recording…"))
            };
            m.shown = SHOWN_GAME;
            m
        }
        E::CaptureStarted { game, shows, .. } => {
            let title = match game {
                Some(game) if now.new_game => tr!("Game detected: {game}", game = game),
                Some(game) => tr!("Recording: {game}", game = game),
                None => tr!("Recording is on").into(),
            };
            let state = match shows {
                Shows::Screen => tr!("Whole screen"),
                Shows::Part => tr!("Everything in the chosen part of the screen"),
                Shows::Game => tr!("Recording the game"),
            };
            recording(&title, state, *shows)
        }
        E::CaptureFailed(_) => bad(tr!("Recording does not work")),
        // At once: the file is still being written, so there is no picture of it.
        E::SaveStarted {
            length,
            game,
            short,
        } => say(
            Tone::Good,
            &tr!(
                "Clip saved, {time}",
                time = text::duration(length.as_millis() as u64)
            ),
            if *short {
                tr!("There was nothing earlier to save")
            } else {
                match game.as_deref() {
                    Some(SCREEN) => shelf::screen(),
                    Some(game) => game,
                    None => tr!("It will be in the Library"),
                }
            },
        ),
        E::SaveBusy => say(
            Tone::Recording,
            tr!("Saving the clip"),
            tr!("This clip is already being saved."),
        ),
        E::SaveFailed(_) => bad(tr!("Clip not saved")),
        E::SecondMissing(why) => say(
            Tone::Bad,
            tr!("The second screen is not recorded"),
            &text::no_second(why),
        ),
        E::CameraMissing(why) => say(
            Tone::Bad,
            tr!("The camera is not recorded"),
            text::no_camera(why),
        ),
        E::SecondNotSaved(_) => bad(tr!("Second screen not saved")),
        E::RecordingStarted => {
            let mut m = say(
                Tone::Recording,
                tr!("Long recording started"),
                tr!("Stop it in MedalCraft"),
            );
            if let Some(key) = now.status.key(HotkeyAction::ToggleRecording) {
                m.key = Some(key.keys.clone());
                m.detail = if key.held {
                    tr!("held down stops the recording").into()
                } else {
                    tr!("stops the recording").into()
                };
            }
            m
        }
        E::RecordingStopped(StopReason::User) => say(
            Tone::Good,
            tr!("Long recording finished"),
            tr!("It will be in the Library"),
        ),
        E::RecordingStopped(StopReason::GameEnded) => say(
            Tone::Good,
            tr!("Long recording finished"),
            tr!("The game was closed"),
        ),
        E::RecordingStopped(_) => bad(tr!("Long recording interrupted")),
        E::MarkAdded { seconds } => say(Tone::Good, tr!("Marker added"), &text::minutes(*seconds)),
        E::NothingToMark => say(
            Tone::Bad,
            tr!("Marker not added"),
            tr!("Start a long recording first"),
        ),
        E::RecordingFailed(_) => bad(tr!("Long recording does not work")),
        E::LiveAsked => say(
            Tone::Bad,
            tr!("The stream has not started"),
            tr!("Confirm it in MedalCraft the first time"),
        ),
        E::LiveStarted => say(
            Tone::Recording,
            tr!("You are live"),
            &live::places(now.settings),
        ),
        E::LiveStopped(LiveEnd::User) => say(Tone::Good, tr!("The stream has ended"), ""),
        E::LiveStopped(LiveEnd::NoPicture) => bad(tr!("The stream has ended")),
        E::LiveFailed(_) => bad(tr!("The stream has not started")),
        E::LiveLost(service, why) => say(
            Tone::Bad,
            &tr!(
                "{service} does not get the stream",
                service = live::name(*service)
            ),
            &live::why(why),
        ),
        E::LiveBack(service) => say(
            Tone::Good,
            &tr!(
                "{service} gets the stream again",
                service = live::name(*service)
            ),
            "",
        ),
        E::ScreenshotSaved(c) => Message {
            picture: c.thumbnail.clone(),
            ..say(Tone::Good, tr!("Screenshot saved"), game(c))
        },
        E::ScreenshotFailed(_) => bad(tr!("Screenshot not saved")),
        // Answered later, in the window of the application: the program keeps the focus.
        E::GameUnsure(program) => say(
            Tone::Good,
            &tr!("Is this a game? {program}", program = program.name),
            tr!("Answer in MedalCraft"),
        ),
        E::LowSpace(_) => bad(tr!("The disk is running out of space")),
        _ => return None,
    })
}

fn game(c: &ClipRecord) -> &str {
    match c.game {
        Some(_) => shelf::game(c),
        None => tr!("It is in the Library"),
    }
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
    /// A game with a protection system runs, and nothing should appear above it. The engine
    /// is asked, because its event may be here before its status.
    pub(super) fn is_quiet(&self) -> bool {
        !self.settings.ui.above_protected && self.engine.as_ref().is_some_and(|e| e.is_protected())
    }

    /// Only after a change, so an overlay that cannot start is not tried again and again.
    pub(super) fn follow_quiet(&mut self) {
        let now = self.is_quiet();
        if std::mem::replace(&mut self.quiet, now) != now {
            self.follow_overlay();
        }
    }

    /// The window exists only while the overlay is on and may be used.
    pub(super) fn follow_overlay(&mut self) {
        self.quiet = self.is_quiet();
        if self.quiet {
            self.close_panel(true);
        }
        if !SUPPORTED || !self.settings.ui.overlay || self.quiet {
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
        self.follow_quiet();
        let new_game = self.new_game;
        match event {
            EngineEvent::GameDetected(_) => self.new_game = true,
            EngineEvent::GameExited(_) | EngineEvent::CaptureStarted { .. } => {
                self.new_game = false
            }
            _ => {}
        }
        let now = Situation {
            settings: &self.settings,
            status: &self.status,
            new_game,
        };
        let Some(mut message) = message(event, &now) else {
            return false;
        };
        message.logo = self.logo.emblem();
        // The quick settings have a place for it, and a card would lie on them.
        if self.tell_in_panel(&message.title, message.tone == Tone::Bad) {
            return true;
        }
        let Some(overlay) = self.overlay.as_ref().filter(|_| !in_front()) else {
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
    use medalcraft_engine::WorkingKey;
    use medalcraft_engine::{EngineState, NoSecond};

    fn started(shows: Shows) -> EngineEvent {
        EngineEvent::CaptureStarted {
            pipeline: String::new(),
            game: Some("Żółw".into()),
            shows,
        }
    }

    #[test]
    fn tells_the_game_and_the_key() {
        let mut settings = Settings::default();
        let mut status = EngineStatus {
            keys: vec![WorkingKey {
                keys: "F9".into(),
                shortcut: HotkeyAction::SaveClip.into(),
                held: false,
            }],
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
            ("Game detected: Żółw", "Starting the recording…")
        );
        let (title, key, detail) = say(&started(Shows::Game), &settings, &status, true).unwrap();
        assert_eq!(
            (&*title, key.as_deref()),
            ("Game detected: Żółw", Some("F9"))
        );
        assert_eq!(detail, "saves the last 30 s");
        status.keys[0].held = true;
        let (_, _, detail) = say(&started(Shows::Game), &settings, &status, true).unwrap();
        assert_eq!(detail, "held down saves the last 30 s");
        status.keys[0].held = false;
        // Started again after a fault: the game is not new.
        let (title, _, detail) = say(&started(Shows::Screen), &settings, &status, false).unwrap();
        assert_eq!(title, "Recording: Żółw");
        assert!(detail.ends_with("of the whole screen"));
        // In a part of the screen it is not only the game either.
        let (_, _, detail) = say(&started(Shows::Part), &settings, &status, false).unwrap();
        assert_eq!(detail, "saves the last 30 s of everything in the area");
        status.keys[0].held = true;
        let (_, _, detail) = say(&started(Shows::Part), &settings, &status, false).unwrap();
        assert_eq!(
            detail,
            "held down saves the last 30 s of everything in the area"
        );
        status.keys[0].held = false;
        // The one of this shortcut, not the usual one.
        status.keys[0].shortcut.seconds = Some(120);
        let (_, _, detail) = say(&started(Shows::Game), &settings, &status, true).unwrap();
        assert_eq!(detail, "saves the last 2 min");
        settings.detection.trigger = Trigger::Manual;
        let (_, _, detail) = say(&detected, &settings, &status, false).unwrap();
        assert_eq!(detail, "Recording is off");
        status.state = Some(EngineState::Capturing);
        let (_, key, _) = say(&detected, &settings, &status, false).unwrap();
        assert!(key.is_some());
        settings.capture.target = TargetMode::Region;
        let (_, _, detail) = say(&detected, &settings, &status, false).unwrap();
        assert!(detail.ends_with("of everything in the area"));
        // Without a working key it does not promise one.
        status.keys.clear();
        let (_, key, detail) = say(&started(Shows::Game), &settings, &status, true).unwrap();
        assert_eq!((key, &*detail), (None, "Recording the game"));
        let (_, _, detail) = say(&started(Shows::Part), &settings, &status, true).unwrap();
        assert_eq!(detail, "Everything in the chosen part of the screen");
        // The next message is in the language chosen meanwhile.
        crate::gui::lang::use_language("pl");
        let (title, _, detail) = say(&started(Shows::Game), &settings, &status, true).unwrap();
        assert_eq!((&*title, &*detail), ("Wykryto grę: Żółw", "Nagrywam grę"));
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
        let begun = |short| EngineEvent::SaveStarted {
            length: Duration::from_secs(30),
            game: Some("Żółw".into()),
            short,
        };
        let less = message(&begun(true), &now).unwrap();
        assert_eq!(less.detail, "There was nothing earlier to save");
        let saved = message(&begun(false), &now).unwrap();
        assert_eq!(
            (saved.tone, &*saved.title, &*saved.detail),
            (Tone::Good, "Clip saved, 0:30", "Żółw")
        );
        // Told already; a file that failed is told in any case.
        let written = EngineEvent::ClipSaved { clip, short: false };
        assert_eq!(message(&written, &now), None);
        assert_eq!(message(&EngineEvent::SaveUndone, &now), None);
        let failed = EngineEvent::SaveFailed("clip export failed".into());
        assert_eq!(message(&failed, &now).unwrap().tone, Tone::Bad);
        assert_ne!(
            message(&EngineEvent::SaveBusy, &now).unwrap().tone,
            Tone::Good
        );
        let closed = EngineEvent::RecordingStopped(StopReason::GameEnded);
        assert_eq!(
            message(&closed, &now).unwrap().detail,
            "The game was closed"
        );
        let lost = EngineEvent::RecordingStopped(StopReason::LowSpace);
        assert_eq!(message(&lost, &now).unwrap().tone, Tone::Bad);
        // The game goes on without the second picture, so its loss must be said.
        let closed = EngineEvent::SecondMissing(NoSecond::Window);
        let closed = message(&closed, &now).unwrap();
        assert_eq!(closed.tone, Tone::Bad);
        assert_eq!(closed.detail, text::no_second(&NoSecond::Window));
        let half = EngineEvent::SecondNotSaved("disk".into());
        assert_eq!(message(&half, &now).unwrap().tone, Tone::Bad);
        assert_eq!(message(&EngineEvent::Warning("x".into()), &now), None);
        assert_eq!(message(&EngineEvent::CaptureStopped, &now), None);
    }
}
