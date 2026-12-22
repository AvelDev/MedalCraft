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

#[cfg(feature = "gui")]
fn main() {
    let filter = std::env::var("RUST_LOG").unwrap_or_else(|_| "warn,medalcraft=info".into());
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .init();
    if let Err(e) = gui::run() {
        eprintln!("MedalCraft: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(feature = "gui"))]
fn main() {
    println!("GUI: cargo run -p medalcraft-desktop --features gui");
}
