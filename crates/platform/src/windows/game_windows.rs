//! Top-level windows that can be the picture of a game.
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowPlacement,
        GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WINDOWPLACEMENT,
        WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    },
};
use ::windows::core::BOOL;
use medalcraft_core::detection::GameWindow;

/// Splash screens, tray helpers and tooltips are smaller than this.
const MIN_SIDE: i32 = 200;

#[derive(Clone, Copy, Debug)]
pub struct TopWindow {
    pub pid: u32,
    pub window: GameWindow,
    pub area: u64,
    /// Covers a whole monitor and has no title bar: full screen or a window without borders.
    pub whole_screen: bool,
}

fn covers_monitor(hwnd: HWND, rect: &RECT) -> bool {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: reads the state of the window and writes to the live structure with its size set.
    unsafe {
        // A maximized window with a hidden taskbar has the same size, but keeps its title.
        if GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}

fn describe(hwnd: HWND) -> Option<TopWindow> {
    let mut pid = 0u32;
    let mut rect = RECT::default();
    // SAFETY: the calls only read window state and write to the live locals passed here; a
    // stale handle makes them fail, which is handled.
    let (minimized, passive) = unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if !IsWindowVisible(hwnd).as_bool() || style & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let minimized = IsIconic(hwnd).as_bool();
        if minimized {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            GetWindowPlacement(hwnd, &mut placement).ok()?;
            rect = placement.rcNormalPosition;
        } else {
            GetWindowRect(hwnd, &mut rect).ok()?;
        }
        // A layer above other programs, which lets the clicks through.
        let passive = style & (WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0;
        (minimized, passive)
    };
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    // The capture takes the inside of the window. A minimized one has none.
    let mut inside = RECT::default();
    // SAFETY: as above.
    let known = !minimized && unsafe { GetClientRect(hwnd, &mut inside) }.is_ok();
    let size = u16::try_from(inside.right)
        .ok()
        .zip(u16::try_from(inside.bottom).ok())
        .filter(|(w, h)| known && *w > 0 && *h > 0);
    (pid != 0 && w >= MIN_SIDE && h >= MIN_SIDE).then(|| TopWindow {
        pid,
        window: GameWindow {
            handle: hwnd.0 as usize as u64,
            minimized,
            size,
        },
        area: w as u64 * h as u64,
        whole_screen: !minimized && !passive && covers_monitor(hwnd, &rect),
    })
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the address of the Vec passed by `list` below, which outlives
    // EnumWindows; the callback runs synchronously on the same thread.
    let out = unsafe { &mut *(data.0 as *mut Vec<TopWindow>) };
    out.extend(describe(hwnd));
    BOOL(1)
}

/// The monitor that the window covers from edge to edge, by its handle.
pub fn filled_monitor(window: u64) -> Option<u64> {
    let hwnd = HWND(window as usize as *mut _);
    let mut rect = RECT::default();
    // SAFETY: a stale handle makes the call fail; `rect` is live.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    covers_monitor(hwnd, &rect).then(|| {
        // SAFETY: only reads the state of the window.
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        monitor.0 as usize as u64
    })
}

pub fn list() -> Vec<TopWindow> {
    let mut out: Vec<TopWindow> = Vec::new();
    // SAFETY: the callback only dereferences `out` during this synchronous call.
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(&mut out as *mut Vec<TopWindow> as isize),
        );
    }
    out
}
