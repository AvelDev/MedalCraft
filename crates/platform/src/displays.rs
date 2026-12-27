use medalcraft_core::video::{Area, CaptureTarget, Output};

/// A monitor as seen by the capture backend (index order matches FFmpeg's monitor index
/// on Windows; on X11 the main monitor comes first). Wayland has no main one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: u32,
    pub name: String,
    /// What the monitor calls itself, for people; empty when it does not say.
    pub title: String,
    /// The same after a restart and in another order: the monitor and its socket.
    pub id: String,
    /// Native handle; 0 where there is none.
    pub handle: u64,
    /// Place on the virtual screen.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    /// Pictures in a second; 0 = unknown.
    pub hz: u32,
    /// It shows HDR now.
    pub hdr: bool,
}

pub fn list_displays() -> Vec<DisplayInfo> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        crate::windows::displays::list()
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        if medalcraft_core::session::is_wayland() {
            crate::linux::wayland::monitors()
        } else {
            crate::linux::x11::monitors()
        }
    }
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    {
        Vec::new()
    }
}

impl DisplayInfo {
    pub fn area(&self) -> Area {
        Area {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// The monitor of this target for Desktop Duplication, on a Windows that draws a border around
/// everything recorded in another way. `None` elsewhere and for windows.
pub fn duplicated(target: &CaptureTarget) -> Option<Output> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        use crate::windows::{build_number, displays};
        if !displays::draws_border(build_number()) {
            return None;
        }
        displays::output_of(target, &displays::list(), &displays::outputs())
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        let _ = target;
        None
    }
}

/// Mixes pictures on the graphics card and changes the colours of HDR.
pub fn studio() -> Option<std::sync::Arc<dyn medalcraft_core::video::Studio>> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        Some(std::sync::Arc::new(crate::windows::studio::WindowsStudio))
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        None
    }
}

/// Where a display index is on the virtual screen and how big it is.
pub fn display_area(index: &str) -> Option<Area> {
    let index: u32 = index.parse().ok()?;
    list_displays()
        .into_iter()
        .find(|d| d.index == index)
        .map(|d| d.area())
}
