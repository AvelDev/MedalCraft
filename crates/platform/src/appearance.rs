//! What the user chose about the look of the system. Asking is cheap, so nothing listens.

/// Windows of programs are light; `None` where the system does not say.
pub fn is_light() -> Option<bool> {
    native::is_light()
}

/// The taskbar, or the panel with the icons of programs, is light. It can differ from the
/// windows. Ask outside the event loop: a desktop on Linux may answer late.
pub fn is_panel_light() -> Option<bool> {
    native::is_panel_light()
}

/// The system wants windows to move and fade. Where it does not say, it does.
pub fn animates() -> bool {
    native::animates()
}

/// Country from the settings of the system, two letters.
pub fn country() -> Option<String> {
    native::country().filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// The user works in this window now. Without a way to know, false: only decorations ask.
pub fn is_in_front(window: Option<isize>) -> bool {
    window.is_some_and(native::is_in_front)
}

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::appearance as native;

#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
mod native {
    pub fn is_light() -> Option<bool> {
        None
    }

    pub fn is_panel_light() -> Option<bool> {
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        {
            crate::linux::tray::is_panel_light()
        }
        #[cfg(not(all(target_os = "linux", feature = "linux-native")))]
        {
            None
        }
    }

    pub fn animates() -> bool {
        true
    }

    /// `pl_PL.UTF-8`
    pub fn country() -> Option<String> {
        let names = ["LC_ALL", "LC_TIME", "LANG"].iter();
        let locale = names
            .filter_map(|n| std::env::var(n).ok())
            .find(|v| !v.is_empty())?;
        let country = locale.split_once('_')?.1;
        Some(country.split(['.', '@']).next()?.to_owned())
    }

    pub fn is_in_front(_: isize) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_changes_nothing_and_answers() {
        let _ = (is_light(), animates());
        assert!(country().is_none_or(|c| c.len() == 2));
        assert!(!is_in_front(None));
        assert!(!is_in_front(Some(0)));
    }
}
