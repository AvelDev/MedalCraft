use medalcraft_core::video::Area;

/// A monitor as seen by the capture backend (index order matches FFmpeg's monitor index
/// on Windows; on X11 the main monitor comes first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: u32,
    pub name: String,
    /// Place on the virtual screen.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

pub fn list_displays() -> Vec<DisplayInfo> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        crate::windows::displays::list()
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    {
        crate::linux::x11::monitors()
    }
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    {
        Vec::new()
    }
}

/// Where a display index is on the virtual screen and how big it is.
pub fn display_area(index: &str) -> Option<Area> {
    let index: u32 = index.parse().ok()?;
    list_displays()
        .into_iter()
        .find(|d| d.index == index)
        .map(|d| Area {
            x: d.x,
            y: d.y,
            width: d.width,
            height: d.height,
        })
}
