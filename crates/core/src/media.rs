use crate::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};
use tokio::sync::mpsc;

/// PID plus birth time prevents PID reuse from selecting another process.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub started_at_unix_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackId(pub u32);

impl TrackId {
    pub const VIDEO: TrackId = TrackId(0);
    pub const GAME_AUDIO: TrackId = TrackId(1);
    pub const MICROPHONE: TrackId = TrackId(2);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
    Aac,
    Opus,
}

impl Codec {
    pub fn is_video(self) -> bool {
        matches!(self, Self::H264 | Self::Hevc | Self::Av1)
    }
}

#[derive(Clone, Debug)]
pub struct EncodedPacket {
    pub track: TrackId,
    pub codec: Codec,
    /// Shared monotonic session clock; preserve PTS/DTS for B-frame reordering.
    pub pts: Duration,
    pub dts: Duration,
    pub duration: Duration,
    pub keyframe: bool,
    pub data: std::sync::Arc<[u8]>,
}

impl EncodedPacket {
    pub fn end(&self) -> Duration {
        self.pts + self.duration
    }
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub path: PathBuf,
    pub duration: Duration,
    pub tracks: Vec<TrackId>,
}

#[derive(Clone, Debug, Default)]
pub struct MuxOptions {
    /// Downmix every audio track into one when writing the clip.
    pub mix_audio: bool,
    /// Human-readable stream titles stored in the container.
    pub track_titles: Vec<(TrackId, String)>,
}

/// Initialize codec extradata, rebase timestamps, write a temporary file, then atomic rename.
/// Runs on a worker task, never on a capture thread.
#[async_trait]
pub trait ClipMuxer: Send + Sync {
    async fn write(
        &self,
        packets: Vec<EncodedPacket>,
        destination: PathBuf,
        options: MuxOptions,
    ) -> Result<Clip>;
}

/// One long recording. It becomes several files only when the picture format changes on
/// the way, because one MP4 track cannot hold two formats.
pub struct RecordingRequest {
    /// Tracks to wait for before the first file starts.
    pub tracks: Vec<TrackId>,
    pub options: MuxOptions,
    /// Path for a file whose first picture has this time on the session clock.
    pub next_file: Box<dyn FnMut(Duration) -> Result<PathBuf> + Send>,
    /// Receives every finished file; may be called from another thread.
    pub finished: Arc<dyn Fn(Clip) + Send + Sync>,
    /// Bytes received so far.
    pub bytes: Arc<AtomicU64>,
}

/// Writes encoded packets to disk while they arrive. A file cut off by a crash or a power
/// loss stays playable.
pub trait StreamRecorder: Send + Sync {
    /// Blocks until the channel closes and every file is finished. After an error the
    /// files written so far have still been reported.
    fn record(
        &self,
        request: RecordingRequest,
        packets: mpsc::Receiver<EncodedPacket>,
    ) -> Result<()>;
    /// Finish a file whose writer was killed.
    fn repair(&self, path: &Path) -> Result<Clip>;
}
