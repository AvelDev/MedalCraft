//! Top-level windows that can be the picture of a game.
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowPlacement, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, WINDOWPLACEMENT, WS_EX_TOOLWINDOW,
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
}

fn describe(hwnd: HWND) -> Option<TopWindow> {
    let mut pid = 0u32;
    let mut rect = RECT::default();
    // SAFETY: the calls only read window state and write to the live locals passed here; a
    // stale handle makes them fail, which is handled.
    let minimized = unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        {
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
        minimized
    };
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    (pid != 0 && w >= MIN_SIDE && h >= MIN_SIDE).then(|| TopWindow {
        pid,
        window: GameWindow {
            handle: hwnd.0 as usize as u64,
            minimized,
            size: None,
        },
        area: w as u64 * h as u64,
    })
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the address of the Vec passed by `list` below, which outlives
    // EnumWindows; the callback runs synchronously on the same thread.
    let out = unsafe { &mut *(data.0 as *mut Vec<TopWindow>) };
    out.extend(describe(hwnd));
    BOOL(1)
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
