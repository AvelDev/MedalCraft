//! The keys of the live stream. They are kept only in the keyring of the system.
use medalcraft_capture::{ffmpeg::Ffmpeg, live::FfmpegLiveStreamer};
use medalcraft_cloud::credentials::{CredentialStore, KeyringCredentialStore};
use medalcraft_core::{
    Error, Result,
    live::{LiveService, LiveStreamer},
};
use medalcraft_engine::config::profile;
use std::{path::Path, sync::Arc};

/// The longest that the Credential Manager of Windows takes is 2560 bytes in UTF-16.
const LONGEST: usize = 1000;

/// The keyring may be locked and ask the user, so nothing here belongs on the UI thread.
#[derive(Clone)]
pub struct StreamKeys(Arc<dyn CredentialStore>);

impl StreamKeys {
    /// `config` is the settings file in use: another file has other keys.
    pub fn new(config: &Path) -> Self {
        let store = KeyringCredentialStore::new(profile(config).as_deref());
        Self(Arc::new(store))
    }

    /// Forgotten with the program; for tests.
    pub fn in_memory() -> Self {
        Self(Arc::new(
            medalcraft_cloud::credentials::MemoryCredentialStore::default(),
        ))
    }

    fn name(service: LiveService) -> String {
        format!("live-{}", service.id())
    }

    /// Whether there is one. The key itself is never given to a front-end.
    pub fn has(&self, service: LiveService) -> Result<bool> {
        Ok(self.get(service)?.is_some())
    }

    fn get(&self, service: LiveService) -> Result<Option<String>> {
        self.0.get(&Self::name(service))
    }

    /// An empty one removes it.
    pub fn set(&self, service: LiveService, key: &str) -> Result<()> {
        let key = key.trim();
        if key.is_empty() {
            return self.0.remove(&Self::name(service));
        }
        // An address or a whole page copied by mistake
        if key.len() > LONGEST || key.contains("://") || key.chars().any(char::is_whitespace) {
            return Err(Error::config("this is not a stream key"));
        }
        self.0.set(&Self::name(service), key)
    }

    pub fn forget(&self) -> Result<()> {
        let mut result = Ok(());
        for service in LiveService::ALL {
            result = result.and(self.0.remove(&Self::name(service)));
        }
        result
    }
}

/// The Flatpak has no network.
pub fn is_available() -> bool {
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    if medalcraft_platform::linux::sandbox::inside() {
        return false;
    }
    true
}

pub(crate) fn streamer(ffmpeg: Ffmpeg, config: &Path) -> Arc<dyn LiveStreamer> {
    let keys = StreamKeys::new(config);
    let read = move |service| keys.get(service);
    Arc::new(FfmpegLiveStreamer::new(ffmpeg, Arc::new(read)))
}

pub(crate) fn forget(config: &Path) -> Result<()> {
    StreamKeys::new(config).forget()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_has_its_own_key() {
        let keys = StreamKeys::in_memory();
        assert!(!keys.has(LiveService::Kick).unwrap());
        keys.set(LiveService::Kick, " live_1?x=1 \n").unwrap();
        assert_eq!(
            keys.get(LiveService::Kick).unwrap().as_deref(),
            Some("live_1?x=1")
        );
        assert!(!keys.has(LiveService::Twitch).unwrap());
        for bad in ["rtmp://a/b", "two words", &"x".repeat(2000)] {
            let e = keys.set(LiveService::Twitch, bad).unwrap_err().to_string();
            assert!(!e.contains(bad), "{e}");
        }
        keys.set(LiveService::Twitch, "a").unwrap();
        keys.set(LiveService::Kick, "").unwrap();
        assert!(!keys.has(LiveService::Kick).unwrap());
        keys.forget().unwrap();
        assert!(!keys.has(LiveService::Twitch).unwrap());
    }
}
