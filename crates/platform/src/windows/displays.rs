use crate::displays::DisplayInfo;
use ::windows::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW,
        GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    },
};
use ::windows::core::{BOOL, PCWSTR};

const MONITORINFOF_PRIMARY: u32 = 1;

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the address of the Vec passed by `list` below, which outlives
    // EnumDisplayMonitors; the callback runs synchronously on the same thread.
    let out = unsafe { &mut *(data.0 as *mut Vec<DisplayInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a properly sized MONITORINFOEXW with cbSize set, as required.
    let ok = unsafe { GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) };
    if ok.as_bool() {
        let r = info.monitorInfo.rcMonitor;
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        // Monitor rectangles are DPI-virtualised for unaware processes; the current
        // display mode reports physical pixels, which is what capture produces.
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: szDevice is NUL-terminated by GetMonitorInfoW; `mode` is sized correctly.
        let physical = unsafe {
            EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
        }
        .as_bool()
        .then_some((mode.dmPelsWidth, mode.dmPelsHeight))
        .filter(|(w, h)| *w > 0 && *h > 0);
        let (width, height) = physical.unwrap_or((
            (r.right - r.left).max(0) as u32,
            (r.bottom - r.top).max(0) as u32,
        ));
        out.push(DisplayInfo {
            index: out.len() as u32,
            name: String::from_utf16_lossy(&info.szDevice[..len]),
            x: r.left,
            y: r.top,
            width,
            height,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    BOOL(1)
}

pub fn list() -> Vec<DisplayInfo> {
    let mut out: Vec<DisplayInfo> = Vec::new();
    // SAFETY: the callback only dereferences `out` during this synchronous call.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut out as *mut Vec<DisplayInfo> as isize),
        );
    }
    out
}
