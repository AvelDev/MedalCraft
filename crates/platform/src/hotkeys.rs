//! Global hotkeys: RegisterHotKey on Windows, XGrabKey on X11 and the portal of the desktop
//! on Wayland. Without them the user can bind the commands of the application to keys.
use medalcraft_core::hotkey::{HotkeyService, Key};

/// Win32 virtual-key code for a key.
pub fn virtual_key(key: Key) -> u32 {
    match key {
        Key::F(n) => 0x70 + u32::from(n) - 1,
        Key::Letter(c) | Key::Digit(c) => c.to_ascii_uppercase() as u32,
        Key::PrintScreen => 0x2C,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Home => 0x24,
        Key::End => 0x23,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::Pause => 0x13,
        Key::ScrollLock => 0x91,
        Key::Space => 0x20,
    }
}

/// Best hotkey backend for this build.
pub fn default_hotkeys() -> Box<dyn HotkeyService> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        Box::new(crate::windows::hotkeys::WindowsHotkeys::default())
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        if medalcraft_core::session::is_wayland() {
            Box::new(crate::linux::shortcuts::PortalHotkeys::default())
        } else {
            Box::new(crate::linux::keys::X11Hotkeys::default())
        }
    }
    #[cfg(not(any(
        all(target_os = "windows", feature = "windows-native"),
        all(target_os = "linux", feature = "linux-native")
    )))]
    {
        Box::new(medalcraft_core::hotkey::NoHotkeys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_virtual_keys() {
        assert_eq!(virtual_key(Key::F(1)), 0x70);
        assert_eq!(virtual_key(Key::F(8)), 0x77);
        assert_eq!(virtual_key(Key::F(24)), 0x87);
        assert_eq!(virtual_key(Key::Letter('s')), 0x53);
        assert_eq!(virtual_key(Key::Digit('7')), 0x37);
    }
}
