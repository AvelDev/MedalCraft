//! A short message above the game. A separate window that never takes the focus or clicks
//! and that screen captures leave out; nothing is loaded into the game.
use crate::emblem::Emblem;
use medalcraft_core::config::OverlayPlace;
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Bad,
    Recording,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub detail: String,
    /// Shown as a key of the keyboard before the detail.
    pub key: Option<String>,
    pub tone: Tone,
    pub place: OverlayPlace,
    pub logo: Emblem,
    /// Instead of the logo.
    pub picture: Option<PathBuf>,
    pub shown: Duration,
}

/// Left, top, right and bottom edge in pixels.
pub type Area = (i32, i32, i32, i32);

/// Top left corner of a window of this size.
pub fn position(place: OverlayPlace, area: Area, size: (i32, i32), margin: i32) -> (i32, i32) {
    use OverlayPlace as P;
    let (left, top, right, bottom) = area;
    let x = match place {
        P::TopLeft | P::BottomLeft => left + margin,
        P::Top | P::Bottom => left + (right - left - size.0) / 2,
        P::TopRight | P::BottomRight => right - margin - size.0,
    };
    let y = match place {
        P::TopLeft | P::Top | P::TopRight => top + margin,
        P::BottomLeft | P::Bottom | P::BottomRight => bottom - margin - size.1,
    };
    (x, y)
}

/// Whether this build can show the message. Windows leaves it out of the recordings; on Linux
/// only KDE Plasma can, see docs/linux-compatibility.md.
pub const SUPPORTED: bool = cfg!(any(
    all(target_os = "windows", feature = "windows-native"),
    all(target_os = "linux", feature = "linux-native")
));

#[cfg(all(target_os = "linux", feature = "linux-native"))]
pub use crate::linux::overlay::Overlay;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
pub use crate::windows::overlay::Overlay;

#[cfg(not(any(
    all(target_os = "windows", feature = "windows-native"),
    all(target_os = "linux", feature = "linux-native")
)))]
pub struct Overlay(());

#[cfg(not(any(
    all(target_os = "windows", feature = "windows-native"),
    all(target_os = "linux", feature = "linux-native")
)))]
impl Overlay {
    pub fn start() -> medalcraft_core::Result<Self> {
        Err(medalcraft_core::Error::unsupported("the overlay"))
    }
    pub fn show(&self, _: Message) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_monitor_of_the_game() {
        use OverlayPlace as P;
        // The second monitor, left of the main one.
        let area = (-1920, 0, 0, 1080);
        let at = |place| position(place, area, (300, 40), 24);
        assert_eq!(at(P::TopLeft), (-1896, 24));
        assert_eq!(at(P::Top), (-1110, 24));
        assert_eq!(at(P::TopRight), (-324, 24));
        assert_eq!(at(P::BottomLeft), (-1896, 1016));
        assert_eq!(at(P::Bottom), (-1110, 1016));
        assert_eq!(at(P::BottomRight), (-324, 1016));
    }
}
