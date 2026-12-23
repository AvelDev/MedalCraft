//! The icon of a window, taken from the program file in the size the screen needs. Slint
//! gives Windows one picture for every place, and Windows makes the small ones from it.
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        WindowsAndMessaging::{
            HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON,
            SM_CXSMICON, SendMessageW, WM_GETICON, WM_SETICON,
        },
    },
};
use ::windows::core::PCWSTR;
use std::{cell::RefCell, collections::HashMap};

/// Number of the icon in the program file, see `apps/desktop/build.rs`.
const ICON: PCWSTR = PCWSTR(1 as _);

thread_local! {
    /// By size; kept for the life of the program, because windows use them.
    static LOADED: RefCell<HashMap<i32, HICON>> = RefCell::default();
}

fn load(size: i32) -> Option<HICON> {
    LOADED.with_borrow_mut(|loaded| {
        if let Some(icon) = loaded.get(&size) {
            return Some(*icon);
        }
        // SAFETY: a null name means the program itself, whose handle needs no release; the
        // icon is named by a number. The result is owned by `LOADED`, never destroyed.
        let icon = unsafe {
            let program = GetModuleHandleW(None).ok()?;
            LoadImageW(
                Some(program.into()),
                ICON,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
            .ok()?
        };
        let icon = HICON(icon.0);
        loaded.insert(size, icon);
        Some(icon)
    })
}

/// Call it on the thread of the window; does nothing when the icons are already right.
pub fn sharpen(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    for (place, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: plain queries; an invalid window gives 0.
        let size = unsafe { GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd)) };
        if size <= 0 {
            return;
        }
        let Some(icon) = load(size) else { return };
        let place = WPARAM(place as usize);
        // SAFETY: the window belongs to this thread, and the icon lives as long as the program.
        unsafe {
            if SendMessageW(hwnd, WM_GETICON, Some(place), None).0 != icon.0 as isize {
                SendMessageW(hwnd, WM_SETICON, Some(place), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}
