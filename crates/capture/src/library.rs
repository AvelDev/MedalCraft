//! Folder-based clip library: `<root>/<Game>/<Game> <date>.mp4`, metadata and thumbnails
//! under `<root>/.medalcraft/`. Nothing leaves the machine.
use crate::{
    edit::{fit, frame, inspect},
    ffmpeg::Ffmpeg,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    edit::ClipEdit,
    library::{ClipKind, ClipLibrary, ClipMetadata, ClipPatch, ClipRecord, DiskSpace},
    media::{Clip, Sound},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const META_DIR: &str = ".medalcraft";
const CLIP_EXTENSIONS: [&str; 5] = ["mp4", "mkv", "ts", "webm", "mov"];
/// Only screenshots of this program: other pictures in the folder are not clips.
const PICTURE_EXTENSION: &str = "png";
const RECORDINGS: &str = "recordings";
const IMPORT_FOLDER: &str = "Zaimportowane";
/// An unfinished import older than this was left by a closed application.
const STALE_IMPORT: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sidecar {
    title: String,
    kind: ClipKind,
    game: Option<String>,
    created_unix_ms: u64,
    duration_ms: u64,
    audio_tracks: u32,
    sounds: Vec<Sound>,
    remote_id: Option<String>,
    link: Option<String>,
    favorite: bool,
    albums: Vec<String>,
    edit: Option<ClipEdit>,
    draft: Option<ClipEdit>,
    /// Set only for clips in the trash.
    trashed_unix_ms: u64,
    trashed_id: String,
}

pub struct FsClipLibrary {
    root: PathBuf,
    ffmpeg: Option<Ffmpeg>,
    /// Serialises read-modify-write of sidecars (engine task vs. upload worker).
    sidecars: Mutex<()>,
    /// Sidecars from the last listing by file name; a listing reads only changed files.
    known: Mutex<HashMap<String, (Stamp, Sidecar)>>,
    space: SpaceProbe,
}

pub type SpaceProbe = Box<dyn Fn(&Path) -> Result<DiskSpace> + Send + Sync>;

fn disk_space(path: &Path) -> Result<DiskSpace> {
    Ok(DiskSpace {
        free: fs4::available_space(path)?,
        total: fs4::total_space(path)?,
    })
}

/// Size of all files in a folder and its subfolders.
fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?, e)))
        .map(|(meta, e)| match meta.is_dir() {
            true => folder_bytes(&e.path()),
            false => meta.len(),
        })
        .sum()
}

/// Modification time and size of a file.
type Stamp = (Option<SystemTime>, u64);

/// Files of a folder. Windows returns this data with the names, so it costs no extra call.
fn stamps(dir: &Path) -> HashMap<String, Stamp> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let name = e.file_name().into_string().ok()?;
            Some((name, (meta.modified().ok(), meta.len())))
        })
        .collect()
}

/// Metadata of a listed file or of the target of a link.
fn entry_metadata(entry: &std::fs::DirEntry) -> Option<std::fs::Metadata> {
    let meta = entry.metadata().ok()?;
    if meta.is_symlink() {
        return std::fs::metadata(entry.path()).ok();
    }
    Some(meta)
}

/// File-system safe name (also on Windows); never empty.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = collapsed
        .trim_matches(|c: char| c == '.' || c == ' ')
        .chars()
        .take(80)
        .collect();
    out = out.trim_end_matches(['.', ' ']).to_owned();
    if out.is_empty() {
        out = "Clip".into();
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.push('_');
    }
    out
}

fn is_picture(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(PICTURE_EXTENSION))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn local_stamp(unix_ms: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_millis_opt(unix_ms as i64)
        .single()
        .map(|t| t.format("%Y-%m-%d %H-%M-%S").to_string())
        .unwrap_or_else(|| unix_ms.to_string())
}

/// Unused `<prefix> <date>` with the extension of the kind in a folder, which exists afterwards.
fn free_name(dir: &Path, prefix: &str, metadata: &ClipMetadata) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = local_stamp(metadata.created_unix_ms);
    let extension = match metadata.kind {
        ClipKind::Screenshot => PICTURE_EXTENSION,
        ClipKind::Clip | ClipKind::Recording => "mp4",
    };
    (1..1000)
        .map(|n| match n {
            1 => dir.join(format!("{prefix} {stamp}.{extension}")),
            n => dir.join(format!("{prefix} {stamp} ({n}).{extension}")),
        })
        .find(|p| !p.exists())
        .ok_or_else(|| Error::Storage("could not allocate a unique clip name".into()))
}

fn remove_stale_imports(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        let stale = path.extension().is_some_and(|e| e == "part")
            && std::fs::metadata(&path)
                .and_then(|m| m.created().or_else(|_| m.modified()))
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE_IMPORT));
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Name for an imported file and the temporary file that reserves it: several imports
/// may run at once. Existing files are never replaced.
fn reserve_import(dir: &Path, stem: &str, extension: &str) -> Result<(PathBuf, PathBuf)> {
    for n in 1..1000 {
        let name = match n {
            1 => format!("{stem}.{extension}"),
            n => format!("{stem} ({n}).{extension}"),
        };
        let (path, part) = (dir.join(&name), dir.join(format!("{name}.part")));
        if path.exists() {
            continue;
        }
        match std::fs::File::create_new(&part) {
            // Another import may have finished under this name in the meantime.
            Ok(_) if path.exists() => {
                let _ = std::fs::remove_file(&part);
            }
            Ok(_) => return Ok((path, part)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Storage(
        "could not allocate a unique clip name".into(),
    ))
}

/// Copy a video into the library; the source is only read.
fn copy_import(source: &Path, part: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::copy(source, part)?;
    let mut permissions = std::fs::metadata(part)?.permissions();
    if permissions.readonly() {
        // The copy inherits the attribute, which would block renaming and deleting it.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(part, permissions)?;
    }
    std::fs::rename(part, destination)
}

impl FsClipLibrary {
    pub fn new(root: impl Into<PathBuf>, ffmpeg: Option<Ffmpeg>) -> Result<Self> {
        let root = root.into();
        for dir in ["meta", "thumbs", "trash", "renders", RECORDINGS] {
            std::fs::create_dir_all(root.join(META_DIR).join(dir))?;
        }
        remove_stale_imports(&root.join(IMPORT_FOLDER));
        Ok(Self {
            root,
            ffmpeg,
            sidecars: Mutex::new(()),
            known: Mutex::default(),
            space: Box::new(disk_space),
        })
    }

    /// Another source of the free space: a full disk is hard to arrange in a test.
    pub fn with_space(mut self, space: SpaceProbe) -> Self {
        self.space = space;
        self
    }

    fn recordings(&self) -> PathBuf {
        self.root.join(META_DIR).join(RECORDINGS)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn id_for(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.root).ok()?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| match c {
                Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Option<_>>()?;
        Some(parts.join("/"))
    }

    /// Resolve an id to a path inside the root; rejects traversal.
    fn path_for(&self, id: &str) -> Result<PathBuf> {
        let mut path = self.root.clone();
        for part in id.split('/') {
            if part.is_empty() || part == "." || part == ".." || part.contains('\\') {
                return Err(Error::NotFound(format!("clip \"{id}\"")));
            }
            path.push(part);
        }
        if id.starts_with(META_DIR) {
            return Err(Error::NotFound(format!("clip \"{id}\"")));
        }
        Ok(path)
    }

    fn key(id: &str) -> String {
        id.replace('/', "~")
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.root
            .join(META_DIR)
            .join("meta")
            .join(format!("{}.json", Self::key(id)))
    }

    fn thumb_path(&self, id: &str) -> PathBuf {
        self.root
            .join(META_DIR)
            .join("thumbs")
            .join(format!("{}.jpg", Self::key(id)))
    }

    fn trash_path(&self, id: &str) -> PathBuf {
        self.root.join(META_DIR).join("trash").join(Self::key(id))
    }

    fn render_dir(&self, id: &str) -> PathBuf {
        self.root.join(META_DIR).join("renders").join(Self::key(id))
    }

    fn albums_path(&self) -> PathBuf {
        self.root.join(META_DIR).join("albums.json")
    }

    fn read_albums(&self) -> Vec<String> {
        std::fs::read_to_string(self.albums_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_albums(&self, albums: &[String]) -> Result<()> {
        let json = serde_json::to_vec_pretty(albums)
            .map_err(|e| Error::Storage(format!("serialize albums: {e}")))?;
        let tmp = self.albums_path().with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, self.albums_path())?;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.sidecars.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the sidecar of an existing clip, creating one for a foreign file.
    fn modify(&self, id: &str, change: impl FnOnce(&mut Sidecar)) -> Result<()> {
        let _guard = self.lock();
        let path = self.path_for(id)?;
        let meta =
            std::fs::metadata(&path).map_err(|_| Error::NotFound(format!("clip \"{id}\"")))?;
        let mut sidecar = self
            .read_sidecar(id)
            .unwrap_or_else(|| Self::foreign_sidecar(&path, &meta));
        change(&mut sidecar);
        self.write_sidecar(id, &sidecar)
    }

    /// Metadata of a file that was put into the folder by hand.
    fn foreign_sidecar(path: &Path, meta: &std::fs::Metadata) -> Sidecar {
        Sidecar {
            title: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            created_unix_ms: meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64),
            ..Sidecar::default()
        }
    }

    fn remove_empty_folder(&self, clip: &Path) {
        if let Some(parent) = clip.parent().filter(|p| *p != self.root) {
            // Fails with "not empty" while other clips remain.
            let _ = std::fs::remove_dir(parent);
        }
    }

    fn read_sidecar(&self, id: &str) -> Option<Sidecar> {
        let text = std::fs::read_to_string(self.meta_path(id)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write_sidecar(&self, id: &str, sidecar: &Sidecar) -> Result<()> {
        let path = self.meta_path(id);
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_vec_pretty(sidecar)
            .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
        let result = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, &path));
        if result.is_err() {
            // A full disk leaves a part of the file.
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(result?)
    }

    fn record(&self, id: String, path: PathBuf) -> Result<ClipRecord> {
        let meta = std::fs::metadata(&path)?;
        let sidecar = self
            .read_sidecar(&id)
            .unwrap_or_else(|| Self::foreign_sidecar(&path, &meta));
        let thumb = Some(self.thumb_path(&id)).filter(|t| t.is_file());
        Ok(Self::describe(id, path, meta.len(), sidecar, thumb))
    }

    /// Every clip made or imported here has a length and every screenshot a sidecar, also
    /// in libraries from before this distinction.
    fn is_foreign(sidecar: &Sidecar) -> bool {
        sidecar.duration_ms == 0 && sidecar.kind != ClipKind::Screenshot
    }

    fn describe(
        id: String,
        path: PathBuf,
        size_bytes: u64,
        sidecar: Sidecar,
        thumbnail: Option<PathBuf>,
    ) -> ClipRecord {
        let mut sounds = sidecar.sounds.clone();
        // Older versions stored only the number of tracks of their recordings.
        if sounds.is_empty() && sidecar.audio_tracks == 2 && !id.starts_with(IMPORT_FOLDER) {
            sounds = Sound::unnamed(2);
        }
        ClipRecord {
            foreign: Self::is_foreign(&sidecar),
            trashed_unix_ms: sidecar.trashed_unix_ms,
            id,
            path,
            thumbnail,
            title: sidecar.title,
            kind: sidecar.kind,
            game: sidecar.game,
            created_unix_ms: sidecar.created_unix_ms,
            duration_ms: sidecar.duration_ms,
            size_bytes,
            audio_tracks: sidecar.audio_tracks,
            sounds,
            remote_id: sidecar.remote_id,
            link: sidecar.link,
            favorite: sidecar.favorite,
            albums: sidecar.albums,
            edit: sidecar.edit,
            draft: sidecar.draft,
        }
    }

    fn make_thumbnail(
        ffmpeg: &Ffmpeg,
        clip: &Path,
        thumb: &Path,
        duration: Duration,
    ) -> Result<()> {
        let seek = if duration > Duration::from_secs(2) {
            "1"
        } else {
            "0"
        };
        let status = ffmpeg
            .command()
            .args(["-loglevel", "error", "-nostdin"])
            // Read by its content; a "%" in the name would be taken for a pattern.
            .args(if is_picture(clip) {
                ["-f", "png_pipe"]
            } else {
                ["-ss", seek]
            })
            .arg("-i")
            .arg(clip)
            .args(["-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "5", "-y"])
            .arg(thumb)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::backend("thumbnail extraction failed"))
        }
    }

    fn scan(&self) -> Vec<(String, PathBuf, std::fs::Metadata)> {
        let mut found: Vec<(PathBuf, std::fs::Metadata)> = Vec::new();
        let is_clip = |p: &Path| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| CLIP_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
                || is_picture(p)
        };
        let hidden = |p: &Path| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        };
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if hidden(&path) {
                continue;
            }
            let Some(meta) = entry_metadata(&entry) else {
                continue;
            };
            if meta.is_dir() {
                if let Ok(inner) = std::fs::read_dir(&path) {
                    for e in inner.flatten() {
                        let p = e.path();
                        if is_clip(&p)
                            && !hidden(&p)
                            && let Some(meta) = entry_metadata(&e).filter(|m| m.is_file())
                        {
                            found.push((p, meta));
                        }
                    }
                }
            } else if is_clip(&path) {
                found.push((path, meta));
            }
        }
        found
            .into_iter()
            .filter_map(|(p, meta)| self.id_for(&p).map(|id| (id, p, meta)))
            .collect()
    }

    fn records(&self) -> Vec<ClipRecord> {
        let meta_dir = self.root.join(META_DIR);
        let sidecars = stamps(&meta_dir.join("meta"));
        let thumbs = stamps(&meta_dir.join("thumbs"));
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let mut before = std::mem::take(&mut *known);
        self.scan()
            .into_iter()
            .filter_map(|(id, path, meta)| {
                let key = Self::key(&id);
                let name = format!("{key}.json");
                let sidecar = sidecars.get(&name).and_then(|stamp| {
                    let sidecar = match before.remove(&name) {
                        Some((old, sidecar)) if old == *stamp => sidecar,
                        _ => self.read_sidecar(&id)?,
                    };
                    known.insert(name, (*stamp, sidecar.clone()));
                    Some(sidecar)
                });
                if sidecar.is_none() && is_picture(&path) {
                    return None;
                }
                let sidecar = sidecar.unwrap_or_else(|| Self::foreign_sidecar(&path, &meta));
                let thumb = thumbs
                    .contains_key(&format!("{key}.jpg"))
                    .then(|| self.thumb_path(&id));
                Some(Self::describe(id, path, meta.len(), sidecar, thumb))
            })
            .collect()
    }
}

#[async_trait]
impl ClipLibrary for FsClipLibrary {
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf> {
        let game = sanitize_name(metadata.game.as_deref().unwrap_or("Desktop"));
        free_name(&self.root.join(&game), &game, metadata)
    }

    fn recording_path(&self, metadata: &ClipMetadata) -> Result<PathBuf> {
        let path = free_name(&self.recordings(), "recording", metadata)?;
        let json = serde_json::to_vec(metadata)
            .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
        std::fs::write(path.with_extension("json"), json)?;
        Ok(path)
    }

    async fn adopt(&self, recording: Clip, metadata: ClipMetadata) -> Result<ClipRecord> {
        let path = self.allocate(&metadata)?;
        // A virus scanner may hold a file that has just been closed.
        let mut tries = 0;
        while let Err(e) = std::fs::rename(&recording.path, &path) {
            tries += 1;
            if tries == 20 {
                return Err(e.into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = std::fs::remove_file(recording.path.with_extension("json"));
        self.add(&Clip { path, ..recording }, metadata).await
    }

    fn unfinished(&self) -> Vec<(PathBuf, ClipMetadata)> {
        let Ok(entries) = std::fs::read_dir(self.recordings()) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|e| {
                let note = e.path();
                let path = note.with_extension("mp4");
                if note.extension()? != "json" {
                    return None;
                }
                if !path.is_file() {
                    let _ = std::fs::remove_file(&note);
                    return None;
                }
                let text = std::fs::read_to_string(&note).ok()?;
                Some((path, serde_json::from_str(&text).unwrap_or_default()))
            })
            .collect()
    }

    fn give_up(&self, recording: &Path) {
        let _ = std::fs::remove_file(recording.with_extension("json"));
        // Without a single picture there is nothing to keep.
        if std::fs::metadata(recording).is_ok_and(|m| m.len() < 64 * 1024) {
            let _ = std::fs::remove_file(recording);
        }
    }

    fn space(&self) -> Result<DiskSpace> {
        (self.space)(&self.root)
    }

    async fn add(&self, clip: &Clip, metadata: ClipMetadata) -> Result<ClipRecord> {
        let id = self
            .id_for(&clip.path)
            .ok_or_else(|| Error::Storage("clip is outside the library root".into()))?;
        let title = clip
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sidecar = Sidecar {
            title,
            kind: metadata.kind,
            game: metadata.game,
            created_unix_ms: if metadata.created_unix_ms == 0 {
                now_ms()
            } else {
                metadata.created_unix_ms
            },
            duration_ms: clip.duration.as_millis() as u64,
            audio_tracks: clip.tracks.len().saturating_sub(1) as u32,
            sounds: clip.tracks.iter().filter_map(|t| Sound::of(*t)).collect(),
            ..Sidecar::default()
        };
        if let Err(e) = self.write_sidecar(&id, &sidecar) {
            // The file is complete, so a video stays, listed under its name. A picture
            // without metadata would never be shown.
            if metadata.kind == ClipKind::Screenshot {
                let _ = std::fs::remove_file(&clip.path);
                return Err(e);
            }
            tracing::warn!(error = %e, "metadata not saved");
        }
        if let Some(ffmpeg) = self.ffmpeg.clone() {
            let (path, thumb, duration) = (clip.path.clone(), self.thumb_path(&id), clip.duration);
            let result = tokio::task::spawn_blocking(move || {
                Self::make_thumbnail(&ffmpeg, &path, &thumb, duration)
            })
            .await;
            if let Ok(Err(e)) | Err(e) = result.map_err(|e| Error::backend(e.to_string())) {
                tracing::warn!(error = %e, "thumbnail not created");
            }
        }
        self.record(id, clip.path.clone())
    }

    async fn list(&self) -> Result<Vec<ClipRecord>> {
        let mut records = self.records();
        records.sort_by_key(|r| std::cmp::Reverse(r.created_unix_ms));
        Ok(records)
    }

    async fn delete(&self, id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip \"{id}\"")));
        }
        std::fs::remove_file(&path)?;
        let _ = std::fs::remove_file(self.meta_path(id));
        let _ = std::fs::remove_file(self.thumb_path(id));
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.remove_empty_folder(&path);
        Ok(())
    }

    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()> {
        self.modify(id, |s| {
            s.remote_id = Some(remote_id.to_owned());
            s.link = None;
        })
    }

    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord> {
        let _guard = self.lock();
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip \"{id}\"")));
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mp4".into());
        let new_path = path.with_file_name(format!("{}.{ext}", sanitize_name(title)));
        if new_path == path {
            return self.record(id.to_owned(), path);
        }
        if new_path.exists() {
            return Err(Error::Storage(format!(
                "a clip named \"{}\" already exists",
                sanitize_name(title)
            )));
        }
        std::fs::rename(&path, &new_path)?;
        let new_id = self
            .id_for(&new_path)
            .ok_or_else(|| Error::Storage("renamed clip escaped the root".into()))?;
        let mut sidecar = self.read_sidecar(id).unwrap_or_default();
        sidecar.title = sanitize_name(title);
        if sidecar.created_unix_ms == 0 {
            sidecar.created_unix_ms = now_ms();
        }
        self.write_sidecar(&new_id, &sidecar)?;
        let _ = std::fs::remove_file(self.meta_path(id));
        let _ = std::fs::rename(self.thumb_path(id), self.thumb_path(&new_id));
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.record(new_id, new_path)
    }

    async fn patch(&self, id: &str, patch: ClipPatch) -> Result<()> {
        if let ClipPatch::Edit(_) = &patch {
            let _ = std::fs::remove_dir_all(self.render_dir(id));
        }
        self.modify(id, |s| match patch {
            ClipPatch::Favorite(on) => s.favorite = on,
            ClipPatch::Album { name, member } => {
                s.albums.retain(|a| *a != name);
                if member {
                    s.albums.push(name);
                }
            }
            ClipPatch::Edit(edit) => {
                if s.edit != edit {
                    s.remote_id = None;
                    s.link = None;
                }
                s.edit = edit;
                s.draft = None;
            }
            ClipPatch::Draft(draft) => s.draft = draft,
            ClipPatch::Link(link) => s.link = link,
        })
    }

    async fn import(&self, source: &Path) -> Result<ClipRecord> {
        let extension = source
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .filter(|e| CLIP_EXTENSIONS.contains(&e.as_str()))
            .ok_or_else(|| Error::unsupported("this file type"))?;
        let ffmpeg = self
            .ffmpeg
            .clone()
            .ok_or_else(|| Error::NotFound("ffmpeg".into()))?;
        let stem = sanitize_name(
            &source
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let dir = self.root.join(IMPORT_FOLDER);
        let from = source.to_path_buf();
        let (info, destination) = tokio::task::spawn_blocking(move || {
            let info = inspect(&ffmpeg, &from)?;
            // Headers can be fine in a file whose picture cannot be decoded.
            let size = fit((info.width, info.height), (320, 320));
            let whole = ClipEdit::whole(info.duration_ms);
            frame(&ffmpeg, &from, &whole, &info, 0, size)
                .map_err(|e| Error::format(format!("unreadable picture: {e}")))?;
            std::fs::create_dir_all(&dir)?;
            let result = reserve_import(&dir, &stem, &extension).and_then(|(to, part)| {
                copy_import(&from, &part, &to).map_err(|e| {
                    let _ = std::fs::remove_file(&part);
                    Error::from(e)
                })?;
                Ok((info, to))
            });
            if result.is_err() {
                // Fails with "not empty" while other clips remain.
                let _ = std::fs::remove_dir(&dir);
            }
            result
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))??;
        let clip = Clip {
            path: destination,
            duration: Duration::from_millis(info.duration_ms),
            tracks: info.tracks(),
        };
        self.add(&clip, ClipMetadata::default()).await
    }

    fn render_path(&self, id: &str) -> PathBuf {
        // Own folder per clip, so the file keeps a readable name when it is shared.
        let stem = Path::new(id).file_stem().unwrap_or_default();
        self.render_dir(id).join(stem).with_added_extension("mp4")
    }

    fn work_bytes(&self) -> u64 {
        let own = self.root.join(META_DIR);
        ["renders", "thumbs", RECORDINGS]
            .iter()
            .map(|d| folder_bytes(&own.join(d)))
            .sum()
    }

    fn clear_renders(&self, keep: &[String]) -> Result<()> {
        let keep: Vec<PathBuf> = keep.iter().map(|id| self.render_dir(id)).collect();
        for entry in std::fs::read_dir(self.root.join(META_DIR).join("renders"))?.flatten() {
            let path = entry.path();
            if path.is_dir() && !keep.contains(&path) {
                std::fs::remove_dir_all(&path)?;
            }
        }
        Ok(())
    }

    async fn trash(&self, id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        if self.trash_path(id).exists() {
            // Never lose an older clip that was deleted under the same name.
            return Err(Error::Storage(format!(
                "clip \"{id}\" is already in the trash"
            )));
        }
        self.modify(id, |s| {
            s.trashed_unix_ms = now_ms();
            s.trashed_id = id.to_owned();
        })?;
        if let Err(e) = std::fs::rename(&path, self.trash_path(id)) {
            let _ = self.modify(id, |s| s.trashed_unix_ms = 0);
            return Err(e.into());
        }
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.remove_empty_folder(&path);
        Ok(())
    }

    async fn trashed(&self) -> Result<Vec<ClipRecord>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.root.join(META_DIR).join("trash"))?.flatten() {
            // The trashed file is named after the sidecar key.
            let key = entry.file_name().to_string_lossy().into_owned();
            let sidecar = self.read_sidecar(&key).unwrap_or_default();
            let deleted = sidecar.trashed_unix_ms;
            let id = Some(sidecar.trashed_id)
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| key.replace('~', "/"));
            if let Ok(record) = self.record(id, entry.path()) {
                found.push((deleted, record));
            }
        }
        found.sort_by_key(|(deleted, _)| std::cmp::Reverse(*deleted));
        Ok(found.into_iter().map(|(_, r)| r).collect())
    }

    async fn restore(&self, id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        let trashed = self.trash_path(id);
        if !trashed.is_file() {
            return Err(Error::NotFound(format!("trashed clip \"{id}\"")));
        }
        if path.exists() {
            return Err(Error::Storage(format!("clip \"{id}\" already exists")));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&trashed, &path)?;
        self.modify(id, |s| s.trashed_unix_ms = 0)
    }

    async fn purge(&self, id: Option<&str>) -> Result<()> {
        let ids = match id {
            Some(id) => vec![id.to_owned()],
            None => self.trashed().await?.into_iter().map(|r| r.id).collect(),
        };
        for id in ids {
            self.path_for(&id)?;
            std::fs::remove_file(self.trash_path(&id))?;
            let _ = std::fs::remove_file(self.meta_path(&id));
            let _ = std::fs::remove_file(self.thumb_path(&id));
        }
        Ok(())
    }

    async fn albums(&self) -> Result<Vec<String>> {
        Ok(self.read_albums())
    }

    async fn create_album(&self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Storage("album name is empty".into()));
        }
        let mut albums = self.read_albums();
        if albums
            .iter()
            .any(|a| a.to_lowercase() == name.to_lowercase())
        {
            return Err(Error::Storage(format!("album \"{name}\" already exists")));
        }
        albums.push(name.to_owned());
        self.write_albums(&albums)
    }

    async fn delete_album(&self, name: &str) -> Result<()> {
        for clip in self.list().await? {
            if clip.albums.iter().any(|a| a == name) {
                self.modify(&clip.id, |s| s.albums.retain(|a| a != name))?;
            }
        }
        let mut albums = self.read_albums();
        albums.retain(|a| a != name);
        self.write_albums(&albums)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_name("Counter-Strike 2"), "Counter-Strike 2");
        assert_eq!(sanitize_name("a<b>:c/d\\e|f?g*h\"i"), "a b c d e f g h i");
        assert_eq!(sanitize_name("  ..  "), "Clip");
        assert_eq!(sanitize_name("CON"), "CON_");
        assert_eq!(sanitize_name("com1.txt"), "com1.txt_");
        assert_eq!(sanitize_name("trailing dot."), "trailing dot");
        assert_eq!(sanitize_name(&"x".repeat(200)).len(), 80);
    }

    #[tokio::test]
    async fn a_repeated_listing_notices_every_change() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        std::fs::create_dir(dir.path().join("Gra")).unwrap();
        for name in ["a.mp4", "b.mp4", "notatki.txt"] {
            std::fs::write(dir.path().join("Gra").join(name), name).unwrap();
        }
        let find = |list: &[ClipRecord], id: &str| list.iter().find(|c| c.id == id).cloned();
        let list = lib.list().await.unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(find(&list, "Gra/a.mp4").unwrap().title, "a");

        let a = "Gra/a.mp4";
        lib.patch(a, ClipPatch::Favorite(true)).await.unwrap();
        assert!(find(&lib.list().await.unwrap(), a).unwrap().favorite);
        // The same length as before, so only the time of the file tells.
        for name in ["raz", "dwa"] {
            lib.modify(a, |s| s.title = name.into()).unwrap();
            assert_eq!(find(&lib.list().await.unwrap(), a).unwrap().title, name);
        }

        std::fs::write(lib.thumb_path(a), "jpg").unwrap();
        std::fs::write(dir.path().join(a), "longer").unwrap();
        let changed = find(&lib.list().await.unwrap(), a).unwrap();
        assert_eq!(changed.thumbnail, Some(lib.thumb_path(a)));
        assert_eq!(changed.size_bytes, 6);
        assert_eq!(Some(changed), lib.record(a.into(), dir.path().join(a)).ok());

        lib.trash(a).await.unwrap();
        assert_eq!(lib.list().await.unwrap().len(), 1);
        lib.restore(a).await.unwrap();
        assert!(find(&lib.list().await.unwrap(), a).unwrap().favorite);
        std::fs::remove_file(lib.meta_path(a)).unwrap();
        assert!(!find(&lib.list().await.unwrap(), a).unwrap().favorite);
    }

    /// Runs only where FFmpeg is installed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn imports_formats_and_leaves_the_sources_alone() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("źródło");
        std::fs::create_dir(&from).unwrap();
        let make = |name: &str, options: &str| {
            let input = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=1 \
                         -f lavfi -i sine=440:d=1";
            let path = from.join(name);
            let mut args: Vec<std::ffi::OsString> = input
                .split_whitespace()
                .chain(options.split_whitespace())
                .map(Into::into)
                .collect();
            args.push(path.clone().into());
            ffmpeg.run(args).ok().map(|_| path)
        };
        let mut sources: Vec<PathBuf> = [
            ("klip.mp4", "-c:v mpeg4 -pix_fmt yuv420p"),
            ("klip.mkv", "-c:v mpeg4 -pix_fmt yuv420p"),
            ("klip.mov", "-c:v mpeg4 -pix_fmt yuv420p"),
        ]
        .into_iter()
        .map(|(name, options)| make(name, options).unwrap())
        .collect();
        // Like a browser recording: the length is not written anywhere.
        sources.extend(make(
            "klip.webm",
            "-c:v libvpx -b:v 300k -c:a libopus -live 1",
        ));
        let mut read_only = std::fs::metadata(&sources[0]).unwrap().permissions();
        read_only.set_readonly(true);
        std::fs::set_permissions(&sources[0], read_only).unwrap();
        let state = |p: &PathBuf| {
            let meta = std::fs::metadata(p).unwrap();
            (std::fs::read(p).unwrap(), meta.modified().unwrap())
        };
        let before: Vec<_> = sources.iter().map(state).collect();

        let root = dir.path().join("klipy");
        let lib = std::sync::Arc::new(FsClipLibrary::new(&root, Some(ffmpeg.clone())).unwrap());
        // All at once and every file twice: names must not collide.
        let tasks: Vec<_> = sources
            .iter()
            .chain(&sources)
            .cloned()
            .map(|path| {
                let lib = std::sync::Arc::clone(&lib);
                tokio::spawn(async move { lib.import(&path).await.unwrap() })
            })
            .collect();
        let mut ids = Vec::new();
        for task in tasks {
            let record = task.await.unwrap();
            assert!(record.duration_ms.abs_diff(1000) < 120, "{record:?}");
            assert!(record.thumbnail.is_some() && record.audio_tracks == 1);
            ids.push(record.id);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 2 * sources.len());
        assert!(ids.contains(&"Zaimportowane/klip (2).mp4".to_owned()));
        // The copy of a read-only file is an ordinary clip.
        lib.delete("Zaimportowane/klip.mp4").await.unwrap();
        lib.trash("Zaimportowane/klip (2).mp4").await.unwrap();

        for (name, data) in [
            ("śmieci.mkv", vec![7u8; 5000]),
            ("ucięty.mp4", before[0].0[..4000].to_vec()),
        ] {
            let path = from.join(name);
            std::fs::write(&path, data).unwrap();
            let error = lib.import(&path).await.unwrap_err().to_string();
            assert!(error.contains("no video"), "{error}");
        }
        assert!(lib.import(&from.join("tekst.txt")).await.is_err());
        assert!(lib.import(&from.join("nie ma.mp4")).await.is_err());
        let left = std::fs::read_dir(root.join(IMPORT_FOLDER)).unwrap();
        assert!(
            left.flatten()
                .all(|e| e.path().extension().is_none_or(|x| x != "part"))
        );
        let after: Vec<_> = sources.iter().map(state).collect();
        assert!(before == after, "sources changed");
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut writable = std::fs::metadata(&sources[0]).unwrap().permissions();
            writable.set_readonly(false);
            std::fs::set_permissions(&sources[0], writable).unwrap();
        }
    }

    #[tokio::test]
    async fn allocate_add_list_rename_delete() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let meta = ClipMetadata {
            game: Some("Half: Life".into()),
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&meta).unwrap();
        assert!(path.starts_with(dir.path().join("Half Life")));
        std::fs::write(&path, b"fake mp4").unwrap();
        let second = lib.allocate(&meta).unwrap();
        assert!(second.to_string_lossy().ends_with("(2).mp4"));

        let clip = Clip {
            path: path.clone(),
            duration: Duration::from_millis(30_500),
            tracks: vec![
                medalcraft_core::media::TrackId(0),
                medalcraft_core::media::TrackId(1),
            ],
        };
        let rec = lib.add(&clip, meta.clone()).await.unwrap();
        assert_eq!(rec.game.as_deref(), Some("Half: Life"));
        assert_eq!(rec.duration_ms, 30_500);
        assert_eq!(rec.audio_tracks, 1);
        assert!(rec.id.starts_with("Half Life/"));

        // Foreign clip without a sidecar is still listed.
        std::fs::write(dir.path().join("loose.mp4"), b"x").unwrap();
        let all = lib.list().await.unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, "loose.mp4"); // newest (mtime now) first

        lib.set_remote_id(&rec.id, "drive-123").await.unwrap();
        let renamed = lib.rename(&rec.id, "Ace clutch").await.unwrap();
        assert_eq!(renamed.title, "Ace clutch");
        assert_eq!(renamed.remote_id.as_deref(), Some("drive-123"));
        assert!(renamed.path.ends_with("Half Life/Ace clutch.mp4"));
        assert!(lib.rename(&renamed.id, "Ace clutch").await.is_ok());

        assert!(lib.delete("../outside.mp4").await.is_err());
        assert!(lib.delete(".medalcraft/meta/x").await.is_err());
        lib.delete(&renamed.id).await.unwrap();
        assert!(!renamed.path.exists());
        assert_eq!(lib.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn trash_albums_and_edits() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let meta = ClipMetadata {
            game: Some("Gra".into()),
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&meta).unwrap();
        std::fs::write(&path, b"fake mp4").unwrap();
        let clip = Clip {
            path: path.clone(),
            duration: Duration::from_secs(10),
            tracks: vec![medalcraft_core::media::TrackId(0)],
        };
        let id = lib.add(&clip, meta).await.unwrap().id;

        lib.create_album("Do pokazania").await.unwrap();
        assert!(lib.create_album("do Pokazania").await.is_err());
        assert!(lib.create_album("  ").await.is_err());
        let album = ClipPatch::Album {
            name: "Do pokazania".into(),
            member: true,
        };
        lib.patch(&id, album.clone()).await.unwrap();
        lib.patch(&id, album).await.unwrap();
        lib.patch(&id, ClipPatch::Favorite(true)).await.unwrap();

        // Only a saved, different edit invalidates the render and the uploaded copy.
        lib.set_remote_id(&id, "drive-1").await.unwrap();
        let link = ClipPatch::Link(Some("https://x".into()));
        lib.patch(&id, link).await.unwrap();
        let mut edit = ClipEdit::whole(10_000);
        edit.end_ms = 4_000;
        let draft = ClipPatch::Draft(Some(edit.clone()));
        lib.patch(&id, draft).await.unwrap();
        let r = lib.list().await.unwrap().remove(0);
        assert_eq!(r.link.as_deref(), Some("https://x"));
        let render = lib.render_path(&id);
        std::fs::create_dir_all(render.parent().unwrap()).unwrap();
        std::fs::write(render, b"old").unwrap();
        let save = ClipPatch::Edit(Some(edit.clone()));
        lib.patch(&id, save).await.unwrap();
        assert!(!lib.render_path(&id).exists());
        let r = lib.list().await.unwrap().remove(0);
        assert_eq!((r.remote_id, r.link, r.draft), (None, None, None));
        assert_eq!(r.edit, Some(edit));
        assert_eq!(r.albums, ["Do pokazania"]);

        lib.trash(&id).await.unwrap();
        assert!(!path.exists() && lib.list().await.unwrap().is_empty());
        assert_eq!(lib.trashed().await.unwrap()[0].id, id);
        lib.restore(&id).await.unwrap();
        let r = lib.list().await.unwrap().remove(0);
        assert!(r.favorite && r.edit.is_some() && path.exists());

        lib.delete_album("Do pokazania").await.unwrap();
        assert!(lib.list().await.unwrap()[0].albums.is_empty());
        assert!(lib.albums().await.unwrap().is_empty());

        lib.trash(&id).await.unwrap();
        assert!(lib.purge(Some("../x")).await.is_err());
        lib.purge(None).await.unwrap();
        assert!(lib.trashed().await.unwrap().is_empty());
        assert!(lib.restore(&id).await.is_err());
    }

    #[tokio::test]
    async fn only_own_screenshots_are_listed_and_old_libraries_open() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let metadata = ClipMetadata {
            game: Some("Gra".into()),
            created_unix_ms: 1_700_000_000_000,
            kind: ClipKind::Screenshot,
        };
        let path = lib.allocate(&metadata).unwrap();
        assert_eq!(path.extension().unwrap(), "png");
        std::fs::write(&path, b"x").unwrap();
        let picture = Clip {
            path: path.clone(),
            duration: Duration::ZERO,
            tracks: vec![medalcraft_core::media::TrackId::VIDEO],
        };
        lib.add(&picture, metadata).await.unwrap();
        std::fs::write(path.with_file_name("okładka.png"), b"x").unwrap();
        // Written by a version that knew only clips.
        std::fs::write(path.with_file_name("Stary.mp4"), b"x").unwrap();
        let old = r#"{"title":"Stary","game":"Gra","created_unix_ms":5,"duration_ms":7,
            "audio_tracks":1,"favorite":true,"albums":["A"]}"#;
        std::fs::write(lib.meta_path("Gra/Stary.mp4"), old).unwrap();

        let clips = lib.list().await.unwrap();
        let kinds: Vec<_> = clips.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [ClipKind::Screenshot, ClipKind::Clip]);
        assert_eq!((clips[1].duration_ms, clips[1].favorite), (7, true));

        let renamed = lib.rename(&clips[0].id, "Zachód").await.unwrap();
        assert_eq!(renamed.id, "Gra/Zachód.png");
        lib.trash(&renamed.id).await.unwrap();
        assert_eq!(lib.trashed().await.unwrap()[0].kind, ClipKind::Screenshot);
        lib.restore(&renamed.id).await.unwrap();
        assert_eq!(lib.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn prepared_files_can_be_cleared_except_those_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        for id in ["Gra/a.mp4", "Gra/b.mp4"] {
            let path = lib.render_path(id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, [0; 100]).unwrap();
        }
        assert_eq!(lib.work_bytes(), 200);
        lib.clear_renders(&["Gra/b.mp4".into()]).unwrap();
        assert_eq!(lib.work_bytes(), 100);
        assert!(lib.render_path("Gra/b.mp4").is_file());
    }
}
