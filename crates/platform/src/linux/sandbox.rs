//! Flatpak. Inside of it the table of processes holds only our own, and most of the services of
//! the desktop are reached through the portals.
use std::{path::PathBuf, sync::OnceLock};

/// Numbers of processes from the outside mean nothing in `/proc` when this is true.
pub fn inside() -> bool {
    static INSIDE: OnceLock<bool> = OnceLock::new();
    *INSIDE.get_or_init(|| std::path::Path::new("/.flatpak-info").exists())
}

/// A folder that lasts until the user signs out and has the same path on the outside.
pub fn shared_folder() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let folder = match std::env::var_os("FLATPAK_ID").filter(|_| inside()) {
        Some(id) => runtime.join("app").join(id),
        None => runtime.join("medalcraft"),
    };
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}
