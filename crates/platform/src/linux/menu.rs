//! The entry in the menu of applications for the AppImage, which nothing installs. The
//! portals take the name and the icon of a program from it, and without it they give no
//! global shortcuts.
use medalcraft_core::Result;
use std::path::{Path, PathBuf};

const ENTRY: &str =
    include_str!("../../../../packaging/linux/io.github.aveldev.MedalCraft.desktop");
const ICON: &str = include_str!("../../../../apps/desktop/ui/logo.svg");
/// Marks our own entry: one made by the user or by another tool stays as it is.
const MARK: &str = "X-MedalCraft-AppImage=true";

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
    write(&files.icon, ICON)?;
    write(&files.entry, &entry(program))
}

fn remove_in(data: &Path) -> Result<()> {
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
}
