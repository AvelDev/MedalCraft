//! Composition ports. Engine owns workers; UI never owns native capture handles.
//!
//! One task owns every adapter and reacts to commands, game events, hotkeys, finished
//! saves and a health tick. State is published through a `watch` channel and discrete
//! notifications through a `broadcast` channel, so any number of front-ends can attach.
mod camera;
pub mod config;
pub mod disclosure;
mod events;
mod hold;
mod jobs;
mod journal;
mod library;
mod live;
mod only_screen;
mod overwrite;
pub mod policy;
mod recording;
mod saving;
mod screen;
mod second;
mod shrink;
pub mod skins;
pub mod storage;
pub mod uploads;
mod voice;

use camera::CameraPart;
pub use camera::{CameraServices, CameraStatus, NoCamera};
pub use jobs::RenderStatus;
use jobs::{Job, Purpose, Render};
use library::Change;
use medalcraft_core::{
    Error, Result,
    audio::{AudioCapabilities, AudioCapturer, AudioEncoder, Levels, NO_VOICE_TRACK, TrackRoute},
    clock::SessionClock,
    config::{Blend, DetectionSettings, Region, SaveScreens, Settings},
    detection::{Evidence, GameDetector, GameEvent, ProcessInfo, Unsure},
    edit::{ClipEdit, ClipEditor, Layout},
    events::{EventGame, GameEvents, GameNews, Link},
    hold::Holds,
    hotkey::{Chord, HotkeyAction, HotkeyEvent, HotkeyOwner, HotkeyService, Shortcut},
    label,
    library::{
        ClipKind, ClipLibrary, ClipMetadata, ClipPatch, ClipRecord, IconStore, SCREEN,
        program_icon_key,
    },
    live::{LiveEnd, LiveService, LiveStatus, LiveStreamer},
    media::{Clip, ClipMuxer, Codec, EncodedPacket, ProcessIdentity, StreamRecorder, TrackId},
    programs::TrackNames,
    video::{
        CaptureTarget, EncoderBackend, EncoderCapability, EncoderConfig, FrameGrabber, NO_AV1,
        ScreenAccess, VideoCapturer, VideoConfig, select_recording,
    },
    voice::{VoiceEvent, VoiceListener},
};
use recording::Recording;
pub use recording::{RESERVE, RecordingStatus, StopReason};
use saving::{Tail, Written};
pub use screen::Consent;
pub use second::{NoSecond, SecondServices, SecondStatus, same_monitor};
use second::{Second, SecondWake};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;
pub use uploads::{CloudState, UploadSink, UploadSinkFactory, UploadStatus};

pub type DetectorFactory = Box<dyn Fn(&Settings) -> Result<Box<dyn GameDetector>> + Send + Sync>;
pub type AudioEncoderFactory = Box<dyn Fn(&Settings) -> Box<dyn AudioEncoder> + Send + Sync>;

pub struct EngineServices {
    pub video: Box<dyn VideoCapturer>,
    /// For another monitor or program next to the game.
    pub second: Option<SecondServices>,
    /// Of the player, over the clips.
    pub camera: Option<CameraServices>,
    pub audio: Box<dyn AudioCapturer>,
    pub audio_encoder: AudioEncoderFactory,
    pub detector: DetectorFactory,
    pub muxer: Arc<dyn ClipMuxer>,
    pub recorder: Arc<dyn StreamRecorder>,
    pub grabber: Arc<dyn FrameGrabber>,
    /// Where the desktop asks the user before it shows the screen.
    pub screen: Option<Arc<dyn ScreenAccess>>,
    pub library: Arc<dyn ClipLibrary>,
    /// Pictures of the programs that were heard, for the clips.
    pub icons: Option<Arc<dyn IconStore>>,
    pub editor: Arc<dyn ClipEditor>,
    pub hotkeys: Box<dyn HotkeyService>,
    pub uploads: Option<Arc<dyn UploadSinkFactory>>,
    /// Hears the phrases that save clips; missing where the system has nothing for it.
    pub voice: Option<Box<dyn VoiceListener>>,
    pub live: Option<Arc<dyn LiveStreamer>>,
    /// `None` = this build cannot listen to games.
    pub events: Option<Box<dyn GameEvents>>,
    /// Memory of the computer in bytes, which limits how much of it the last moments take.
    pub memory: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    /// Starting a session (portal dialogs, device activation).
    AwaitingPermission,
    Capturing,
    /// A snapshot is being written in the background; capture continues.
    Saving,
    Stopping,
    Faulted(String),
}

#[derive(Clone, Debug)]
// A few of them at a time wait in a queue, so their size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    StartCapture,
    StopCapture,
    SaveClip {
        seconds: Option<u32>,
    },
    /// Write the clip from the last `EngineEvent::SaveFailed` once again.
    RetryClip,
    /// Long recording; starts the capture when nothing is being captured.
    StartRecording,
    StopRecording,
    /// Go live with the destinations from the settings. The front-end has asked the user before
    /// the first time.
    StartLive,
    StopLive,
    /// A long recording of a monitor or of a part of it instead of the game, once. It ends
    /// like any other; the settings stay as they are.
    RecordScreen {
        /// See `video::Monitor::id`; empty = the main one. Where the desktop shares the screen,
        /// the user picks it there.
        monitor: String,
        region: Option<Region>,
    },
    /// The shared screen as a picture (`EngineEvent::ScreenSeen`), to choose a part of it. Only
    /// where the desktop decides what is seen; `anew` = for `RecordScreen`, not for the settings.
    LookAtScreen {
        anew: bool,
    },
    /// A picture of what is or would be recorded.
    TakeScreenshot,
    /// The same as the main hotkey of the action.
    Press(HotkeyAction),
    /// Listen for the phrases without saving clips, and tell how loud it is. Only while the
    /// clips with the voice are on.
    TestVoice(bool),
    /// Show the window of the desktop with the hotkeys, where it decides about them.
    ConfigureHotkeys,
    ReloadSettings(Box<Settings>),
    /// Move to the trash.
    TrashClips(Vec<String>),
    RestoreClips(Vec<String>),
    /// Delete one trashed clip permanently.
    PurgeClip(String),
    EmptyTrash,
    PatchClips {
        ids: Vec<String>,
        patch: ClipPatch,
    },
    CreateAlbum(String),
    DeleteAlbum(String),
    /// Videos and files with exported clips.
    ImportClips(Vec<PathBuf>),
    /// Clips with all that is known about them into one file (`EngineEvent::ClipsExported`).
    ExportClips {
        ids: Vec<String>,
        path: PathBuf,
    },
    /// The sound of a clip as it is edited, in an MP3; answered like `ExportClips`.
    SaveSound {
        id: String,
        path: PathBuf,
    },
    /// Render an edit into a separate clip.
    SaveCopy {
        id: String,
        edit: Box<ClipEdit>,
    },
    /// Put the edited version in the place of the original, which goes to the trash. One file,
    /// or both files of a clip. Answered with `EngineEvent::Overwritten` or `OverwriteFailed`.
    Overwrite(Vec<(String, ClipEdit)>),
    /// Ask for the finished file of a clip; answered with `EngineEvent::FileReady`.
    PrepareFile(String),
    /// The files of these clips to be dragged out of the window (`EngineEvent::DragReady`).
    PrepareDrag(Vec<String>),
    /// Both files of a clip with a second picture (`EngineEvent::BothReady`).
    PrepareBoth {
        id: String,
        /// Limit for each of the files; 0 = none.
        megabytes: u32,
    },
    /// One film of the two pictures (`EngineEvent::FilmReady`).
    PrepareFilm {
        id: String,
        layout: Layout,
        /// 0 = no limit.
        megabytes: u32,
    },
    /// Like `PrepareFile`, with a limit of the size.
    PrepareLimited {
        id: String,
        megabytes: u32,
    },
    /// A part of the clip as a GIF, also answered with `EngineEvent::FileReady`.
    PrepareGif {
        id: String,
        start_ms: u64,
        end_ms: u64,
        megabytes: u32,
    },
    /// Save the picture at a time of the source as a screenshot, as this edit shows it.
    SaveFrame {
        id: String,
        edit: Box<ClipEdit>,
        at_ms: u64,
    },
    /// Ask for a public link, uploading first if needed (`EngineEvent::LinkReady`).
    ShareClip(String),
    /// Cancel rendering and uploading of a clip.
    CancelTransfer(String),
    /// Do not make this new clip smaller.
    KeepSize(String),
    /// The clip that is open now in the player or in the editor: its file must not change.
    HoldClip(Option<String>),
    RenameClip {
        id: String,
        title: String,
    },
    RefreshLibrary,
    /// Delete the files prepared for sharing.
    ClearRenders,
    UploadClip(String),
    CloudSignIn,
    CloudSignOut,
    Shutdown,
}

/// What is in the recorded picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Nothing but the game
    Game,
    /// The monitor, with everything on it
    Screen,
    /// A part of the monitor, with everything in it
    Part,
}

impl Shows {
    fn of(target: &CaptureTarget) -> Self {
        match target {
            CaptureTarget::Monitor { part: Some(_), .. }
            | CaptureTarget::PortalSelection { part: Some(_), .. } => Self::Part,
            CaptureTarget::Display(_)
            | CaptureTarget::Monitor { .. }
            | CaptureTarget::PortalSelection { window: false, .. } => Self::Screen,
            _ => Self::Game,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    CaptureStarted {
        pipeline: String,
        game: Option<String>,
        shows: Shows,
    },
    CaptureStopped,
    CaptureFailed(String),
    /// The chosen second picture is not recorded; the game is. Told once until it changes.
    SecondMissing(NoSecond),
    /// The chosen camera is not recorded; the game is. Told once until it changes.
    CameraMissing(NoCamera),
    /// The game was saved without its second picture. `RetryClip` tries it again.
    SecondNotSaved(String),
    GameDetected(String),
    GameExited(String),
    /// The user has to say whether this program is a game; asked once.
    GameUnsure(Unsure),
    /// A clip was cut out of the memory and is on its way to the disk: the player may be told
    /// at once. `ClipSaved` or `SaveFailed` follows.
    SaveStarted {
        length: Duration,
        game: Option<String>,
        /// As in `ClipSaved`.
        short: bool,
    },
    /// The clip of `SaveStarted` could not be written. `SaveFailed` tells why.
    SaveUndone,
    /// Nothing was done: the same clip is still being written after the last press.
    SaveBusy,
    ClipSaved {
        clip: ClipRecord,
        /// Less was in the memory than was asked for.
        short: bool,
    },
    ScreenshotSaved(ClipRecord),
    ScreenshotFailed(String),
    /// Free bytes; sent once until there is space again.
    LowSpace(u64),
    /// The clips exceed the limit and the automatic clean-up is off.
    OverLimit {
        used: u64,
        limit: u64,
    },
    /// The user moved them to the trash; those that failed are in a `Warning`.
    Trashed(Vec<ClipRecord>),
    /// Clips moved to the trash and deleted from it.
    CleanedUp {
        trashed: usize,
        purged: usize,
    },
    RecordingStarted,
    /// A moment of the recording was marked, this long after its start.
    MarkAdded {
        seconds: u64,
    },
    /// Only a long recording can have marks and none is being made.
    NothingToMark,
    /// The hotkey of the quick settings above the game; the desktop shows or closes them.
    OverlayAsked,
    /// The hotkey of the live stream, and the user has never agreed to one.
    LiveAsked,
    /// It goes out with the first picture that may be shown.
    LiveStarted,
    LiveStopped(LiveEnd),
    LiveFailed(String),
    /// This destination is not live; it is tried again. The others go on.
    LiveLost(LiveService, String),
    LiveBack(LiveService),
    /// The file is being finished.
    RecordingStopped(StopReason),
    /// A change of the picture format on the way makes more than one file.
    RecordingSaved(ClipRecord),
    /// Recorded before the application was killed.
    RecordingRecovered(ClipRecord),
    RecordingFailed(String),
    ClipImported(ClipRecord),
    /// So many clips from one file.
    ClipsImported(usize),
    /// Also the sound of one, see `Command::SaveSound`.
    ClipsExported(PathBuf),
    CopySaved(ClipRecord),
    /// These files are the edited versions now. A file that was not an MP4 has a new id.
    Overwritten {
        ids: Vec<String>,
        clips: Vec<ClipRecord>,
    },
    /// The originals are as they were. No reason when the user cancelled the work.
    OverwriteFailed {
        ids: Vec<String>,
        why: Option<String>,
    },
    FileReady {
        clip_id: String,
        path: PathBuf,
        /// The limit it was asked for, here and below; 0 = none.
        megabytes: u32,
    },
    /// Some of the files for `PrepareDrag` have to be made first.
    DragPreparing,
    DragReady(Vec<PathBuf>),
    BothReady {
        clip_id: String,
        game: PathBuf,
        second: PathBuf,
        megabytes: u32,
    },
    FilmReady {
        clip_id: String,
        path: PathBuf,
        megabytes: u32,
    },
    LinkReady {
        clip_id: String,
        url: String,
    },
    SaveFailed(String),
    /// Only during `Command::TestVoice`: the microphone is open.
    VoiceReady,
    /// Also only then: loudness of the microphone, 0..=1.
    VoiceLevel(f32),
    /// And the place of the phrase that was heard, in the settings.
    VoiceHeard(usize),
    VoiceFailed(String),
    /// PNG, or why there is none.
    ScreenSeen(std::result::Result<Arc<Vec<u8>>, String>),
    Warning(String),
}

#[derive(Clone, Debug, Default)]
pub struct EngineStatus {
    pub state: Option<EngineState>,
    /// Where the desktop has to be asked for the picture.
    pub consent: Consent,
    pub game: Option<String>,
    /// Program of the game, as the lists in the settings name it.
    pub game_file: Option<String>,
    /// Why it counts as a game.
    pub game_why: Option<Evidence>,
    /// A game with a protection system runs, also when another one is recorded.
    pub protected: bool,
    /// Running programs that wait for the answer of the user. They are not recorded.
    pub unsure: Vec<Unsure>,
    pub pipeline: String,
    pub encoder: Option<EncoderBackend>,
    pub second: SecondStatus,
    pub camera: CameraStatus,
    pub audio_tracks: usize,
    /// How loud they are, for whoever looks.
    pub levels: Arc<Levels>,
    /// Whose the tracks of the programs are.
    pub programs: TrackNames,
    /// Why the sound of the game is missing from the recording.
    pub audio_problem: Option<String>,
    pub buffered: Duration,
    pub buffer_bytes: usize,
    pub dropped_packets: u64,
    /// Clips and recordings being finished.
    pub saving: usize,
    /// New clips from the editor and imports in progress.
    pub making: usize,
    pub recording: Option<RecordingStatus>,
    pub live: Option<LiveStatus>,
    pub last_clip: Option<ClipRecord>,
    pub last_error: Option<String>,
    pub warning: Option<String>,
    /// Keys that save a clip, when they work.
    pub hotkey: Option<String>,
    /// All keys that work, the main ones of each action first.
    pub keys: Vec<WorkingKey>,
    pub hotkeys_by: HotkeyOwner,
    pub hotkey_error: Option<String>,
    /// Other hotkeys that do not work.
    pub hotkey_problems: Vec<(HotkeyAction, String)>,
    pub clips: Vec<ClipRecord>,
    /// False until the first scan of the clip folder ends.
    pub library_ready: bool,
    /// The clip folder cannot be read; the lists are what it had before.
    pub library_problem: Option<String>,
    pub trash: Vec<ClipRecord>,
    pub usage: storage::Usage,
    pub albums: Vec<String>,
    pub renders: Vec<RenderStatus>,
    /// The new clip that is being made smaller. Those that wait have `ClipRecord::shrink`.
    pub shrinking: Option<RenderStatus>,
    /// Grows when there are new icons of games.
    pub icons: u64,
    /// Names of games by the plain names of their programs.
    pub game_names: Arc<HashMap<String, String>>,
    /// Games that are listened to, and whether they can be heard.
    pub links: BTreeMap<EventGame, Link>,
    pub settings: Settings,
    pub cloud: CloudState,
}

/// Keys that do something now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingKey {
    pub keys: String,
    pub shortcut: Shortcut,
    /// They have to be held down.
    pub held: bool,
}

impl EngineStatus {
    pub fn state(&self) -> EngineState {
        self.state.clone().unwrap_or(EngineState::Idle)
    }
    /// The first keys of an action, for hints.
    pub fn key(&self, action: HotkeyAction) -> Option<&WorkingKey> {
        self.keys.iter().find(|k| k.shortcut.action == action)
    }
    /// Whether the keys of `key` have to be held; from the settings while none work.
    pub fn is_held(&self, action: HotkeyAction) -> bool {
        let set = || self.settings.hotkeys.hold.contains(&action);
        self.key(action).map_or_else(set, |k| k.held)
    }
    /// Keys that save exactly as much as the button does.
    pub fn save_key(&self) -> Option<&WorkingKey> {
        let usual = self.settings.clips.clip_seconds;
        self.keys.iter().find(|k| {
            k.shortcut.action == HotkeyAction::SaveClip
                && k.shortcut.seconds.is_none_or(|s| s == usual)
        })
    }
    pub fn is_capturing(&self) -> bool {
        matches!(self.state(), EngineState::Capturing | EngineState::Saving)
    }
}

/// Cloneable front-end handle.
#[derive(Clone)]
pub struct EngineHandle {
    /// Without a limit: what the user asked for must not get lost in a busy moment.
    commands: mpsc::UnboundedSender<Command>,
    status: watch::Receiver<EngineStatus>,
    events: broadcast::Sender<EngineEvent>,
}

impl EngineHandle {
    pub async fn send(&self, command: Command) -> Result<()> {
        self.try_send(command)
    }
    /// Non-async variant for UI callbacks.
    pub fn try_send(&self, command: Command) -> Result<()> {
        self.commands
            .send(command)
            .map_err(|_| Error::InvalidState("engine stopped"))
    }
    pub fn status(&self) -> EngineStatus {
        self.status.borrow().clone()
    }
    /// Already true when `GameDetected` comes.
    pub fn is_protected(&self) -> bool {
        self.status.borrow().protected
    }
    pub fn watch(&self) -> watch::Receiver<EngineStatus> {
        self.status.clone()
    }
    pub fn events(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }
}

struct Session {
    cancel: CancellationToken,
    packets: mpsc::Receiver<EncodedPacket>,
    /// Handed to a restarted video source; also keeps the channel open.
    sender: mpsc::Sender<EncodedPacket>,
    video: VideoConfig,
    /// Tracks of sound in this session.
    audio: Vec<TrackId>,
    /// Those of them that have delivered something.
    heard: HashSet<TrackId>,
    /// Tracks for programs that somebody uses.
    loud: HashSet<TrackId>,
    started: Instant,
    /// When the picture was lost; cleared once a new source has been stable.
    lost: Option<Instant>,
    resumed: Instant,
}

enum Wake {
    Command(Option<Command>),
    Packet(Option<EncodedPacket>),
    Game(Option<GameEvent>),
    Hotkey(hold::Key),
    Saved(Saved),
    Second(SecondWake),
    Camera(SecondWake),
    Uploads(u64, OpenedUploads),
    Job(Job),
    Consent(screen::Answer),
    Voice(VoiceEvent),
    News(GameNews),
    Tick,
}

pub(crate) enum Saved {
    Clip(Box<Written>),
    /// One file of a recording.
    Recording(Result<ClipRecord>),
    RecordingEnded(u64, Result<()>),
    Recovered(ClipRecord),
    Screenshot(Result<ClipRecord>),
}

const PACKET_QUEUE: usize = 4096;
const PCM_QUEUE: usize = 1024;
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const STABLE_SESSION: Duration = Duration::from_secs(30);
/// How long a lost picture may be replaced without giving up the replay buffer.
const RECOVERY: Duration = Duration::from_secs(5);
/// A clip of the end of a game can still be saved this long after the recording ends.
/// Later the hotkey reports that nothing is recorded instead of saving old video.
const AFTERGLOW: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });
/// Longest wait for clips that are still being written when the engine stops.
pub const SAVE_PATIENCE: Duration = Duration::from_secs(300);

type OpenedUploads = Result<Option<Arc<dyn UploadSink>>>;

pub struct Engine {
    video: Box<dyn VideoCapturer>,
    second: Option<Second>,
    camera: Option<CameraPart>,
    audio: Box<dyn AudioCapturer>,
    audio_encoder_factory: AudioEncoderFactory,
    audio_encoder: Option<Box<dyn AudioEncoder>>,
    detector_factory: DetectorFactory,
    detector_cancel: Option<CancellationToken>,
    muxer: Arc<dyn ClipMuxer>,
    recorder: Arc<dyn StreamRecorder>,
    grabber: Arc<dyn FrameGrabber>,
    screen: screen::Screen,
    /// Screenshots being taken.
    grabbing: usize,
    /// The window has another size, but a long recording runs.
    resize_waits: bool,
    memory: Option<u64>,
    /// The buffer of the second picture gets smaller after the clips that wait for their sound.
    fit_waits: bool,
    recording: Option<Recording>,
    /// The recording is, or is going to be, one of the screen alone.
    only_screen: Option<only_screen::OnlyScreen>,
    /// When to look at the recorded monitor again.
    monitors_at: Instant,
    /// The pictures in the buffer come only when something changes, see `MuxOptions::held_fps`.
    held: Option<u32>,
    /// The second picture of the same recording.
    second_recording: Option<Recording>,
    streaming: live::Streaming,
    /// Ended recordings that still wait for their last sound.
    closing: Vec<(Recording, Tail)>,
    waiting: saving::Waiting,
    counters: journal::Counters,
    storage: storage::Watch,
    library_watch: library::Watch,
    /// Recordings started so far; the number is their id.
    recordings: u64,
    /// Stopped recordings whose files are not finished yet.
    finishing: HashSet<u64>,
    library: Arc<dyn ClipLibrary>,
    icons: Option<Arc<dyn IconStore>>,
    /// Keys of icons that were looked at since the start.
    icons_kept: HashSet<String>,
    editor: Arc<dyn ClipEditor>,
    renders: Vec<Render>,
    shrinking: shrink::Shrinking,
    /// Clips whose two files are being prepared to go out together.
    together: Vec<jobs::Together>,
    /// Files that are being prepared for a drag, one after another.
    dragged: jobs::Dragged,
    /// Clips whose link is to be created once their upload ends.
    share_wanted: HashSet<String>,
    jobs_tx: mpsc::Sender<Job>,
    jobs_rx: mpsc::Receiver<Job>,
    hotkeys: Box<dyn HotkeyService>,
    voice: voice::Voice,
    events: events::Events,
    uploads_factory: Option<Arc<dyn UploadSinkFactory>>,
    uploads: Option<Arc<dyn UploadSink>>,
    /// Bumped on every (re)open so that late results of older opens are dropped.
    uploads_generation: u64,
    uploads_tx: mpsc::Sender<(u64, OpenedUploads)>,
    uploads_rx: mpsc::Receiver<(u64, OpenedUploads)>,
    finished_uploads: usize,
    settings: Settings,
    status: EngineStatus,
    status_tx: watch::Sender<EngineStatus>,
    events_tx: broadcast::Sender<EngineEvent>,
    session: Option<Session>,
    games: Vec<ProcessInfo>,
    /// Game of the latest session; kept after exit so post-game clips are labelled.
    last_game: Option<ProcessInfo>,
    /// When the video left after the last session is dropped.
    stale_at: Option<Instant>,
    manual: Option<bool>,
    restart_at: Option<Instant>,
    backoff: Duration,
    /// The user knows that there is no track with the conversation.
    voice_warned: bool,
    av1_warned: bool,
    /// Starts in AV1 that failed one after another.
    av1_failures: u32,
    /// The encoder passed its test, but a recording started only in H.264.
    av1_refused: bool,
    encoder_caps: Option<Vec<EncoderCapability>>,
    audio_caps: Option<AudioCapabilities>,
    save_tx: mpsc::Sender<Saved>,
    save_rx: mpsc::Receiver<Saved>,
    hotkey_tx: mpsc::Sender<hold::Key>,
    hotkey_rx: mpsc::Receiver<hold::Key>,
    /// As the adapter got them.
    chords: Vec<Chord>,
    game_tx: mpsc::Sender<GameEvent>,
    game_rx: mpsc::Receiver<GameEvent>,
    shutdown: CancellationToken,
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn note_saved(what: &str, record: &ClipRecord) {
    tracing::info!(
        clip = %label::clip(&record.path),
        size = record.size_bytes,
        length_ms = record.duration_ms,
        "{what} saved"
    );
}

fn finished(state: &CloudState) -> usize {
    state
        .uploads
        .iter()
        .filter(|u| matches!(u.phase, uploads::UploadPhase::Done { .. }))
        .count()
}

/// Spawn the engine on the current Tokio runtime (multi-threaded recommended).
pub fn spawn(
    services: EngineServices,
    settings: Settings,
) -> (EngineHandle, tokio::task::JoinHandle<()>) {
    let (commands_tx, commands_rx) = mpsc::unbounded_channel();
    let (engine, status_rx, events_tx) = Engine::new(services, settings);
    let task = tokio::spawn(engine.run(commands_rx));
    (
        EngineHandle {
            commands: commands_tx,
            status: status_rx,
            events: events_tx,
        },
        task,
    )
}

impl Engine {
    pub fn new(
        services: EngineServices,
        settings: Settings,
    ) -> (
        Self,
        watch::Receiver<EngineStatus>,
        broadcast::Sender<EngineEvent>,
    ) {
        SessionClock::epoch();
        let status = EngineStatus {
            state: Some(EngineState::Idle),
            settings: settings.clone(),
            ..EngineStatus::default()
        };
        let (status_tx, status_rx) = watch::channel(status.clone());
        let (events_tx, _) = broadcast::channel(64);
        let (save_tx, save_rx) = mpsc::channel(16);
        let (hotkey_tx, hotkey_rx) = mpsc::channel(8);
        let (jobs_tx, jobs_rx) = mpsc::channel(16);
        let (uploads_tx, uploads_rx) = mpsc::channel(4);
        let (game_tx, game_rx) = mpsc::channel(64);
        let engine = Self {
            video: services.video,
            second: services.second.map(Second::new),
            camera: services.camera.map(CameraPart::new),
            audio: services.audio,
            audio_encoder_factory: services.audio_encoder,
            audio_encoder: None,
            detector_factory: services.detector,
            detector_cancel: None,
            muxer: services.muxer,
            recorder: services.recorder,
            grabber: services.grabber,
            screen: screen::Screen::new(services.screen),
            grabbing: 0,
            resize_waits: false,
            memory: services.memory,
            fit_waits: false,
            recording: None,
            only_screen: None,
            monitors_at: Instant::now(),
            held: None,
            second_recording: None,
            streaming: live::Streaming::new(services.live),
            closing: Vec::new(),
            waiting: saving::Waiting::default(),
            counters: journal::Counters::default(),
            storage: storage::Watch::default(),
            library_watch: library::Watch::default(),
            recordings: 0,
            finishing: HashSet::new(),
            library: services.library,
            icons: services.icons,
            icons_kept: HashSet::new(),
            editor: services.editor,
            renders: Vec::new(),
            shrinking: shrink::Shrinking::default(),
            together: Vec::new(),
            dragged: jobs::Dragged::new(),
            share_wanted: HashSet::new(),
            jobs_tx,
            jobs_rx,
            hotkeys: services.hotkeys,
            voice: voice::Voice::new(services.voice),
            events: events::Events::new(services.events),
            uploads_factory: services.uploads,
            uploads: None,
            uploads_generation: 0,
            uploads_tx,
            uploads_rx,
            finished_uploads: 0,
            settings,
            status,
            status_tx,
            events_tx: events_tx.clone(),
            session: None,
            games: Vec::new(),
            last_game: None,
            stale_at: None,
            manual: None,
            restart_at: None,
            backoff: Duration::from_secs(2),
            voice_warned: false,
            av1_warned: false,
            av1_failures: 0,
            av1_refused: false,
            encoder_caps: None,
            audio_caps: None,
            save_tx,
            save_rx,
            hotkey_tx,
            hotkey_rx,
            chords: Vec::new(),
            game_tx,
            game_rx,
            shutdown: CancellationToken::new(),
        };
        (engine, status_rx, events_tx)
    }

    fn publish(&mut self) {
        self.status.settings = self.settings.clone();
        self.status.game_file = self.current_game().map(|g| g.file.clone());
        self.status.game_why = self.current_game().map(|g| g.why);
        self.status.protected = self.games.iter().any(|g| g.protected);
        self.status.renders = self.render_status();
        self.status.shrinking = self.shrink_status();
        self.status.cloud = self.uploads.as_ref().map(|u| u.state()).unwrap_or_default();
        self.status_tx.send_replace(self.status.clone());
    }

    fn emit(&self, event: EngineEvent) {
        let _ = self.events_tx.send(event);
    }

    fn set_state(&mut self, state: EngineState) {
        self.status.state = Some(state);
        self.publish();
    }

    fn refresh_state(&mut self) {
        let state = match (&self.session, self.status.saving) {
            (Some(_), 0) => EngineState::Capturing,
            (Some(_), _) => EngineState::Saving,
            (None, _) if self.screen.is_asking() => EngineState::AwaitingPermission,
            (None, _) => match self.status.state() {
                EngineState::Faulted(m) if self.restart_at.is_some() => EngineState::Faulted(m),
                _ => EngineState::Idle,
            },
        };
        self.status.state = Some(state);
    }

    pub async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        self.register_hotkeys();
        self.start_detector();
        self.open_uploads();
        self.recover_recordings();
        // Thousands of clips take seconds to read for the first time.
        self.watch_library();
        self.reconcile().await;
        self.publish();
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let wake = {
                let session = &mut self.session;
                let second = &mut self.second;
                let camera = &mut self.camera;
                tokio::select! {
                    c = commands.recv() => Wake::Command(c),
                    p = async {
                        match session {
                            Some(s) => s.packets.recv().await,
                            None => std::future::pending().await,
                        }
                    } => Wake::Packet(p),
                    g = self.game_rx.recv() => Wake::Game(g),
                    Some(a) = self.hotkey_rx.recv() => Wake::Hotkey(a),
                    Some(r) = self.save_rx.recv() => Wake::Saved(r),
                    Some((g, r)) = self.uploads_rx.recv() => Wake::Uploads(g, r),
                    Some(j) = self.jobs_rx.recv() => Wake::Job(j),
                    s = async {
                        match second {
                            Some(s) => s.next().await,
                            None => std::future::pending().await,
                        }
                    } => Wake::Second(s),
                    s = async {
                        match camera {
                            Some(c) => c.source.next().await,
                            None => std::future::pending().await,
                        }
                    } => Wake::Camera(s),
                    v = self.voice.next() => Wake::Voice(v),
                    n = self.events.next() => Wake::News(n),
                    a = self.screen.answer() => Wake::Consent(a),
                    _ = tick.tick() => Wake::Tick,
                }
            };
            match wake {
                Wake::Command(None) | Wake::Command(Some(Command::Shutdown)) => break,
                Wake::Command(Some(c)) => self.handle(c).await,
                Wake::Packet(Some(p)) => self.on_packet(p),
                // The session itself holds a sender, so this does not happen while it lives.
                Wake::Packet(None) => {}
                Wake::Game(Some(event)) => self.on_game_event(event).await,
                Wake::Game(None) => {}
                Wake::Hotkey(e) => self.on_hotkey(e).await,
                Wake::Second(s) => self.on_second(s),
                Wake::Camera(s) => self.on_camera(s),
                Wake::Saved(result) => self.on_saved(result).await,
                Wake::Uploads(g, r) => self.on_uploads_opened(g, r),
                Wake::Job(j) => self.on_job(j).await,
                Wake::Consent(a) => self.on_consent(a).await,
                Wake::Voice(v) => self.on_voice(v),
                Wake::News(n) => self.on_game_news(n),
                Wake::Tick => self.on_tick().await,
            }
        }
        tracing::info!("the engine stops");
        self.set_state(EngineState::Stopping);
        self.hotkeys.stop();
        self.voice.stop();
        self.events.stop();
        self.drop_work().await;
        self.end_live_for_good().await;
        self.stop_capture("the engine stops").await;
        if let Some(second) = &mut self.second {
            second.stop_for_good().await;
        }
        if let Some(camera) = &mut self.camera {
            camera.source.stop_for_good().await;
        }
        self.screen.close_for_good();
        self.end_recording_for_good().await;
        self.finish_saves().await;
        if let Some(c) = self.detector_cancel.take() {
            c.cancel();
        }
        self.shutdown.cancel();
        if let Some(u) = self.uploads.take() {
            u.shutdown().await;
        }
        self.set_state(EngineState::Idle);
        tracing::info!("the engine stopped");
    }

    async fn handle(&mut self, command: Command) {
        tracing::info!("command: {}", journal::command(&command));
        match command {
            Command::StartCapture => {
                self.manual = Some(true);
                self.restart_at = None;
                // Asked by the user, so the answer has to come even if it is the same.
                self.status.last_error = None;
                self.reconcile().await;
            }
            Command::StopCapture => {
                if self.recording.is_none() && self.only_screen.is_some() {
                    self.forget_waiting_recording().await;
                }
                self.manual = Some(false);
                self.restart_at = None;
                self.reconcile().await;
                if self.only_screen.is_some()
                    && let Some(r) = &mut self.recording
                {
                    r.borrowed = Some(Some(false));
                }
                self.end_recording(StopReason::User).await;
                self.end_live(LiveEnd::User).await;
            }
            Command::SaveClip { seconds } => self.save_clip(seconds, None),
            Command::RetryClip => self.retry_clip(),
            Command::StartRecording => self.start_recording().await,
            Command::StartLive => self.start_live().await,
            Command::StopLive => self.end_live(LiveEnd::User).await,
            Command::RecordScreen { monitor, region } => {
                self.record_screen(monitor, region).await;
            }
            Command::LookAtScreen { anew } => self.look_at_screen(anew),
            Command::TakeScreenshot => self.take_screenshot(),
            Command::Press(action) => self.press(action.into()).await,
            Command::TestVoice(on) => self.voice.testing = on,
            Command::ConfigureHotkeys => self.hotkeys.configure(),
            Command::StopRecording => {
                self.forget_waiting_recording().await;
                self.end_recording(StopReason::User).await;
            }
            Command::ReloadSettings(settings) => self.reload(*settings).await,
            Command::TrashClips(ids) => {
                let done = self.change(&ids, Change::Trash).await;
                if !done.is_empty() {
                    self.emit(EngineEvent::Trashed(done));
                }
            }
            Command::RestoreClips(ids) => {
                self.change(&ids, Change::Restore).await;
            }
            Command::PurgeClip(id) => {
                let r = self.library.purge(Some(&id)).await;
                self.report(r, "cannot delete clip");
                self.refresh_library().await;
            }
            Command::EmptyTrash => {
                let r = self.library.purge(None).await;
                self.report(r, "cannot empty the trash");
                self.refresh_library().await;
            }
            Command::ClearRenders => self.clear_renders().await,
            Command::PatchClips { ids, patch } => {
                self.change(&ids, Change::Patch(Box::new(patch))).await;
            }
            Command::CreateAlbum(name) => {
                let r = self.library.create_album(&name).await;
                self.report(r, "cannot create album");
                self.refresh_library().await;
            }
            Command::DeleteAlbum(name) => {
                let r = self.library.delete_album(&name).await;
                self.report(r, "cannot delete album");
                self.refresh_library().await;
            }
            Command::ImportClips(paths) => self.import(paths),
            Command::ExportClips { ids, path } => self.export(&ids, path),
            Command::SaveSound { id, path } => self.save_sound(&id, path),
            Command::SaveCopy { id, edit } => self.save_copy(&id, *edit),
            Command::Overwrite(files) => self.overwrite(files).await,
            Command::PrepareFile(id) => self.prepare(&id, Purpose::File),
            Command::PrepareDrag(ids) => self.prepare_drag(&ids),
            Command::PrepareBoth { id, megabytes } => self.prepare_both(&id, megabytes),
            Command::PrepareFilm {
                id,
                layout,
                megabytes,
            } => self.prepare_film(&id, layout, megabytes),
            Command::PrepareLimited { id, megabytes } => {
                self.prepare_within(&id, Purpose::File, megabytes);
            }
            Command::PrepareGif {
                id,
                start_ms,
                end_ms,
                megabytes,
            } => self.prepare_gif(&id, (start_ms, end_ms), megabytes),
            Command::SaveFrame { id, edit, at_ms } => self.save_frame(&id, *edit, at_ms),
            Command::ShareClip(id) => self.share(&id),
            Command::CancelTransfer(id) => self.cancel_upload(&id).await,
            Command::KeepSize(id) => self.keep_size(&id).await,
            Command::HoldClip(id) => self.hold_clip(id),
            Command::RenameClip { id, title } => {
                // Renaming moves the file that the queued job points to.
                if self.is_clip_busy(&id) {
                    self.warn("the clip is being uploaded; rename it afterwards".into());
                } else {
                    let files = self.ids_of(&id);
                    self.stop_shrinking(&files).await;
                    let r = self.library.rename(&id, &title).await.map(|new| {
                        // The number of a clip belongs to its file.
                        let (old, new) = (label::clip(&id), label::clip(&new.id));
                        tracing::info!(%old, %new, "clip renamed");
                    });
                    self.report(r, "cannot rename clip");
                }
                self.refresh_library().await;
            }
            Command::RefreshLibrary => self.refresh_library().await,
            Command::UploadClip(id) => self.upload(&id),
            Command::CloudSignIn => {
                if let Some(u) = self.uploads.clone() {
                    let tx = self.events_tx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = u.sign_in().await
                            && !matches!(e, Error::Cancelled)
                        {
                            let _ = tx.send(EngineEvent::Warning(format!("sign-in failed: {e}")));
                        }
                    });
                } else {
                    self.warn("cloud uploads are disabled in settings".into());
                }
            }
            Command::CloudSignOut => {
                if let Some(u) = &self.uploads
                    && let Err(e) = u.sign_out().await
                {
                    self.warn(format!("sign-out failed: {e}"));
                }
            }
            Command::Shutdown => {}
        }
        self.follow_voice();
        self.follow_events();
        self.refresh_state();
        self.publish();
    }

    fn warn(&mut self, message: String) {
        tracing::warn!("{}", label::without_names(&message));
        self.status.warning = Some(message.clone());
        self.emit(EngineEvent::Warning(message));
    }

    fn report(&mut self, result: Result<()>, context: &str) {
        if let Err(e) = result {
            self.warn(format!("{context}: {e}"));
        }
    }

    /// Both files of a clip with a second picture, or the one that was asked for.
    fn upload(&mut self, id: &str) {
        if self.uploads.is_none() {
            self.warn("cloud uploads are disabled in settings".into());
            return;
        }
        let second = self.clip(id).and_then(|c| c.second).map(|s| s.id);
        for id in [id].into_iter().chain(second.as_deref()) {
            self.prepare(id, Purpose::Upload);
        }
    }

    /// (Re)open uploads in the background: a locked keyring must not delay recording.
    fn open_uploads(&mut self) {
        self.uploads_generation += 1;
        let old = self.uploads.take();
        let Some(factory) = self.uploads_factory.clone() else {
            return;
        };
        let generation = self.uploads_generation;
        let (settings, library) = (self.settings.clone(), Arc::clone(&self.library));
        let tx = self.uploads_tx.clone();
        tokio::spawn(async move {
            if let Some(old) = old {
                old.shutdown().await;
            }
            let opened = factory.open(&settings, library).await;
            if let Err(mpsc::error::SendError((_, Ok(Some(late))))) =
                tx.send((generation, opened)).await
            {
                late.shutdown().await;
            }
        });
    }

    fn on_uploads_opened(&mut self, generation: u64, opened: OpenedUploads) {
        match opened {
            Ok(Some(sink)) if generation != self.uploads_generation => {
                tokio::spawn(async move { sink.shutdown().await });
            }
            _ if generation != self.uploads_generation => {}
            Ok(sink) => {
                tracing::info!(on = sink.is_some(), "cloud uploads");
                self.finished_uploads = sink.as_ref().map_or(0, |s| finished(&s.state()));
                self.uploads = sink;
            }
            Err(e) => self.warn(format!("cloud uploads disabled: {e}")),
        }
        self.publish();
    }

    fn register_hotkeys(&mut self) {
        self.hotkeys.stop();
        self.status.hotkey_problems.clear();
        self.status.hotkey_error = None;
        self.status.hotkeys_by = HotkeyOwner::Application;
        let desktop = self.hotkeys.asks_the_desktop();
        let (mut chords, repeated) = self.settings.chords();
        chords.retain(|c| desktop || c.keys.is_some());
        self.chords.clone_from(&chords);
        let holds = Holds::new(chords.clone(), self.settings.hotkeys.hold_time());
        // The one before ends with the adapter that was stopped, and a held key with it.
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(hold::relay(rx, holds, self.hotkey_tx.clone()));
        match self.hotkeys.start(chords, tx) {
            Ok(failed) => {
                let works = |i: usize| !desktop && failed.iter().all(|(f, _)| *f != i);
                let chords = self.chords.iter().enumerate();
                let keys: Vec<_> = chords
                    .filter_map(|(i, c)| Some((i, c.keys?.to_string())))
                    .filter(|(i, _)| works(*i))
                    .collect();
                for (i, key) in &keys {
                    tracing::info!(chord = ?self.chords[*i], key, "hotkey registered");
                }
                let action = |i: usize| Some(self.chords.get(i)?.first()?.action);
                let failed = failed.into_iter();
                let failed = failed.filter_map(|(i, message)| Some((action(i)?, message)));
                let twice = repeated.into_iter();
                let twice = twice.map(|(a, keys)| (a, format!("hotkey {keys} is set twice")));
                let problems: Vec<_> = failed.chain(twice).collect();
                for (action, message) in problems {
                    tracing::warn!(?action, %message, "hotkey unavailable");
                    if action == HotkeyAction::SaveClip && self.status.hotkey_error.is_none() {
                        self.status.hotkey_error = Some(message);
                    } else {
                        self.status.hotkey_problems.push((action, message));
                    }
                }
                self.show_keys(&keys);
            }
            Err(e) => {
                tracing::warn!(error = %e, "global hotkey unavailable");
                self.no_hotkeys(e.to_string(), matches!(e, Error::Unsupported(_)));
            }
        }
    }

    /// `keys`: places in `chords` with the keys that work there.
    fn show_keys(&mut self, keys: &[(usize, String)]) {
        let mut all = Vec::new();
        for (i, keys) in keys {
            let Some(chord) = self.chords.get(*i) else {
                continue;
            };
            for (shortcut, held) in [(chord.tap, false), (chord.held, true)] {
                all.extend(shortcut.map(|shortcut| WorkingKey {
                    keys: keys.clone(),
                    shortcut,
                    held,
                }));
            }
        }
        self.status.keys = all;
        let clip = self.status.key(HotkeyAction::SaveClip);
        self.status.hotkey = clip.map(|k| k.keys.clone());
    }

    fn no_hotkeys(&mut self, message: String, never: bool) {
        self.show_keys(&[]);
        self.status.hotkey_error = Some(message);
        if never {
            self.status.hotkeys_by = HotkeyOwner::Nobody;
        }
    }

    async fn on_hotkey(&mut self, key: hold::Key) {
        let event = match key {
            hold::Key::Run(shortcut) => return self.press(shortcut).await,
            hold::Key::Told(event) => event,
        };
        match event {
            // They end in the relay.
            HotkeyEvent::Pressed(_) | HotkeyEvent::Released(_) => {}
            HotkeyEvent::Asking => {
                self.status.hotkeys_by = HotkeyOwner::Asked;
                self.publish();
            }
            HotkeyEvent::Assigned { configurable, keys } => {
                for (i, key) in &keys {
                    let chord = self.chords.get(*i);
                    tracing::info!(?chord, key, "hotkey assigned by the desktop");
                }
                tracing::info!(keys = keys.len(), "the desktop answered about the hotkeys");
                self.status.hotkeys_by = HotkeyOwner::Desktop { configurable };
                self.status.hotkey_error = None;
                self.show_keys(&keys);
                self.publish();
            }
            HotkeyEvent::Unavailable(message) => {
                tracing::warn!(%message, "no hotkeys");
                self.no_hotkeys(message, true);
                self.publish();
            }
        }
    }

    async fn press(&mut self, Shortcut { action, seconds }: Shortcut) {
        tracing::info!(?action, seconds, "hotkey");
        match action {
            HotkeyAction::SaveClip => self.save_clip(seconds, None),
            HotkeyAction::SaveGame => self.save_clip(seconds, Some(SaveScreens::Game)),
            HotkeyAction::SaveSecond => self.save_clip(seconds, Some(SaveScreens::Second)),
            HotkeyAction::TakeScreenshot => self.take_screenshot(),
            HotkeyAction::AddMark => self.add_mark(),
            HotkeyAction::Overlay => self.emit(EngineEvent::OverlayAsked),
            HotkeyAction::ToggleLive => {
                self.toggle_live().await;
                self.publish();
            }
            HotkeyAction::ToggleRecording => {
                self.toggle_recording().await;
                self.publish();
            }
        }
    }

    fn start_detector(&mut self) {
        if let Some(c) = self.detector_cancel.take() {
            c.cancel();
        }
        let mut detector = match (self.detector_factory)(&self.settings) {
            Ok(d) => d,
            Err(e) => {
                self.warn(format!("game detection unavailable: {e}"));
                return;
            }
        };
        let cancel = self.shutdown.child_token();
        // What the previous detector still had to say follows the old rules.
        (self.game_tx, self.game_rx) = mpsc::channel(64);
        let tx = self.game_tx.clone();
        let known = self.games.clone();
        let token = cancel.clone();
        tokio::spawn(async move {
            if let Err(e) = detector.watch(known, tx, token).await {
                tracing::warn!(error = %e, "game detector stopped");
            }
        });
        self.detector_cancel = Some(cancel);
    }

    async fn refresh_library(&mut self) {
        if self.is_reading_first() {
            return;
        }
        let started = Instant::now();
        let listed = library::read(&*self.library).await;
        self.show_library(listed);
        tracing::debug!(
            clips = self.status.clips.len(),
            trash = self.status.trash.len(),
            albums = self.status.albums.len(),
            clips_mb = self.status.usage.clips / 1_000_000,
            free_mb = self.status.usage.free / 1_000_000,
            ms = started.elapsed().as_millis() as u64,
            "library refreshed"
        );
    }

    fn current_game(&self) -> Option<&ProcessInfo> {
        self.games.last()
    }

    fn wants_capture(&self) -> bool {
        self.only_screen.is_some()
            || self.live_wants_capture()
            || policy::should_capture(
                self.settings.detection.trigger,
                !self.games.is_empty(),
                self.manual,
            )
    }

    async fn reconcile(&mut self) {
        let want = self.wants_capture();
        match (want, self.session.is_some()) {
            (true, false) => {
                if self.restart_at.is_some_and(|t| Instant::now() < t) {
                    return;
                }
                if self.may_see_the_screen()
                    && let Err(e) = self.start_capture().await
                {
                    self.screen.reopen_next_time();
                    self.fault(e.to_string()).await;
                }
            }
            (false, true) => {
                let reason = match self.manual {
                    Some(false) => "asked by the user",
                    _ => "no game and no recording",
                };
                self.stop_capture(reason).await;
                self.give_back_the_screen();
                self.emit(EngineEvent::CaptureStopped);
            }
            (false, false) => {
                self.give_back_the_screen();
                self.restart_at = None;
                if matches!(self.status.state(), EngineState::Faulted(_)) {
                    self.status.state = Some(EngineState::Idle);
                }
            }
            (true, true) => {}
        }
        self.refresh_state();
        self.publish();
    }

    fn encoder_capabilities(&mut self) -> Result<Vec<EncoderCapability>> {
        if let Some(c) = &self.encoder_caps {
            return Ok(c.clone());
        }
        let encoder = self.video.hardware_encoder();
        let caps = match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
            Ok(tokio::runtime::RuntimeFlavor::MultiThread) => {
                tokio::task::block_in_place(|| encoder.capabilities())
            }
            _ => encoder.capabilities(),
        }?;
        for c in &caps {
            tracing::info!(backend = ?c.backend, codecs = ?c.codecs, "encoder works");
        }
        self.encoder_caps = Some(caps.clone());
        Ok(caps)
    }

    async fn start_capture(&mut self) -> Result<()> {
        self.set_state(EngineState::AwaitingPermission);
        let caps = self.encoder_capabilities()?;
        let wanted = self.settings.capture.codec.codec();
        let allowed = if wanted == Codec::Av1 && self.av1_refused {
            Codec::H264
        } else {
            wanted
        };
        let (backend, codec) = select_recording(
            self.settings.capture.encoder,
            allowed,
            self.settings.capture.allow_software_fallback,
            &caps,
        )
        .inspect_err(|_| {
            self.encoder_caps = None;
            self.video.hardware_encoder().forget();
        })?;
        if codec != wanted && !std::mem::replace(&mut self.av1_warned, true) {
            self.warn(NO_AV1.into());
        }
        let target = self.source()?;
        self.refresh_space();
        let room = self.room();
        let alone = self.only_screen.is_some();
        let game = self.current_game().filter(|_| !alone).cloned();
        let s = &self.settings;
        // Windows gives a picture of a monitor only when something on it has changed.
        let sparse = matches!(target, CaptureTarget::Monitor { .. });
        tracing::info!(
            ?backend,
            ?codec,
            wanted = ?s.capture.encoder,
            game = game.as_ref().map(|g| label::game(&g.name).to_string()),
            "capture starts"
        );
        let begun = Instant::now();
        let mut config = VideoConfig {
            canvas: None,
            target,
            width: s.capture.width,
            height: s.capture.height,
            fps: s.capture.fps,
            encoder: EncoderConfig {
                backend,
                codec,
                bitrate: s.capture.bitrate,
                keyframe_interval: Duration::from_secs(u64::from(
                    s.capture.keyframe_interval_seconds,
                )),
            },
            draw_cursor: s.capture.draw_cursor,
            blend: if sparse { Blend::Off } else { s.capture.blend },
            hdr: s.capture.hdr,
            // The times of pictures that come now and then have to be their own.
            paired: self.is_paired() || self.films_camera() || sparse,
            sparse,
        };
        self.held = sparse.then_some(s.capture.fps);
        let (replay, _) = policy::buffers(s, room);
        let options = policy::mux_options(s);
        {
            let buffer = self.video.replay_buffer();
            buffer.configure(replay)?;
            buffer.clear();
            self.stale_at = None;
            buffer.set_mux_options(options);
        }
        if let Some(second) = &mut self.second {
            second.buffer.clear();
        }
        if let Some(camera) = &mut self.camera {
            camera.source.buffer.clear();
        }
        let (tx, rx) = mpsc::channel(PACKET_QUEUE);
        let cancel = self.shutdown.child_token();
        let mut started = self.start_video(&mut config, &caps, &tx, &cancel).await;
        if let (Err(e), CaptureTarget::Window(_)) = (&started, &config.target) {
            self.window_failed(e);
            config.target = policy::display_target(&self.settings);
            started = self.start_video(&mut config, &caps, &tx, &cancel).await;
        }
        if let Err(e) = started {
            self.av1_failures += u32::from(codec == Codec::Av1);
            cancel.cancel();
            return Err(e);
        }
        self.av1_failures = 0;
        let sender = tx.clone();
        let audio_caps = self.audio_caps().cloned();
        let routes = policy::audio_routes(&self.settings, game.as_ref(), audio_caps.as_ref());
        self.status.audio_tracks = 0;
        tracing::info!(tracks = %journal::routes(&routes), "sound");
        let mut tracks = policy::tracks(&routes);
        if self.recording.is_none() {
            self.audio.forget_programs();
        }
        self.tell_games();
        if !alone && policy::everything_is_heard(&self.settings, &routes) {
            let why = if game.is_none() {
                "no game is known"
            } else {
                "it is not supported here"
            };
            self.warn(format!("recording the sound of the whole system: {why}"));
        }
        if policy::voice_is_missing(&self.settings, &routes)
            && !std::mem::replace(&mut self.voice_warned, true)
        {
            self.warn(NO_VOICE_TRACK.into());
        }
        if !routes.is_empty() {
            let count = routes.len();
            match self.start_audio(routes, tx, cancel.clone()).await {
                Ok(()) => self.status.audio_tracks = count,
                Err(e) => {
                    tracks.clear();
                    self.warn(format!("audio unavailable, recording video only: {e}"));
                }
            }
        }
        tracing::debug!(
            target = %journal::target(&config.target),
            size = %format_args!("{}x{}", config.width, config.height),
            fps = config.fps,
            "session"
        );
        let shows = Shows::of(&config.target);
        let encoder = config.encoder.backend;
        self.session = Some(Session {
            cancel,
            packets: rx,
            sender,
            video: config,
            audio: tracks,
            heard: HashSet::new(),
            loud: HashSet::new(),
            started: Instant::now(),
            lost: None,
            resumed: Instant::now(),
        });
        let pipeline = self.video.health().pipeline;
        self.counters = journal::Counters::default();
        tracing::info!(
            %pipeline,
            ms = begun.elapsed().as_millis() as u64,
            "capture started"
        );
        self.status.pipeline = pipeline.clone();
        self.status.encoder = Some(encoder);
        let game = game.map(|g| g.name);
        self.status.last_error = None;
        self.refresh_state();
        // The start of the recording tells about the screen alone.
        if !alone {
            self.status.game = game.clone();
            self.emit(EngineEvent::CaptureStarted {
                pipeline,
                game,
                shows,
            });
        }
        self.watch_second();
        self.follow_live();
        self.watch_camera();
        Ok(())
    }

    /// AV1 that failed also the last time gets one try in H.264. When that works, the encoder is
    /// to blame and not the screen, so the recordings stay in H.264 until the settings change.
    async fn start_video(
        &mut self,
        config: &mut VideoConfig,
        caps: &[EncoderCapability],
        packets: &mpsc::Sender<EncodedPacket>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let started = self
            .video
            .start(config.clone(), packets.clone(), cancel.clone())
            .await;
        let Err(error) = started else { return Ok(()) };
        let again = config.encoder.codec == Codec::Av1 && self.av1_failures > 0;
        if !again || matches!(error, Error::PermissionDenied(_)) {
            return Err(error);
        }
        let c = &self.settings.capture;
        let other = select_recording(c.encoder, Codec::H264, c.allow_software_fallback, caps);
        let Ok((backend, codec)) = other else {
            return Err(error);
        };
        let mut plain = config.clone();
        (plain.encoder.backend, plain.encoder.codec) = (backend, codec);
        let started = self
            .video
            .start(plain.clone(), packets.clone(), cancel.clone())
            .await;
        if let Err(e) = started {
            tracing::debug!(error = %e, "H.264 does not start either");
            return Err(error);
        }
        tracing::warn!(%error, "AV1 does not start here, recording in H.264");
        *config = plain;
        self.av1_refused = true;
        if !std::mem::replace(&mut self.av1_warned, true) {
            self.warn(NO_AV1.into());
        }
        Ok(())
    }

    /// A game is recorded as a game, whatever its program is.
    fn tell_games(&self) {
        let games = self.games.iter().map(|g| (g.file.clone(), g.name.clone()));
        self.audio.games(games.collect());
    }

    /// Counts the tracks and keeps the icons of programs that were heard for the first time.
    fn watch_programs(&mut self) {
        let Some(session) = &self.session else { return };
        let of_programs = |t: &&TrackId| t.program_number().is_some();
        if !session.audio.iter().any(|t| of_programs(&t)) {
            return;
        }
        let heard = self.audio.programs().all();
        let others = session.audio.iter().filter(|t| !of_programs(t)).count();
        self.status.audio_tracks = heard.len() + others;
        let Some(icons) = &self.icons else { return };
        for heard in heard.into_values() {
            let key = program_icon_key(&heard.program.file);
            let Some(path) = heard.path.filter(|_| self.icons_kept.insert(key.clone())) else {
                continue;
            };
            let icons = Arc::clone(icons);
            tokio::task::spawn_blocking(move || icons.keep(&key, &path));
        }
    }

    /// Before anything is recorded, so that the icon is there with the first clip.
    fn keep_game_icon(&self, game: &ProcessInfo) {
        let game = game.clone();
        self.with_icons(move |icons| icons.keep_game(&game));
    }

    /// Reads files of others, so nothing waits for it.
    pub(crate) fn with_icons(&self, work: impl FnOnce(&dyn IconStore) -> bool + Send + 'static) {
        let Some(icons) = self.icons.clone() else {
            return;
        };
        let tx = self.jobs_tx.clone();
        tokio::task::spawn_blocking(move || {
            if work(&*icons) {
                let _ = tx.blocking_send(Job::Icons(icons.game_names()));
            }
        });
    }

    fn audio_caps(&mut self) -> Option<&AudioCapabilities> {
        // On Windows 10 a trial tells, and right after the computer starts it may fail.
        let again = |c: &AudioCapabilities| cfg!(windows) && !c.per_application;
        if self.audio_caps.as_ref().is_none_or(again) {
            self.audio_caps = self.audio.capabilities().ok();
        }
        self.audio_caps.as_ref()
    }

    async fn start_audio(
        &mut self,
        routes: Vec<TrackRoute>,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.audio.separate_tracks(routes)?;
        let (pcm_tx, pcm_rx) = mpsc::channel(PCM_QUEUE);
        let mut encoder = (self.audio_encoder_factory)(&self.settings);
        encoder.measure(Arc::clone(&self.status.levels));
        self.status.programs = self.audio.programs();
        encoder.start(pcm_rx, packets, cancel.clone()).await?;
        if let Err(e) = self.audio.capture_app_audio(pcm_tx, cancel).await {
            let _ = encoder.stop().await;
            return Err(e);
        }
        self.audio_encoder = Some(encoder);
        Ok(())
    }

    /// Gives the buffers the length from the settings without a break in the recording. What is
    /// in them stays, as far as it is not too old for the new length.
    fn fit_buffers(&mut self) {
        // Their second picture is taken from its buffer when the sound is complete.
        self.fit_waits =
            (self.second.is_some() || self.camera.is_some()) && self.waiting.is_waiting();
        let (game, second) = policy::buffers(&self.settings, self.room());
        tracing::info!(
            seconds = game.duration.as_secs(),
            mb = game.max_bytes / 1_000_000,
            disk_mb = game.max_disk / 1_000_000,
            "length of the buffer"
        );
        let mut result = self.video.replay_buffer().configure(game);
        if let Some(s) = &mut self.second {
            result = result.and(s.limit(second, self.fit_waits));
        }
        let limits = policy::camera_buffer(&self.settings, self.room());
        if let Some(c) = &mut self.camera {
            result = result.and(c.source.limit(limits, self.fit_waits));
        }
        self.report(result, "cannot change the length of the buffer");
    }

    async fn stop_capture(&mut self, reason: &str) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        tracing::info!(
            reason,
            seconds = session.started.elapsed().as_secs(),
            "capture stops"
        );
        session.cancel.cancel();
        // The last moments are still on their way. The workers wait for a place in the queue,
        // so it is emptied while they end.
        let mut last = Vec::new();
        {
            let (audio, video) = (&mut self.audio, &mut self.video);
            let mut encoder = self.audio_encoder.take();
            let stop = async {
                if let Err(e) = audio.stop().await {
                    tracing::warn!(error = %e, "audio stop");
                }
                if let Some(encoder) = &mut encoder
                    && let Err(e) = encoder.stop().await
                {
                    tracing::warn!(error = %e, "audio encoder stop");
                }
                if let Err(e) = video.stop().await {
                    tracing::warn!(error = %e, "video stop");
                }
            };
            tokio::pin!(stop);
            loop {
                tokio::select! {
                    () = &mut stop => break,
                    Some(p) = session.packets.recv() => last.push(p),
                }
            }
        }
        self.status.audio_problem = None;
        while let Ok(p) = session.packets.try_recv() {
            last.push(p);
        }
        for p in last {
            self.on_packet(p);
        }
        self.finish_tails(true);
        self.stop_second();
        self.follow_live();
        self.stop_camera();
        self.status.pipeline.clear();
        self.stale_at = Some(Instant::now() + AFTERGLOW);
        self.refresh_state();
    }

    /// Replace the video source of the running session. Sound and the replay buffer stay.
    async fn switch_video(&mut self, target: CaptureTarget) -> Result<()> {
        let Some(session) = &mut self.session else {
            return Ok(());
        };
        tracing::info!(to = %journal::target(&target), "switching the video source");
        // A file has one size of the picture, so until its end the window is scaled into it.
        let health = self.video.health();
        session.video.canvas = match self.status.recording {
            Some(_) => session.video.canvas.or(health.canvas),
            None => None,
        };
        session.video.target = target;
        if let Err(e) = self.video.stop().await {
            tracing::warn!(error = %e, "video stop");
        }
        self.video
            .start(
                session.video.clone(),
                session.sender.clone(),
                session.cancel.clone(),
            )
            .await?;
        session.resumed = Instant::now();
        self.status.pipeline = self.video.health().pipeline;
        tracing::info!(pipeline = %self.status.pipeline, "video source switched");
        self.follow_live();
        Ok(())
    }

    /// The picture ended: a display source does so when a game enters or leaves full screen
    /// or changes the resolution, a window source when its window closes.
    async fn recover_video(&mut self, message: String) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.lost.is_none() {
            tracing::info!(%message, "the picture ended");
        }
        let lost = *session.lost.get_or_insert_with(Instant::now);
        let window = matches!(session.video.target, CaptureTarget::Window(_));
        // What the user chose has no substitute.
        let on_monitor = matches!(session.video.target, CaptureTarget::Monitor { .. });
        let chosen = matches!(session.video.target, CaptureTarget::PortalSelection { .. });
        if chosen && !self.screen.is_shared() {
            if lost.elapsed() >= self.window_patience() {
                self.sharing_ended().await;
            }
            return;
        }
        // On X11 and from the portal a new size ends the source, although it is still there.
        if (window || chosen) && !cfg!(windows) {
            let target = session.video.target.clone();
            if self.switch_video(target).await.is_ok() {
                if let Some(session) = &mut self.session {
                    session.lost = None;
                }
                return;
            }
        }
        let patience = if window {
            self.window_patience()
        } else {
            Duration::ZERO
        };
        if lost.elapsed() < patience {
            return;
        }
        if lost.elapsed() > patience + RECOVERY {
            self.fault(message).await;
            return;
        }
        if chosen {
            return;
        }
        let target = match on_monitor {
            true => match self.source() {
                Ok(target) => target,
                Err(e) => return tracing::debug!(error = %e, "nothing takes its place"),
            },
            false => policy::display_target(&self.settings),
        };
        if let Err(e) = self.switch_video(target).await {
            tracing::debug!(error = %e, "video source is not back yet");
        }
    }

    /// A closed window usually means that the game is closing: let the detector tell.
    fn window_patience(&self) -> Duration {
        let poll = Duration::from_millis(self.settings.detection.poll_interval_ms);
        (poll * 2 + Duration::from_secs(1)).min(Duration::from_secs(10))
    }

    /// Follow the game window: it may appear late or be replaced (full screen, splash).
    async fn follow_window(&mut self) {
        self.resize_waits = false;
        let Ok(target) = self.source() else { return };
        let Some(session) = &self.session else { return };
        if !matches!(target, CaptureTarget::Window(_)) || target == session.video.target {
            return;
        }
        // A file has one size of the picture. Until its end the window is scaled into it.
        let same = policy::same_window(&target, &session.video.target);
        if cfg!(windows) && same && self.status.recording.is_some() {
            self.resize_waits = true;
            return;
        }
        if let Err(e) = self.switch_video(target).await {
            self.window_failed(&e);
            let display = policy::display_target(&self.settings);
            if let Err(e) = self.switch_video(display).await {
                tracing::warn!(error = %e, "display capture did not start");
            }
        }
    }

    /// After a long recording the window gets back a picture of its own shape.
    async fn follow_shape(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        if self.status.recording.is_some() || session.video.canvas.is_none() {
            return;
        }
        let kept = session.video.canvas.take();
        if self.video.health().canvas == kept {
            return;
        }
        let target = session.video.target.clone();
        if let Err(e) = self.switch_video(target).await {
            // The health of the source tells the rest.
            tracing::warn!(error = %e, "the picture did not get its own shape");
        }
    }

    fn window_failed(&mut self, error: &Error) {
        self.warn(format!(
            "game window capture failed, recording the display instead: {error}"
        ));
    }

    async fn fault(&mut self, message: String) {
        tracing::error!(%message, "capture fault");
        // The same problem again and again is told once; the status shows it all the time.
        let known = self.status.last_error.as_ref() == Some(&message);
        self.stop_capture("fault").await;
        self.restart_at = Some(Instant::now() + self.backoff);
        tracing::info!(seconds = self.backoff.as_secs(), "trying again later");
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
        self.status.last_error = Some(message.clone());
        self.status.state = Some(EngineState::Faulted(message.clone()));
        if !known {
            self.emit(EngineEvent::CaptureFailed(message));
        }
        self.publish();
    }

    async fn on_tick(&mut self) {
        self.finish_tails(false);
        if self.fit_waits && !self.waiting.is_waiting() {
            self.fit_buffers();
        }
        self.watch_library();
        self.watch_recording().await;
        self.watch_live().await;
        if self.resize_waits && self.status.recording.is_none() {
            self.follow_window().await;
        }
        self.follow_shape().await;
        self.follow_monitor().await;
        self.watch_storage().await;
        self.watch_shrinking().await;
        self.summary();
        self.watch_second();
        self.watch_camera();
        self.follow_voice();
        self.watch_events();
        if let Some(session) = &mut self.session {
            let health = self.video.health();
            if !health.running {
                let message = health
                    .last_error
                    .unwrap_or_else(|| "video capture stopped".into());
                self.recover_video(message).await;
                self.publish();
                return;
            }
            if session.resumed.elapsed() > RECOVERY {
                session.lost = None;
            }
            if session.started.elapsed() > STABLE_SESSION {
                self.backoff = Duration::from_secs(2);
            }
            let problem = self.audio.problem();
            if self.status.audio_problem.is_none()
                && let Some(new) = &problem
            {
                self.warn(new.clone());
            }
            self.status.audio_problem = problem;
            self.watch_programs();
        } else if self.restart_at.is_some_and(|t| Instant::now() >= t) {
            self.restart_at = None;
            self.reconcile().await;
        }
        if self.session.is_none() && self.stale_at.is_some_and(|t| Instant::now() >= t) {
            self.stale_at = None;
            self.video.replay_buffer().clear();
            if let Some(second) = &mut self.second {
                second.buffer.clear();
            }
            if let Some(camera) = &mut self.camera {
                camera.source.buffer.clear();
            }
        }
        let stats = self.video.replay_buffer().stats();
        self.status.buffered = stats.buffered;
        self.status.buffer_bytes = stats.bytes;
        self.status.dropped_packets = stats.dropped_packets;
        // Finished uploads mark their clips in the library.
        let done = self.uploads.as_ref().map_or(0, |u| finished(&u.state()));
        if done != self.finished_uploads {
            self.finished_uploads = done;
            self.refresh_library().await;
        }
        if !self.share_wanted.is_empty() {
            self.finish_shares();
        }
        self.publish();
    }

    /// The window or the sound of the current game is recorded, not all of the computer.
    fn follows_the_game(&self) -> bool {
        use medalcraft_core::config::{GameAudio, TargetMode};
        self.only_screen.is_none()
            && (self.settings.capture.target == TargetMode::GameWindow
                || self.settings.audio.game_audio == GameAudio::Application)
    }

    /// Of a few running games the one in front is recorded. A long recording stays with
    /// its game.
    async fn on_foreground(&mut self, front: &ProcessIdentity) {
        let Some(at) = self.games.iter().position(|g| g.identity == *front) else {
            return;
        };
        if at + 1 == self.games.len() || self.recording.is_some() {
            return;
        }
        let game = self.games.remove(at);
        tracing::info!(game = %label::game(&game.name), "another game is in front");
        self.status.game = Some(game.name.clone());
        self.last_game = Some(game.clone());
        self.games.push(game);
        if self.session.is_some() && self.follows_the_game() {
            self.stop_capture("another game").await;
        }
        self.reconcile().await;
    }

    async fn on_game_event(&mut self, event: GameEvent) {
        self.follow_games(event).await;
        self.tell_games();
    }

    async fn follow_games(&mut self, event: GameEvent) {
        match event {
            GameEvent::GameStarted(game) => {
                tracing::info!(
                    game = %label::game(&game.name),
                    program = %label::program(&game.file),
                    why = ?game.why,
                    runtime = ?game.runtime,
                    protected = game.protected,
                    window = game.window.is_some(),
                    "game detected"
                );
                self.keep_game_icon(&game);
                self.games.retain(|g| g.identity != game.identity);
                self.games.push(game.clone());
                self.last_game = Some(game.clone());
                self.recorded_game_returns(&game).await;
                self.recording_follows(&game);
                // In the manual mode a game changes nothing about what the user started.
                if self.settings.detection.trigger != medalcraft_core::config::Trigger::Manual {
                    self.manual = None;
                }
                self.status.game = Some(game.name.clone());
                // The status first: it says whether the message may be shown.
                self.publish();
                self.emit(EngineEvent::GameDetected(game.name));
                if self.session.is_some() && self.follows_the_game() {
                    self.stop_capture("another game").await;
                }
                self.restart_at = None;
                self.reconcile().await;
            }
            GameEvent::GameExited(identity) => {
                let left = self.games.iter().find(|g| g.identity == identity).cloned();
                if let Some(game) = &left {
                    tracing::info!(game = %label::game(&game.name), "game exited");
                    self.emit(EngineEvent::GameExited(game.name.clone()));
                }
                let current = self.current_game().is_some_and(|g| g.identity == identity);
                self.games.retain(|g| g.identity != identity);
                self.status.game = self.current_game().map(|g| g.name.clone());
                // Another game still runs: record that one now.
                if current && let Some(next) = self.current_game().cloned() {
                    self.last_game = Some(next);
                    if self.session.is_some() && self.follows_the_game() {
                        self.stop_capture("another game").await;
                    }
                }
                if self.games.is_empty() && self.status.consent == Consent::Refused {
                    self.status.consent = Consent::None;
                }
                self.reconcile().await;
                if self.recording_ends_with(&identity) {
                    self.recorded_game_left(left.as_ref()).await;
                }
                if !self.waits_for_its_game() {
                    self.end_recording_without_capture(StopReason::GameEnded)
                        .await;
                }
            }
            GameEvent::WindowChanged(game) => {
                let window = game.window.is_some();
                tracing::debug!(game = %label::game(&game.name), window, "window changed");
                if let Some(g) = self.games.iter_mut().find(|g| g.identity == game.identity) {
                    *g = game;
                }
                self.follow_window().await;
                self.publish();
            }
            GameEvent::Unsure(programs) => {
                let old = std::mem::replace(&mut self.status.unsure, programs);
                self.publish();
                for new in self.status.unsure.iter().filter(|u| !old.contains(u)) {
                    // Asked before and not answered: it waits in the settings.
                    if self.settings.detection.clone().ask(&new.file) {
                        tracing::info!(program = %label::program(&new.file), "it may be a game; asking");
                        self.emit(EngineEvent::GameUnsure(new.clone()));
                    }
                }
            }
            GameEvent::ForegroundChanged(Some(front)) => self.on_foreground(&front).await,
            GameEvent::ForegroundChanged(None) => {}
            GameEvent::RescanRequired => tracing::warn!("the list of programs was lost"),
        }
    }

    async fn on_saved(&mut self, saved: Saved) {
        let result = match saved {
            Saved::Clip(result) => result,
            Saved::Recording(Ok(record)) => {
                self.tidy_soon();
                note_saved("recording", &record);
                // The other file of the same recording was or will be announced.
                if record.pair.as_ref().is_none_or(|p| !p.second) {
                    self.status.last_clip = Some(record.clone());
                    self.emit(EngineEvent::RecordingSaved(record));
                }
                self.refresh_library().await;
                self.publish();
                return;
            }
            Saved::Recording(Err(e)) => return self.recording_failed(e.to_string()),
            Saved::RecordingEnded(id, result) => return self.on_recording_ended(id, result).await,
            Saved::Screenshot(result) => {
                self.grabbing = self.grabbing.saturating_sub(1);
                match result {
                    Ok(record) => {
                        note_saved("screenshot", &record);
                        self.emit(EngineEvent::ScreenshotSaved(record));
                        self.refresh_library().await;
                        self.publish();
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "screenshot failed");
                        self.emit(EngineEvent::ScreenshotFailed(e.to_string()));
                    }
                }
                return;
            }
            Saved::Recovered(record) => {
                note_saved("recovered recording", &record);
                self.emit(EngineEvent::RecordingRecovered(record));
                self.refresh_library().await;
                self.publish();
                return;
            }
        };
        self.status.saving = self.status.saving.saturating_sub(1);
        self.tidy_soon();
        let Written {
            record,
            asked,
            short,
            failed,
        } = *result;
        self.waiting.answered(asked);
        let saved = record.is_some();
        if let Some(record) = record {
            self.status.last_clip = Some(record.clone());
            self.emit(EngineEvent::ClipSaved {
                clip: record,
                short,
            });
            self.refresh_library().await;
        }
        match failed {
            Some((clip, e)) if saved => self.keep_second(clip, e.to_string()),
            Some((clip, e)) => self.keep_failed(clip, format!("clip export failed: {e}")),
            None => {}
        }
        self.refresh_state();
        self.publish();
    }

    fn take_screenshot(&mut self) {
        if !self.has_space(0) {
            let message = "not enough free disk space to save".to_owned();
            self.emit(EngineEvent::ScreenshotFailed(message));
            return;
        }
        let target = match self.source() {
            Ok(target) => target,
            Err(e) => return self.emit(EngineEvent::ScreenshotFailed(e.to_string())),
        };
        let game = match self.only_screen {
            Some(_) => Some(SCREEN.into()),
            None => self.current_game().map(|g| g.name.clone()),
        };
        let metadata = ClipMetadata {
            game,
            created_unix_ms: now_unix_ms(),
            kind: ClipKind::Screenshot,
            ..ClipMetadata::default()
        };
        let cursor = self.settings.capture.draw_cursor;
        let consent = self
            .screen
            .for_a_moment(&self.settings, &target, self.sharing());
        let (library, grabber, tx) = (
            Arc::clone(&self.library),
            Arc::clone(&self.grabber),
            self.save_tx.clone(),
        );
        let layers = self.settings.layers.clone();
        let (muxer, editor) = (Arc::clone(&self.muxer), Arc::clone(&self.editor));
        let camera = self.camera_now();
        self.grabbing += 1;
        tokio::spawn(async move {
            let result = async {
                // The screen is shared until the picture is taken.
                let _permit = consent.await?;
                let path = library.allocate(&metadata)?;
                grabber.grab(target, cursor, &path).await?;
                if !layers.is_default() {
                    let tools = (&*muxer, &*library, &*editor);
                    camera::onto_screenshot(&path, camera, &layers, tools).await;
                }
                let picture = Clip {
                    path,
                    duration: Duration::ZERO,
                    tracks: vec![TrackId::VIDEO],
                    ..Clip::default()
                };
                library.add(&picture, metadata).await
            }
            .await;
            let _ = tx.send(Saved::Screenshot(result)).await;
        });
    }

    /// A clip asked for just before the end must not be lost.
    async fn finish_saves(&mut self) {
        let end = tokio::time::Instant::now() + SAVE_PATIENCE;
        while self.status.saving > 0 || self.grabbing > 0 || self.status.making > 0 {
            tokio::select! {
                Some(result) = self.save_rx.recv() => self.on_saved(result).await,
                Some(job) = self.jobs_rx.recv() => self.on_job(job).await,
                () = tokio::time::sleep_until(end) => {
                    let (saving, making) = (self.status.saving, self.status.making);
                    tracing::error!(saving, making, "clips were not finished");
                    break;
                }
            }
        }
    }

    async fn reload(&mut self, settings: Settings) {
        if let Err(e) = settings.validate() {
            self.warn(format!("settings rejected: {e}"));
            return;
        }
        for change in disclosure::changes(&self.settings, &settings) {
            tracing::info!("setting {change}");
        }
        let old = std::mem::replace(&mut self.settings, settings);
        self.live_settings_changed(&old);
        if old.clips.hotkey != self.settings.clips.hotkey || old.hotkeys != self.settings.hotkeys {
            self.register_hotkeys();
        }
        let asked = DetectionSettings {
            unsure: self.settings.detection.unsure.clone(),
            ..old.detection.clone()
        };
        if asked != self.settings.detection {
            // The new detector finds the rest again.
            self.status.unsure.clear();
            let ignored = |g: &ProcessInfo| {
                let file = &g.file;
                self.settings.detection.ignores(file) && !old.detection.ignores(file)
            };
            // Recording started by hand during the game would go on without it.
            if self.settings.detection.trigger == medalcraft_core::config::Trigger::Games
                && self.games.iter().any(ignored)
            {
                self.manual = None;
            }
            self.start_detector();
        }
        if old.storage != self.settings.storage {
            self.storage = storage::Watch::default();
            self.refresh_usage();
        }
        // Started for another size.
        if old.sizes.shrink_mb != self.settings.sizes.shrink_mb {
            self.drop_work().await;
        }
        if old.cloud != self.settings.cloud {
            self.open_uploads();
        }
        if old.clips.directory != self.settings.clips.directory {
            self.warn("the clip folder change applies after restarting MedalCraft".into());
        }
        if old.ffmpeg != self.settings.ffmpeg
            || old.capture.encoder != self.settings.capture.encoder
        {
            self.encoder_caps = None;
        }
        let coder = |s: &Settings| {
            let c = &s.capture;
            (
                c.codec,
                c.encoder,
                c.allow_software_fallback,
                s.ffmpeg.clone(),
            )
        };
        if coder(&old) != coder(&self.settings) {
            (self.av1_failures, self.av1_refused) = (0, false);
        }
        if old.capture != self.settings.capture {
            self.av1_warned = false;
        }
        let room = self.room();
        let limits = |s: &Settings| (policy::buffers(s, room), policy::camera_buffer(s, room));
        if limits(&old) != limits(&self.settings) {
            self.fit_buffers();
        }
        if self.session.is_some() && policy::capture_changed(&old, &self.settings) {
            self.stop_capture("changed settings").await;
        }
        self.restart_at = None;
        self.reconcile().await;
        self.end_recording_without_capture(StopReason::User).await;
    }
}

#[cfg(test)]
mod tests;
