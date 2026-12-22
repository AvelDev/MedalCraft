//! Local clip library contract. Clips stay on disk; metadata is a sidecar, never remote.
use crate::{Result, edit::ClipEdit, media::Clip};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipMetadata {
    pub game: Option<String>,
    pub created_unix_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Public link, once the user asked for one.
    pub link: Option<String>,
    pub favorite: bool,
    pub albums: Vec<String>,
    /// Applied when the clip is copied or uploaded.
    pub edit: Option<ClipEdit>,
    /// Editor changes the user has not saved yet.
    pub draft: Option<ClipEdit>,
}

/// One metadata change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipPatch {
    Favorite(bool),
    Album {
        name: String,
        member: bool,
    },
    /// Saving an edit drops the draft; a changed edit also forgets the uploaded copy.
    Edit(Option<ClipEdit>),
    Draft(Option<ClipEdit>),
    Link(Option<String>),
}

#[async_trait]
pub trait ClipLibrary: Send + Sync {
    /// Unique destination for a new clip; the parent directory exists afterwards.
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf>;
    /// Register a finished clip: write sidecar metadata and (best effort) a thumbnail.
    async fn add(&self, clip: &Clip, metadata: ClipMetadata) -> Result<ClipRecord>;
    /// Newest first.
    async fn list(&self) -> Result<Vec<ClipRecord>>;
    /// Delete permanently, without the trash.
    async fn delete(&self, id: &str) -> Result<()>;
    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()>;
    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord>;
    async fn patch(&self, id: &str, patch: ClipPatch) -> Result<()>;
    /// Copy a foreign video into the library.
    async fn import(&self, source: &Path) -> Result<ClipRecord>;
    /// Where the rendered version of an edited clip is cached until the edit changes.
    fn render_path(&self, id: &str) -> PathBuf;

    async fn trash(&self, id: &str) -> Result<()>;
    /// Newest deletion first; ids are the ones the clips had in the library.
    async fn trashed(&self) -> Result<Vec<ClipRecord>>;
    async fn restore(&self, id: &str) -> Result<()>;
    /// Delete one trashed clip, or all of them, permanently.
    async fn purge(&self, id: Option<&str>) -> Result<()>;

    async fn albums(&self) -> Result<Vec<String>>;
    async fn create_album(&self, name: &str) -> Result<()>;
    /// Removes the album only; its clips stay.
    async fn delete_album(&self, name: &str) -> Result<()>;
}
