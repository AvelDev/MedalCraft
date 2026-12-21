/// A monitor as seen by the capture backend (index order matches FFmpeg's monitor index
/// on Windows; X11 captures the whole virtual screen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayInfo {
    pub index: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

pub fn list_displays() -> Vec<DisplayInfo> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        crate::windows::displays::list()
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        Vec::new()
    }
}

/// Native size of a display index, for aspect-correct scaling.
pub fn display_size(index: &str) -> Option<(u32, u32)> {
    let index: u32 = index.parse().ok()?;
    list_displays()
        .into_iter()
        .find(|d| d.index == index)
        .map(|d| (d.width, d.height))
}
