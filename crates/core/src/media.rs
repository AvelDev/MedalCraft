use crate::{
    Result,
    programs::{Category, Program, TrackNames},
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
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
    /// PCM of all programs in one packet, two channels for each track. The encoder makes
    /// `TrackId::program` of it, and no file has it.
    pub const PROGRAMS: TrackId = TrackId(20);
    const FIRST_PROGRAM: u32 = 21;

    /// The programs are numbered in a session, and then again in the order of a file.
    pub const fn program(number: u8) -> TrackId {
        TrackId(Self::FIRST_PROGRAM + number as u32)
    }

    pub fn program_number(self) -> Option<u8> {
        u8::try_from(self.0.checked_sub(Self::FIRST_PROGRAM)?).ok()
    }
}

/// What a track of sound holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sound {
    Game,
    /// Programs for talking, Discord for example.
    Voice,
    Microphone,
    /// One program, by its number among the programs of the file. `Program` says which.
    Program(u8),
}

impl Sound {
    /// Those with a fixed place, in the order of the tracks in a file. The programs come
    /// before the microphone.
    pub const ALL: [Sound; 3] = [Self::Game, Self::Voice, Self::Microphone];

    pub fn track(self) -> TrackId {
        match self {
            Self::Game => TrackId::GAME_AUDIO,
            Self::Voice => TrackId::VOICE,
            Self::Microphone => TrackId::MICROPHONE,
            Self::Program(n) => TrackId::program(n),
        }
    }

    pub fn of(track: TrackId) -> Option<Self> {
        if let Some(n) = track.program_number() {
            return Some(Self::Program(n));
        }
        Self::ALL.into_iter().find(|s| s.track() == track)
    }

    /// Name of the track in the file. Players show it, and it tells the tracks apart later.
    /// A program has a better one, see `Program::title`. Files of all versions have these Polish
    /// names, so they never change.
    pub fn title(self) -> &'static str {
        match self {
            Self::Game => "Gra",
            Self::Voice => "Rozmowa",
            Self::Microphone => "Mikrofon",
            Self::Program(_) => "Program",
        }
    }

    /// Tracks of a file from their names. Without names that say what they are it is the game
    /// first and the microphone second, as in the older versions.
    pub fn from_titles(titles: &[String]) -> Named {
        let mut programs = Vec::new();
        let sounds: Option<Vec<Self>> = titles
            .iter()
            .map(|t| {
                if let Some(program) = Program::from_title(t) {
                    programs.push(program);
                    return u8::try_from(programs.len() - 1).ok().map(Self::Program);
                }
                Self::ALL.into_iter().find(|s| s.title() == t)
            })
            .collect();
        if let Some(sounds) = sounds
            .filter(|f| !f.is_empty() && f.iter().enumerate().all(|(i, s)| !f[..i].contains(s)))
        {
            return Named {
                sounds,
                programs,
                named: true,
            };
        }
        Named {
            sounds: Self::unnamed(titles.len()),
            programs: Vec::new(),
            named: !titles.is_empty() && titles.iter().all(|t| t == "Game" || t == "Microphone"),
        }
    }

    pub fn unnamed(count: usize) -> Vec<Self> {
        [Self::Game, Self::Microphone][..count.min(2)].to_vec()
    }
}

/// What the names of the tracks in a file say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub sounds: Vec<Sound>,
    /// `Sound::Program(n)` is the n-th of them.
    pub programs: Vec<Program>,
    /// The names say what the tracks are.
    pub named: bool,
}

/// Place of a track of sound in a file: the game first, the microphone last.
pub fn sound_order(track: TrackId, programs: &TrackNames) -> (u8, Category, TrackId) {
    let category = programs
        .program(track)
        .map_or(Category::Other, |p| p.category);
    let place = match Sound::of(track) {
        Some(Sound::Game) => 0,
        Some(Sound::Voice) => 1,
        Some(Sound::Program(_)) => 2,
        Some(Sound::Microphone) => 3,
        None => 4,
    };
    (place, category, track)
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

/// A file with packets that left the memory.
pub trait PacketFile: Send + Sync + std::fmt::Debug {
    fn read(&self, at: u64, to: &mut [u8]) -> Result<()>;
}

/// The bytes of a packet, in the memory or in a file that lives as long as somebody needs it.
#[derive(Clone, Debug)]
pub enum PacketData {
    Memory(Arc<[u8]>),
    File {
        file: Arc<dyn PacketFile>,
        at: u64,
        len: u32,
    },
}

impl PacketData {
    pub fn len(&self) -> usize {
        match self {
            Self::Memory(data) => data.len(),
            Self::File { len, .. } => *len as usize,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Without waiting, for packets that come straight from an encoder: those are never in a
    /// file. Nothing for one that is.
    pub fn fresh(&self) -> &[u8] {
        match self {
            Self::Memory(data) => data,
            Self::File { .. } => &[],
        }
    }

    /// Reads the disk when they are not in the memory, so not for a thread that must not wait.
    pub fn bytes(&self) -> Result<Cow<'_, [u8]>> {
        match self {
            Self::Memory(data) => Ok(Cow::Borrowed(data)),
            Self::File { file, at, len } => {
                let mut data = vec![0; *len as usize];
                file.read(*at, &mut data)?;
                Ok(Cow::Owned(data))
            }
        }
    }
}

impl From<Vec<u8>> for PacketData {
    fn from(data: Vec<u8>) -> Self {
        Self::Memory(data.into())
    }
}

impl From<Arc<[u8]>> for PacketData {
    fn from(data: Arc<[u8]>) -> Self {
        Self::Memory(data)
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
    pub data: PacketData,
}

impl EncodedPacket {
    pub fn end(&self) -> Duration {
        self.pts + self.duration
    }

    /// A frame of digital silence. One of AAC has 13 bytes with its header, or 28 with the name
    /// of the encoder; the quietest sound that can be heard needs more.
    pub fn is_silence(&self) -> bool {
        self.codec == Codec::Aac && self.data.len() <= SILENT_FRAME
    }
}

/// With the header of 7 bytes that a frame has outside of MP4.
pub const SILENT_FRAME: usize = 30;

#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub path: PathBuf,
    pub duration: Duration,
    pub tracks: Vec<TrackId>,
    /// Those of `TrackId::program(n)` in `tracks`.
    pub programs: Vec<Program>,
}

#[derive(Clone, Debug, Default)]
pub struct MuxOptions {
    /// Downmix every audio track into one when writing the clip.
    pub mix_audio: bool,
    /// Turn down loud moments of that mix instead of cutting them off.
    pub limiter: bool,
    /// Human-readable stream titles stored in the container.
    pub track_titles: Vec<(TrackId, String)>,
    /// Whose the tracks of the programs are, known best at the end.
    pub programs: TrackNames,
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
    /// Finish a file whose writer was killed. `programs`: as in the options it was made with.
    fn repair(&self, path: &Path, programs: &TrackNames) -> Result<Clip>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_tracks_apart_by_their_names() {
        use Sound::*;
        let read = |t: &[&str]| {
            let read = Sound::from_titles(&t.iter().map(|t| t.to_string()).collect::<Vec<_>>());
            (read.sounds, read.named)
        };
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
        for s in Sound::ALL.into_iter().chain([0, 7, 60].map(Program)) {
            assert_eq!(Sound::of(s.track()), Some(s));
        }
        assert_eq!(Sound::of(TrackId::PROGRAMS), None);
        // Two browsers and a microphone; the programs count on their own.
        let titles = [
            "Przeglądarka: Edge [msedge.exe]",
            "Przeglądarka: Chrome [chrome.exe]",
            "Mikrofon",
        ];
        let tracks = Sound::from_titles(&titles.map(Into::into));
        assert_eq!(tracks.sounds, [Program(0), Program(1), Microphone]);
        assert_eq!(tracks.programs[1].file, "chrome.exe");
        assert!(tracks.named);
    }
}
