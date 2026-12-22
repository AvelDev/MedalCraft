//! The icon made by Slint. Slint ignores a failed registration, so the taskbar is asked.
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{
            DefSubclassProc, NIF_INFO, NIIF_ERROR, NIIF_INFO, NIIF_NOSOUND,
            NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
            NOTIFYICONIDENTIFIER, SetWindowSubclass, Shell_NotifyIconGetRect, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            FindWindowExW, GetWindowThreadProcessId, SetForegroundWindow, WM_APP,
        },
    },
};
use ::windows::core::{PCWSTR, w};
use std::{io, sync::OnceLock};

/// Hidden window and icon number used by Slint's `system_tray/windows.rs`.
const CLASS: PCWSTR = w!("SlintSystemTrayWindow");
const ICON: u32 = 1;
const ICON_MESSAGE: u32 = WM_APP + 1;

static CLICKED: OnceLock<fn()> = OnceLock::new();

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

/// Copies with a NUL at the end; a cut never leaves half of a character.
fn fill(target: &mut [u16], text: &str) {
    let room = target.len() - 1;
    let mut at = 0;
    for c in text.chars() {
        if at + c.len_utf16() > room {
            break;
        }
        at += c.encode_utf16(&mut target[at..]).len();
    }
    target[at] = 0;
}

pub fn notify(title: &str, text: &str, error: bool) -> io::Result<()> {
    let hwnd = owner().ok_or_else(|| io::Error::other("no icon"))?;
    watch_clicks(hwnd);
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_NOSOUND
            | NIIF_RESPECT_QUIET_TIME
            | if error { NIIF_ERROR } else { NIIF_INFO },
        ..Default::default()
    };
    let (mut info, mut info_title) = ([0; 256], [0; 64]);
    fill(&mut info, text);
    fill(&mut info_title, title);
    data.szInfo = info;
    data.szInfoTitle = info_title;
    // SAFETY: `data` is fully initialized and outlives the call.
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
        return Err(io::Error::other("the taskbar refused the message"));
    }
    Ok(())
}

pub fn on_notice(clicked: fn()) {
    let _ = CLICKED.set(clicked);
}

/// Slint does not pass clicks on messages on, so its window procedure is extended. Its
/// window appears only with the event loop; adding the same procedure again changes nothing.
fn watch_clicks(hwnd: HWND) {
    // SAFETY: the window belongs to this thread and the procedure is a static function
    // that passes everything on.
    if !unsafe { SetWindowSubclass(hwnd, Some(procedure), 1, 0) }.as_bool() {
        tracing::debug!("clicks on notifications are not available");
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == ICON_MESSAGE
        && (lparam.0 as u32 & 0xffff) == NIN_BALLOONUSERCLICK
        && let Some(clicked) = CLICKED.get()
    {
        clicked();
    }
    // SAFETY: called with the arguments that the system gave.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_messages_are_cut_between_characters() {
        let mut out = [7u16; 5];
        fill(&mut out, "abc🎮");
        assert_eq!(out, [97, 98, 99, 0, 7]);
        fill(&mut out, "żółć i więcej");
        assert_eq!(String::from_utf16_lossy(&out[..4]), "żółć");
        assert_eq!(out[4], 0);
    }
}
