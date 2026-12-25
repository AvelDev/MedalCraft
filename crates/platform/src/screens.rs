//! What can be recorded as the second picture: monitors and the windows of programs.
use crate::displays;
use medalcraft_core::video::{Monitor, ProgramWindow, Screens};

pub struct SystemScreens;

/// Name of the program file of a process.
#[cfg(all(target_os = "windows", feature = "windows-native"))]
fn file_of(pid: u32) -> Option<String> {
    let path = crate::windows::processes::Opened::new(pid)?.path()?;
    Some(path.rsplit('\\').next()?.to_owned())
}

#[cfg(all(target_os = "linux", feature = "linux-native"))]
fn file_of(pid: u32) -> Option<String> {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

impl Screens for SystemScreens {
    fn monitors(&self) -> Vec<Monitor> {
        let all = displays::list_displays().into_iter();
        all.map(|d| Monitor {
            area: d.area(),
            id: d.id,
            handle: d.handle,
        })
        .collect()
    }

    fn window_of(&self, program: &str) -> Option<ProgramWindow> {
        #[cfg(any(
            all(target_os = "linux", feature = "linux-native"),
            all(target_os = "windows", feature = "windows-native")
        ))]
        {
            use medalcraft_core::config::plain_name;
            #[cfg(target_os = "linux")]
            let mut all = crate::linux::x11::windows();
            #[cfg(target_os = "windows")]
            let mut all = crate::windows::game_windows::list();
            all.sort_by_key(|w| (w.window.minimized, std::cmp::Reverse(w.area)));
            let wanted = plain_name(program);
            let same = |pid| file_of(pid).is_some_and(|f| plain_name(&f) == wanted);
            all.into_iter()
                .find(|w| same(w.pid))
                .map(|w| ProgramWindow {
                    handle: w.window.handle,
                    size: w.window.size.filter(|_| !w.window.minimized),
                })
        }
        #[cfg(not(any(
            all(target_os = "linux", feature = "linux-native"),
            all(target_os = "windows", feature = "windows-native")
        )))]
        {
            let _ = program;
            None
        }
    }

    fn filled_by(&self, window: u64) -> Option<String> {
        #[cfg(all(target_os = "windows", feature = "windows-native"))]
        {
            let monitor = crate::windows::game_windows::filled_monitor(window)?;
            let mut all = displays::list_displays().into_iter();
            all.find(|d| d.handle == monitor).map(|d| d.id)
        }
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        {
            // X11 only says that a window is in full screen, so it is known with one monitor.
            let full = crate::linux::x11::windows()
                .iter()
                .any(|w| w.window.handle == window && w.whole_screen);
            match &displays::list_displays()[..] {
                [only] if full => Some(only.id.clone()),
                _ => None,
            }
        }
        #[cfg(not(any(
            all(target_os = "linux", feature = "linux-native"),
            all(target_os = "windows", feature = "windows-native")
        )))]
        {
            let _ = window;
            None
        }
    }

    fn unsupported(&self) -> Option<&'static str> {
        #[cfg(target_os = "linux")]
        if medalcraft_core::session::is_wayland() {
            return Some("recording a second screen under Wayland");
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_does_not_run_has_no_window() {
        assert_eq!(SystemScreens.window_of("nie ma takiego.exe"), None);
        assert_eq!(SystemScreens.window_of(""), None);
    }
}
