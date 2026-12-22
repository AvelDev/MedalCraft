use crate::{Error, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadJob {
    pub id: String,
    /// Library id of the clip, used to record the remote id after completion.
    pub clip_id: String,
    pub title: String,
    pub path: PathBuf,
    /// Size at enqueue time; the clip is immutable afterwards and re-checked before retry.
    pub size: u64,
    pub provider: String,
    pub mime_type: String,
}

/// Opaque handle to secure storage, never the token itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialRef(pub String);

/// Sensitive resumable URL belongs in secure storage, not logs or the queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkOutcome {
    Incomplete { next_offset: u64 },
    Complete { remote_id: String },
}

#[async_trait]
pub trait CloudUploader: Send + Sync {
    fn provider_id(&self) -> &'static str;
    /// External browser + PKCE S256 + state + one-shot loopback listener.
    async fn authenticate(&self, cancel: CancellationToken) -> Result<CredentialRef>;
    /// Credentials persisted by an earlier `authenticate`, if still present.
    async fn restore(&self) -> Result<Option<CredentialRef>>;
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
    /// Ask the provider which bytes it has; the confirmed offset never comes from
    /// the number of bytes sent.
    async fn query_status(&self, session: &UploadSession, total_size: u64) -> Result<ChunkOutcome>;
    /// File that an earlier attempt of this job finished although its answer never
    /// arrived. Checked before a job starts over, so that it is not uploaded twice.
    async fn find_uploaded(
        &self,
        _credentials: &CredentialRef,
        _job: &UploadJob,
    ) -> Result<Option<String>> {
        Ok(None)
    }
    /// Forget a session (delete its secret URL) after completion or expiry.
    async fn discard_session(&self, session: &UploadSession) -> Result<()>;
    async fn revoke(&self, credentials: &CredentialRef) -> Result<()>;
    /// Let anyone with the link view the file; returns the link.
    async fn share(&self, _credentials: &CredentialRef, _remote_id: &str) -> Result<String> {
        Err(Error::unsupported("links from this provider"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    Pending,
    Uploading,
    RetryAt(u64),
    Completed(String),
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRecord {
    pub job: UploadJob,
    pub state: JobState,
    pub confirmed_offset: u64,
    pub attempts: u32,
}

#[async_trait]
pub trait UploadQueue: Send + Sync {
    async fn enqueue(&self, job: UploadJob) -> Result<()>;
    /// Claim and state transition must be atomic; recover abandoned leases at startup.
    async fn claim_next(&self, worker: &str, lease_until_unix_ms: u64)
    -> Result<Option<UploadJob>>;
    async fn checkpoint(&self, job: &str, session: &UploadSession, state: JobState) -> Result<()>;
    async fn cancel(&self, job: &str) -> Result<()>;
    /// Extend the lease of a job this worker is still uploading.
    async fn renew_lease(&self, job: &str, worker: &str, lease_until_unix_ms: u64) -> Result<()>;
    /// Last checkpointed session of a job (to resume after a crash).
    async fn session(&self, job: &str) -> Result<Option<UploadSession>>;
    /// All jobs, oldest first.
    async fn list(&self) -> Result<Vec<JobRecord>>;
}
