use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    detection::{GameDetector, GameEvent, ProcessInfo},
    media::ProcessIdentity,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
#[derive(Default)]
pub struct StubGameDetector;
#[async_trait]
impl GameDetector for StubGameDetector {
    async fn get_process_info(&self, _: &ProcessIdentity) -> Result<Option<ProcessInfo>> {
        Err(Error::NotImplemented("process lookup"))
    }
    async fn snapshot(&self) -> Result<Vec<ProcessInfo>> {
        Err(Error::NotImplemented("process snapshot"))
    }
    async fn watch(&mut self, _: mpsc::Sender<GameEvent>, _: CancellationToken) -> Result<()> {
        Err(Error::NotImplemented("game detection"))
    }
}
