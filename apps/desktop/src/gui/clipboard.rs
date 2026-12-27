//! Copying under Wayland, from the window that has the keyboard. Where it is not possible the
//! usual way through `arboard` is tried, which Flatpak does not let through.
use super::Gui;
#[cfg(all(target_os = "linux", feature = "linux-native"))]
use medalcraft_platform::linux::clipboard as imp;
use std::path::PathBuf;

/// `None` while no window was there to copy from.
#[cfg(all(target_os = "linux", feature = "linux-native"))]
#[derive(Default)]
pub struct Shared(Option<imp::Clipboard>);

#[cfg_attr(
    not(all(target_os = "linux", feature = "linux-native")),
    allow(dead_code)
)]
pub enum What<'a> {
    Text(&'a str),
    Png(Vec<u8>),
    Files(&'a [PathBuf]),
}

impl Gui {
    /// Only under Wayland.
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    pub(super) fn window_clipboard(&mut self) -> Option<&imp::Clipboard> {
        use super::ComponentHandle;
        use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
        // The person at the computer keeps the clipboard, see `clipboard`.
        if std::env::var_os("MEDALCRAFT_TEST_CLIPBOARD").is_some() {
            return None;
        }
        if self.shared_clipboard.0.is_none() {
            let handle = self.ui.window().window_handle();
            let display = match handle.display_handle().map(|d| d.as_raw()) {
                Ok(RawDisplayHandle::Wayland(d)) => d.display,
                _ => return None,
            };
            // SAFETY: the connection belongs to the event loop, which outlives `Gui`.
            match unsafe { imp::Clipboard::new(display.as_ptr()) } {
                Ok(clipboard) => self.shared_clipboard.0 = Some(clipboard),
                Err(e) => {
                    tracing::warn!(error = %e, "no clipboard of the window");
                    return None;
                }
            }
        }
        self.shared_clipboard.0.as_ref()
    }

    /// Whether it is in the clipboard now.
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    pub(super) fn copy_from_window(&mut self, what: What) -> bool {
        self.window_clipboard().is_some_and(|c| {
            c.set(match what {
                What::Text(text) => imp::Content::Text(text.into()),
                What::Png(data) => imp::Content::Png(data),
                What::Files(files) => imp::Content::Files(files.into()),
            })
        })
    }

    #[cfg(not(all(target_os = "linux", feature = "linux-native")))]
    pub(super) fn copy_from_window(&mut self, _: What) -> bool {
        false
    }
}
