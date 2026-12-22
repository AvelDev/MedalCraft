//! State of the notification area icon that Slint shows.

/// False when nothing shows the icon, so a hidden window could not be brought back.
/// Elsewhere than on Windows Slint itself ends the event loop in that case.
pub fn icon_present() -> bool {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        crate::windows::tray::icon_present()
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        true
    }
}

/// Bring a window above the others; Windows allows it only after an action of the user.
#[cfg(windows)]
pub fn bring_to_front(hwnd: isize) {
    #[cfg(feature = "windows-native")]
    crate::windows::tray::bring_to_front(hwnd);
    #[cfg(not(feature = "windows-native"))]
    let _ = hwnd;
}
