//! Updates in the background, only in a build with the feature `updates`; no package has it
//! yet. What is still missing before that: docs/aktualizacje.md.
use medalcraft_updates::{
    Config, Result, check, http::Https, install, install::Ready, manifest::Channel, place,
    policy::Work,
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Given to the build, so that a copy built by somebody else asks nobody.
const KEY: Option<&str> = option_env!("MEDALCRAFT_UPDATE_KEY");
const MANIFEST: Option<&str> = option_env!("MEDALCRAFT_UPDATE_MANIFEST");

/// Another installer is waiting for the end of the application.
static REPLACED: AtomicBool = AtomicBool::new(false);

pub fn replaced() {
    REPLACED.store(true, Ordering::Relaxed);
}

pub struct Updates(Arc<Mutex<Option<Ready>>>);

/// Asks once. `None` where somebody else brings the updates.
pub fn start(runtime: &tokio::runtime::Handle, folder: PathBuf) -> Option<Updates> {
    if place::here().way() != place::Way::Installer {
        return None;
    }
    let config = Config {
        public_key: KEY?.into(),
        manifest: MANIFEST?.into(),
        channel: Channel::Alpha,
        current: env!("CARGO_PKG_VERSION").parse().ok()?,
        folder,
    };
    let ready = Arc::default();
    let updates = Updates(Arc::clone(&ready));
    runtime.spawn(async move {
        match bring(&config).await {
            Ok(Some(new)) => {
                tracing::info!(version = %new.update.version, "an update waits for the end");
                *ready.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
            }
            Ok(None) => tracing::info!("no newer version"),
            Err(e) => tracing::warn!(error = %e, "no update"),
        }
    });
    Some(updates)
}

async fn bring(config: &Config) -> Result<Option<Ready>> {
    let source = Https::new()?;
    match check(config, &source).await? {
        Some(update) => install::download(&update, &config.folder, &source)
            .await
            .map(Some),
        None => {
            install::clean(&config.folder);
            Ok(None)
        }
    }
}

impl Updates {
    /// After the end of the engine. The new version starts with the next start of the user.
    pub fn install(self, work: Work) {
        let ready = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(ready) = ready else {
            return;
        };
        if !work.may_end() || REPLACED.load(Ordering::Relaxed) {
            tracing::info!("the update waits for another time");
            return;
        }
        match ready.start(false) {
            Ok(()) => tracing::info!("the installer of the update was started"),
            Err(e) => tracing::warn!(error = %e, "the installer did not start"),
        }
    }
}
