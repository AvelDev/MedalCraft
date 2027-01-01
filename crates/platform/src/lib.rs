//! OS integration. Backend loops own native objects; communicate via bounded channels.
pub mod appearance;
pub mod autostart;
pub mod catalog;
pub mod closing;
pub mod detection;
pub mod displays;
pub mod emblem;
pub mod hotkeys;
pub mod icons;
pub mod instance;
#[cfg(all(target_os = "linux", feature = "linux-native"))]
pub mod linux;
pub mod overlay;
pub mod panel;
pub mod pictures;
mod processes;
pub mod programs;
pub mod screens;
pub mod share;
pub mod stores;
pub mod system;
pub mod traces;
pub mod tray;
#[cfg(all(target_os = "windows", feature = "windows-native"))]
pub mod windows;
