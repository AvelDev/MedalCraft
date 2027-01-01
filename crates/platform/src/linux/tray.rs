//! Whether the desktop shows icons of programs; GNOME does so only with an extension. Also
//! how light the panel with them is.
use std::{path::Path, time::Duration};
use zbus::zvariant::OwnedValue;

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

/// Plasma has themes whose panel does not follow the colours of the windows, as in "Breeze
/// Twilight". `None`: it follows them.
fn of_plasma(config: &Path) -> Option<bool> {
    // The second file has the values of the chosen global theme.
    let files = ["plasmarc", "kdedefaults/plasmarc"];
    let texts = files.map(|f| std::fs::read_to_string(config.join(f)));
    let name = texts.iter().flatten().find_map(|text| {
        let mut section = "";
        text.lines().map(str::trim).find_map(|line| {
            if line.starts_with('[') {
                section = line;
            }
            let value = line.strip_prefix("name=")?;
            (section == "[Theme]").then_some(value)
        })
    })?;
    match name {
        "breeze-dark" => Some(false),
        "breeze-light" => Some(true),
        _ => None,
    }
}

/// What the desktop tells programs about its colours: 1 dark, 2 light.
fn of_windows() -> zbus::Result<Option<bool>> {
    let bus = zbus::blocking::connection::Builder::session()?
        .method_timeout(PATIENCE)
        .build()?;
    let settings = zbus::blocking::Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )?;
    let asked = ("org.freedesktop.appearance", "color-scheme");
    let value: OwnedValue = settings.call("ReadOne", &asked)?;
    Ok(match u32::try_from(value) {
        Ok(1) => Some(false),
        Ok(2) => Some(true),
        _ => None,
    })
}

pub fn is_panel_light() -> Option<bool> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    // The bar of GNOME is dark in both of its looks.
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("GNOME")) {
        return Some(false);
    }
    if desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE")) {
        let folder = |name, rest: &str| {
            let folder = std::env::var_os(name).filter(|f| !f.is_empty())?;
            Some(Path::new(&folder).join(rest))
        };
        let config = folder("XDG_CONFIG_HOME", "").or_else(|| folder("HOME", ".config"));
        if let Some(light) = config.and_then(|c| of_plasma(&c)) {
            return Some(light);
        }
    }
    of_windows().unwrap_or_else(|e| {
        tracing::debug!(error = %e, "the desktop does not tell its colours");
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_of_plasma_can_differ_from_the_windows() {
        let config = tempfile::tempdir().unwrap();
        let config = config.path();
        assert_eq!(of_plasma(config), None);
        std::fs::create_dir(config.join("kdedefaults")).unwrap();
        let chosen = config.join("kdedefaults/plasmarc");
        std::fs::write(&chosen, "[Theme]\nname=breeze-dark\n").unwrap();
        assert_eq!(of_plasma(config), Some(false));
        let own = config.join("plasmarc");
        std::fs::write(
            &own,
            "[Other]\nname=breeze-dark\n[Theme]\nname=breeze-light\n",
        )
        .unwrap();
        assert_eq!(of_plasma(config), Some(true));
        std::fs::write(&own, "[Theme]\nname=default\n").unwrap();
        assert_eq!(of_plasma(config), None);
    }
}
