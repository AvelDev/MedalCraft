use crate::{
    Result,
    media::{ProcessIdentity, TrackId},
};
use async_trait::async_trait;
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct AudioStream {
    pub id: String,
    pub process: Option<ProcessIdentity>,
    pub name: String,
}
#[derive(Clone, Debug)]
pub enum AudioSource {
    Application {
        process: ProcessIdentity,
        include_children: bool,
    },
    Microphone(String),
}
#[derive(Clone, Debug)]
pub struct TrackRoute {
    pub source: AudioSource,
    pub track: TrackId,
}
#[derive(Clone, Debug)]
pub struct AudioPacket {
    pub track: TrackId,
    pub pts: Duration,
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved f32 PCM. A worker owns resampling/encoding, not the RT callback.
    pub samples: Arc<[f32]>,
}
#[derive(Clone, Debug)]
pub struct AudioCapabilities {
    pub per_application: bool,
    pub process_tree: bool,
    pub separate_tracks: bool,
}
#[async_trait]
pub trait AudioCapturer: Send {
    fn capabilities(&self) -> Result<AudioCapabilities>;
    async fn list_streams(&self) -> Result<Vec<AudioStream>>;
    /// Configure before start; reject routes that would mix or duplicate track IDs.
    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()>;
    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn stop(&mut self) -> Result<()>;
}
