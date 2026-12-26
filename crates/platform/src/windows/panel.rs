//! See `crate::panel`.
use super::overlay;
use ::windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow},
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, HWND_TOPMOST, IsWindow, SW_HIDE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongW, SetWindowPos, ShowWindow,
        WDA_EXCLUDEFROMCAPTURE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    },
};
use medalcraft_core::{Error, Result, video::Area};

pub use overlay::moves;

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

pub fn front() -> isize {
    // SAFETY: no preconditions; the handle may be null.
    unsafe { GetForegroundWindow() }.0 as isize
}

pub fn area(window: isize) -> Option<Area> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a window that is gone gives the main monitor; `info` is live with its size set.
    let known = unsafe {
        let monitor = MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info).as_bool()
    };
    let m = info.rcMonitor;
    known.then(|| Area {
        x: m.left,
        y: m.top,
        width: (m.right - m.left).max(0) as u32,
        height: (m.bottom - m.top).max(0) as u32,
    })
}

pub fn focus(window: isize) {
    // SAFETY: a window that is gone only makes the calls fail.
    unsafe {
        if IsWindow(Some(hwnd(window))).as_bool() {
            let _ = SetForegroundWindow(hwnd(window));
        }
    }
}

pub fn dress(window: isize, area: Option<Area>) -> Result<()> {
    prepare(window)?;
    let (at, size) = area.map_or(((0, 0), (0, 0)), |a| {
        ((a.x, a.y), (a.width as i32, a.height as i32))
    });
    let mut flags = SWP_SHOWWINDOW | SWP_FRAMECHANGED;
    if area.is_none() {
        flags |= SWP_NOMOVE | SWP_NOSIZE;
    }
    let window = hwnd(window);
    // SAFETY: the window belongs to this thread; a stale handle only makes the calls fail.
    unsafe {
        SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            at.0,
            at.1,
            size.0,
            size.1,
            flags,
        )
        .map_err(|e| Error::backend(format!("the panel has no place: {e}")))?;
        // Allowed right after the hotkey; otherwise the first click brings the keyboard.
        if !SetForegroundWindow(window).as_bool() {
            tracing::debug!("the panel did not get the keyboard");
        }
    }
    Ok(())
}

/// Leaves the window hidden: the taskbar looks at the style only when a window appears.
fn prepare(window: isize) -> Result<()> {
    if !overlay::can_be_left_out() {
        return Err(Error::unsupported("a window left out of recordings"));
    }
    let window = hwnd(window);
    // SAFETY: as in `dress`.
    unsafe {
        SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)
            .map_err(|e| Error::backend(format!("the panel would be recorded: {e}")))?;
        let _ = ShowWindow(window, SW_HIDE);
        let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let style = (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
        SetWindowLongW(window, GWL_EXSTYLE, style as i32);
        let quiet = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, quiet);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowDisplayAffinity, IsWindowVisible, WS_EX_TOPMOST,
        WS_POPUP,
    };
    use ::windows::core::w;

    /// The window of this test never appears.
    #[test]
    fn a_dressed_window_is_on_top_and_left_out() {
        if !overlay::can_be_left_out() {
            return;
        }
        // SAFETY: a window of a system class, made, asked and destroyed on this thread.
        unsafe {
            let window = CreateWindowExW(
                WS_EX_APPWINDOW,
                w!("Static"),
                w!("test"),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            prepare(window.0 as isize).unwrap();
            let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            let mut affinity = 0;
            GetWindowDisplayAffinity(window, &mut affinity).unwrap();
            assert!(!IsWindowVisible(window).as_bool());
            DestroyWindow(window).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            assert_eq!(style & WS_EX_APPWINDOW.0, 0);
            let wanted = WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
            assert_eq!(style & wanted, wanted);
        }
        assert!(area(0).is_some_and(|a| a.width > 0 && a.height > 0));
        focus(0);
    }
}
