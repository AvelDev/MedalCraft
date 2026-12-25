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
    pub const VOICE: TrackId = TrackId(3);
    /// One track made of several, or a track of an unknown file.
    pub const MIXED: TrackId = TrackId(9);
}

/// What a track of sound holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sound {
    Game,
    /// Programs for talking, Discord for example.
    Voice,
    Microphone,
}

impl Sound {
    /// In the order of the tracks in a file.
    pub const ALL: [Sound; 3] = [Self::Game, Self::Voice, Self::Microphone];

    pub fn track(self) -> TrackId {
        match self {
            Self::Game => TrackId::GAME_AUDIO,
            Self::Voice => TrackId::VOICE,
            Self::Microphone => TrackId::MICROPHONE,
        }
    }

    pub fn of(track: TrackId) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.track() == track)
    }

    /// Name of the track in the file. Players show it, and it tells the tracks apart later.
    pub fn title(self) -> &'static str {
        match self {
            Self::Game => "Gra",
            Self::Voice => "Rozmowa",
            Self::Microphone => "Mikrofon",
        }
    }

    /// Tracks of a file from their names, and whether the names say what they are. Without
    /// such names it is the game first and the microphone second, as in the older versions.
    pub fn from_titles(titles: &[String]) -> (Vec<Self>, bool) {
        let named: Option<Vec<Self>> = titles
            .iter()
            .map(|t| Self::ALL.into_iter().find(|s| s.title() == t))
            .collect();
        if let Some(found) = named
            .filter(|f| !f.is_empty() && f.iter().enumerate().all(|(i, s)| !f[..i].contains(s)))
        {
            return (found, true);
        }
        let old = !titles.is_empty() && titles.iter().all(|t| t == "Game" || t == "Microphone");
        (Self::unnamed(titles.len()), old)
    }

    pub fn unnamed(count: usize) -> Vec<Self> {
        [Self::Game, Self::Microphone][..count.min(2)].to_vec()
    }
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
    /// Pictures per second of a source that gives one only when something changes. The file
    /// says so, because a picture in it may stay for long.
    pub held_fps: Option<u32>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_tracks_apart_by_their_names() {
        use Sound::*;
        let read =
            |t: &[&str]| Sound::from_titles(&t.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        assert_eq!(
            read(&["Mikrofon", "Gra", "Rozmowa"]),
            (vec![Microphone, Game, Voice], true)
        );
        assert_eq!(read(&["Rozmowa"]), (vec![Voice], true));
        assert_eq!(
            read(&["Game", "Microphone"]),
            (vec![Game, Microphone], true)
        );
        // Somebody else's file, or names that do not tell the tracks apart.
        for other in [
            ["SoundHandler", "x", "y"],
            ["Gra", "Gra", "Mikrofon"],
            ["Gra", "", ""],
        ] {
            assert_eq!(read(&other), (vec![Game, Microphone], false), "{other:?}");
        }
        assert_eq!(read(&[]), (vec![], false));
        for s in Sound::ALL {
            assert_eq!(Sound::of(s.track()), Some(s));
        }
    }
}
