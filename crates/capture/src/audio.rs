use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    audio::{AudioCapabilities, AudioCapturer, AudioPacket, AudioStream, TrackRoute},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
#[derive(Default)]
pub struct StubAudioCapturer;
#[async_trait]
impl AudioCapturer for StubAudioCapturer {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        Err(Error::NotImplemented("audio probe"))
    }
    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        Err(Error::NotImplemented("audio streams"))
    }
    fn separate_tracks(&mut self, _: Vec<TrackRoute>) -> Result<()> {
        Err(Error::NotImplemented("track routing"))
    }
    async fn capture_app_audio(
        &mut self,
        _: mpsc::Sender<AudioPacket>,
        _: CancellationToken,
    ) -> Result<()> {
        Err(Error::NotImplemented("application audio"))
    }
    async fn stop(&mut self) -> Result<()> {
        Ok(())
    }
}
