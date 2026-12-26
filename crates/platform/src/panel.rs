//! What the window of the quick settings needs from the system: the monitor of the game, a
//! place above it and outside of recordings, and the way back to the game.
//!
//! The window itself is an ordinary one, made by the application. Nothing is loaded into the
//! game. Where a system has nothing of its own here, the window works without it: it is
//! transparent and above the others as far as the desktop allows.
//!
//! For Linux: `dress` gets no window there yet. A layer surface under Wayland would replace
//! the window, so the place for it is `see_through` and the code that makes the window in
//! `gui/panel.rs`; X11 already does everything through the window manager.
use medalcraft_core::{Result, video::Area};

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::panel as imp;

#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
mod imp {
    use super::{Area, Result};
    pub fn front() -> isize {
        0
    }
    pub fn area(_: isize) -> Option<Area> {
        None
    }
    pub fn focus(_: isize) {}
    pub fn dress(_: isize, _: Option<Area>) -> Result<()> {
        Ok(())
    }
    pub fn moves() -> bool {
        true
    }
}

/// The game: what was in front when the player asked for the panel.
#[derive(Clone, Copy, Debug)]
pub struct Behind {
    window: isize,
    /// Its monitor; `None` leaves the place to the window manager.
    pub area: Option<Area>,
}

impl Behind {
    pub fn now() -> Self {
        let window = imp::front();
        let area = imp::area(window);
        Self { window, area }
    }

    /// Gives the keyboard back. Window managers of Linux do it by themselves.
    pub fn focus(&self) {
        imp::focus(self.window);
    }
}

/// Above everything, off the taskbar and out of recordings, with the keyboard.
/// Fails where recordings would show the window.
pub fn dress(window: isize, area: Option<Area>) -> Result<()> {
    imp::dress(window, area)
}

/// `None` where the system does not say.
pub fn is_front(window: isize) -> Option<bool> {
    let front = imp::front();
    (cfg!(windows) && window != 0).then_some(front == window)
}

/// Whether what is behind a transparent window can be seen. Windows drawn without the
/// graphics card are always opaque under Wayland.
pub fn see_through() -> bool {
    !medalcraft_core::session::is_wayland()
}

/// People can switch the movements of the system off.
pub fn moves() -> bool {
    imp::moves()
}
