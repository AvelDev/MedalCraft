use crate::{encoder::StubHardwareEncoder, replay::StubReplayBuffer};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    media::EncodedPacket,
    video::{HardwareEncoder, ReplayBuffer, VideoCapturer, VideoConfig},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
#[derive(Default)]
pub struct StubVideoCapturer {
    replay: StubReplayBuffer,
    encoder: StubHardwareEncoder,
}
#[async_trait]
impl VideoCapturer for StubVideoCapturer {
    async fn start(
        &mut self,
        _: VideoConfig,
        _: mpsc::Sender<EncodedPacket>,
        _: CancellationToken,
    ) -> Result<()> {
        Err(Error::NotImplemented("video capture"))
    }
    async fn stop(&mut self) -> Result<()> {
        Ok(())
    }
    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer {
        &mut self.replay
    }
    fn hardware_encoder(&self) -> &dyn HardwareEncoder {
        &self.encoder
    }
}
