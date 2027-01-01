//! The entry in the menu of applications for the AppImage, which nothing installs. The
//! portals take the name and the icon of a program from it, and without it they give no
//! global shortcuts. Also the icon in the colours of the skin: a file of the user goes before
//! that of the package, and Wayland takes the icons of windows from there.
use crate::emblem::Emblem;
use medalcraft_core::Result;
use std::path::{Path, PathBuf};

const ENTRY: &str =
    include_str!("../../../../packaging/linux/io.github.aveldev.MedalCraft.desktop");
const ICON: &str = include_str!("../../../../apps/desktop/ui/logo.svg");
/// Marks our own entry: one made by the user or by another tool stays as it is.
const MARK: &str = "X-MedalCraft-AppImage=true";
/// The same for an icon in other colours.
const ICON_MARK: &str = "<!-- colours of the skin of MedalCraft -->";

struct Files {
    entry: PathBuf,
    icon: PathBuf,
}

fn files(data: &Path) -> Files {
    let id = super::APP_ID;
    Files {
        entry: data.join("applications").join(format!("{id}.desktop")),
        icon: data
            .join("icons/hicolor/scalable/apps")
            .join(format!("{id}.svg")),
    }
}

/// `$XDG_DATA_HOME`, by default `~/.local/share`.
fn data_home() -> Option<PathBuf> {
    let folder = |name, rest: &str| {
        let folder = PathBuf::from(std::env::var_os(name)?).join(rest);
        folder.is_absolute().then_some(folder)
    };
    folder("XDG_DATA_HOME", "").or_else(|| folder("HOME", ".local/share"))
}

/// A path as one argument of `Exec`; the string itself has escapes of its own.
pub(super) fn argument(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => out.extend(["\\\\", &c.to_string()]),
            '\\' => out.push_str(r"\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

fn entry(program: &str) -> String {
    let exec = format!(
        "Exec={}\nTryExec={}\n{MARK}",
        argument(program),
        program.replace('\\', r"\\")
    );
    ENTRY.replace("Exec=medalcraft-desktop", &exec)
}

fn is_ours(entry: &Path) -> bool {
    match std::fs::read_to_string(entry) {
        Ok(text) => text.lines().any(|l| l == MARK),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

fn write(path: &Path, text: &str) -> Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // The menu may be reading it right now.
    let new = path.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)?;
    Ok(())
}

fn add_in(data: &Path, program: &Path) -> Result<()> {
    let (files, Some(program)) = (files(data), program.to_str()) else {
        return Ok(());
    };
    // A line break would make a second key out of the rest.
    if program.contains(['\n', '\r']) || !is_ours(&files.entry) {
        return Ok(());
    }
    // Another one gets its colours when the settings are known.
    if !files.icon.exists() {
        write(&files.icon, ICON)?;
    }
    write(&files.entry, &entry(program))
}

/// True when something changed.
fn set_icon_in(data: &Path, emblem: Emblem) -> Result<bool> {
    let files = files(data);
    let old = match std::fs::read_to_string(&files.icon) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if old
        .as_ref()
        .is_some_and(|t| t != ICON && !t.contains(ICON_MARK))
    {
        return Ok(false); // chosen by the user
    }
    let new = if emblem != Emblem::default() {
        format!("{}\n{ICON_MARK}\n", emblem.svg().trim_end())
    } else if files.entry.exists() && is_ours(&files.entry) {
        ICON.to_owned()
    } else {
        // The package has this one.
        let there = old.is_some_and(|t| t.contains(ICON_MARK));
        if there {
            std::fs::remove_file(&files.icon)?;
        }
        return Ok(there);
    };
    if old.as_ref() == Some(&new) {
        return Ok(false);
    }
    write(&files.icon, &new)?;
    Ok(true)
}

/// Desktops keep icons in memory. GTK looks at the time of the folder, Plasma waits for a signal.
fn tell_desktop(data: &Path) {
    let now = std::time::SystemTime::now();
    let touched = std::fs::File::open(data.join("icons/hicolor")).and_then(|f| f.set_modified(now));
    let told = || -> zbus::Result<()> {
        let bus = zbus::blocking::Connection::session()?;
        // Of every kind: on the panel, in the menu, in windows
        for kind in 0..6i32 {
            let (path, name) = ("/KIconLoader", "org.kde.KIconLoader");
            bus.emit_signal(None::<&str>, path, name, "iconChanged", &kind)?;
        }
        Ok(())
    };
    if let Err(e) = touched.map_err(zbus::Error::from).and_then(|()| told()) {
        tracing::debug!(error = %e, "the desktop was not told about the icon");
    }
}

pub fn set_icon(emblem: Emblem) -> std::io::Result<()> {
    let Some(data) = data_home().filter(|_| !Path::new("/.flatpak-info").exists()) else {
        return Ok(()); // the desktop does not see the files of a sandbox
    };
    if set_icon_in(&data, emblem).map_err(std::io::Error::other)? {
        tell_desktop(&data);
    }
    Ok(())
}

fn remove_in(data: &Path) -> Result<()> {
    set_icon_in(data, Emblem::default())?;
    let files = files(data);
    if !files.entry.exists() || !is_ours(&files.entry) {
        return Ok(());
    }
    std::fs::remove_file(files.entry)?;
    if files.icon.exists() {
        std::fs::remove_file(files.icon)?;
    }
    Ok(())
}

/// For a program that runs from an AppImage; it may have been moved since the last time.
pub fn add() {
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let (Some(program), Some(data)) = (program.filter(|p| p.is_file()), data_home()) else {
        return;
    };
    if let Err(e) = add_in(&data, &program) {
        tracing::warn!(error = %e, "no entry in the menu of applications");
    }
}

pub fn remove() -> Result<()> {
    data_home().map_or(Ok(()), |data| remove_in(&data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_path() {
        assert_eq!(argument("/a b/x"), r#""/a b/x""#);
        assert_eq!(argument(r#"/$a"%`\"#), r#""/\\$a\\"%%\\`\\\\""#);
        let entry = entry("/games/M.AppImage");
        assert!(entry.contains("\nExec=\"/games/M.AppImage\"\nTryExec=/games/M.AppImage\n"));
        assert_eq!(entry.matches("Exec=").count(), 2, "{entry}");
    }

    #[test]
    fn follows_the_program_and_leaves_the_entries_of_others() {
        let data = std::env::temp_dir().join(format!("medalcraft-menu-{}", std::process::id()));
        let files = files(&data);
        add_in(&data, Path::new("/a/M.AppImage")).unwrap();
        add_in(&data, Path::new("/b/M.AppImage")).unwrap();
        let text = std::fs::read_to_string(&files.entry).unwrap();
        assert!(text.contains("TryExec=/b/M.AppImage") && !text.contains("/a/"));
        assert!(files.icon.is_file());
        remove_in(&data).unwrap();
        assert!(!files.entry.exists() && !files.icon.exists());

        std::fs::write(&files.entry, "[Desktop Entry]\nExec=other\n").unwrap();
        add_in(&data, Path::new("/a/M.AppImage")).unwrap();
        remove_in(&data).unwrap();
        let text = std::fs::read_to_string(&files.entry).unwrap();
        assert!(text.ends_with("Exec=other\n"));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn the_icon_takes_the_colours_and_gives_way_to_that_of_the_package() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        let files = files(data);
        let read = || std::fs::read_to_string(&files.icon).unwrap();
        let green = Emblem {
            tile: medalcraft_core::color::Rgb(0x00_8800),
            ..Emblem::default()
        };
        assert!(!set_icon_in(data, Emblem::default()).unwrap());
        assert!(set_icon_in(data, green).unwrap());
        assert!(!set_icon_in(data, green).unwrap());
        assert!(read().contains("#008800"));
        assert!(set_icon_in(data, Emblem::default()).unwrap());
        assert!(!files.icon.exists());

        // An AppImage has no other icon than this one.
        add_in(data, Path::new("/a/M.AppImage")).unwrap();
        set_icon_in(data, green).unwrap();
        add_in(data, Path::new("/a/M.AppImage")).unwrap();
        assert!(read().contains("#008800"));
        set_icon_in(data, Emblem::default()).unwrap();
        assert_eq!(read(), ICON);
        set_icon_in(data, green).unwrap();
        remove_in(data).unwrap();
        assert!(!files.icon.exists() && !files.entry.exists());

        std::fs::write(&files.icon, "<svg/>").unwrap();
        assert!(!set_icon_in(data, green).unwrap());
        assert_eq!(read(), "<svg/>");
    }
}
