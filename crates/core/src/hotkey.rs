//! Global hotkey contract. Parsing is platform-independent; registration is an adapter.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows / Super key.
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// F1..=F24
    F(u8),
    /// 'A'..='Z'
    Letter(char),
    /// '0'..='9'
    Digit(char),
    PrintScreen,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Pause,
    ScrollLock,
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Hotkey {
    /// Parse chords like `F8`, `Alt+F10`, `Ctrl+Shift+S` (case-insensitive, `+` separated).
    pub fn parse(text: &str) -> Result<Self> {
        let mut modifiers = Modifiers::default();
        let mut key = None;
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty()) {
            return Err(Error::config(format!("invalid hotkey \"{text}\"")));
        }
        for part in parts {
            let lower = part.to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "win" | "super" | "meta" | "cmd" => modifiers.meta = true,
                _ => {
                    if key.is_some() {
                        return Err(Error::config(format!(
                            "hotkey \"{text}\" has more than one key"
                        )));
                    }
                    key = Some(parse_key(&lower).ok_or_else(|| {
                        Error::config(format!("unknown key \"{part}\" in hotkey \"{text}\""))
                    })?);
                }
            }
        }
        let key = key.ok_or_else(|| Error::config(format!("hotkey \"{text}\" has no key")))?;
        let plain = modifiers == Modifiers::default();
        if plain && matches!(key, Key::Letter(_) | Key::Digit(_) | Key::Space) {
            return Err(Error::config(format!(
                "hotkey \"{text}\" would block normal typing; add a modifier"
            )));
        }
        Ok(Self { modifiers, key })
    }
}

fn parse_key(lower: &str) -> Option<Key> {
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then_some(Key::F(n));
    }
    let mut chars = lower.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return Some(Key::Letter(c.to_ascii_uppercase()));
        }
        if c.is_ascii_digit() {
            return Some(Key::Digit(c));
        }
    }
    Some(match lower {
        "printscreen" | "prtsc" | "print" => Key::PrintScreen,
        "insert" | "ins" => Key::Insert,
        "delete" | "del" => Key::Delete,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "pause" => Key::Pause,
        "scrolllock" => Key::ScrollLock,
        "space" => Key::Space,
        _ => return None,
    })
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.modifiers;
        for (on, name) in [
            (m.ctrl, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
            (m.meta, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::F(n) => write!(f, "F{n}"),
            Key::Letter(c) | Key::Digit(c) => write!(f, "{c}"),
            other => write!(f, "{other:?}"),
        }
    }
}

/// The settings name the actions like `save-clip`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HotkeyAction {
    SaveClip,
    /// Start or finish a long recording.
    ToggleRecording,
    TakeScreenshot,
    /// Mark this moment of the long recording.
    AddMark,
    /// A clip without the second picture.
    SaveGame,
    /// A clip of the second picture alone.
    SaveSecond,
    /// Show or close the quick settings above the game.
    Overlay,
    /// Start or end the live stream.
    ToggleLive,
}

impl HotkeyAction {
    pub const ALL: [Self; 8] = [
        Self::SaveClip,
        Self::ToggleRecording,
        Self::TakeScreenshot,
        Self::AddMark,
        Self::SaveGame,
        Self::SaveSecond,
        Self::Overlay,
        Self::ToggleLive,
    ];

    /// The actions that save the last moments, so they can have a length of their own.
    pub fn saves_moments(self) -> bool {
        matches!(self, Self::SaveClip | Self::SaveGame | Self::SaveSecond)
    }
}

/// What a hotkey does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub action: HotkeyAction,
    /// How much of the last moments it saves; `None` = `clips.clip_seconds`.
    pub seconds: Option<u32>,
}

impl From<HotkeyAction> for Shortcut {
    fn from(action: HotkeyAction) -> Self {
        let seconds = None;
        Self { action, seconds }
    }
}

/// The same keys may do one thing when they are tapped and another one when they are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    /// `None` only where the desktop decides about the keys: it may still give it some.
    pub keys: Option<Hotkey>,
    pub tap: Option<Shortcut>,
    pub held: Option<Shortcut>,
}

impl Chord {
    /// The first of the two, for names and messages.
    pub fn first(&self) -> Option<Shortcut> {
        self.tap.or(self.held)
    }

    /// Only the release or the time tells which of the two it is.
    pub fn is_both(&self) -> bool {
        self.tap.is_some() && self.held.is_some()
    }
}

/// Who decides which keys do what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HotkeyOwner {
    /// The settings of the application.
    #[default]
    Application,
    /// The desktop shows the user a question about the keys; none works before the answer.
    Asked,
    /// The desktop, which took the settings only as a proposal (Wayland).
    Desktop {
        /// It can show a window where the user changes them.
        configurable: bool,
    },
    /// The user, who may bind the commands of the application to keys of the desktop.
    Nobody,
}

/// A `usize` is a place in the list given to `HotkeyService::start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    /// The keys went down.
    Pressed(usize),
    /// The keys are up again; every adapter tells it, because some have to be held.
    Released(usize),
    /// The desktop waits for the user.
    Asking,
    /// The desktop chose the keys, now or later. One that is missing has none.
    Assigned {
        configurable: bool,
        keys: Vec<(usize, String)>,
    },
    /// Found out after the start: this desktop has no global hotkeys.
    Unavailable(String),
}

/// Registers global hotkeys and forwards presses. Implementations own their OS thread.
pub trait HotkeyService: Send {
    /// Every chord comes once. Returns those that could not be registered; the others work.
    fn start(
        &mut self,
        chords: Vec<Chord>,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(usize, String)>>;
    fn stop(&mut self);
    /// The keys work only after `HotkeyEvent::Assigned`.
    fn asks_the_desktop(&self) -> bool {
        false
    }
    /// Open the window of the desktop where the user changes the keys.
    fn configure(&mut self) {}
}

/// Used where global hotkeys are unavailable (e.g. Wayland without portal support).
#[derive(Default)]
pub struct NoHotkeys;

impl HotkeyService for NoHotkeys {
    fn start(
        &mut self,
        _: Vec<Chord>,
        _: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(usize, String)>> {
        Err(Error::unsupported("global hotkeys on this platform"))
    }
    fn stop(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_chords() {
        assert_eq!(
            Hotkey::parse("F8").unwrap(),
            Hotkey {
                modifiers: Modifiers::default(),
                key: Key::F(8)
            }
        );
        let h = Hotkey::parse("ctrl + Shift+s").unwrap();
        assert!(h.modifiers.ctrl && h.modifiers.shift && !h.modifiers.alt);
        assert_eq!(h.key, Key::Letter('S'));
        assert_eq!(h.to_string(), "Ctrl+Shift+S");
        assert_eq!(Hotkey::parse("Alt+F10").unwrap().to_string(), "Alt+F10");
    }

    #[test]
    fn rejects_bad_chords() {
        for bad in ["", "Ctrl+", "F25", "Ctrl+A+B", "Shift", "A", "Ctrl+Nope"] {
            assert!(Hotkey::parse(bad).is_err(), "{bad} should fail");
        }
    }
}
