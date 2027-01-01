//! State of the notification area icon that Slint shows.

/// False when nothing shows the icon, so a hidden window could not be brought back.
pub fn icon_present() -> bool {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        crate::windows::tray::icon_present()
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        crate::linux::tray::icon_present()
    }
    // Slint itself ends the event loop when there is nothing left to show.
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    {
        true
    }
}

/// From the menu of applications, so it has the colours of the skin; `linux::APP_ID`.
#[cfg(target_os = "linux")]
const ICON: &str = "--icon=io.github.aveldev.MedalCraft";

/// Message of the system for a time without a window. Makes no sound.
/// Call it on the thread of the event loop.
pub fn notify(title: &str, text: &str, error: bool) {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    if let Err(e) = crate::windows::tray::notify(title, text, error) {
        tracing::debug!(error = %e, "no notification");
    }
    #[cfg(target_os = "linux")]
    {
        // Optional part of every desktop; without it there is only the sound.
        let mut command = std::process::Command::new("notify-send");
        command
            .args(["--app-name=MedalCraft", "--urgency"])
            .arg(if error { "critical" } else { "normal" })
            .args([ICON, "--", title, text]);
        std::thread::spawn(move || {
            if let Err(e) = command.status() {
                tracing::debug!(error = %e, "no notification");
            }
        });
    }
    #[cfg(not(any(
        target_os = "linux",
        all(target_os = "windows", feature = "windows-native")
    )))]
    let _ = (title, text, error);
}

/// `clicked` runs when the user picks the last message. Only Windows reports it.
pub fn on_notice(clicked: fn()) {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    crate::windows::tray::on_notice(clicked);
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    let _ = clicked;
}

/// Bring a window above the others; Windows allows it only after an action of the user.
#[cfg(windows)]
pub fn bring_to_front(hwnd: isize) {
    #[cfg(feature = "windows-native")]
    crate::windows::tray::bring_to_front(hwnd);
    #[cfg(not(feature = "windows-native"))]
    let _ = hwnd;
}

/// Give a window the logo in these colours and in the sizes of its screen.
#[cfg(windows)]
pub fn sharpen_icon(hwnd: isize, emblem: crate::emblem::Emblem) {
    #[cfg(feature = "windows-native")]
    crate::windows::icon::sharpen(hwnd, emblem);
    #[cfg(not(feature = "windows-native"))]
    let _ = (hwnd, emblem);
}
