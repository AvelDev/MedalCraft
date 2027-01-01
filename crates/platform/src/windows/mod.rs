//! Windows adapters. Native objects live on the threads that created them; the rest of
//! the program only sees channels and plain data.
pub mod appearance;
pub mod autostart;
mod card;
pub mod closing;
pub mod displays;
pub mod drag;
pub mod game_windows;
pub mod gpu;
pub mod hotkeys;
pub mod icon;
pub mod instance;
pub mod overlay;
pub mod panel;
pub mod processes;
mod programs;
pub mod share;
pub mod shortcut;
pub mod stores;
pub mod studio;
pub mod system;
pub mod tray;
mod voice;
pub mod wasapi;

use ::windows::Win32::{
    System::{
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    },
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
};
use ::windows::core::{HSTRING, w};
use std::time::{Duration, Instant};

/// PID owning the foreground window, if any.
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: GetForegroundWindow has no preconditions and returns a possibly-null handle.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid, writable u32 for the duration of the call; a stale HWND
    // only makes the call return 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// Current QueryPerformanceCounter value in 100 ns units (the unit WASAPI reports).
pub fn qpc_100ns() -> Option<u64> {
    let (mut counter, mut frequency) = (0i64, 0i64);
    // SAFETY: both pointers reference live stack variables; the calls only write to them.
    unsafe {
        QueryPerformanceCounter(&mut counter).ok()?;
        QueryPerformanceFrequency(&mut frequency).ok()?;
    }
    if frequency <= 0 || counter < 0 {
        return None;
    }
    Some((counter as u128 * 10_000_000 / frequency as u128) as u64)
}

/// Maps WASAPI QPC timestamps onto `Instant`s by sampling both clocks once.
#[derive(Clone, Copy, Debug)]
pub struct QpcMapper {
    instant: Instant,
    qpc_100ns: u64,
}

impl QpcMapper {
    pub fn new() -> Option<Self> {
        let instant = Instant::now();
        Some(Self {
            instant,
            qpc_100ns: qpc_100ns()?,
        })
    }

    pub fn to_instant(&self, qpc_100ns: u64) -> Instant {
        if qpc_100ns >= self.qpc_100ns {
            self.instant + Duration::from_nanos((qpc_100ns - self.qpc_100ns) * 100)
        } else {
            self.instant
                .checked_sub(Duration::from_nanos((self.qpc_100ns - qpc_100ns) * 100))
                .unwrap_or(self.instant)
        }
    }
}

/// Set to a build number such as 19045 to take the ways of that Windows on a newer one.
const ENV_BUILD: &str = "MEDALCRAFT_TEST_WINDOWS_BUILD";

/// Windows build number (e.g. 22631).
pub fn build_number() -> Option<u32> {
    if let Some(forced) = std::env::var(ENV_BUILD).ok().and_then(|b| b.parse().ok()) {
        return Some(forced);
    }
    registry_text("CurrentBuildNumber")?.parse().ok()
}

/// A text about this Windows.
fn registry_text(name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut buffer = [0u16; 32];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer`/`size` describe a writable buffer of `size` bytes that outlives the
    // call; the key and value names are NUL-terminated wide strings.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.is_err() {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_build_number_and_qpc() {
        assert!(build_number().unwrap_or(0) > 10_000);
        let mapper = QpcMapper::new().unwrap();
        let later = qpc_100ns().unwrap();
        let mapped = mapper.to_instant(later);
        assert!(mapped.duration_since(mapper.instant) < Duration::from_secs(1));
    }
}
