use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

/// PID plus birth time prevents PID reuse from selecting another process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub started_at_unix_ms: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
    Aac,
    Opus,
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
#[derive(Clone, Debug)]
pub struct Clip {
    pub path: PathBuf,
    pub duration: Duration,
    pub tracks: Vec<TrackId>,
}
