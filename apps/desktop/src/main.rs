// No console window for the GUI build on Windows.
#![cfg_attr(
    all(windows, feature = "gui", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(any(feature = "gui", test))]
mod form;
#[cfg(feature = "gui")]
mod gui;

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
            _ => tracing::warn!(?arg, "unknown argument"),
        }
    }
    o
}

#[cfg(feature = "gui")]
fn main() {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "warn,medalcraft=info".into());
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .init();
    if let Err(e) = gui::run(options(std::env::args_os().skip(1))) {
        eprintln!("MedalCraft: {e}");
        std::process::exit(1);
    }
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
                remove_autostart: false,
            }
        );
        assert!(options(["--remove-autostart".into()]).remove_autostart);
        assert_eq!(options([]), Options::default());
    }
}
