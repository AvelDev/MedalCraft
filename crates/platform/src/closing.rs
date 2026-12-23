//! Lets the installer end the running application before it replaces the file, as if the
//! user picked "Zakończ". Copies of the program in other folders are left alone.
use std::{io, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    NothingRan,
    /// It ended by itself, so it finished writing.
    Ended,
    StillRuns,
}

/// `quit` runs once, on another thread, when somebody calls `close_others`.
pub fn listen(quit: impl FnOnce() + Send + 'static) {
    if let Err(e) = imp::listen(Box::new(quit)) {
        tracing::warn!(error = %e, "the installer will not be able to end the application");
    }
}

/// Ask every running copy of this program file to end and wait for that.
pub fn close_others(patience: Duration) -> io::Result<Closed> {
    imp::close_others(patience)
}

pub(crate) type Quit = Box<dyn FnOnce() + Send>;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::closing as imp;

#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
mod imp {
    use super::{Closed, Quit};
    use std::{io, time::Duration};

    pub fn listen(_quit: Quit) -> io::Result<()> {
        Ok(())
    }

    /// Package managers replace files of running programs there.
    pub fn close_others(_patience: Duration) -> io::Result<Closed> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
