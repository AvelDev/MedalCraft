//! Local clip library contract. Clips stay on disk; metadata is a sidecar, never remote.
use crate::{Result, media::Clip};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipMetadata {
    pub game: Option<String>,
    pub created_unix_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipRecord {
    /// Stable identifier: path of the clip relative to the library root, `/` separated.
    pub id: String,
    pub path: PathBuf,
    pub thumbnail: Option<PathBuf>,
    pub title: String,
    pub game: Option<String>,
    pub created_unix_ms: u64,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub audio_tracks: u32,
    /// Remote file id after a completed upload.
    pub remote_id: Option<String>,
}

#[async_trait]
pub trait ClipLibrary: Send + Sync {
    /// Unique destination for a new clip; the parent directory exists afterwards.
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf>;
    /// Register a finished clip: write sidecar metadata and (best effort) a thumbnail.
    async fn add(&self, clip: &Clip, metadata: ClipMetadata) -> Result<ClipRecord>;
    /// Newest first.
    async fn list(&self) -> Result<Vec<ClipRecord>>;
    async fn delete(&self, id: &str) -> Result<()>;
    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()>;
    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord>;
}
