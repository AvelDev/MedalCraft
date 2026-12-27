// No console window for the GUI build on Windows.
#![cfg_attr(
    all(windows, feature = "gui", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(any(feature = "gui", test))]
mod form;
#[cfg(feature = "gui")]
mod gui;

#[cfg(any(feature = "gui", test))]
use medalcraft_core::hotkey::HotkeyAction;

/// The version for logs and reports.
#[cfg(feature = "gui")]
const ABOUT: &str = concat!(
    "MedalCraft ",
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("MEDALCRAFT_COMMIT"),
    "), ",
    env!("MEDALCRAFT_TARGET"),
    ", ",
    env!("MEDALCRAFT_PROFILE")
);

#[cfg(feature = "gui")]
fn compose(
    settings: &medalcraft_core::config::Settings,
    config: &std::path::Path,
) -> medalcraft_core::Result<medalcraft_engine::EngineServices> {
    medalcraft_runtime::build(settings, config)
}

#[cfg(any(feature = "gui", test))]
#[derive(Debug, Default, PartialEq)]
struct Options {
    config: Option<std::path::PathBuf>,
    /// Start without a window; used by the entry that starts with the system.
    background: bool,
    /// For the uninstaller: remove that entry and end.
    remove_autostart: bool,
    /// For the uninstaller: remove the settings and the sign-in, never clips, and end.
    remove_data: bool,
    /// Forget the skin: the way back from one that cannot be read.
    default_look: bool,
    /// For the installer: end the running copies of this file, wait for them and end.
    quit: bool,
    /// Do in the running application what its hotkey does, and end.
    press: Option<HotkeyAction>,
}

#[cfg(any(feature = "gui", test))]
const COMMANDS: [(HotkeyAction, &str); 8] = [
    (HotkeyAction::SaveClip, "--save-clip"),
    (HotkeyAction::ToggleRecording, "--toggle-recording"),
    (HotkeyAction::TakeScreenshot, "--screenshot"),
    (HotkeyAction::AddMark, "--add-mark"),
    (HotkeyAction::SaveGame, "--save-game"),
    (HotkeyAction::SaveSecond, "--save-second-screen"),
    (HotkeyAction::ToggleLive, "--toggle-live"),
    (HotkeyAction::Overlay, "--overlay"),
];

#[cfg(any(feature = "gui", test))]
fn command(argument: &str) -> Option<HotkeyAction> {
    let found = COMMANDS.iter().find(|(_, name)| *name == argument);
    found.map(|(action, _)| *action)
}

/// A GUI has nowhere to complain, so unknown arguments are only logged.
#[cfg(any(feature = "gui", test))]
fn options(args: impl IntoIterator<Item = std::ffi::OsString>) -> Options {
    let mut o = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--config") => o.config = args.next().map(Into::into),
            Some("--background") => o.background = true,
            Some("--remove-autostart") => o.remove_autostart = true,
            Some("--remove-data") => o.remove_data = true,
            Some("--default-look") => o.default_look = true,
            Some("--quit") => o.quit = true,
            Some(other) if command(other).is_some() => o.press = command(other),
            _ => tracing::warn!("unknown argument"),
        }
    }
    o
}

#[cfg(feature = "gui")]
fn main() {
    medalcraft_logs::start(medalcraft_logs::Terminal::Output, ABOUT);
    let options = options(std::env::args_os().skip(1));
    let done = if options.quit {
        gui::close_others()
    } else {
        gui::run(options).map(|()| 0)
    };
    let code = done.unwrap_or_else(|e| {
        tracing::error!(error = %e, "ended with an error");
        eprintln!("MedalCraft: {e}");
        1
    });
    medalcraft_logs::finish();
    std::process::exit(code);
}

#[cfg(not(feature = "gui"))]
fn main() {
    println!("GUI: cargo run -p medalcraft-desktop --features gui");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_command_of_the_autostart_entry() {
        let o = options(["--background", "--config", "C:/a b/c.toml", "--x"].map(Into::into));
        assert_eq!(
            o,
            Options {
                config: Some("C:/a b/c.toml".into()),
                background: true,
                ..Options::default()
            }
        );
        assert!(options(["--remove-autostart".into()]).remove_autostart);
        assert!(options(["--remove-data".into()]).remove_data);
        assert!(options(["--quit".into()]).quit);
        assert!(options(["--default-look".into()]).default_look);
        for (action, name) in COMMANDS {
            assert_eq!(options([name.into()]).press, Some(action));
        }
        assert_eq!(options([]), Options::default());
    }
}
