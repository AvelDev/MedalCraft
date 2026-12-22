//! The icon made by Slint. Slint ignores a failed registration, so the taskbar is asked.
use ::windows::Win32::{
    Foundation::HWND,
    UI::{
        Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect},
        WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, SetForegroundWindow},
    },
};
use ::windows::core::{PCWSTR, w};

/// Hidden window and icon number used by Slint's `system_tray/windows.rs`.
const CLASS: PCWSTR = w!("SlintSystemTrayWindow");
const ICON: u32 = 1;

fn owner() -> Option<HWND> {
    let mut last = None;
    loop {
        // SAFETY: the class name is a static, NUL-terminated string; `last` is a window
        // found before, and a destroyed one only makes the call fail.
        let hwnd = unsafe { FindWindowExW(None, last, CLASS, PCWSTR::null()) }.ok()?;
        let mut pid = 0u32;
        // SAFETY: `pid` is a valid, writable u32 for the duration of the call.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == std::process::id() {
            return Some(hwnd);
        }
        last = Some(hwnd);
    }
}

pub fn icon_present() -> bool {
    let Some(hwnd) = owner() else { return false };
    let icon = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: ICON,
        ..Default::default()
    };
    // SAFETY: `icon` is fully initialized and outlives the call.
    unsafe { Shell_NotifyIconGetRect(&icon) }.is_ok()
}

pub fn bring_to_front(hwnd: isize) {
    // SAFETY: an invalid window handle only makes the call fail.
    let _ = unsafe { SetForegroundWindow(HWND(hwnd as *mut _)) };
}
