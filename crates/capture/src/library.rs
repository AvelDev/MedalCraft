//! Folder-based clip library: `<root>/<Game>/<Game> <date>.mp4`, metadata and thumbnails
//! under `<root>/.medalcraft/`. Nothing leaves the machine.
use crate::{
    edit::{fit, frame, inspect},
    ffmpeg::Ffmpeg,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, RenderProgress},
    events::MarkKind,
    layers::{self, Layer},
    library::{
        ClipKind, ClipLibrary, ClipMetadata, ClipPatch, ClipRecord, DiskSpace, FileStamp, Pair,
        Remade, change_mark, join_pairs,
    },
    media::{Clip, Sound},
    programs::Program,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

mod archive;
mod overwrite;
mod zip;

const META_DIR: &str = ".medalcraft";
const CLIP_EXTENSIONS: [&str; 5] = ["mp4", "mkv", "ts", "webm", "mov"];
/// Only screenshots of this program: other pictures in the folder are not clips.
const PICTURE_EXTENSION: &str = "png";
/// Ends the name of the file with the second picture of a clip.
const SECOND_SUFFIX: &str = " - second screen";
const RECORDINGS: &str = "recordings";
/// How long a file of a layer waits for its clip: a long recording is described at its end.
const LONELY_LAYER: Duration = Duration::from_secs(48 * 3600);
/// Smaller versions of clips that have not taken their place yet.
const SMALLER: &str = "smaller";
/// The older part of a long replay buffer.
const BUFFER: &str = "buffer";
const IMPORT_FOLDER: &str = "Imported";
/// Imported clips from the versions up to 0.1.0-alpha.6 stay in this one.
const OLD_IMPORT_FOLDER: &str = "Zaimportowane";
/// An unfinished import that nobody has written to for so long was left by a closed
/// application. A copied file keeps its old date, so the time of its creation counts too.
const STALE_IMPORT: Duration = Duration::from_secs(3600);
/// The same for files that FFmpeg writes to all the time.
const STALE_CLIP: Duration = Duration::from_secs(120);
/// With an extension or two more, file systems take names of up to 255 units.
const LONGEST_KEY: usize = 246;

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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    programs: Vec<Program>,
    remote_id: Option<String>,
    link: Option<String>,
    favorite: bool,
    albums: Vec<String>,
    edit: Option<ClipEdit>,
    draft: Option<ClipEdit>,
    /// Set only for clips in the trash.
    trashed_unix_ms: u64,
    trashed_id: String,
    marks: Vec<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mark_kinds: Vec<MarkKind>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    automatic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pair: Option<Pair>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    shrink: bool,
}

pub struct FsClipLibrary {
    root: PathBuf,
    ffmpeg: Option<Ffmpeg>,
    /// Serialises read-modify-write of sidecars (engine task vs. upload worker).
    sidecars: Mutex<()>,
    /// Sidecars from the last listing by file name; a listing reads only changed files.
    known: Mutex<HashMap<String, (FileStamp, Sidecar)>>,
    /// Names given to files that do not exist yet: two clips of the same second must not
    /// be written to the same place.
    promised: Mutex<HashSet<PathBuf>>,
    space: SpaceProbe,
}

pub type SpaceProbe = Box<dyn Fn(&Path) -> Result<DiskSpace> + Send + Sync>;

fn disk_space(path: &Path) -> Result<DiskSpace> {
    Ok(DiskSpace {
        free: fs4::available_space(path)?,
        total: fs4::total_space(path)?,
    })
}

/// Made when it is needed, see `spill`.
pub fn buffer_folder(root: &Path) -> PathBuf {
    root.join(META_DIR).join(BUFFER)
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

/// Files of a folder. Windows returns this data with the names, so it costs no extra call.
fn stamps(dir: &Path) -> HashMap<String, FileStamp> {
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

/// The file appears complete or not at all, also when the power goes out.
fn write_whole(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_added_extension("tmp");
    let write = || {
        let mut file = match std::fs::File::create(&tmp) {
            // Somebody cleaned up the hidden folder.
            Err(e) if e.kind() == ErrorKind::NotFound => {
                std::fs::create_dir_all(path.parent().unwrap_or(path))?;
                std::fs::File::create(&tmp)?
            }
            file => file?,
        };
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    };
    let result = write();
    if result.is_err() {
        // A full disk leaves a part of the file.
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `None` when there is no such file. A file that cannot be read now is an error: writing
/// over it would lose what it holds. A damaged one is put aside.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice(&text) {
        Ok(value) => Ok(Some(value)),
        Err(e) => {
            tracing::warn!(line = e.line(), "damaged metadata put aside");
            std::fs::rename(path, path.with_added_extension("bad"))?;
            Ok(None)
        }
    }
}

/// The two names lead to one file; Windows does not tell capital letters apart.
fn is_same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Neither written nor, for a copy with an old date, made in this time.
fn untouched_for(path: &Path, time: Duration) -> bool {
    std::fs::metadata(path).is_ok_and(|m| {
        let last = m.modified().ok().max(m.created().ok());
        last.is_some_and(|t| t.elapsed().is_ok_and(|age| age > time))
    })
}

/// The end of a name that is too long is replaced, but not the extension.
fn shortened(name: String) -> String {
    let length = if cfg!(windows) {
        name.encode_utf16().count()
    } else {
        name.len()
    };
    if length <= LONGEST_KEY {
        return name;
    }
    // FNV-1a: the same in every version of the application.
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    let start = &name[..name.floor_char_boundary(150)];
    format!("{start}~{hash:016x}.{extension}")
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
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
    // Linux counts bytes, and the name of a clip holds the game and the date.
    out.truncate(out.floor_char_boundary(180));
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
fn free_name(
    dir: &Path,
    prefix: &str,
    metadata: &ClipMetadata,
    promised: &mut HashSet<PathBuf>,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = local_stamp(metadata.created_unix_ms);
    let extension = match metadata.kind {
        ClipKind::Screenshot => PICTURE_EXTENSION,
        ClipKind::Clip | ClipKind::Recording => "mp4",
    };
    let end = match &metadata.pair {
        Some(pair) if pair.second => SECOND_SUFFIX,
        _ => "",
    };
    (1..1000)
        .map(|n| match n {
            1 => dir.join(format!("{prefix} {stamp}{end}.{extension}")),
            n => dir.join(format!("{prefix} {stamp} ({n}){end}.{extension}")),
        })
        .find(|p| !p.exists() && promised.insert(p.clone()))
        .ok_or_else(|| Error::Storage("could not allocate a unique clip name".into()))
}

/// Whether the clip came from outside, by the folder in its identity.
fn is_imported(id: &str) -> bool {
    let folder = id.split('/').next();
    folder == Some(IMPORT_FOLDER) || folder == Some(OLD_IMPORT_FOLDER)
}

/// Remove files that a closed application left half-way in a folder.
fn sweep(folder: &Path, age: Duration, ours: impl Fn(&str) -> bool) -> usize {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|e| ours(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| p.is_file() && untouched_for(p, age))
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count()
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
        for dir in ["meta", "thumbs", "trash", "renders", RECORDINGS, SMALLER] {
            std::fs::create_dir_all(root.join(META_DIR).join(dir)).map_err(|e| {
                let message = format!("the clip folder: {e}");
                match e.kind() {
                    std::io::ErrorKind::PermissionDenied => Error::PermissionDenied(message),
                    _ => Error::NotFound(message),
                }
            })?;
        }
        let library = Self {
            root,
            ffmpeg,
            sidecars: Mutex::new(()),
            known: Mutex::default(),
            promised: Mutex::default(),
            space: Box::new(disk_space),
        };
        std::fs::create_dir_all(layers::folder(&library.root))?;
        library.clean_up();
        library.convert_trash();
        Ok(library)
    }

    /// Files that a killed application left half-way. Only this program gives such names,
    /// and nobody has written to the files for a while.
    fn clean_up(&self) {
        let own = self.root.join(META_DIR);
        let hidden = |n: &str| n.starts_with('.') && n.ends_with(".partial");
        let mut removed = 0;
        for folder in [IMPORT_FOLDER, OLD_IMPORT_FOLDER] {
            removed += sweep(&self.root.join(folder), STALE_IMPORT, |n| {
                n.ends_with(".part")
            });
        }
        for parent in [&self.root, &own.join("renders")] {
            let folders = std::fs::read_dir(parent).into_iter().flatten().flatten();
            for folder in folders.map(|e| e.path()).filter(|p| p.is_dir()) {
                removed += sweep(&folder, STALE_CLIP, hidden);
            }
        }
        // Made again when the clip still waits for it.
        removed += sweep(&own.join(SMALLER), STALE_CLIP, |_| true);
        // Left when the computer lost its power; those in use cannot be removed.
        removed += sweep(&own.join(BUFFER), Duration::ZERO, |n| n.ends_with(".part"));
        for folder in [&own, &own.join("meta"), &self.recordings()] {
            removed += sweep(folder, STALE_CLIP, |n| {
                n.ends_with(".json.tmp") || n.ends_with(".repaired")
            });
        }
        if removed > 0 {
            tracing::info!(files = removed, "unfinished files removed");
        }
    }

    /// Older versions kept a trashed clip under a name that a new clip could take.
    fn convert_trash(&self) {
        let trash = self.root.join(META_DIR).join("trash");
        for entry in std::fs::read_dir(trash).into_iter().flatten().flatten() {
            let old = entry.file_name().to_string_lossy().into_owned();
            if is_trash_key(&old) {
                continue;
            }
            let convert = || -> Result<()> {
                let id = old.replace('~', "/");
                // Without a date it describes a clip in the library.
                let own = self.read_sidecar(&old)?.filter(|s| s.trashed_unix_ms > 0);
                let described = own.is_some();
                let mut sidecar = own.unwrap_or_else(|| Sidecar {
                    title: stem(Path::new(&id)),
                    ..Sidecar::default()
                });
                if sidecar.trashed_id.is_empty() {
                    sidecar.trashed_id = id;
                }
                let new = self.trash_key(&sidecar.trashed_id, sidecar.trashed_unix_ms);
                self.write_sidecar(&new, &sidecar)?;
                std::fs::rename(entry.path(), self.trash_path(&new))?;
                if described {
                    self.move_extras(&old, &new);
                }
                Ok(())
            };
            if let Err(e) = convert() {
                tracing::warn!(error = %e, "a trashed clip keeps its old name");
            }
        }
    }

    /// Unused name for a file in the trash. It begins with the time, so no clip in the
    /// library has the same.
    fn trash_key(&self, id: &str, unix_ms: u64) -> String {
        (unix_ms..)
            .map(|ms| shortened(format!("{ms:013}~{}", id.replace('/', "~"))))
            .find(|key| !self.trash_path(key).exists())
            .unwrap_or_default()
    }

    /// The name in the trash of a clip given by that name or by the id it had before; of a
    /// few with the same id, the one deleted last.
    fn find_trashed(&self, id: &str) -> Result<String> {
        self.path_for(id)?;
        if !id.contains('/') && self.trash_path(id).is_file() {
            return Ok(id.to_owned());
        }
        let trash = self.root.join(META_DIR).join("trash");
        std::fs::read_dir(trash)?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|key| {
                let sidecar = self.read_sidecar(key).ok().flatten();
                sidecar.is_some_and(|s| s.trashed_id == id)
            })
            .max()
            .ok_or_else(|| Error::NotFound(format!("trashed clip \"{id}\"")))
    }

    /// The thumbnail follows its clip; the description under the old name goes.
    fn move_extras(&self, old: &str, new: &str) {
        let _ = std::fs::remove_file(self.meta_path(old));
        let _ = std::fs::rename(self.thumb_path(old), self.thumb_path(new));
    }

    /// The folder of a game as it is on the disk: "HADES" and "Hades" are one folder on
    /// Windows, but the ids of their clips would differ.
    fn game_folder(&self, game: &str) -> PathBuf {
        let path = self.root.join(game);
        if !cfg!(windows) || !path.exists() {
            return path;
        }
        let entries = std::fs::read_dir(&self.root).into_iter().flatten();
        entries
            .flatten()
            .find(|e| e.file_name().to_string_lossy().to_lowercase() == game.to_lowercase())
            .map_or(path, |e| e.path())
    }

    /// The same name with a number.
    fn free_path(&self, wanted: &Path) -> PathBuf {
        let extension = wanted.extension().unwrap_or_default().to_string_lossy();
        (2..)
            .map(|n| wanted.with_file_name(format!("{} ({n}).{extension}", stem(wanted))))
            .find(|p| !self.is_taken(p))
            .unwrap_or_default()
    }

    /// Also when the file is still being written.
    fn is_taken(&self, path: &Path) -> bool {
        path.exists() || self.promised().contains(path)
    }

    fn promised(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
        self.promised.lock().unwrap_or_else(PoisonError::into_inner)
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
        shortened(id.replace('/', "~"))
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

    /// With those that only the clips remember, when the list was lost.
    fn read_albums(&self) -> Result<Vec<String>> {
        let mut albums: Vec<String> = read_json(&self.albums_path())?.unwrap_or_default();
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let mut more: Vec<&String> = known.values().flat_map(|(_, s)| &s.albums).collect();
        more.sort();
        for name in more {
            if !albums.contains(name) {
                albums.push(name.clone());
            }
        }
        Ok(albums)
    }

    fn write_albums(&self, albums: &[String]) -> Result<()> {
        let json = serde_json::to_vec_pretty(albums)
            .map_err(|e| Error::Storage(format!("serialize albums: {e}")))?;
        Ok(write_whole(&self.albums_path(), &json)?)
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
            .read_sidecar(id)?
            .unwrap_or_else(|| Self::foreign_sidecar(&path, &meta));
        change(&mut sidecar);
        self.write_sidecar(id, &sidecar)
    }

    /// Metadata of a file that was put into the folder by hand.
    fn foreign_sidecar(path: &Path, meta: &std::fs::Metadata) -> Sidecar {
        Sidecar {
            title: stem(path),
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

    fn read_sidecar(&self, id: &str) -> Result<Option<Sidecar>> {
        read_json(&self.meta_path(id))
    }

    fn write_sidecar(&self, id: &str, sidecar: &Sidecar) -> Result<()> {
        let json = serde_json::to_vec_pretty(sidecar)
            .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
        Ok(write_whole(&self.meta_path(id), &json)?)
    }

    fn record(&self, id: String, path: PathBuf) -> Result<ClipRecord> {
        let meta = std::fs::metadata(&path)?;
        let sidecar = self
            .read_sidecar(&id)?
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
        if sounds.is_empty() && sidecar.audio_tracks == 2 && !is_imported(&id) {
            sounds = Sound::unnamed(2);
        }
        ClipRecord {
            foreign: Self::is_foreign(&sidecar),
            trashed_unix_ms: sidecar.trashed_unix_ms,
            trashed_id: sidecar.trashed_id,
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
            programs: sidecar.programs,
            remote_id: sidecar.remote_id,
            link: sidecar.link,
            favorite: sidecar.favorite,
            albums: sidecar.albums,
            edit: sidecar.edit,
            draft: sidecar.draft,
            marks: sidecar.marks,
            mark_kinds: sidecar.mark_kinds,
            automatic: sidecar.automatic,
            pair: sidecar.pair,
            shrink: sidecar.shrink,
            second: None,
        }
    }

    /// As good as it can be: a clip without a picture is still a clip.
    async fn thumbnail(&self, id: &str, clip: &Path, duration: Duration) {
        let Some(ffmpeg) = self.ffmpeg.clone() else {
            return;
        };
        let (path, thumb) = (clip.to_path_buf(), self.thumb_path(id));
        let result = tokio::task::spawn_blocking(move || {
            Self::make_thumbnail(&ffmpeg, &path, &thumb, duration)
        })
        .await;
        if let Ok(Err(e)) | Err(e) = result.map_err(|e| Error::backend(e.to_string())) {
            tracing::warn!(error = %e, "thumbnail not created");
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
        let make = |seek: &[&str]| {
            let mut command = ffmpeg.command();
            command.args(["-loglevel", "error", "-nostdin"]);
            // Read by its content; a "%" in the name would be taken for a pattern.
            command.args(if is_picture(clip) {
                &["-f", "png_pipe"]
            } else {
                seek
            });
            command.arg("-i").arg(clip);
            command.args(["-frames:v", "1", "-vf", "scale=640:-2", "-q:v", "5"]);
            // One file: a "%" in its name is not a pattern either.
            command.args(["-update", "1", "-y"]).arg(thumb);
            command.stdin(Stdio::null()).stdout(Stdio::null());
            command.stderr(Stdio::null()).status()
        };
        let mut status = make(&["-ss", seek])?;
        if !thumb.is_file() {
            // Nothing changed in the picture since then: the one before is still there.
            status = make(&["-noaccurate_seek", "-ss", seek])?;
        }
        if status.success() {
            Ok(())
        } else {
            Err(Error::backend("thumbnail extraction failed"))
        }
    }

    /// An error when the folder is gone: an empty list would mean that there are no clips.
    fn scan(&self) -> Result<Vec<(String, PathBuf, std::fs::Metadata)>> {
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
        let entries = std::fs::read_dir(&self.root)
            .map_err(|e| Error::NotFound(format!("the clip folder: {e}")))?;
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
        Ok(found
            .into_iter()
            .filter_map(|(p, meta)| self.id_for(&p).map(|id| (id, p, meta)))
            .collect())
    }

    fn records(&self) -> Result<Vec<ClipRecord>> {
        let files = self.scan()?;
        let meta_dir = self.root.join(META_DIR);
        let sidecars = stamps(&meta_dir.join("meta"));
        let thumbs = stamps(&meta_dir.join("thumbs"));
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let mut before = std::mem::take(&mut *known);
        let records = files
            .into_iter()
            .filter_map(|(id, path, meta)| {
                let key = Self::key(&id);
                let name = format!("{key}.json");
                let sidecar = sidecars.get(&name).and_then(|stamp| {
                    let sidecar = match before.remove(&name) {
                        Some((old, sidecar)) if old == *stamp => sidecar,
                        old => match self.read_sidecar(&id) {
                            Ok(sidecar) => sidecar?,
                            // In use for a moment; the next listing reads it.
                            Err(_) => return old.map(|(_, sidecar)| sidecar),
                        },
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
            .collect();
        Ok(records)
    }

    /// The file recorded together with this one.
    fn other_file(&self, id: &str) -> Option<String> {
        let pair = self.read_sidecar(id).ok().flatten()?.pair?;
        let records = self.records().ok()?;
        let clip = join_pairs(records)
            .into_iter()
            .find(|c| c.file(id).is_some())?;
        let other = clip.files().find(|c| c.id != id)?;
        (other.pair.as_ref()?.id == pair.id).then(|| other.id.clone())
    }

    /// The same in the trash, by the name there.
    fn other_trashed(&self, key: &str) -> Option<String> {
        self.read_sidecar(key).ok().flatten()?.pair?;
        let clips = join_pairs(self.trashed_files().ok()?);
        let clip = clips.into_iter().find(|c| c.file(key).is_some())?;
        clip.files().find(|c| c.id != key).map(|c| c.id.clone())
    }

    /// Names of the files of the layers of a clip.
    fn layers_of(&self, id: &str) -> Vec<String> {
        let sidecar = self.read_sidecar(id).ok().flatten().unwrap_or_default();
        let edits = sidecar.edit.iter().chain(&sidecar.draft);
        let layers = edits.flat_map(|e| &e.layers).flat_map(Layer::files);
        layers.map(str::to_owned).collect()
    }

    /// Deletes these files of layers, and those that nobody has needed for long, as far as no
    /// clip has them any more: a copy in the trash may need them, and one picture is in many.
    fn drop_layers(&self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let _guard = self.lock();
        let folder = layers::folder(&self.root);
        let old = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        let old = old
            .filter(|e| untouched_for(&e.path(), LONELY_LAYER))
            .filter_map(|e| e.file_name().into_string().ok());
        let mut unused: HashSet<String> = old.chain(names.iter().cloned()).collect();
        unused.retain(|n| layers::is_plain_name(n));
        let notes = [self.root.join(META_DIR).join("meta"), self.recordings()];
        for note in notes
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
        {
            match std::fs::read_to_string(&note) {
                Ok(text) => unused.retain(|n| !text.contains(n.as_str())),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                // It could be the one that needs them.
                Err(_) => return,
            }
        }
        for name in unused {
            let _ = std::fs::remove_file(folder.join(name));
        }
    }

    fn delete_file(&self, id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip \"{id}\"")));
        }
        let layers = self.layers_of(id);
        std::fs::remove_file(&path)?;
        let _ = std::fs::remove_file(self.meta_path(id));
        let _ = std::fs::remove_file(self.thumb_path(id));
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.remove_empty_folder(&path);
        self.drop_layers(&layers);
        Ok(())
    }

    fn rename_file(&self, id: &str, title: &str) -> Result<ClipRecord> {
        let _guard = self.lock();
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip \"{id}\"")));
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mp4".into());
        let title = sanitize_name(title);
        let new_path = path.with_file_name(format!("{title}.{ext}"));
        if new_path == path {
            // The clip could have had a name from the game until now.
            if let Some(mut sidecar) = self.read_sidecar(id)?
                && sidecar.title != title
            {
                sidecar.title = title;
                self.write_sidecar(id, &sidecar)?;
            }
            return self.record(id.to_owned(), path);
        }
        // Only the size of the letters changes.
        let same = is_same_file(&path, &new_path);
        if !same && self.is_taken(&new_path) {
            return Err(Error::Storage(format!(
                "a clip named \"{title}\" already exists"
            )));
        }
        let new_id = self
            .id_for(&new_path)
            .ok_or_else(|| Error::Storage("renamed clip escaped the root".into()))?;
        let mut sidecar = match self.read_sidecar(id)? {
            Some(sidecar) => sidecar,
            None => Self::foreign_sidecar(&path, &std::fs::metadata(&path)?),
        };
        sidecar.title = title;
        if same {
            std::fs::rename(&path, &new_path)?;
            let _ = std::fs::rename(self.meta_path(id), self.meta_path(&new_id));
            let _ = std::fs::rename(self.thumb_path(id), self.thumb_path(&new_id));
            self.write_sidecar(&new_id, &sidecar)?;
        } else {
            // First what is known about the clip: an error half-way must not lose it.
            self.write_sidecar(&new_id, &sidecar)?;
            if let Err(e) = std::fs::rename(&path, &new_path) {
                let _ = std::fs::remove_file(self.meta_path(&new_id));
                return Err(e.into());
            }
            self.move_extras(id, &new_id);
        }
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.record(new_id, new_path)
    }

    fn patch_file(&self, id: &str, patch: ClipPatch) -> Result<()> {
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
                // What was recorded with the clip is not a change of it.
                let edit = edit.or_else(|| {
                    let layers = s.edit.take().map(|e| e.layers).unwrap_or_default();
                    (!layers.is_empty()).then(|| ClipEdit {
                        layers,
                        ..ClipEdit::whole(s.duration_ms)
                    })
                });
                if s.edit != edit {
                    s.remote_id = None;
                    s.link = None;
                }
                s.shrink &= edit
                    .as_ref()
                    .is_none_or(|e| e.has_only_layers(s.duration_ms));
                s.edit = edit;
                s.draft = None;
            }
            ClipPatch::Draft(draft) => s.draft = draft,
            ClipPatch::Link(link) => s.link = link,
            ClipPatch::Shrink(on) => s.shrink = on,
            ClipPatch::Mark { at_ms, on } => {
                (s.marks, s.mark_kinds) = change_mark(&s.marks, &s.mark_kinds, at_ms, on);
            }
        })
    }

    fn trash_file(&self, id: &str) -> Result<()> {
        let _guard = self.lock();
        let path = self.path_for(id)?;
        let meta =
            std::fs::metadata(&path).map_err(|_| Error::NotFound(format!("clip \"{id}\"")))?;
        let mut sidecar = self
            .read_sidecar(id)?
            .unwrap_or_else(|| Self::foreign_sidecar(&path, &meta));
        sidecar.trashed_unix_ms = now_ms();
        sidecar.trashed_id = id.to_owned();
        // A name of its own: another clip may get the old one before this one is deleted.
        let key = self.trash_key(id, sidecar.trashed_unix_ms);
        self.write_sidecar(&key, &sidecar)?;
        if let Err(e) = std::fs::rename(&path, self.trash_path(&key)) {
            let _ = std::fs::remove_file(self.meta_path(&key));
            return Err(e.into());
        }
        self.move_extras(id, &key);
        let _ = std::fs::remove_dir_all(self.render_dir(id));
        self.remove_empty_folder(&path);
        Ok(())
    }

    fn trashed_files(&self) -> Result<Vec<ClipRecord>> {
        let mut found: Vec<ClipRecord> = Vec::new();
        for entry in std::fs::read_dir(self.root.join(META_DIR).join("trash"))?.flatten() {
            let key = entry.file_name().to_string_lossy().into_owned();
            match self.record(key, entry.path()) {
                Ok(record) => found.push(record),
                Err(e) => tracing::debug!(error = %e, "a trashed clip cannot be read"),
            }
        }
        Ok(found)
    }

    fn restore_file(&self, id: &str) -> Result<()> {
        let _guard = self.lock();
        let key = self.find_trashed(id)?;
        let mut sidecar = self.read_sidecar(&key)?.unwrap_or_default();
        let mut old = std::mem::take(&mut sidecar.trashed_id);
        if old.is_empty() {
            // The description is lost; the name still tells where the clip was.
            old = key
                .split_once('~')
                .map_or("", |(_, old)| old)
                .replace('~', "/");
        }
        let mut path = self.path_for(&old)?;
        if self.is_taken(&path) {
            path = self.free_path(&path);
            sidecar.title.clear();
        }
        if sidecar.title.is_empty() {
            sidecar.title = stem(&path);
        }
        let new_id = self
            .id_for(&path)
            .ok_or_else(|| Error::Storage("restored clip escaped the root".into()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        sidecar.trashed_unix_ms = 0;
        self.write_sidecar(&new_id, &sidecar)?;
        if let Err(e) = std::fs::rename(self.trash_path(&key), &path) {
            let _ = std::fs::remove_file(self.meta_path(&new_id));
            return Err(e.into());
        }
        self.move_extras(&key, &new_id);
        Ok(())
    }
}

/// `<time>~<the rest>`, see `trash_key`.
fn is_trash_key(name: &str) -> bool {
    let (time, _) = name.split_once('~').unwrap_or_default();
    time.len() >= 13 && time.bytes().all(|b| b.is_ascii_digit())
}

#[async_trait]
impl ClipLibrary for FsClipLibrary {
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf> {
        let game = sanitize_name(metadata.game.as_deref().unwrap_or("Desktop"));
        free_name(
            &self.game_folder(&game),
            &game,
            metadata,
            &mut self.promised(),
        )
    }

    fn film_path(&self) -> Result<PathBuf> {
        let folder = layers::folder(&self.root);
        std::fs::create_dir_all(&folder)?;
        let mut promised = self.promised();
        (now_ms()..)
            .map(|ms| folder.join(format!("camera-{ms}.mp4")))
            .find(|p| !p.exists() && promised.insert(p.clone()))
            .ok_or_else(|| Error::Storage("could not allocate a film".into()))
    }

    fn keep_picture(&self, picture: &Path) -> Result<String> {
        let data = std::fs::read(picture)?;
        let extension = match data.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xff, 0xd8, 0xff, ..] => "jpg",
            _ => return Err(Error::unsupported("a picture that is not a PNG or a JPG")),
        };
        // The same picture is kept once, and a changed one under another name.
        let hash = data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        });
        let name = format!("picture-{hash:016x}.{extension}");
        let path = layers::folder(&self.root).join(&name);
        if !path.is_file() {
            write_whole(&path, &data)?;
        }
        Ok(name)
    }

    fn recording_path(&self, metadata: &ClipMetadata) -> Result<PathBuf> {
        let path = free_name(
            &self.recordings(),
            "recording",
            metadata,
            &mut self.promised(),
        )?;
        self.note_recording(&path, metadata)?;
        Ok(path)
    }

    fn note_recording(&self, recording: &Path, metadata: &ClipMetadata) -> Result<()> {
        let json = serde_json::to_vec(metadata)
            .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
        write_whole(&recording.with_extension("json"), &json)?;
        Ok(())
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
        self.promised().remove(&clip.path);
        let duration_ms = clip.duration.as_millis() as u64;
        let sidecar = Sidecar {
            title: metadata.title.unwrap_or_else(|| stem(&clip.path)),
            kind: metadata.kind,
            game: metadata.game,
            created_unix_ms: if metadata.created_unix_ms == 0 {
                now_ms()
            } else {
                metadata.created_unix_ms
            },
            duration_ms,
            audio_tracks: clip.tracks.len().saturating_sub(1) as u32,
            sounds: clip.tracks.iter().filter_map(|t| Sound::of(*t)).collect(),
            programs: clip.programs.clone(),
            pair: metadata.pair,
            shrink: metadata.shrink,
            edit: metadata.edit.map(|e| e.clamped(duration_ms)),
            // The last pictures of a recording may be missing.
            marks: metadata
                .marks
                .iter()
                .map(|m| *m.min(&duration_ms))
                .collect(),
            mark_kinds: metadata.mark_kinds,
            automatic: metadata.automatic,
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
        self.thumbnail(&id, &clip.path, clip.duration).await;
        self.record(id, clip.path.clone())
    }

    async fn list(&self) -> Result<Vec<ClipRecord>> {
        let mut records = join_pairs(self.records()?);
        records.sort_by_key(|r| std::cmp::Reverse(r.created_unix_ms));
        Ok(records)
    }

    async fn delete(&self, id: &str) -> Result<()> {
        let other = self.other_file(id);
        self.delete_file(id)?;
        other.map_or(Ok(()), |other| self.delete_file(&other))
    }

    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()> {
        self.modify(id, |s| {
            s.remote_id = Some(remote_id.to_owned());
            s.link = None;
        })
    }

    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord> {
        let Some(other) = self.other_file(id) else {
            return self.rename_file(id, title);
        };
        let before = self.record(id.to_owned(), self.path_for(id)?)?;
        // The name of the second picture ends the same way, whichever of them was renamed.
        let second = before.pair.as_ref().is_some_and(|p| p.second);
        let plain = sanitize_name(title.trim_end().trim_end_matches(SECOND_SUFFIX));
        let named = |second: bool| match second {
            true => format!("{plain}{SECOND_SUFFIX}"),
            false => plain.clone(),
        };
        let mut renamed = self.rename_file(id, &named(second))?;
        match self.rename_file(&other, &named(!second)) {
            Ok(other) if !second => renamed.second = Some(Box::new(other)),
            Ok(_) => {}
            Err(e) => {
                // Both have the new name or none of them.
                let _ = self.rename_file(&renamed.id, &before.title);
                return Err(e);
            }
        }
        Ok(renamed)
    }

    async fn patch(&self, id: &str, patch: ClipPatch) -> Result<()> {
        if let ClipPatch::Favorite(_) | ClipPatch::Album { .. } = &patch
            && let Some(other) = self.other_file(id)
        {
            self.patch_file(&other, patch.clone())?;
        }
        self.patch_file(id, patch)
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
        let stem = sanitize_name(&stem(source));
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
            programs: info.programs,
        };
        self.add(&clip, ClipMetadata::default()).await
    }

    async fn export(
        &self,
        ids: &[String],
        to: &Path,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.write_archive(ids, to, progress, cancel).await
    }

    async fn import_archive(&self, source: &Path) -> Result<Vec<Result<ClipRecord>>> {
        self.read_archive(source).await
    }

    fn render_path(&self, id: &str) -> PathBuf {
        // Own folder per clip, so the file keeps a readable name when it is shared.
        let stem = Path::new(id).file_stem().unwrap_or_default();
        self.render_dir(id).join(stem).with_added_extension("mp4")
    }

    fn work_bytes(&self) -> u64 {
        let own = self.root.join(META_DIR);
        folder_bytes(&own).saturating_sub(folder_bytes(&own.join("trash")))
    }

    fn render_bytes(&self) -> u64 {
        folder_bytes(&self.root.join(META_DIR).join("renders"))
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

    fn smaller_path(&self, id: &str) -> PathBuf {
        let folder = self.root.join(META_DIR).join(SMALLER);
        folder.join(Self::key(id)).with_added_extension("mp4")
    }

    fn stamp(&self, id: &str) -> Result<FileStamp> {
        let meta = std::fs::metadata(self.path_for(id)?)?;
        Ok((meta.modified().ok(), meta.len()))
    }

    async fn replace(&self, id: &str, made: &Path, was: FileStamp) -> Result<()> {
        let _guard = self.lock();
        let path = self.path_for(id)?;
        // Nobody knows what this clip is without its description, so nothing is replaced.
        let mut sidecar = self
            .read_sidecar(id)?
            .ok_or_else(|| Error::NotFound(format!("clip \"{id}\"")))?;
        if self.stamp(id)? != was {
            return Err(Error::InvalidState("the clip has changed in the meantime"));
        }
        let size = std::fs::metadata(made)?.len();
        if size == 0 || size >= was.1 {
            return Err(Error::InvalidState("the new file is not smaller"));
        }
        // The date of the file tells when the clip was made; not knowing it stops nothing.
        let file = std::fs::OpenOptions::new().write(true).open(made)?;
        if let Some(time) = was.0 {
            let _ = file.set_modified(time);
        }
        file.sync_all()?;
        drop(file);
        // The system refuses it while a player reads the clip.
        std::fs::rename(made, &path)?;
        sidecar.shrink = false;
        if let Err(e) = self.write_sidecar(id, &sidecar) {
            // The clip is below the limit now, so nobody makes it smaller once again.
            tracing::warn!(error = %e, "metadata not saved");
        }
        Ok(())
    }

    fn remade_path(&self, id: &str) -> PathBuf {
        let folder = self.root.join(META_DIR).join(SMALLER);
        folder
            .join(format!("edited {}", Self::key(id)))
            .with_added_extension("mp4")
    }

    async fn overwrite(&self, files: &[Remade]) -> Result<Vec<ClipRecord>> {
        let made = self.take_places(files)?;
        for (remade, (id, path)) in files.iter().zip(&made) {
            self.thumbnail(id, path, remade.clip.duration).await;
        }
        let records = made.into_iter().map(|(id, path)| self.record(id, path));
        records.collect()
    }

    async fn trash(&self, id: &str) -> Result<()> {
        let other = self.other_file(id);
        // The other one first: when a player holds it, nothing has happened yet.
        if let Some(other) = &other {
            self.trash_file(other)?;
        }
        let result = self.trash_file(id);
        if let (Err(_), Some(other)) = (&result, &other) {
            let _ = self.restore_file(other);
        }
        result
    }

    async fn trashed(&self) -> Result<Vec<ClipRecord>> {
        let mut found = join_pairs(self.trashed_files()?);
        found.sort_by_key(|r| std::cmp::Reverse(r.trashed_unix_ms));
        Ok(found)
    }

    async fn restore(&self, id: &str) -> Result<()> {
        let key = self.find_trashed(id)?;
        let other = self.other_trashed(&key);
        self.restore_file(&key)?;
        other.map_or(Ok(()), |other| self.restore_file(&other))
    }
    async fn purge(&self, id: Option<&str>) -> Result<()> {
        let keys: Vec<String> = match id {
            Some(id) => {
                let key = self.find_trashed(id)?;
                let other = self.other_trashed(&key);
                [key].into_iter().chain(other).collect()
            }
            None => self.trashed_files()?.into_iter().map(|r| r.id).collect(),
        };
        let (mut failed, mut layers) = (None, Vec::new());
        for key in keys {
            let own = self.layers_of(&key);
            if let Err(e) = std::fs::remove_file(self.trash_path(&key)) {
                // One file in use does not keep the others.
                failed.get_or_insert(e);
                continue;
            }
            layers.extend(own);
            let _ = std::fs::remove_file(self.meta_path(&key));
            let _ = std::fs::remove_file(self.thumb_path(&key));
        }
        self.drop_layers(&layers);
        failed.map_or(Ok(()), |e| Err(e.into()))
    }

    async fn albums(&self) -> Result<Vec<String>> {
        self.read_albums()
    }

    async fn create_album(&self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Storage("album name is empty".into()));
        }
        let mut albums = self.read_albums()?;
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
        for clip in self.records()? {
            if clip.albums.iter().any(|a| a == name) {
                self.modify(&clip.id, |s| s.albums.retain(|a| a != name))?;
            }
        }
        // A clip that comes back must not bring the album with it.
        for clip in self.trashed_files()? {
            let _guard = self.lock();
            if clip.albums.iter().any(|a| a == name)
                && let Some(mut sidecar) = self.read_sidecar(&clip.id)?
            {
                sidecar.albums.retain(|a| a != name);
                self.write_sidecar(&clip.id, &sidecar)?;
            }
        }
        // What the clips say is known from the listing.
        self.records()?;
        let mut albums = self.read_albums()?;
        albums.retain(|a| a != name);
        self.write_albums(&albums)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_cannot_be_used_is_named_as_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let error = FsClipLibrary::new(file.join("Clips"), None).err().unwrap();
        assert!(error.to_string().contains("the clip folder: "), "{error}");
    }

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
        std::fs::create_dir(dir.path().join("Game")).unwrap();
        for name in ["a.mp4", "b.mp4", "notes.txt"] {
            std::fs::write(dir.path().join("Game").join(name), name).unwrap();
        }
        let find = |list: &[ClipRecord], id: &str| list.iter().find(|c| c.id == id).cloned();
        let list = lib.list().await.unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(find(&list, "Game/a.mp4").unwrap().title, "a");

        let a = "Game/a.mp4";
        lib.patch(a, ClipPatch::Favorite(true)).await.unwrap();
        assert!(find(&lib.list().await.unwrap(), a).unwrap().favorite);
        // The same length as before, so only the time of the file tells.
        for name in ["one", "two"] {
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

    /// A clip in the library, as the muxer would leave it.
    pub(super) async fn put(lib: &FsClipLibrary, game: &str, content: &str) -> ClipRecord {
        let metadata = ClipMetadata {
            game: Some(game.into()),
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&metadata).unwrap();
        std::fs::write(&path, content).unwrap();
        let clip = Clip {
            path,
            duration: Duration::from_secs(5),
            tracks: vec![medalcraft_core::media::TrackId::VIDEO],
            ..Clip::default()
        };
        lib.add(&clip, metadata).await.unwrap()
    }

    /// Camera films and own pictures live as long as some clip has them, also in the trash.
    #[tokio::test]
    async fn the_files_of_the_layers_go_with_their_last_clip() {
        use medalcraft_core::layers::{Film, LayerSettings};
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let source = dir.path().join("logo of mine.png");
        std::fs::write(&source, b"\x89PNG picture").unwrap();
        let add = async |name: &str| {
            let film = lib.film_path().unwrap();
            std::fs::write(&film, "film").unwrap();
            let file = film.file_name().unwrap().to_string_lossy().into_owned();
            let films = vec![Film { file, offset_ms: 5 }];
            let picture = lib.keep_picture(&source).unwrap();
            let metadata = ClipMetadata {
                game: Some(name.into()),
                shrink: true,
                edit: LayerSettings::default().edit(films, Some(picture.clone())),
                ..ClipMetadata::default()
            };
            let path = lib.allocate(&metadata).unwrap();
            std::fs::write(&path, "clip").unwrap();
            let clip = Clip {
                path,
                duration: Duration::from_secs(5),
                ..Clip::default()
            };
            (lib.add(&clip, metadata).await.unwrap(), film, picture)
        };
        let ((a, film_a, picture), (b, film_b, same)) = (add("A").await, add("B").await);
        assert_eq!(picture, same, "kept once");
        assert_ne!(film_a, film_b);
        let picture = layers::folder(dir.path()).join(picture);
        let edit = a.edit.clone().unwrap();
        assert_eq!((edit.end_ms, edit.layers.len()), (5_000, 2));
        assert!(edit.has_only_layers(5_000) && a.shrink);

        // The changes of the user go, what was recorded stays.
        let changed = ClipEdit {
            start_ms: 1_000,
            ..edit.clone()
        };
        lib.patch(&a.id, ClipPatch::Edit(Some(changed)))
            .await
            .unwrap();
        lib.patch(&a.id, ClipPatch::Edit(None)).await.unwrap();
        let list = lib.list().await.unwrap();
        let again = list.iter().find(|c| c.id == a.id).unwrap();
        assert_eq!(again.edit.as_ref(), Some(&edit));

        lib.trash(&a.id).await.unwrap();
        assert!(film_a.exists());
        lib.purge(None).await.unwrap();
        assert!(!film_a.exists() && film_b.exists() && picture.exists());
        lib.delete(&b.id).await.unwrap();
        assert!(!film_b.exists() && !picture.exists());
        assert!(lib.keep_picture(&dir.path().join("none.png")).is_err());
        std::fs::write(&source, "text").unwrap();
        assert!(lib.keep_picture(&source).is_err());
    }

    /// Two files recorded together, the way the engine adds them.
    pub(super) async fn put_pair(lib: &FsClipLibrary) -> ClipRecord {
        for second in [false, true] {
            let metadata = ClipMetadata {
                game: Some("Game".into()),
                created_unix_ms: 1_700_000_000_000,
                pair: Some(Pair {
                    id: "para".into(),
                    second,
                    offset_ms: 0,
                }),
                ..ClipMetadata::default()
            };
            let path = lib.allocate(&metadata).unwrap();
            std::fs::write(&path, if second { "second" } else { "game" }).unwrap();
            let clip = Clip {
                path,
                duration: Duration::from_secs(5),
                tracks: vec![medalcraft_core::media::TrackId::VIDEO],
                ..Clip::default()
            };
            lib.add(&clip, metadata).await.unwrap();
        }
        let mut list = lib.list().await.unwrap();
        assert_eq!(list.len(), 1);
        list.remove(0)
    }

    #[tokio::test]
    async fn a_mark_is_kept_with_its_kind() {
        use medalcraft_core::events::MarkKind;
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let metadata = ClipMetadata {
            marks: vec![3_000],
            mark_kinds: vec![MarkKind::Kill],
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&metadata).unwrap();
        std::fs::write(&path, "x").unwrap();
        let clip = Clip {
            path,
            duration: Duration::from_secs(5),
            ..Clip::default()
        };
        let id = lib.add(&clip, metadata).await.unwrap().id;
        let mark = |at_ms, on| lib.patch(&id, ClipPatch::Mark { at_ms, on });
        mark(1_000, true).await.unwrap();
        // Read from the disk again.
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let marked = async || lib.list().await.unwrap()[0].marked().collect::<Vec<_>>();
        let both = [(1_000, MarkKind::Hand), (3_000, MarkKind::Kill)];
        assert_eq!(marked().await, both);
        let gone = ClipPatch::Mark {
            at_ms: 3_000,
            on: false,
        };
        lib.patch(&id, gone).await.unwrap();
        assert_eq!(marked().await, both[..1]);
    }

    #[tokio::test]
    async fn a_pair_is_one_clip() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let clip = put_pair(&lib).await;
        let second = clip.second.clone().unwrap();
        assert_eq!(second.id, clip.id.replace(".mp4", " - second screen.mp4"));
        assert_eq!(clip.bytes(), 10);

        lib.patch(&clip.id, ClipPatch::Favorite(true))
            .await
            .unwrap();
        lib.create_album("Album").await.unwrap();
        let album = ClipPatch::Album {
            name: "Album".into(),
            member: true,
        };
        lib.patch(&clip.id, album).await.unwrap();
        // The edits are separate.
        let edit = ClipPatch::Edit(Some(ClipEdit::whole(3)));
        lib.patch(&second.id, edit).await.unwrap();
        let list = lib.list().await.unwrap();
        let (game, other) = (&list[0], list[0].second.as_ref().unwrap());
        assert!(game.favorite && other.favorite);
        assert_eq!((game.albums.len(), other.albums.len()), (1, 1));
        assert!(game.edit.is_none() && other.edit.is_some());

        let renamed = lib.rename(&clip.id, "Zwycięstwo").await.unwrap();
        let second = renamed.second.clone().unwrap();
        assert_eq!(second.title, "Zwycięstwo - second screen");
        assert!(renamed.path.is_file() && second.path.is_file());
        // The second name is taken by somebody else, so nothing changes.
        std::fs::write(dir.path().join("Game/New - second screen.mp4"), b"x").unwrap();
        assert!(lib.rename(&renamed.id, "New").await.is_err());
        let list = lib.list().await.unwrap();
        let same = list.iter().find(|c| c.id == renamed.id).unwrap();
        assert_eq!(same.files().count(), 2);

        lib.trash(&renamed.id).await.unwrap();
        assert!(!renamed.path.exists() && !second.path.exists());
        let trashed = lib.trashed().await.unwrap();
        assert_eq!((trashed.len(), trashed[0].files().count()), (1, 2));
        lib.restore(&renamed.id).await.unwrap();
        assert!(renamed.path.is_file() && second.path.is_file());
        assert!(lib.trashed().await.unwrap().is_empty());
        lib.trash(&renamed.id).await.unwrap();
        let key = lib.trashed().await.unwrap()[0].id.clone();
        lib.purge(Some(&key)).await.unwrap();
        assert!(lib.trashed().await.unwrap().is_empty());
        let left = std::fs::read_dir(dir.path().join(".medalcraft/trash")).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[tokio::test]
    async fn half_of_a_pair_is_an_ordinary_clip() {
        for game_is_gone in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let lib = FsClipLibrary::new(dir.path(), None).unwrap();
            let clip = put_pair(&lib).await;
            let second = clip.second.clone().unwrap();
            let (gone, left) = if game_is_gone {
                (&clip.id, &second.id)
            } else {
                (&second.id, &clip.id)
            };
            std::fs::remove_file(lib.path_for(gone).unwrap()).unwrap();
            let list = lib.list().await.unwrap();
            assert_eq!((list.len(), &list[0].id), (1, left));
            assert!(list[0].second.is_none());
            lib.patch(left, ClipPatch::Favorite(true)).await.unwrap();
            let renamed = lib.rename(left, "Alone").await.unwrap();
            assert_eq!(renamed.title, "Alone");
            lib.trash(&renamed.id).await.unwrap();
            assert_eq!(lib.trashed().await.unwrap().len(), 1);
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_in_use_keeps_the_whole_pair() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let clip = put_pair(&lib).await;
        for file in clip.files() {
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&file.path)
                .unwrap();
            assert!(lib.trash(&clip.id).await.is_err());
            assert_eq!(lib.list().await.unwrap()[0].files().count(), 2);
            drop(held);
        }
    }

    /// Puts a smaller file for the clip on the disk.
    fn smaller(lib: &FsClipLibrary, id: &str, content: &str) -> PathBuf {
        let made = lib.smaller_path(id);
        std::fs::write(&made, content).unwrap();
        made
    }

    #[tokio::test]
    async fn a_smaller_file_takes_the_place_and_everything_else_stays() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let id = put_pair(&lib).await.id;
        for patch in [
            ClipPatch::Shrink(true),
            ClipPatch::Favorite(true),
            ClipPatch::Album {
                name: "Best".into(),
                member: true,
            },
        ] {
            lib.patch(&id, patch).await.unwrap();
        }
        let id = lib.rename(&id, "Mój klip").await.unwrap().id;
        // The wait goes on after a restart and under the new name.
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let was = lib.list().await.unwrap().remove(0);
        assert!(was.shrink && !was.second.as_ref().unwrap().shrink);

        let stamp = lib.stamp(&id).unwrap();
        lib.replace(&id, &smaller(&lib, &id, "g"), stamp)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&was.path).unwrap(), b"g");
        assert!(!lib.smaller_path(&id).exists());
        assert_eq!(lib.stamp(&id).unwrap().0, stamp.0, "the date of the file");
        let now = lib.list().await.unwrap().remove(0);
        let wanted = ClipRecord {
            shrink: false,
            size_bytes: 1,
            ..was
        };
        assert_eq!(now, wanted);

        // An edit needs the full quality.
        let second = now.second.unwrap().id;
        lib.patch(&second, ClipPatch::Shrink(true)).await.unwrap();
        lib.patch(&second, ClipPatch::Edit(None)).await.unwrap();
        assert!(lib.list().await.unwrap()[0].second.as_ref().unwrap().shrink);
        let edit = ClipPatch::Edit(Some(ClipEdit::whole(3_000)));
        lib.patch(&second, edit).await.unwrap();
        assert!(!lib.list().await.unwrap()[0].second.as_ref().unwrap().shrink);
    }

    #[tokio::test]
    async fn the_clip_stays_when_something_is_wrong_with_the_smaller_one() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let clip = put(&lib, "Game", "oryginał").await;
        lib.patch(&clip.id, ClipPatch::Shrink(true)).await.unwrap();
        let whole = |what: &str| {
            assert_eq!(std::fs::read(&clip.path).unwrap(), "oryginał".as_bytes());
            let sidecar = lib.read_sidecar(&clip.id).unwrap().unwrap();
            assert!(sidecar.shrink && sidecar.game.is_some(), "{what}");
        };
        let stamp = lib.stamp(&clip.id).unwrap();
        // Empty, not smaller, and never made.
        for content in ["", "as long as it"] {
            let made = smaller(&lib, &clip.id, content);
            assert!(lib.replace(&clip.id, &made, stamp).await.is_err());
            whole(content);
        }
        let none = dir.path().join("nothing.mp4");
        assert!(lib.replace(&clip.id, &none, stamp).await.is_err());
        whole("no file");
        // Somebody wrote to the clip after the work on it began.
        let made = smaller(&lib, &clip.id, "m");
        let old = (Some(UNIX_EPOCH), stamp.1);
        assert!(lib.replace(&clip.id, &made, old).await.is_err());
        whole("another stamp");
        // A player reads it.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut open = std::fs::OpenOptions::new();
            let held = open.read(true).share_mode(1).open(&clip.path).unwrap();
            assert!(lib.replace(&clip.id, &made, stamp).await.is_err());
            whole("in use");
            assert!(made.exists(), "it can be tried again");
            drop(held);
        }
        // In the trash or renamed: another clip may have the name by now.
        lib.trash(&clip.id).await.unwrap();
        assert!(lib.replace(&clip.id, &made, stamp).await.is_err());
        assert!(!clip.path.exists());
        lib.restore(&clip.id).await.unwrap();
        whole("back from the trash");
        lib.replace(&clip.id, &made, stamp).await.unwrap();
        assert_eq!(std::fs::read(&clip.path).unwrap(), b"m");
    }

    #[tokio::test]
    async fn clips_of_one_second_get_different_names() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let metadata = ClipMetadata {
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        // The files appear only after they are written.
        let first = lib.allocate(&metadata).unwrap();
        let second = lib.allocate(&metadata).unwrap();
        assert_ne!(first, second);
        // A renamed clip must not take the place of one that is being written either.
        std::fs::write(&second, b"x").unwrap();
        let id = lib.list().await.unwrap()[0].id.clone();
        assert!(lib.rename(&id, &stem(&first)).await.is_err());
        let recordings = [0, 1].map(|_| lib.recording_path(&metadata).unwrap());
        assert_ne!(recordings[0], recordings[1]);
    }

    #[tokio::test]
    async fn the_trash_does_not_share_anything_with_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let favorite = ClipPatch::Favorite(true);
        let first = put(&lib, "Game", "first").await;
        lib.patch(&first.id, favorite).await.unwrap();
        lib.trash(&first.id).await.unwrap();

        // The same name again, described on its own and deleted as well.
        let second = put(&lib, "Game", "second").await;
        assert_eq!(second.id, first.id);
        let draft = ClipPatch::Draft(Some(ClipEdit::whole(9)));
        lib.patch(&second.id, draft).await.unwrap();
        let trashed = lib.trashed().await.unwrap();
        assert!(trashed[0].favorite && trashed[0].draft.is_none());
        lib.purge(Some(&trashed[0].id)).await.unwrap();
        let list = lib.list().await.unwrap();
        assert!(list[0].draft.is_some() && !list[0].favorite);

        lib.trash(&second.id).await.unwrap();
        let third = put(&lib, "Game", "third").await;
        std::thread::sleep(Duration::from_millis(5));
        lib.trash(&third.id).await.unwrap();
        assert_eq!(lib.trashed().await.unwrap().len(), 2);
        // By the old id the last one comes back; the other finds its place taken.
        lib.restore(&third.id).await.unwrap();
        let read = |c: &ClipRecord| std::fs::read_to_string(&c.path).unwrap();
        assert_eq!(read(&third), "third");
        lib.restore(&second.id).await.unwrap();
        let list = lib.list().await.unwrap();
        assert_eq!(list.len(), 2);
        let back = list.iter().find(|c| c.id != third.id).unwrap();
        assert!(back.id.ends_with(" (2).mp4") && back.title.ends_with(" (2)"));
        assert_eq!(read(back), "second");
        assert!(back.draft.is_some() && back.trashed_unix_ms == 0);
        assert!(lib.trashed().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_trash_of_an_older_version_still_works() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let old = dir.path().join(".medalcraft/trash");
        std::fs::write(old.join("Game~a.mp4"), b"a").unwrap();
        std::fs::write(old.join("Game~b.mp4"), b"b").unwrap();
        std::fs::write(lib.thumb_path("Game/a.mp4"), b"jpg").unwrap();
        let a = r#"{"title":"a","favorite":true,"trashed_unix_ms":5,"trashed_id":"Game/a.mp4"}"#;
        std::fs::write(lib.meta_path("Game/a.mp4"), a).unwrap();
        // Described later for a clip in the library.
        std::fs::write(lib.meta_path("Game/b.mp4"), r#"{"title":"żywy"}"#).unwrap();

        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let trashed = lib.trashed().await.unwrap();
        assert_eq!(trashed.len(), 2);
        assert!(trashed[0].favorite && trashed[0].thumbnail.is_some());
        assert!(lib.meta_path("Game/b.mp4").exists());
        for id in ["Game/a.mp4", "Game/b.mp4"] {
            lib.restore(id).await.unwrap();
        }
        assert!(dir.path().join("Game/b.mp4").exists());
        let a = lib.record("Game/a.mp4".into(), dir.path().join("Game/a.mp4"));
        assert!(a.unwrap().favorite);
    }

    #[tokio::test]
    async fn what_cannot_be_read_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let clip = put(&lib, "Game", "x").await;
        let meta = lib.meta_path(&clip.id);
        let favorite = |on| ClipPatch::Favorite(on);
        // Damaged: the clip works on, and the old file can still be looked at.
        std::fs::write(&meta, [0; 40]).unwrap();
        assert_eq!(lib.list().await.unwrap().len(), 1);
        lib.patch(&clip.id, favorite(true)).await.unwrap();
        assert!(lib.list().await.unwrap()[0].favorite);
        assert!(meta.with_added_extension("bad").exists());
        // Unreadable, like a file in use: nothing may change.
        std::fs::remove_file(&meta).unwrap();
        std::fs::create_dir(&meta).unwrap();
        assert!(lib.patch(&clip.id, favorite(false)).await.is_err());
        assert!(lib.rename(&clip.id, "Other").await.is_err());
        assert!(lib.trash(&clip.id).await.is_err());
        assert!(clip.path.exists() && meta.is_dir());
    }

    #[tokio::test]
    async fn the_library_survives_what_others_do_to_its_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("clips");
        let lib = FsClipLibrary::new(&root, None).unwrap();
        let clip = put(&lib, "Game", "x").await;
        lib.create_album("A").await.unwrap();
        let album = ClipPatch::Album {
            name: "A".into(),
            member: true,
        };
        lib.patch(&clip.id, album).await.unwrap();
        lib.list().await.unwrap();
        // A lost list of albums is made again from the clips.
        std::fs::write(lib.albums_path(), b"[").unwrap();
        assert_eq!(lib.albums().await.unwrap(), ["A"]);
        lib.trash(&clip.id).await.unwrap();
        lib.delete_album("A").await.unwrap();
        lib.restore(&clip.id).await.unwrap();
        lib.list().await.unwrap();
        assert!(lib.albums().await.unwrap().is_empty());

        std::fs::remove_dir_all(root.join(META_DIR)).unwrap();
        let favorite = ClipPatch::Favorite(true);
        lib.patch(&clip.id, favorite).await.unwrap();
        assert!(lib.list().await.unwrap()[0].favorite);
        // Without the folder there is no answer, instead of an empty library.
        std::fs::rename(&root, dir.path().join("odłączony")).unwrap();
        assert!(lib.list().await.is_err());
    }

    #[tokio::test]
    async fn long_and_strange_names_fit_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let games = ["漢", "😀", "ż"].map(|c| c.repeat(90));
        for game in games.iter().map(String::as_str).chain(["100% %d.", "aux"]) {
            let clip = put(&lib, game, "x").await;
            let favorite = ClipPatch::Favorite(true);
            lib.patch(&clip.id, favorite).await.unwrap();
            let clip = lib.rename(&clip.id, game).await.unwrap();
            lib.trash(&clip.id).await.unwrap();
            lib.restore(&clip.id).await.unwrap();
            assert!(lib.record(clip.id.clone(), clip.path).unwrap().favorite);
        }
        assert_eq!(lib.list().await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn capital_letters_do_not_make_another_clip() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let clip = put(&lib, "Hades", "x").await;
        let favorite = ClipPatch::Favorite(true);
        lib.patch(&clip.id, favorite).await.unwrap();
        let clip = lib.rename(&clip.id, "action").await.unwrap();
        let clip = lib.rename(&clip.id, "Action").await.unwrap();
        assert_eq!(clip.title, "Action");
        let list = lib.list().await.unwrap();
        assert_eq!((list.len(), list[0].id.as_str()), (1, "Hades/Action.mp4"));
        assert!(list[0].favorite);
        // The same folder on Windows, another one elsewhere; both clips are described.
        put(&lib, "HADES", "y").await;
        let list = lib.list().await.unwrap();
        assert!(list.len() == 2 && list.iter().all(|c| !c.foreign));
    }

    #[test]
    fn only_old_leftovers_of_this_program_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        FsClipLibrary::new(dir.path(), None).unwrap();
        let file = |name: &str, old: bool| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = std::fs::File::create(&path).unwrap();
            if old {
                let past = SystemTime::now() - Duration::from_secs(9000);
                let times = std::fs::FileTimes::new().set_modified(past);
                #[cfg(windows)]
                let times = {
                    use std::os::windows::fs::FileTimesExt;
                    times.set_created(past)
                };
                file.set_times(times).unwrap();
            }
            path
        };
        let stays = [
            file("Game/a.mp4", true),
            file("Game/film.mp4.part", true),
            file("Game/.b.mp4.partial", false),
            file(".medalcraft/meta/Game~x.mp4.json", true),
            file(".medalcraft/recordings/recording.mp4", true),
        ];
        let goes = [
            file("Game/.a.mp4.partial", true),
            file("Imported/z.mp4.part", true),
            file("Zaimportowane/z.mp4.part", true),
            file(".medalcraft/meta/Game~x.mp4.json.tmp", true),
            file(".medalcraft/renders/Game~x.mp4/.x.mp4.partial", true),
            file(".medalcraft/recordings/recording.repaired", true),
            file(".medalcraft/smaller/Game~a.mp4.mp4", true),
        ];
        FsClipLibrary::new(dir.path(), None).unwrap();
        assert!(stays.iter().all(|p| p.exists()));
        // On Linux nobody can change when a file was made.
        if cfg!(windows) {
            assert!(goes.iter().all(|p| !p.exists()), "{goes:?}");
        }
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
            ("clip.mp4", "-c:v mpeg4 -pix_fmt yuv420p"),
            ("clip.mkv", "-c:v mpeg4 -pix_fmt yuv420p"),
            ("clip.mov", "-c:v mpeg4 -pix_fmt yuv420p"),
        ]
        .into_iter()
        .map(|(name, options)| make(name, options).unwrap())
        .collect();
        // Like a browser recording: the length is not written anywhere.
        sources.extend(make(
            "clip.webm",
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

        let root = dir.path().join("clips");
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
        assert!(ids.contains(&"Imported/clip (2).mp4".to_owned()));
        // The copy of a read-only file is an ordinary clip.
        lib.delete("Imported/clip.mp4").await.unwrap();
        lib.trash("Imported/clip (2).mp4").await.unwrap();

        for (name, data) in [
            ("śmieci.mkv", vec![7u8; 5000]),
            ("ucięty.mp4", before[0].0[..4000].to_vec()),
        ] {
            let path = from.join(name);
            std::fs::write(&path, data).unwrap();
            let error = lib.import(&path).await.unwrap_err().to_string();
            assert!(error.contains("no video"), "{error}");
        }
        assert!(lib.import(&from.join("text.txt")).await.is_err());
        assert!(lib.import(&from.join("not here.mp4")).await.is_err());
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
    async fn a_clip_can_have_a_name_from_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let meta = ClipMetadata {
            game: Some("Counter-Strike 2".into()),
            created_unix_ms: 1_700_000_000_000,
            title: Some("3 kills on Mirage".into()),
            marks: vec![1000, 2000, 99_000],
            mark_kinds: vec![MarkKind::Kill, MarkKind::Death],
            automatic: true,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&meta).unwrap();
        std::fs::write(&path, b"fake mp4").unwrap();
        let clip = Clip {
            path: path.clone(),
            duration: Duration::from_secs(8),
            tracks: vec![medalcraft_core::media::TrackId::VIDEO],
            ..Clip::default()
        };
        let rec = lib.add(&clip, meta).await.unwrap();
        assert_eq!(rec.title, "3 kills on Mirage");
        assert!(rec.automatic && rec.path == path);
        let listed = lib.list().await.unwrap().remove(0);
        let marked = [
            (1000, MarkKind::Kill),
            (2000, MarkKind::Death),
            (8000, MarkKind::Hand),
        ];
        assert_eq!(listed.marked().collect::<Vec<_>>(), marked);
        // What the user types wins, also the name that the file has already.
        let own = stem(&path);
        let named = lib.rename(&rec.id, &own).await.unwrap();
        assert_eq!((named.title, named.path), (own, path));
        let named = lib.rename(&rec.id, "Best").await.unwrap();
        assert_eq!((named.title.as_str(), named.marks.len()), ("Best", 3));
    }

    #[tokio::test]
    async fn marks_survive_a_crash_a_rename_and_old_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let mut meta = ClipMetadata {
            kind: ClipKind::Recording,
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        let path = lib.recording_path(&meta).unwrap();
        std::fs::write(&path, b"fake mp4").unwrap();
        meta.marks = vec![1200, 9000];
        lib.note_recording(&path, &meta).unwrap();
        assert_eq!(lib.unfinished(), [(path.clone(), meta.clone())]);

        let clip = Clip {
            path,
            duration: Duration::from_secs(8),
            tracks: vec![medalcraft_core::media::TrackId::VIDEO],
            ..Clip::default()
        };
        let rec = lib.adopt(clip, meta).await.unwrap();
        assert_eq!(rec.marks, [1200, 8000]);
        let rec = lib.rename(&rec.id, "Finał").await.unwrap();
        assert_eq!(rec.marks, [1200, 8000]);

        let meta = lib.meta_path(&rec.id);
        let text = std::fs::read_to_string(&meta).unwrap();
        assert!(!text.contains("mark_kinds"), "{text}");
        let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
        old.as_object_mut().unwrap().remove("marks").unwrap();
        std::fs::write(&meta, old.to_string()).unwrap();
        let listed = lib.list().await.unwrap();
        assert_eq!(
            (listed[0].title.as_str(), listed[0].marks.len()),
            ("Finał", 0)
        );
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
            ..Clip::default()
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
            game: Some("Game".into()),
            created_unix_ms: 1_700_000_000_000,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&meta).unwrap();
        std::fs::write(&path, b"fake mp4").unwrap();
        let clip = Clip {
            path: path.clone(),
            duration: Duration::from_secs(10),
            tracks: vec![medalcraft_core::media::TrackId(0)],
            ..Clip::default()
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
        assert_eq!(lib.trashed().await.unwrap()[0].trashed_id, id);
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
            game: Some("Game".into()),
            created_unix_ms: 1_700_000_000_000,
            kind: ClipKind::Screenshot,
            ..ClipMetadata::default()
        };
        let path = lib.allocate(&metadata).unwrap();
        assert_eq!(path.extension().unwrap(), "png");
        std::fs::write(&path, b"x").unwrap();
        let picture = Clip {
            path: path.clone(),
            duration: Duration::ZERO,
            tracks: vec![medalcraft_core::media::TrackId::VIDEO],
            ..Clip::default()
        };
        lib.add(&picture, metadata).await.unwrap();
        std::fs::write(path.with_file_name("okładka.png"), b"x").unwrap();
        // Written by a version that knew only clips.
        std::fs::write(path.with_file_name("Old.mp4"), b"x").unwrap();
        let old = r#"{"title":"Old","game":"Game","created_unix_ms":5,"duration_ms":7,
            "audio_tracks":1,"favorite":true,"albums":["A"]}"#;
        std::fs::write(lib.meta_path("Game/Old.mp4"), old).unwrap();

        let clips = lib.list().await.unwrap();
        let kinds: Vec<_> = clips.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [ClipKind::Screenshot, ClipKind::Clip]);
        assert_eq!((clips[1].duration_ms, clips[1].favorite), (7, true));

        let renamed = lib.rename(&clips[0].id, "Zachód").await.unwrap();
        assert_eq!(renamed.id, "Game/Zachód.png");
        lib.trash(&renamed.id).await.unwrap();
        assert_eq!(lib.trashed().await.unwrap()[0].kind, ClipKind::Screenshot);
        lib.restore(&renamed.id).await.unwrap();
        assert_eq!(lib.list().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn prepared_files_can_be_cleared_except_those_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        for id in ["Game/a.mp4", "Game/b.mp4"] {
            let path = lib.render_path(id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, [0; 100]).unwrap();
        }
        assert_eq!(lib.work_bytes(), 200);
        lib.clear_renders(&["Game/b.mp4".into()]).unwrap();
        assert_eq!(lib.work_bytes(), 100);
        assert!(lib.render_path("Game/b.mp4").is_file());
    }
}
