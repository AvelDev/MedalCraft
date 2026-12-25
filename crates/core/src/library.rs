//! Local clip library contract. Clips stay on disk; metadata is a sidecar, never remote.
use crate::{
    Result,
    edit::ClipEdit,
    media::{Clip, Sound},
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClipKind {
    /// Saved from the replay buffer, imported or rendered.
    #[default]
    Clip,
    /// Recorded from start to stop.
    Recording,
    /// A picture, not a video.
    Screenshot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipMetadata {
    pub game: Option<String>,
    pub created_unix_ms: u64,
    pub kind: ClipKind,
    /// Moments marked by the player, in milliseconds from the start of the file.
    pub marks: Vec<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskSpace {
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipRecord {
    /// Stable identifier: path of the clip relative to the library root, `/` separated.
    pub id: String,
    pub path: PathBuf,
    pub thumbnail: Option<PathBuf>,
    pub title: String,
    pub kind: ClipKind,
    pub game: Option<String>,
    pub created_unix_ms: u64,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub audio_tracks: u32,
    /// What the tracks hold, in the order of the file; empty when it is not known.
    pub sounds: Vec<Sound>,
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
    /// Put into the folder by hand, not made or imported by this program.
    pub foreign: bool,
    /// When the clip was moved to the trash; 0 = it is not there or the date is unknown.
    pub trashed_unix_ms: u64,
    /// The id it had before; empty when it is not in the trash, where `id` is another one.
    #[serde(default)]
    pub trashed_id: String,
    /// See `ClipMetadata::marks`.
    #[serde(default)]
    pub marks: Vec<u64>,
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
    /// File for a recording in progress, hidden from the listing until `adopt`.
    fn recording_path(&self, metadata: &ClipMetadata) -> Result<PathBuf>;
    /// Keep new metadata of a recording in progress, in case no one finishes it.
    fn note_recording(&self, recording: &Path, metadata: &ClipMetadata) -> Result<()>;
    /// Move a finished recording among the clips.
    async fn adopt(&self, recording: Clip, metadata: ClipMetadata) -> Result<ClipRecord>;
    /// Recordings that no one finished, for example after a crash.
    fn unfinished(&self) -> Vec<(PathBuf, ClipMetadata)>;
    /// Stop offering a recording that cannot be repaired. Its file stays.
    fn give_up(&self, recording: &Path);
    /// Space on the disk of the library.
    fn space(&self) -> Result<DiskSpace>;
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

    /// Space taken by everything but the clips and the trash: prepared files, thumbnails,
    /// metadata and recordings in progress.
    fn work_bytes(&self) -> u64;
    /// The part of it that `clear_renders` can free.
    fn render_bytes(&self) -> u64;
    /// Delete the prepared files of all clips but these.
    fn clear_renders(&self, keep: &[String]) -> Result<()>;

    async fn trash(&self, id: &str) -> Result<()>;
    /// Newest deletion first.
    async fn trashed(&self) -> Result<Vec<ClipRecord>>;
    /// By the id in the trash or before it. When its place is taken, the clip gets a number.
    async fn restore(&self, id: &str) -> Result<()>;
    /// Delete one trashed clip, or all of them, permanently.
    async fn purge(&self, id: Option<&str>) -> Result<()>;

    async fn albums(&self) -> Result<Vec<String>>;
    async fn create_album(&self, name: &str) -> Result<()>;
    /// Removes the album only; its clips stay.
    async fn delete_album(&self, name: &str) -> Result<()>;
}
