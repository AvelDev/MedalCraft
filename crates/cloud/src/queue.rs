use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    cloud::{JobState, UploadJob, UploadQueue, UploadSession},
};
#[derive(Default)]
pub struct SqliteUploadQueue;
#[async_trait]
impl UploadQueue for SqliteUploadQueue {
    async fn enqueue(&self, _: UploadJob) -> Result<()> {
        Err(Error::NotImplemented("persistent queue"))
    }
    async fn claim_next(&self, _: &str, _: u64) -> Result<Option<UploadJob>> {
        Err(Error::NotImplemented("queue lease"))
    }
    async fn checkpoint(&self, _: &str, _: &UploadSession, _: JobState) -> Result<()> {
        Err(Error::NotImplemented("queue checkpoint"))
    }
    async fn cancel(&self, _: &str) -> Result<()> {
        Err(Error::NotImplemented("queue cancellation"))
    }
}
