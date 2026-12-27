use crate::{
    Result,
    config::ProgramSounds,
    media::{EncodedPacket, ProcessIdentity, TrackId},
    programs::TrackNames,
    voice::loudness,
};
use async_trait::async_trait;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Tests only: id of the output device that is played to and recorded instead of the
/// default one. A device that is missing means an error and silence, never the default.
pub const ENV_TEST_OUTPUT: &str = "MEDALCRAFT_TEST_AUDIO_OUTPUT";

/// In `ENV_TEST_OUTPUT`: everything plays as usual, but no device gets the sound.
pub const SILENT_OUTPUT: &str = "silent";

/// `Some` whenever the variable is there: a mistake in it must not reach the speakers.
pub fn test_output() -> Option<String> {
    std::env::var_os(ENV_TEST_OUTPUT).map(|id| id.to_string_lossy().trim().to_owned())
}

/// Why nothing is played or recorded; the user interface knows this text.
pub fn no_test_output(id: &str) -> String {
    format!("no audio output {id:?} from {ENV_TEST_OUTPUT}")
}

/// Start of a problem of a route; the names of the programs that play follow. The user
/// interface knows this text.
pub const NO_GAME_SOUND: &str = "no sound of the game was found; playing now: ";

/// The system gives no track with the conversation. The user interface knows this text.
pub const NO_VOICE_TRACK: &str =
    "the conversation is recorded together with the game: it cannot be separated here";

/// Several programs for talking play at once and the system can leave out only one; the
/// names of those that got into the track of the game follow. The user interface knows this.
pub const VOICE_IN_GAME: &str = "only one voice program can be left out; also in the game track: ";

/// The system gives no tracks for the programs. The user interface knows this text.
pub const NO_PROGRAM_TRACKS: &str =
    "all programs are recorded in one track: they cannot be separated here";

/// Programs inside of others whose sound cannot be told apart; the names follow. The user
/// interface knows this text.
pub const SHARED_SOUND: &str = "these programs share one track, because one started the other: ";

/// The tracks have less sound than the computer plays. The user interface knows this text.
pub const SOUND_IS_MISSING: &str = "a part of the sound of the computer is not in any track";

#[derive(Clone, Debug)]
pub struct AudioStream {
    pub id: String,
    pub process: Option<ProcessIdentity>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioSource {
    Application {
        process: ProcessIdentity,
        include_children: bool,
    },
    /// Loopback of the default output device (everything the user hears).
    SystemOutput,
    /// Everything the user hears except the programs with these file names.
    SystemWithout(Vec<String>),
    /// All running programs with these file names, now or later. Silence while there are none.
    Programs(Vec<String>),
    /// Every program on its own track, all in packets of `TrackId::PROGRAMS`.
    EveryProgram(ProgramSounds),
    /// "default" or a backend device identifier.
    Microphone(String),
    /// Synthetic sine; diagnostics and headless tests.
    TestTone { frequency_hz: u32 },
}

#[derive(Clone, Debug, PartialEq)]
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

impl AudioPacket {
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.frames() as f64 / f64::from(self.sample_rate.max(1)))
    }
}

/// How loud every track has been since somebody looked. Nothing is measured while nobody does.
#[derive(Debug, Default)]
pub struct Levels(Mutex<Measured>);

#[derive(Debug, Default)]
struct Measured {
    asked: Option<Instant>,
    loud: BTreeMap<TrackId, f32>,
}

impl Levels {
    /// Whoever looks does it more often than this.
    const PATIENCE: Duration = Duration::from_secs(1);

    fn lock(&self) -> MutexGuard<'_, Measured> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn hear(&self, packet: &AudioPacket) {
        let mut measured = self.lock();
        if measured.asked.is_none_or(|t| t.elapsed() > Self::PATIENCE) {
            return;
        }
        let mut note = |track, level: f32| {
            let loudest = measured.loud.entry(track).or_default();
            *loudest = loudest.max(level);
        };
        if packet.track != TrackId::PROGRAMS {
            return note(packet.track, loudness(packet.samples.iter().copied()));
        }
        let channels = usize::from(packet.channels);
        for n in 0..channels / 2 {
            let frames = packet.samples.chunks_exact(channels);
            let own = frames.flat_map(|f| [f[2 * n], f[2 * n + 1]]);
            note(TrackId::program(n as u8), loudness(own));
        }
    }

    /// The loudest moments since the last call, 0..=1; a track without sound may be missing.
    pub fn take(&self) -> BTreeMap<TrackId, f32> {
        let mut measured = self.lock();
        measured.asked = Some(Instant::now());
        std::mem::take(&mut measured.loud)
    }
}

#[derive(Clone, Debug)]
pub struct AudioCapabilities {
    pub per_application: bool,
    pub process_tree: bool,
    /// `AudioSource::SystemWithout` works.
    pub system_without: bool,
    /// `AudioSource::EveryProgram` works.
    pub every_program: bool,
    pub separate_tracks: bool,
}

#[async_trait]
pub trait AudioCapturer: Send + Sync {
    fn capabilities(&self) -> Result<AudioCapabilities>;
    async fn list_streams(&self) -> Result<Vec<AudioStream>>;
    /// Configure before start; reject routes that would mix or duplicate track IDs.
    fn separate_tracks(&mut self, routes: Vec<TrackRoute>) -> Result<()>;
    /// Start every configured route and return; PCM flows until cancel/stop.
    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()>;
    /// Why a running route has no sound, when the source knows it.
    fn problem(&self) -> Option<String> {
        None
    }
    /// Whose the tracks of the programs are; filled while recording.
    fn programs(&self) -> TrackNames {
        TrackNames::default()
    }
    /// Give out the tracks of the programs from the beginning again. Without it a program has
    /// the same track in the next session, for a recording that goes on.
    fn forget_programs(&mut self) {}
    /// Running games as (file name, name): a program among them counts as a game.
    fn games(&self, _games: Vec<(String, String)>) {}
    async fn stop(&mut self) -> Result<()>;
}

/// Worker turning PCM into encoded packets on the session clock. Fills gaps with
/// silence so every track stays continuous even when a loopback source is idle.
#[async_trait]
pub trait AudioEncoder: Send {
    /// Before `start`: tell here how loud the sound that comes in is.
    fn measure(&mut self, _levels: Arc<Levels>) {}
    async fn start(
        &mut self,
        input: mpsc::Receiver<AudioPacket>,
        output: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn stop(&mut self) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_measured_only_for_somebody() {
        let packet = |track, channels: u16, samples: Vec<f32>| AudioPacket {
            track,
            pts: Duration::ZERO,
            sample_rate: 48_000,
            channels,
            samples: samples.into(),
        };
        let levels = Levels::default();
        let game = packet(TrackId::GAME_AUDIO, 2, vec![1.0; 960]);
        levels.hear(&game);
        assert!(levels.take().is_empty(), "nobody looked");
        levels.hear(&game);
        levels.hear(&packet(TrackId::GAME_AUDIO, 2, vec![0.0; 960]));
        assert_eq!(levels.take()[&TrackId::GAME_AUDIO], 1.0, "the loudest");
        assert!(levels.take().is_empty(), "from the beginning again");
        // Every program on its own: only the second one plays.
        levels.hear(&packet(
            TrackId::PROGRAMS,
            4,
            [0.0, 0.0, 1.0, 1.0].repeat(480),
        ));
        let loud = levels.take();
        assert_eq!(loud[&TrackId::program(0)], 0.0);
        assert_eq!(loud[&TrackId::program(1)], 1.0);
    }
}
