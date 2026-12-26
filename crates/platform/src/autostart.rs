//! Start with the user's session. The system keeps the state, so it is always asked.
use std::{io, path::Path};

/// Tells the application to stay in the notification area.
pub const BACKGROUND: &str = "--background";

pub struct Autostart(imp::Entry);

impl Autostart {
    /// `profile` and its settings file name an entry apart from the usual one.
    /// `None` where this system or build cannot do it.
    pub fn new(profile: Option<(&str, &Path)>) -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        imp::Entry::new(&exe, profile).map(Self)
    }

    pub fn enabled(&self) -> bool {
        self.0.enabled()
    }

    pub fn set(&self, on: bool) -> io::Result<()> {
        if on { self.0.enable() } else { self.0.remove() }
    }
}

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::autostart as imp;

#[cfg(all(target_os = "linux", feature = "linux-native"))]
use crate::linux::autostart as imp;

#[cfg(not(any(
    all(target_os = "linux", feature = "linux-native"),
    all(target_os = "windows", feature = "windows-native")
)))]
mod imp {
    use std::{io, path::Path};

    pub enum Entry {}

    impl Entry {
        pub fn new(_exe: &Path, _profile: Option<(&str, &Path)>) -> Option<Self> {
            None
        }
        pub fn enabled(&self) -> bool {
            match *self {}
        }
        pub fn enable(&self) -> io::Result<()> {
            match *self {}
        }
        pub fn remove(&self) -> io::Result<()> {
            match *self {}
        }
    }
}
