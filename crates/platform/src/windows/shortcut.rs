//! The icon of the shortcuts to this program: in the Start menu, on the desktop and those
//! pinned to the taskbar. Only shortcuts that lead to this very file are changed, and one
//! whose icon the user chose stays as it is.
use crate::emblem::Emblem;
use ::windows::Win32::{
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE,
    },
    UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserPinned, IShellLinkW, KF_FLAG_DEFAULT,
        SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, SLGP_RAWPATH,
        ShellLink,
    },
};
use ::windows::core::{GUID, HSTRING, Interface, Result};
use std::path::{Path, PathBuf};

/// Every colour has a file of its own: Windows remembers icons by the names of their files.
const NAME: &str = "shortcut-";

struct Com;

impl Com {
    fn start() -> Result<Self> {
        // SAFETY: called on a thread made for this, which gives it back in `drop`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: ends the successful start above; every object is gone before.
        unsafe { CoUninitialize() }
    }
}

fn known(folder: &GUID) -> Option<PathBuf> {
    // SAFETY: the text belongs to this function and is freed after it was copied.
    unsafe {
        let text = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(text.0.cast()));
        path
    }
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

fn same(a: &str, b: &Path) -> bool {
    a.to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// `icon`: `None` = that of the program. True when the shortcut was changed.
fn dress(link: &Path, program: &Path, folder: &Path, icon: Option<&Path>) -> Result<bool> {
    // SAFETY: all objects live on this thread, and the buffers outlive the calls.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shell.cast()?;
        let name = HSTRING::from(link);
        file.Load(&name, STGM_READWRITE)?;
        let mut buffer = [0u16; 1024];
        shell.GetPath(&mut buffer, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        if !same(&text(&buffer), program) {
            return Ok(false);
        }
        buffer.fill(0);
        let mut number = 0;
        shell.GetIconLocation(&mut buffer, &mut number)?;
        let now = text(&buffer);
        let ours = Path::new(&now).parent() == Some(folder)
            && Path::new(&now)
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(NAME));
        let plain = now.is_empty() || (same(&now, program) && number == 0);
        let right = icon.map_or(plain, |i| same(&now, i));
        if right || !(ours || plain) {
            return Ok(false);
        }
        shell.SetIconLocation(&HSTRING::from(icon.unwrap_or(program)), 0)?;
        file.Save(&name, true)?;
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW,
            Some(name.as_ptr().cast()),
            None,
        );
    }
    Ok(true)
}

fn links(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|f| f.path());
    files
        .filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .collect()
}

/// Files of colours that no shortcut has any more.
fn clean(folder: &Path, keep: Option<&Path>) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let old = name.starts_with(NAME) && name.ends_with(".ico");
        if old && keep != Some(&file.path()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn dress_all(
    places: &[PathBuf],
    program: &Path,
    folder: &Path,
    emblem: Emblem,
) -> std::io::Result<()> {
    let _com = Com::start().map_err(std::io::Error::other)?;
    let icon = (emblem != Emblem::default()).then(|| {
        folder.join(format!(
            "{NAME}{:06x}-{:06x}.ico",
            emblem.tile.0, emblem.sign.0
        ))
    });
    if let Some(icon) = icon.as_deref().filter(|i| !i.is_file()) {
        std::fs::create_dir_all(folder)?;
        std::fs::write(icon, emblem.ico().map_err(std::io::Error::other)?)?;
    }
    let mut left = false;
    for link in places.iter().flat_map(|p| links(p)) {
        match dress(&link, program, folder, icon.as_deref()) {
            Ok(true) => tracing::debug!("a shortcut has a new icon"),
            Ok(false) => {}
            Err(e) => {
                left = true;
                tracing::debug!(error = %e, "a shortcut keeps its icon");
            }
        }
    }
    // One that could not be changed may still need its old file.
    if !left {
        clean(folder, icon.as_deref());
    }
    Ok(())
}

/// Takes a moment and needs a thread without windows. `folder` keeps the icons.
pub fn set_icon(folder: &Path, emblem: Emblem) -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let mut places: Vec<PathBuf> = [FOLDERID_Programs, FOLDERID_Desktop]
        .iter()
        .filter_map(known)
        .collect();
    if let Some(pinned) = known(&FOLDERID_UserPinned) {
        places.extend(["TaskBar", "StartMenu"].map(|p| pinned.join(p)));
    }
    dress_all(&places, &program, folder, emblem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::color::{Rgb, WHITE};

    fn make(link: &Path, program: &Path, icon: Option<&Path>) {
        // SAFETY: as in `dress`.
        unsafe {
            let shell: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shell.SetPath(&HSTRING::from(program)).unwrap();
            if let Some(icon) = icon {
                shell.SetIconLocation(&HSTRING::from(icon), 0).unwrap();
            }
            let file: IPersistFile = shell.cast().unwrap();
            file.Save(&HSTRING::from(link), true).unwrap();
        }
    }

    fn icon_of(link: &Path) -> String {
        // SAFETY: as in `dress`.
        unsafe {
            let shell: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let file: IPersistFile = shell.cast().unwrap();
            file.Load(&HSTRING::from(link), STGM_READWRITE).unwrap();
            let (mut buffer, mut number) = ([0u16; 1024], 0);
            shell.GetIconLocation(&mut buffer, &mut number).unwrap();
            text(&buffer)
        }
    }

    #[test]
    fn changes_only_own_shortcuts_and_goes_back() {
        let _com = Com::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let place = dir.path().join("links");
        let folder = dir.path().join("icons");
        std::fs::create_dir(&place).unwrap();
        let program = std::env::current_exe().unwrap();
        let other = PathBuf::from(r"C:\Windows\explorer.exe");
        let [own, chosen, foreign] =
            ["own", "chosen", "foreign"].map(|n| place.join(format!("{n}.lnk")));
        make(&own, &program, None);
        make(&chosen, &program, Some(&other));
        make(&foreign, &other, None);
        let places = [place];
        let paint = |tile| Emblem {
            tile: Rgb(tile),
            sign: WHITE,
        };
        for tile in [0x00_8800, 0x88_0000] {
            dress_all(&places, &program, &folder, paint(tile)).unwrap();
            let icon = icon_of(&own);
            assert!(icon.contains(&format!("{tile:06x}")), "{icon}");
            assert!(Path::new(&icon).is_file());
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        }
        assert!(same(&icon_of(&chosen), &other));
        assert_eq!(icon_of(&foreign), "");
        dress_all(&places, &program, &folder, Emblem::default()).unwrap();
        assert!(same(&icon_of(&own), &program));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
