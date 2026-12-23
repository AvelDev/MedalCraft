//! Whether the desktop shows icons of programs; GNOME does so only with an extension.
use std::time::Duration;

/// The desktop answers at once or not at all, and the window waits for it.
const PATIENCE: Duration = Duration::from_secs(1);

pub fn icon_present() -> bool {
    let ask = || -> zbus::Result<bool> {
        let bus = zbus::blocking::connection::Builder::session()?
            .method_timeout(PATIENCE)
            .build()?;
        zbus::blocking::Proxy::new(
            &bus,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )?
        .get_property("IsStatusNotifierHostRegistered")
    };
    ask().unwrap_or_else(|e| {
        tracing::debug!(error = %e, "no notification area");
        false
    })
}
