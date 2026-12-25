//! A window with a clock that a recording can be read back from: 16 stripes, white for a set
//! bit of the milliseconds since the start of the system. Two of them show how far two
//! recorded pictures are from each other. It never takes the focus and closes by itself.
//!   trial_clock <seconds> <x> <y> [top]
//! `top` keeps it above other windows, for a recording of its monitor.

#[cfg(all(windows, feature = "windows-native"))]
fn main() {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{BLACK_BRUSH, FillRect, GetDC, GetStockObject, HBRUSH, ReleaseDC, WHITE_BRUSH},
        },
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64},
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
            RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOPMOST, WS_POPUP,
        },
    };
    use windows::core::w;

    const SIZE: (i32, i32) = (640, 480);
    const BITS: i32 = 16;

    unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: called by the system with its own arguments, on the thread of the window.
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    let mut args = std::env::args()
        .skip(1)
        .map_while(|a| a.parse::<i32>().ok());
    let seconds = args.next().unwrap_or(30);
    let (x, y) = (args.next().unwrap_or(60), args.next().unwrap_or(60));
    let top = std::env::args().nth(4).is_some();
    let above = if top {
        WS_EX_TOPMOST
    } else {
        Default::default()
    };
    // SAFETY: the class and its names are static; the window and its device context belong
    // to this thread.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None).expect("own handle").into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("MedalCraftTrialClock"),
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | above,
            w!("MedalCraftTrialClock"),
            w!("MedalCraft trial clock"),
            WS_POPUP,
            x,
            y,
            SIZE.0,
            SIZE.1,
            None,
            None,
            Some(instance),
            None,
        )
        .expect("window");
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let brush =
            |white: bool| HBRUSH(GetStockObject(if white { WHITE_BRUSH } else { BLACK_BRUSH }).0);
        let mut frequency = 0;
        let _ = QueryPerformanceFrequency(&mut frequency);
        let end = GetTickCount64() + seconds as u64 * 1000;
        while GetTickCount64() < end {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            let mut ticks = 0;
            let _ = QueryPerformanceCounter(&mut ticks);
            let ms = i128::from(ticks) * 1000 / i128::from(frequency.max(1));
            let dc = GetDC(Some(window));
            for bit in 0..BITS {
                let width = SIZE.0 / BITS;
                let stripe = RECT {
                    left: bit * width,
                    top: 0,
                    right: (bit + 1) * width,
                    bottom: SIZE.1,
                };
                FillRect(dc, &stripe, brush(ms >> bit & 1 == 1));
            }
            ReleaseDC(Some(window), dc);
            if DwmFlush().is_err() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}

#[cfg(not(all(windows, feature = "windows-native")))]
fn main() {}
