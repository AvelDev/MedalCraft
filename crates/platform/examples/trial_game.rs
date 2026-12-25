//! A window that plays the game in `scripts/trial-game.ps1`: one colour, so a recording of
//! anything else is easy to notice. It never takes the focus and closes by itself.
//!   trial_game <seconds>

#[cfg(all(windows, feature = "windows-native"))]
fn main() {
    use windows::Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{CreateSolidBrush, InvalidateRect},
        System::LibraryLoader::GetModuleHandleW,
        UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
            RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WM_DESTROY, WM_TIMER,
            WNDCLASSW, WS_EX_NOACTIVATE, WS_POPUP,
        },
    };
    use windows::core::w;

    const END: usize = 1;
    const FRAME: usize = 2;

    unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: called by the system with its own arguments, on the thread of the window.
        unsafe {
            match (m, w.0) {
                (WM_TIMER, END) | (WM_DESTROY, _) => PostQuitMessage(0),
                (WM_TIMER, FRAME) => {
                    let _ = InvalidateRect(Some(h), None, true);
                }
                _ => return DefWindowProcW(h, m, w, l),
            }
        }
        LRESULT(0)
    }

    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok());
    let seconds: u32 = seconds.unwrap_or(30);
    // SAFETY: the class and its names are static; the window belongs to this thread, which
    // runs its messages until the end.
    unsafe {
        // Otherwise Windows enlarges the window on a scaled screen.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None).expect("own handle").into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("MedalCraftTrialGame"),
            // #20c060
            hbrBackground: CreateSolidBrush(COLORREF(0x0060_c020)),
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("MedalCraftTrialGame"),
            w!("MedalCraft trial game"),
            WS_POPUP,
            60,
            60,
            640,
            480,
            None,
            None,
            Some(instance),
            None,
        )
        .expect("window");
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetTimer(Some(window), END, seconds * 1000, None);
        SetTimer(Some(window), FRAME, 16, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

#[cfg(not(all(windows, feature = "windows-native")))]
fn main() {}
