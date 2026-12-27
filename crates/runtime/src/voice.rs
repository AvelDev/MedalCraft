//! Clips saved with the voice: what the system can do, and the files that are downloaded.
use medalcraft_capture::ffmpeg::Ffmpeg;
use medalcraft_core::{
    Result,
    config::Settings,
    voice::{Phrase, VoiceListener},
};
use medalcraft_engine::config::voice_path;
use medalcraft_voice::{VoskListener, files};
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

pub use files::Plan;

/// The Flatpak has no access to the network, so nothing could be downloaded there.
pub fn is_available() -> bool {
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    if medalcraft_platform::linux::sandbox::inside() {
        return false;
    }
    files::SUPPORTED && cfg!(any(target_os = "linux", feature = "windows-native"))
}

/// Room on the disk and memory while it listens, in MB.
pub fn needs(config: &Path) -> (u64, u64) {
    files::needs(&voice_path(config))
}

pub fn is_installed(config: &Path) -> bool {
    files::installed(&voice_path(config))
}

/// See `files::install`. Not inside a Tokio runtime.
pub fn install(
    config: &Path,
    polish: bool,
    progress: &(dyn Fn(u64, u64) + Sync),
    cancel: &CancellationToken,
) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(files::install(
        &voice_path(config),
        polish,
        progress,
        cancel,
    ))
}

/// What of the phrases can be heard. Reads files.
pub fn plan(config: &Path, phrases: &[Phrase]) -> Result<Plan> {
    let texts: Vec<_> = phrases.iter().map(|p| p.text.clone()).collect();
    files::plan(&voice_path(config), &texts)
}

pub(crate) fn forget(config: &Path) -> Result<()> {
    files::forget(&voice_path(config))
}

pub(crate) fn listener(
    settings: &Settings,
    ffmpeg: &Ffmpeg,
    config: &Path,
) -> Option<Box<dyn VoiceListener>> {
    if !is_available() {
        return None;
    }
    // A stream of its own: clips may be recorded without the microphone.
    let (settings, ffmpeg) = (settings.clone(), ffmpeg.clone());
    let microphone = Arc::new(move || crate::audio_capturer(&settings, &ffmpeg));
    Some(Box::new(VoskListener::new(voice_path(config), microphone)))
}
