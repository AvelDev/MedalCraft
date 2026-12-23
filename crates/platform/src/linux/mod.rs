//! Linux adapters: X11, PipeWire and the services of the desktop on the session bus.
pub mod screen;
pub mod secrets;
pub mod tray;
pub mod x11;

/// Name of the desktop file.
pub const APP_ID: &str = "io.github.aveldev.MedalCraft";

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
