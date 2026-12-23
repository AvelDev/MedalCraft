//! Kind of the graphical session on Linux. X11 lets every program see the screen and the
//! keyboard; under Wayland both go through the portals of the desktop.

/// False on other systems. `DISPLAY` proves nothing: XWayland sets it too, and it shows
/// only its own windows.
pub fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && wayland(|name| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()))
}

fn wayland(env: impl Fn(&str) -> Option<String>) -> bool {
    env("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || env("XDG_SESSION_TYPE").is_some_and(|v| v == "wayland")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xwayland_does_not_look_like_x11() {
        let env = |set: &'static [(&str, &str)]| {
            wayland(move |name| Some(set.iter().find(|(n, _)| *n == name)?.1.to_owned()))
        };
        assert!(env(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")]));
        assert!(env(&[("XDG_SESSION_TYPE", "wayland")]));
        assert!(!env(&[("DISPLAY", ":0"), ("XDG_SESSION_TYPE", "x11")]));
        assert!(!env(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "")]));
    }
}
