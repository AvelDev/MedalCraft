//! The window of the system in which the user picks who gets some files.
use medalcraft_core::share::ShareWindow;
use std::rc::Rc;

/// `None` where the system has no such window. Nothing is shown yet.
pub fn window() -> Option<Rc<dyn ShareWindow>> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    if crate::windows::share::is_available() {
        return Some(Rc::new(crate::windows::share::ShareSheet::default()));
    }
    None
}
