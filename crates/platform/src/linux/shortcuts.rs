//! Global hotkeys of a Wayland session: the GlobalShortcuts portal. The desktop takes the
//! settings as a proposal, may ask the user, and remembers its own keys.
use super::{keysym_name, register};
use ashpd::desktop::{
    Session,
    global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut as Assigned},
};
use futures_util::StreamExt;
use medalcraft_core::{
    Error, Result,
    hotkey::{Chord, Hotkey, HotkeyAction, HotkeyEvent, HotkeyService, Shortcut},
};
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinHandle};

/// Since this version the desktop can show the window with the keys.
const CONFIGURE: u32 = 2;

const HEAD_START: Duration = Duration::from_secs(2);
/// A desktop that asks nobody answers in this time.
const SOON: Duration = Duration::from_secs(1);

/// Of the main hotkey. Stable: the desktop remembers the keys under this name.
fn name(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::SaveClip => "save-clip",
        HotkeyAction::ToggleRecording => "toggle-recording",
        HotkeyAction::TakeScreenshot => "take-screenshot",
        HotkeyAction::AddMark => "add-mark",
        HotkeyAction::SaveGame => "save-game",
        HotkeyAction::SaveSecond => "save-second-screen",
        HotkeyAction::Overlay => "overlay",
        HotkeyAction::ToggleLive => "toggle-live",
    }
}

/// The desktop shows it in its own settings.
fn description(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::SaveClip => "Save clip",
        HotkeyAction::ToggleRecording => "Start or stop a long recording",
        HotkeyAction::TakeScreenshot => "Take a screenshot",
        HotkeyAction::AddMark => "Add a marker to a long recording",
        HotkeyAction::SaveGame => "Save clip of the game only",
        HotkeyAction::SaveSecond => "Save clip of the second screen only",
        HotkeyAction::Overlay => "Show the quick settings over the game",
        HotkeyAction::ToggleLive => "Start or end the live stream",
    }
}

/// The names of the chords for the desktop, all different: one of another length has the length
/// in it, so that it keeps its keys when the list changes.
fn ids(chords: &[Chord]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for chord in chords {
        let plain = match chord.first() {
            Some(s) => {
                let seconds = s.seconds.map(|s| format!("-{s}s"));
                name(s.action).to_owned() + &seconds.unwrap_or_default()
            }
            None => "none".into(),
        };
        let numbered = (2..).map(|n| format!("{plain}-{n}"));
        let id = std::iter::once(plain.clone()).chain(numbered);
        ids.extend(id.into_iter().find(|id| !ids.contains(id)));
    }
    ids
}

/// What the desktop shows about one chord.
fn describe(chord: &Chord) -> String {
    let one = |s: Shortcut| match s.seconds {
        Some(seconds) => format!("{} ({seconds} s)", description(s.action)),
        None => description(s.action).into(),
    };
    match (chord.tap, chord.held) {
        (Some(tap), Some(held)) => format!("{}; held: {}", one(tap), one(held)),
        (Some(s), None) | (None, Some(s)) => one(s),
        (None, None) => String::new(),
    }
}

/// The notation of the XDG shortcuts specification.
fn trigger(hotkey: &Hotkey) -> String {
    let m = hotkey.modifiers;
    let mut text = String::new();
    for (on, name) in [
        (m.ctrl, "CTRL+"),
        (m.alt, "ALT+"),
        (m.shift, "SHIFT+"),
        (m.meta, "LOGO+"),
    ] {
        if on {
            text.push_str(name);
        }
    }
    text + &keysym_name(hotkey.key)
}

/// Also those without keys, so that the user can give them some in the desktop.
fn proposal(chords: &[Chord], ids: &[String]) -> Vec<NewShortcut> {
    chords
        .iter()
        .zip(ids)
        .map(|(chord, id)| {
            let wanted = chord.keys.as_ref().map(trigger);
            NewShortcut::new(id.as_str(), describe(chord)).preferred_trigger(wanted.as_deref())
        })
        .collect()
}

/// GNOME writes a sentence with an accelerator of GTK: `Press <Shift>F8`.
fn keys(description: &str, gnome: bool) -> String {
    let text = description.trim();
    if !gnome {
        return text.into();
    }
    let accelerator = text.rsplit(' ').next().unwrap_or(text);
    accelerator
        .replace("<Control>", "Ctrl+")
        .replace('<', "")
        .replace('>', "+")
}

fn place(ids: &[String], id: &str) -> Option<usize> {
    ids.iter().position(|known| known == id)
}

fn assigned(configurable: bool, ids: &[String], shortcuts: &[Assigned]) -> HotkeyEvent {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let gnome = desktop.split(':').any(|d| d == "GNOME");
    let keys = shortcuts
        .iter()
        .map(|s| (s.id(), keys(s.trigger_description(), gnome)))
        .filter(|(_, keys)| !keys.is_empty())
        .filter_map(|(id, keys)| Some((place(ids, id)?, keys)))
        .collect();
    HotkeyEvent::Assigned { configurable, keys }
}

/// The keys belong to the session, which must not outlive the task.
struct Open(Option<Session<GlobalShortcuts>>);

impl Drop for Open {
    fn drop(&mut self) {
        if let (Some(session), Ok(runtime)) = (self.0.take(), tokio::runtime::Handle::try_current())
        {
            runtime.spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}

async fn run(
    chords: Vec<Chord>,
    events: &mpsc::Sender<HotkeyEvent>,
    mut configure: mpsc::Receiver<()>,
) -> std::result::Result<(), ashpd::Error> {
    register().await;
    let portal = GlobalShortcuts::new().await?;
    let configurable = portal.version() >= CONFIGURE;
    let mut pressed = std::pin::pin!(portal.receive_activated().await?);
    let mut released = std::pin::pin!(portal.receive_deactivated().await?);
    let mut changed = std::pin::pin!(portal.receive_shortcuts_changed().await?);
    let open = Open(Some(portal.create_session(Default::default()).await?));
    let Some(session) = &open.0 else {
        return Ok(());
    };
    let mut closed = std::pin::pin!(session.receive_closed().await?);
    // The window of the application comes to the front when it opens and would cover the
    // question of the desktop.
    tokio::time::sleep(HEAD_START).await;
    let ids = ids(&chords);
    let shortcuts = proposal(&chords, &ids);
    let options = BindShortcutsOptions::default();
    let mut bound = std::pin::pin!(portal.bind_shortcuts(session, &shortcuts, None, options));
    let bound = match tokio::time::timeout(SOON, &mut bound).await {
        Ok(bound) => bound,
        Err(_) => {
            let _ = events.send(HotkeyEvent::Asking).await;
            bound.await
        }
    };
    let bound = bound?.response();
    let first = match bound {
        Ok(b) => assigned(configurable, &ids, b.shortcuts()),
        // The user closed the question of the desktop.
        Err(ashpd::Error::Response(e)) => {
            tracing::info!(error = %e, "the desktop assigned no hotkeys");
            assigned(configurable, &ids, &[])
        }
        Err(e) => return Err(e),
    };
    let _ = events.send(first).await;
    // The portal sends these only to the owner of the session, and there is one at a time.
    loop {
        tokio::select! {
            // The two signals of a short press may both wait here; the first one goes first.
            biased;
            Some(e) = pressed.next() => {
                if let Some(i) = place(&ids, e.shortcut_id()) {
                    let _ = events.try_send(HotkeyEvent::Pressed(i));
                }
            }
            Some(e) = released.next() => {
                if let Some(i) = place(&ids, e.shortcut_id()) {
                    let _ = events.try_send(HotkeyEvent::Released(i));
                }
            }
            Some(e) = changed.next() => {
                let _ = events.send(assigned(configurable, &ids, e.shortcuts())).await;
            }
            Some(()) = configure.recv() => {
                if let Err(e) = portal.configure_shortcuts(session, None, Default::default()).await {
                    tracing::warn!(error = %e, "the desktop did not show the hotkeys");
                }
            }
            _ = closed.next() => return Err(ashpd::Error::NoResponse),
        }
    }
}

struct Running {
    task: JoinHandle<()>,
    configure: mpsc::Sender<()>,
}

/// Must be started inside a Tokio runtime.
#[derive(Default)]
pub struct PortalHotkeys(Option<Running>);

impl HotkeyService for PortalHotkeys {
    /// The answer of the desktop comes later, as an event.
    fn start(
        &mut self,
        chords: Vec<Chord>,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(usize, String)>> {
        self.stop();
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| Error::unsupported("global hotkeys outside of a runtime"))?;
        let (configure, asked) = mpsc::channel(1);
        let task = runtime.spawn(async move {
            if let Err(e) = run(chords, &events, asked).await {
                tracing::warn!(error = %e, "no global hotkeys from the desktop");
                let _ = events.send(HotkeyEvent::Unavailable(e.to_string())).await;
            }
        });
        self.0 = Some(Running { task, configure });
        Ok(Vec::new())
    }

    fn stop(&mut self) {
        if let Some(r) = self.0.take() {
            r.task.abort();
        }
    }

    fn asks_the_desktop(&self) -> bool {
        true
    }

    fn configure(&mut self) {
        if let Some(r) = &self.0 {
            let _ = r.configure.try_send(());
        }
    }
}

impl Drop for PortalHotkeys {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_triggers_as_the_specification_wants() {
        let t = |text: &str| trigger(&Hotkey::parse(text).unwrap());
        assert_eq!(t("F8"), "F8");
        assert_eq!(t("Ctrl+Alt+S"), "CTRL+ALT+s");
        assert_eq!(t("Win+Shift+PrintScreen"), "SHIFT+LOGO+Print");
        assert_eq!(t("Alt+PageUp"), "ALT+Prior");
    }

    #[test]
    fn reads_what_the_desktops_write() {
        assert_eq!(keys("Press F8", true), "F8");
        assert_eq!(keys("Naciśnij <Shift><Control>F8", true), "Shift+Ctrl+F8");
        assert_eq!(keys("", true), "");
        assert_eq!(keys("Meta+Page Up", false), "Meta+Page Up");
    }

    #[test]
    fn names_are_unambiguous() {
        let chord = |action, seconds| Chord {
            tap: Some(Shortcut { action, seconds }),
            ..Chord::default()
        };
        let mut chords: Vec<Chord> = HotkeyAction::ALL.map(|a| chord(a, None)).to_vec();
        for seconds in [Some(120), Some(120), None] {
            chords.push(chord(HotkeyAction::SaveClip, seconds));
        }
        let ids = ids(&chords);
        let own = HotkeyAction::ALL.len();
        // Desktops remember these from older versions.
        assert_eq!(ids[..2], ["save-clip", "toggle-recording"]);
        assert_eq!(
            ids[own..],
            ["save-clip-120s", "save-clip-120s-2", "save-clip-2"]
        );
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(place(&ids, id), Some(i));
        }
        assert_eq!(place(&ids, "other"), None);
        assert_eq!(proposal(&chords, &ids).len(), chords.len());
        chords[own].held = chords[0].tap;
        assert_eq!(describe(&chords[own]), "Save clip (120 s); held: Save clip");
    }
}
