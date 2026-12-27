//! Handing files to another program through a window of the system.
use crate::Result;
use std::path::PathBuf;

/// Only on the thread of the windows.
pub trait ShareWindow {
    /// Opens it next to `window`, the native handle of ours, and returns at once. The files stay
    /// where they are and are only read. `title` is for people.
    fn show(&self, window: isize, title: &str, files: &[PathBuf]) -> Result<()>;
}
