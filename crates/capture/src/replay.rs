use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    media::{Clip, EncodedPacket},
    video::{ReplayBuffer, ReplayConfig},
};
use std::{path::PathBuf, time::Duration};
#[derive(Default)]
pub struct StubReplayBuffer;
#[async_trait]
impl ReplayBuffer for StubReplayBuffer {
    fn configure(&mut self, _: ReplayConfig) -> Result<()> {
        Err(Error::NotImplemented("replay configuration"))
    }
    fn push(&mut self, _: EncodedPacket) -> Result<()> {
        Err(Error::NotImplemented("GOP ring"))
    }
    async fn save_last(&mut self, _: Duration, _: PathBuf) -> Result<Clip> {
        Err(Error::NotImplemented("clip snapshot"))
    }
    fn clear(&mut self) {}
}
