use crate::{Result, media::ProcessIdentity};
use async_trait::async_trait;
use std::path::PathBuf;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    Native,
    Wine,
    Proton,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsApi {
    DirectX,
    Vulkan,
    OpenGl,
    Unknown,
}

/// Why a program counts as a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// The user said so.
    Added,
    /// On the list of known games.
    Known,
    Steam,
    Epic,
    Gog,
    Xbox,
    Riot,
    Ubisoft,
    Ea,
    BattleNet,
    Heroic,
    Lutris,
    /// Windows itself keeps it among its games, and it draws like one.
    Windows,
    /// Files of a game engine lie next to it, and it draws like a game.
    Engine,
}

impl Evidence {
    /// Holds only for a process that was watched, so another detector has to be told.
    pub fn is_behaviour(self) -> bool {
        matches!(self, Self::Windows | Self::Engine)
    }
}

/// A program that behaves like a game, but may be something else. The user decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsure {
    /// Name for the lists of added and ignored games.
    pub file: String,
    pub name: String,
}

/// Main window of a game, where the OS lets us see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameWindow {
    pub handle: u64,
    /// A minimized window delivers no pictures until it is restored.
    pub minimized: bool,
    /// The picture gets this shape, so that it has no black bars.
    pub size: Option<(u16, u16)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessInfo {
    pub identity: ProcessIdentity,
    /// Display name (catalog title or executable stem).
    pub name: String,
    /// The program on the disk; under Wine the Windows one.
    pub executable: PathBuf,
    /// Name for the lists of added and ignored games: under Wine the Windows program.
    pub file: String,
    pub parent: Option<ProcessIdentity>,
    pub why: Evidence,
    pub runtime: Runtime,
    /// A hint, never proof that the process renders with this API.
    pub graphics: GraphicsApi,
    pub steam_app_id: Option<String>,
    /// Appears some time after the process and may be replaced while it runs.
    pub window: Option<GameWindow>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GameEvent {
    GameStarted(ProcessInfo),
    GameExited(ProcessIdentity),
    /// The main window of a running game appeared, vanished or was replaced.
    WindowChanged(ProcessInfo),
    /// All programs that run now and wait for the answer of the user.
    Unsure(Vec<Unsure>),
    ForegroundChanged(Option<ProcessIdentity>),
    /// Reconcile after a missed event, permission change or compositor restart.
    RescanRequired,
}

pub trait GameEventHandler: Send + Sync {
    fn on_game_start(&self, game: &ProcessInfo);
    fn on_game_exit(&self, process: &ProcessIdentity);
}

#[async_trait]
pub trait GameDetector: Send {
    async fn get_process_info(&self, process: &ProcessIdentity) -> Result<Option<ProcessInfo>>;
    /// Currently running processes classified as games.
    async fn snapshot(&self) -> Result<Vec<ProcessInfo>>;
    /// Ordered, bounded event stream. Dispatcher invokes GameEventHandler outside OS hooks.
    /// Runs until cancelled. `known` games were reported before; one that is gone or no
    /// longer counts as a game is reported as exited.
    async fn watch(
        &mut self,
        known: Vec<ProcessInfo>,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()>;
}
