//! Global hotkeys of a Wayland session: the GlobalShortcuts portal. The desktop takes the
//! settings as a proposal, may ask the user, and remembers its own keys.
use super::{keysym_name, register};
use ashpd::desktop::{
    Session,
    global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut},
};
use futures_util::StreamExt;
use medalcraft_core::{
    Error, Result,
    hotkey::{Hotkey, HotkeyAction, HotkeyEvent, HotkeyService},
};
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinHandle};

/// Since this version the desktop can show the window with the keys.
const CONFIGURE: u32 = 2;

const HEAD_START: Duration = Duration::from_secs(2);
/// A desktop that asks nobody answers in this time.
const SOON: Duration = Duration::from_secs(1);

/// Stable: the desktop remembers the keys under this name.
fn id(action: HotkeyAction) -> &'static str {
    match action {
        HotkeyAction::SaveClip => "save-clip",
        HotkeyAction::ToggleRecording => "toggle-recording",
        HotkeyAction::TakeScreenshot => "take-screenshot",
        HotkeyAction::AddMark => "add-mark",
        HotkeyAction::SaveGame => "save-game",
        HotkeyAction::SaveSecond => "save-second-screen",
        HotkeyAction::Overlay => "overlay",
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
    }
}

fn action(name: &str) -> Option<HotkeyAction> {
    HotkeyAction::ALL.into_iter().find(|a| id(*a) == name)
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

/// All actions, so that the user can give keys to every one of them in the desktop.
fn proposal(bindings: &[(Hotkey, HotkeyAction)]) -> Vec<NewShortcut> {
    HotkeyAction::ALL
        .into_iter()
        .map(|a| {
            let wanted = bindings.iter().find(|b| b.1 == a).map(|b| trigger(&b.0));
            NewShortcut::new(id(a), description(a)).preferred_trigger(wanted.as_deref())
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

fn assigned(configurable: bool, shortcuts: &[Shortcut]) -> HotkeyEvent {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let gnome = desktop.split(':').any(|d| d == "GNOME");
    let keys = shortcuts
        .iter()
        .map(|s| (s.id(), keys(s.trigger_description(), gnome)))
        .filter(|(_, keys)| !keys.is_empty())
        .filter_map(|(id, keys)| Some((action(id)?, keys)))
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
    bindings: Vec<(Hotkey, HotkeyAction)>,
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
    let shortcuts = proposal(&bindings);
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
        Ok(b) => assigned(configurable, b.shortcuts()),
        // The user closed the question of the desktop.
        Err(ashpd::Error::Response(e)) => {
            tracing::info!(error = %e, "the desktop assigned no hotkeys");
            assigned(configurable, &[])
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
                if let Some(a) = action(e.shortcut_id()) {
                    let _ = events.try_send(HotkeyEvent::Pressed(a));
                }
            }
            Some(e) = released.next() => {
                if let Some(a) = action(e.shortcut_id()) {
                    let _ = events.try_send(HotkeyEvent::Released(a));
                }
            }
            Some(e) = changed.next() => {
                let _ = events.send(assigned(configurable, e.shortcuts())).await;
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
        bindings: Vec<(Hotkey, HotkeyAction)>,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(HotkeyAction, String)>> {
        self.stop();
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| Error::unsupported("global hotkeys outside of a runtime"))?;
        let (configure, asked) = mpsc::channel(1);
        let task = runtime.spawn(async move {
            if let Err(e) = run(bindings, &events, asked).await {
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
        for a in HotkeyAction::ALL {
            assert_eq!(action(id(a)), Some(a));
        }
        assert_eq!(action("other"), None);
        assert_eq!(proposal(&[]).len(), HotkeyAction::ALL.len());
    }
}
