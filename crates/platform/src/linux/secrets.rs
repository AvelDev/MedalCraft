//! Consents to see the screen, kept like passwords in the Secret Service. Whoever has one
//! can watch the screen without asking, so the values never reach the settings or the logs.
use std::{collections::HashMap, sync::Arc, sync::Mutex, sync::PoisonError, time::Duration};

/// The keyring may wait for its password.
const PATIENCE: Duration = Duration::from_secs(60);

pub(super) fn screen_key(window: bool, once: bool) -> &'static str {
    match (window, once) {
        // Picked for a recording of the screen, which leaves the usual choice alone.
        (_, true) => "screen-once",
        (true, _) => "screen-window",
        _ => "screen-monitor",
    }
}

/// The second picture is another monitor or window.
pub(super) fn second_key(window: bool) -> &'static str {
    if window {
        "second-window"
    } else {
        "second-monitor"
    }
}

/// Without a keyring the consents last until the application ends.
pub(super) struct Secrets {
    service: String,
    known: Arc<Mutex<HashMap<&'static str, Option<String>>>>,
    /// Two writes must not end in the wrong order.
    writing: Arc<Mutex<()>>,
}

impl Secrets {
    pub fn new(profile: Option<&str>) -> Self {
        Self {
            // The same name as for the sign-in to the cloud.
            service: profile.map_or("MedalCraft".into(), |p| format!("MedalCraft {p}")),
            known: Arc::default(),
            writing: Arc::default(),
        }
    }

    pub async fn get(&self, key: &'static str) -> Option<String> {
        let known = |k: &Self| k.known.lock().ok()?.get(key).cloned();
        if let Some(value) = known(self) {
            return value;
        }
        let service = self.service.clone();
        let read = tokio::task::spawn_blocking(move || {
            keyring::Entry::new(&service, key).and_then(|e| e.get_password())
        });
        match tokio::time::timeout(PATIENCE, read).await {
            Ok(Ok(Ok(value))) => Some(value),
            Ok(Ok(Err(keyring::Error::NoEntry))) => None,
            _ => {
                tracing::warn!("no keyring: the desktop will ask about the screen again");
                None
            }
        }
    }

    fn remember(&self, key: &'static str, value: Option<String>) {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, value.clone());
        let (service, known) = (self.service.clone(), Arc::clone(&self.known));
        let writing = Arc::clone(&self.writing);
        tokio::task::spawn_blocking(move || {
            let _one = writing.lock().unwrap_or_else(PoisonError::into_inner);
            let newest = known.lock().unwrap_or_else(PoisonError::into_inner);
            if newest.get(key) != Some(&value) {
                return;
            }
            drop(newest);
            let result = keyring::Entry::new(&service, key).and_then(|e| match &value {
                Some(v) => e.set_password(v),
                None => e.delete_credential(),
            });
            if let Err(e) = result
                && !matches!(e, keyring::Error::NoEntry)
            {
                tracing::warn!("the keyring did not store the consent to see the screen");
            }
        });
    }

    pub fn set(&self, key: &'static str, value: String) {
        self.remember(key, Some(value));
    }

    pub fn remove(&self, key: &'static str) {
        self.remember(key, None);
    }
}

/// Forget the consents of a profile. Not for a running application.
pub fn forget(profile: Option<&str>) -> medalcraft_core::Result<()> {
    let service = Secrets::new(profile).service;
    for key in [
        screen_key(false, false),
        screen_key(true, false),
        screen_key(false, true),
        second_key(false),
        second_key(true),
    ] {
        match keyring::Entry::new(&service, key).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => {
                return Err(medalcraft_core::Error::Storage(format!(
                    "secure storage delete failed: {e}"
                )));
            }
        }
    }
    Ok(())
}
