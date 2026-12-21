use crate::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadJob {
    pub id: String,
    pub path: PathBuf,
    pub size: u64,
    pub provider: String,
    pub mime_type: String,
}
/// Opaque handle to secure storage, never the token itself.
#[derive(Clone, Debug)]
pub struct CredentialRef(pub String);
/// Sensitive resumable URL belongs in secure storage, not logs or the queue.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadSession {
    pub id: String,
    pub confirmed_offset: u64,
}
#[derive(Clone, Debug)]
pub struct UploadChunk {
    pub offset: u64,
    pub bytes: Arc<[u8]>,
    pub total_size: u64,
}
#[derive(Clone, Debug)]
pub struct UploadProgress {
    pub job_id: String,
    pub confirmed_bytes: u64,
    pub total_bytes: u64,
}
pub type ProgressCallback = Arc<dyn Fn(UploadProgress) + Send + Sync>;
#[derive(Clone, Debug)]
pub enum ChunkOutcome {
    Incomplete { next_offset: u64 },
    Complete { remote_id: String },
}
#[async_trait]
pub trait CloudUploader: Send + Sync {
    fn provider_id(&self) -> &'static str;
    /// External browser + PKCE S256 + state + one-shot loopback listener.
    async fn authenticate(&self, cancel: CancellationToken) -> Result<CredentialRef>;
    async fn begin_upload(
        &self,
        credentials: &CredentialRef,
        job: &UploadJob,
    ) -> Result<UploadSession>;
    async fn upload_chunk(
        &self,
        session: &UploadSession,
        chunk: UploadChunk,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ChunkOutcome>;
    async fn query_status(&self, session: &UploadSession, total_size: u64) -> Result<ChunkOutcome>;
    async fn revoke(&self, credentials: &CredentialRef) -> Result<()>;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum JobState {
    Pending,
    Uploading,
    RetryAt(u64),
    Completed(String),
    Cancelled,
    Failed(String),
}
#[async_trait]
pub trait UploadQueue: Send + Sync {
    async fn enqueue(&self, job: UploadJob) -> Result<()>;
    /// Claim and state transition must be atomic; recover abandoned leases at startup.
    async fn claim_next(&self, worker: &str, lease_until_unix_ms: u64)
    -> Result<Option<UploadJob>>;
    async fn checkpoint(&self, job: &str, session: &UploadSession, state: JobState) -> Result<()>;
    async fn cancel(&self, job: &str) -> Result<()>;
}
