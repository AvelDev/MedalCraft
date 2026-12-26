//! Linux adapters: X11, PipeWire and the services of the desktop on the session bus.
pub mod autostart;
pub mod card;
pub mod clipboard;
pub mod keys;
pub mod kwin;
pub mod menu;
pub mod overlay;
pub mod pipewire;
pub mod sandbox;
pub mod screen;
pub mod second;
pub mod secrets;
pub mod shortcuts;
pub mod tray;
pub mod wayland;
pub mod x11;

use medalcraft_core::hotkey::Key;

/// Name of the desktop file.
pub const APP_ID: &str = "io.github.aveldev.MedalCraft";

/// The name of a key in xkbcommon, which X11 and the portals share.
fn keysym_name(key: Key) -> String {
    match key {
        Key::F(n) => format!("F{n}"),
        Key::Letter(c) => c.to_ascii_lowercase().to_string(),
        Key::Digit(c) => c.to_string(),
        Key::PrintScreen => "Print".into(),
        Key::Insert => "Insert".into(),
        Key::Delete => "Delete".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "Prior".into(),
        Key::PageDown => "Next".into(),
        Key::Pause => "Pause".into(),
        Key::ScrollLock => "Scroll_Lock".into(),
        Key::Space => "space".into(),
    }
}

/// Tell the portals who is asking. They know it by themselves when the application was
/// started from the menu; an old portal does not take it, and then the name is only missing.
async fn register() {
    static ONCE: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    ONCE.get_or_init(|| async {
        let Ok(id) = ashpd::AppID::try_from(APP_ID) else {
            return;
        };
        if let Err(e) = ashpd::register_host_app(id).await {
            tracing::debug!(error = %e, "the portal did not take the name");
        }
    })
    .await;
}
