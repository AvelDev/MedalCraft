use async_trait::async_trait;
use medalcraft_core::{
    Result,
    media::{Clip, EncodedPacket},
};
use std::path::PathBuf;
/// Initialize codec extradata, rebase timestamps, write a temporary file, then atomic rename.
#[async_trait]
pub trait ClipMuxer: Send {
    async fn write(&mut self, packets: Vec<EncodedPacket>, destination: PathBuf) -> Result<Clip>;
}
