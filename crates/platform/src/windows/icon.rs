//! The icon of a window in the size the screen needs, taken from the program file or drawn in
//! the colours of the skin. Slint gives Windows one picture for every place, and Windows makes
//! the small ones from it.
//! Also the icons and names of other programs, read from their files as plain data: nothing
//! of them runs, and nothing is asked over the network.
use crate::emblem::Emblem;
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
    },
    Storage::FileSystem::{
        GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        WindowsAndMessaging::{
            CreateIcon, DestroyIcon, GetIconInfo, HICON, ICON_BIG, ICON_SMALL, ICONINFO,
            IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, PrivateExtractIconsW, SM_CXICON, SM_CXSMICON,
            SendMessageW, WM_GETICON, WM_SETICON,
        },
    },
};
use ::windows::core::{HSTRING, PCWSTR, w};
use medalcraft_core::library::Icon;
use std::{cell::RefCell, collections::HashMap, ffi::c_void, path::Path};

/// Number of the icon in the program file, see `apps/desktop/build.rs`.
const ICON: PCWSTR = PCWSTR(1 as _);

thread_local! {
    /// By size and colours; kept as long as a window may use them.
    static LOADED: RefCell<HashMap<(i32, Emblem), HICON>> = RefCell::default();
}

fn painted(size: i32, emblem: Emblem) -> Option<HICON> {
    let mut icon = emblem.draw(u32::try_from(size).ok()?);
    for pixel in icon.rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    // Windows ignores the mask of an icon with transparency of its own, but wants to have it.
    let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
    // SAFETY: both buffers have rows for `size` lines, of 32 bits and of 1 bit for a pixel,
    // and Windows copies them.
    unsafe { CreateIcon(None, size, size, 1, 32, mask.as_ptr(), icon.rgba.as_ptr()) }.ok()
}

fn load(size: i32, emblem: Emblem) -> Option<HICON> {
    LOADED.with_borrow_mut(|loaded| {
        if let Some(icon) = loaded.get(&(size, emblem)) {
            return Some(*icon);
        }
        if emblem != Emblem::default() {
            let icon = painted(size, emblem)?;
            loaded.insert((size, emblem), icon);
            return Some(icon);
        }
        // SAFETY: a null name means the program itself, whose handle needs no release; the
        // icon is named by a number. The result is owned by `LOADED`.
        let icon = unsafe {
            let program = GetModuleHandleW(None).ok()?;
            LoadImageW(
                Some(program.into()),
                ICON,
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )
            .ok()?
        };
        let icon = HICON(icon.0);
        loaded.insert((size, emblem), icon);
        Some(icon)
    })
}

/// Icons in colours that the window no longer has; a slider of colours makes many of them.
/// Those of the program file stay, because other windows may use them.
fn forget_others(emblem: Emblem) {
    LOADED.with_borrow_mut(|loaded| {
        loaded.retain(|(_, of), icon| {
            let used = *of == emblem || *of == Emblem::default();
            if !used {
                // SAFETY: made by `painted`, and the only window that had it has another one.
                let _ = unsafe { DestroyIcon(*icon) };
            }
            used
        });
    });
}

/// Call it on the thread of the window; does nothing when the icons are already right. Only
/// one window may have colours of its own.
pub fn sharpen(hwnd: isize, emblem: Emblem) {
    let hwnd = HWND(hwnd as *mut _);
    for (place, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: plain queries; an invalid window gives 0.
        let size = unsafe { GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd)) };
        if size <= 0 {
            return;
        }
        let Some(icon) = load(size, emblem) else {
            return;
        };
        let place = WPARAM(place as usize);
        // SAFETY: the window belongs to this thread, and the icon lives as long as it is there.
        unsafe {
            if SendMessageW(hwnd, WM_GETICON, Some(place), None).0 != icon.0 as isize {
                SendMessageW(hwnd, WM_SETICON, Some(place), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
    if emblem != Emblem::default() {
        forget_others(emblem);
    }
}

/// A file on a drive of this computer; others would mean a wait and a question to a server.
pub fn is_local(path: &Path) -> bool {
    const REMOTE: u32 = 4;
    let text = path.to_string_lossy();
    // The stores write their paths with both kinds of slashes.
    let Some((drive, _)) = text
        .split_once(':')
        .filter(|(d, rest)| d.len() == 1 && rest.starts_with(['\\', '/']))
    else {
        return false;
    };
    let root = HSTRING::from(format!("{drive}:\\"));
    // SAFETY: `root` is a live text with an end.
    unsafe { GetDriveTypeW(&root) != REMOTE }
}

/// Pixels of a bitmap as BGRA rows from the top.
fn pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut about = BITMAP::default();
    let bytes = size_of::<BITMAP>() as i32;
    // SAFETY: `about` is live and has `bytes` bytes.
    let known = unsafe { GetObjectW(bitmap.into(), bytes, Some((&raw mut about).cast())) };
    let (width, height) = (about.bmWidth, about.bmHeight);
    if known == 0 || !(1..=1024).contains(&width) || !(1..=2048).contains(&height) {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut data = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer has room for `height` rows of 32-bit pixels, as `info` says; the
    // screen context is only read and given back.
    let lines = unsafe {
        let screen = GetDC(None);
        let to = Some(data.as_mut_ptr().cast::<c_void>());
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            to,
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    (lines == height).then_some((width as u32, height as u32, data))
}

/// The icon of a program from its file, about `size` pixels wide. It takes a moment.
pub fn of_program(path: &Path, size: u32) -> Option<Icon> {
    if !is_local(path) {
        return None;
    }
    let mut name = [0u16; 260];
    let text: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    name.get_mut(..text.len())
        .filter(|_| text.len() < 260)?
        .copy_from_slice(&text);
    let mut icons = [HICON::default()];
    let side = size as i32;
    // SAFETY: the name ends with a zero and `icons` has the one place that is asked for.
    let found = unsafe { PrivateExtractIconsW(&name, 0, side, side, Some(&mut icons), None, 0) };
    if found == 0 || found == u32::MAX || icons[0].is_invalid() {
        return None;
    }
    let mut info = ICONINFO::default();
    // SAFETY: the icon was just made; `info` gets two bitmaps that are deleted below.
    let known = unsafe { GetIconInfo(icons[0], &mut info) }.is_ok();
    let color = known.then(|| pixels(info.hbmColor)).flatten();
    let mask = known.then(|| pixels(info.hbmMask)).flatten();
    // SAFETY: all three belong to this function; deleting an empty one does nothing.
    unsafe {
        if known {
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
        }
        let _ = DestroyIcon(icons[0]);
    }
    let (width, height, mut data) = color?;
    // Old icons have no transparency of their own, only a mask: white = not there.
    let plain = data.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    let mask = mask.filter(|(w, h, _)| (*w, *h) == (width, height));
    for (i, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.swap(0, 2);
        if plain {
            let hidden = mask.as_ref().is_some_and(|m| m.2[i * 4] != 0);
            pixel[3] = if hidden { 0 } else { 255 };
        }
    }
    Some(Icon {
        width,
        height,
        rgba: data,
    })
}

/// What the maker of a program calls it, for example "Google Chrome".
pub fn product_name(path: &Path) -> Option<String> {
    if !is_local(path) {
        return None;
    }
    let file = HSTRING::from(path);
    // SAFETY: the buffer has the size that Windows asked for. `VerQueryValueW` gives places
    // inside of it, with their lengths, and they are read before it goes away.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 || size > 1 << 20 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let find = |name: PCWSTR| {
            let (mut at, mut length) = (std::ptr::null_mut::<c_void>(), 0u32);
            let found = VerQueryValueW(data.as_ptr().cast(), name, &mut at, &mut length);
            (found.as_bool() && !at.is_null() && length > 0).then_some((at, length))
        };
        let (at, length) = find(w!("\\VarFileInfo\\Translation"))?;
        if length < 4 {
            return None;
        }
        let [language, page] = at.cast::<[u16; 2]>().read_unaligned();
        for key in ["FileDescription", "ProductName"] {
            let name = format!("\\StringFileInfo\\{language:04x}{page:04x}\\{key}");
            if let Some((at, length)) = find(PCWSTR(HSTRING::from(name).as_ptr())) {
                let units = std::slice::from_raw_parts(at.cast::<u16>(), length as usize);
                let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
                let text = String::from_utf16_lossy(&units[..end]).trim().to_owned();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::color::Rgb;

    #[test]
    fn an_icon_has_the_colours_of_the_skin() {
        let emblem = Emblem {
            tile: Rgb(0x12_8844),
            ..Emblem::default()
        };
        let icon = load(32, emblem).unwrap();
        let mut info = ICONINFO::default();
        // SAFETY: the icon is live; the two bitmaps are deleted below.
        unsafe { GetIconInfo(icon, &mut info) }.unwrap();
        let (width, height, data) = pixels(info.hbmColor).unwrap();
        // SAFETY: both belong to this test.
        unsafe {
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
        }
        assert_eq!((width, height), (32, 32));
        let at = (16 * 32 + 2) * 4;
        assert_eq!(data[at..at + 4], [0x44, 0x88, 0x12, 255]);
        assert_eq!(data[3], 0, "a round corner");
        forget_others(Emblem::default());
        LOADED.with_borrow(|l| assert!(l.keys().all(|(_, of)| *of == Emblem::default())));
    }

    /// Files of Windows itself, so the test needs nothing else and shows nothing.
    #[test]
    fn reads_the_icon_and_the_name_of_a_program() {
        let windows = std::env::var_os("SystemRoot").unwrap();
        let program = Path::new(&windows).join("explorer.exe");
        let icon = of_program(&program, 48).unwrap();
        assert_eq!((icon.width, icon.height), (48, 48));
        assert_eq!(icon.rgba.len(), 48 * 48 * 4);
        let pixels = icon.rgba.as_chunks::<4>().0;
        let seen = pixels.iter().filter(|p| p[3] > 200).count();
        assert!((200..48 * 48).contains(&seen), "{seen}");
        assert!(!product_name(&program).unwrap().is_empty());
        for other in [
            r"\\server\x\a.exe",
            r"C:\there is no such\a.exe",
            "a.exe",
            "",
        ] {
            assert!(of_program(Path::new(other), 48).is_none(), "{other}");
            assert!(product_name(Path::new(other)).is_none(), "{other}");
        }
    }
}
