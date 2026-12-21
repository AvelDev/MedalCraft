//! OS integration. Backend loops own native objects; communicate via bounded channels.
#[cfg(target_os = "linux")]
pub mod linux;
pub mod stub;
#[cfg(target_os = "windows")]
pub mod windows;
