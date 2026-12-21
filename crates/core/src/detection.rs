use crate::{Result, media::ProcessIdentity};
use async_trait::async_trait;
use std::path::PathBuf;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
#[derive(Clone, Debug)]
pub enum Runtime {
    Native,
    Wine,
    Proton,
}
#[derive(Clone, Debug)]
pub enum GraphicsApi {
    DirectX,
    Vulkan,
    OpenGl,
    Unknown,
}
#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub identity: ProcessIdentity,
    pub executable: PathBuf,
    pub parent: Option<ProcessIdentity>,
    pub runtime: Runtime,
    pub graphics: GraphicsApi,
    pub steam_app_id: Option<String>,
}
#[derive(Clone, Debug)]
pub enum GameEvent {
    GameStarted(ProcessInfo),
    GameExited(ProcessIdentity),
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
    async fn snapshot(&self) -> Result<Vec<ProcessInfo>>;
    /// Ordered, bounded event stream. Dispatcher invokes GameEventHandler outside OS hooks.
    async fn watch(
        &mut self,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()>;
}
