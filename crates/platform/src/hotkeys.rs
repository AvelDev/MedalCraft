//! Global hotkeys. Windows uses RegisterHotKey on a dedicated message-loop thread;
//! other platforms currently report Unsupported (the UI and CLI still save clips).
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
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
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
