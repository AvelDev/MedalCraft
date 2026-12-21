//! Cloud upload port seen by the engine. The scheduling worker is provider-independent;
//! providers implement `CloudUploader`, persistence implements `UploadQueue`.
use async_trait::async_trait;
use medalcraft_core::{Result, library::ClipRecord};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadPhase {
    Queued,
    Uploading,
    Retrying { in_seconds: u64 },
    Done { remote_id: String },
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadStatus {
    pub job_id: String,
    pub clip_id: String,
    pub title: String,
    pub confirmed_bytes: u64,
    pub total_bytes: u64,
    pub phase: UploadPhase,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudState {
    pub available: bool,
    pub provider: String,
    pub signed_in: bool,
    pub signing_in: bool,
    pub uploads: Vec<UploadStatus>,
}

#[async_trait]
pub trait UploadSink: Send + Sync {
    /// Queue a clip; returns once the job is durable.
    async fn upload(&self, clip: ClipRecord) -> Result<()>;
    /// Browser-based sign-in (PKCE); returns when finished, cancelled or timed out.
    async fn sign_in(&self) -> Result<()>;
    /// Revoke tokens and delete them from secure storage.
    async fn sign_out(&self) -> Result<()>;
    fn state(&self) -> CloudState;
}
