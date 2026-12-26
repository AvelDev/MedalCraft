//! How this copy of the application came here decides who updates it.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// By the installer for Windows.
    Installed,
    /// A folder unpacked from the ZIP.
    Portable,
    AppImage,
    Flatpak,
    /// Built from the sources, or a package of a distribution.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The application downloads the installer and starts it.
    Installer,
    /// The user replaces the files. The application may only say that there is a new version.
    ByHand,
    /// Somebody else does it, so the application does not even ask.
    Store,
}

impl Place {
    pub fn way(self) -> Way {
        match self {
            Self::Installed => Way::Installer,
            Self::Portable | Self::AppImage => Way::ByHand,
            Self::Flatpak | Self::Other => Way::Store,
        }
    }
}

pub fn here() -> Place {
    let program = std::env::current_exe().unwrap_or_default();
    let flatpak = std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists();
    let appimage = std::env::var_os("APPIMAGE").is_some();
    place(cfg!(windows), flatpak, appimage, &program)
}

fn place(windows: bool, flatpak: bool, appimage: bool, program: &Path) -> Place {
    if !windows {
        return match (flatpak, appimage) {
            (true, _) => Place::Flatpak,
            (_, true) => Place::AppImage,
            _ => Place::Other,
        };
    }
    // The installer leaves its uninstaller next to the program.
    if program.with_file_name("unins000.exe").is_file() {
        Place::Installed
    } else {
        Place::Portable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_installer_updates_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("medalcraft-desktop.exe");
        let way = |windows, flatpak, appimage| place(windows, flatpak, appimage, &program).way();
        assert_eq!(way(true, false, false), Way::ByHand);
        std::fs::write(dir.path().join("unins000.exe"), "x").unwrap();
        assert_eq!(way(true, false, false), Way::Installer);
        assert_eq!(way(false, true, false), Way::Store);
        assert_eq!(way(false, true, true), Way::Store);
        assert_eq!(way(false, false, true), Way::ByHand);
        assert_eq!(way(false, false, false), Way::Store);
    }
}
