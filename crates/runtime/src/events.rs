//! Listening to games that say what happens in them: what the system can do, and where the
//! files for the games belong.
use medalcraft_core::{Result, events::GameEvents};
use medalcraft_engine::config::events_path;
use medalcraft_events::{Folders, LocalGames};
use medalcraft_platform::stores::Stores;
use std::{path::Path, sync::Arc};

/// The Flatpak has no access to the network, and that is also the address of this computer.
pub fn is_available() -> bool {
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    if medalcraft_platform::linux::sandbox::inside() {
        return false;
    }
    true
}

/// Read every time: a game can be installed or moved while the application works.
fn folders() -> Folders {
    Arc::new(|id| Stores::load().steam_folders(id))
}

pub(crate) fn listener(config: &Path) -> Option<Box<dyn GameEvents>> {
    is_available().then(|| Box::new(LocalGames::new(events_path(config), folders())) as _)
}

pub(crate) fn forget(config: &Path) -> Result<()> {
    medalcraft_events::forget(events_path(config), folders())
}
