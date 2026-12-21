use crate::{
    Result,
    media::{Clip, Codec, EncodedPacket, ProcessIdentity},
};
use async_trait::async_trait;
use std::{path::PathBuf, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderBackend {
    Nvenc,
    Vaapi,
    Amf,
    QuickSync,
    Software,
}
#[derive(Clone, Debug)]
pub struct EncoderCapability {
    pub backend: EncoderBackend,
    pub codecs: Vec<Codec>,
    pub gpu_import: bool,
}
#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub backend: EncoderBackend,
    pub codec: Codec,
    pub bitrate: u32,
    pub keyframe_interval: Duration,
}
#[derive(Clone, Debug)]
pub enum CaptureTarget {
    /// Backend must resolve it to a permitted native source; not a universal window handle.
    Process(ProcessIdentity),
    PortalSelection,
    Display(String),
    Window(String),
}
#[derive(Clone, Debug)]
pub struct VideoConfig {
    pub target: CaptureTarget,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub encoder: EncoderConfig,
}
#[derive(Clone, Debug)]
pub struct ReplayConfig {
    pub duration: Duration,
    pub max_bytes: usize,
}
/// Native frame lifetime, device, fences and thread affinity stay inside the adapter.
/// This contract emits encoded packets, never copies raw GPU frames through Tokio.
#[async_trait]
pub trait VideoCapturer: Send {
    async fn start(
        &mut self,
        config: VideoConfig,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn stop(&mut self) -> Result<()>;
    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer;
    fn hardware_encoder(&self) -> &dyn HardwareEncoder;
}
pub trait HardwareEncoder: Send + Sync {
    /// Probe runtime drivers, device and codec support. No silent software fallback.
    fn capabilities(&self) -> Result<Vec<EncoderCapability>>;
}
#[async_trait]
pub trait ReplayBuffer: Send {
    fn configure(&mut self, config: ReplayConfig) -> Result<()>;
    /// Evict whole GOPs within both limits. Audio/video share the same clock.
    fn push(&mut self, packet: EncodedPacket) -> Result<()>;
    /// Snapshot a decodable GOP-aligned range; mux off the capture thread.
    async fn save_last(&mut self, duration: Duration, destination: PathBuf) -> Result<Clip>;
    fn clear(&mut self);
}
