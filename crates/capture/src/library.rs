//! Folder-based clip library: `<root>/<Game>/<Game> <date>.mp4`, metadata and thumbnails
//! under `<root>/.medalcraft/`. Nothing leaves the machine.
use crate::ffmpeg::Ffmpeg;
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    library::{ClipLibrary, ClipMetadata, ClipRecord},
    media::Clip,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const META_DIR: &str = ".medalcraft";
const CLIP_EXTENSIONS: [&str; 3] = ["mp4", "mkv", "ts"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sidecar {
    title: String,
    game: Option<String>,
    created_unix_ms: u64,
    duration_ms: u64,
    audio_tracks: u32,
    remote_id: Option<String>,
}

pub struct FsClipLibrary {
    root: PathBuf,
    ffmpeg: Option<Ffmpeg>,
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

impl FsClipLibrary {
    pub fn new(root: impl Into<PathBuf>, ffmpeg: Option<Ffmpeg>) -> Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(root.join(META_DIR).join("meta"))?;
        std::fs::create_dir_all(root.join(META_DIR).join("thumbs"))?;
        Ok(Self { root, ffmpeg })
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
                return Err(Error::NotFound(format!("clip {id}")));
            }
            path.push(part);
        }
        if id.starts_with(META_DIR) {
            return Err(Error::NotFound(format!("clip {id}")));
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

    fn read_sidecar(&self, id: &str) -> Option<Sidecar> {
        let text = std::fs::read_to_string(self.meta_path(id)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write_sidecar(&self, id: &str, sidecar: &Sidecar) -> Result<()> {
        let path = self.meta_path(id);
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_vec_pretty(sidecar)
            .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    fn record(&self, id: String, path: PathBuf) -> Result<ClipRecord> {
        let meta = std::fs::metadata(&path)?;
        let sidecar = self.read_sidecar(&id).unwrap_or_else(|| Sidecar {
            title: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            game: None,
            created_unix_ms: meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64),
            ..Sidecar::default()
        });
        let thumb = self.thumb_path(&id);
        Ok(ClipRecord {
            id,
            path,
            thumbnail: thumb.is_file().then_some(thumb),
            title: sidecar.title,
            game: sidecar.game,
            created_unix_ms: sidecar.created_unix_ms,
            duration_ms: sidecar.duration_ms,
            size_bytes: meta.len(),
            audio_tracks: sidecar.audio_tracks,
            remote_id: sidecar.remote_id,
        })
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
            .args(["-loglevel", "error", "-nostdin", "-ss", seek, "-i"])
            .arg(clip)
            .args(["-frames:v", "1", "-vf", "scale=320:-2", "-q:v", "5", "-y"])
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

    fn scan(&self) -> Vec<(String, PathBuf)> {
        let mut found: Vec<PathBuf> = Vec::new();
        let is_clip = |p: &Path| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| CLIP_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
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
            if path.is_dir() {
                if let Ok(inner) = std::fs::read_dir(&path) {
                    for e in inner.flatten() {
                        let p = e.path();
                        if p.is_file() && is_clip(&p) && !hidden(&p) {
                            found.push(p);
                        }
                    }
                }
            } else if is_clip(&path) {
                found.push(path);
            }
        }
        found
            .into_iter()
            .filter_map(|p| self.id_for(&p).map(|id| (id, p)))
            .collect()
    }
}

#[async_trait]
impl ClipLibrary for FsClipLibrary {
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf> {
        let game = sanitize_name(metadata.game.as_deref().unwrap_or("Desktop"));
        let dir = self.root.join(&game);
        std::fs::create_dir_all(&dir)?;
        let stamp = local_stamp(metadata.created_unix_ms);
        for n in 1..1000 {
            let name = if n == 1 {
                format!("{game} {stamp}.mp4")
            } else {
                format!("{game} {stamp} ({n}).mp4")
            };
            let candidate = dir.join(name);
            if !candidate.exists() {
                return Ok(candidate);
            }
        }
        Err(Error::Storage(
            "could not allocate a unique clip name".into(),
        ))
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
            game: metadata.game,
            created_unix_ms: if metadata.created_unix_ms == 0 {
                now_ms()
            } else {
                metadata.created_unix_ms
            },
            duration_ms: clip.duration.as_millis() as u64,
            audio_tracks: clip.tracks.len().saturating_sub(1) as u32,
            remote_id: None,
        };
        self.write_sidecar(&id, &sidecar)?;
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
        let mut records: Vec<ClipRecord> = self
            .scan()
            .into_iter()
            .filter_map(|(id, path)| self.record(id, path).ok())
            .collect();
        records.sort_by_key(|r| std::cmp::Reverse(r.created_unix_ms));
        Ok(records)
    }

    async fn delete(&self, id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip {id}")));
        }
        std::fs::remove_file(&path)?;
        let _ = std::fs::remove_file(self.meta_path(id));
        let _ = std::fs::remove_file(self.thumb_path(id));
        if let Some(parent) = path.parent().filter(|p| *p != self.root) {
            // Remove the game folder once it is empty; ignore "not empty".
            let _ = std::fs::remove_dir(parent);
        }
        Ok(())
    }

    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()> {
        let path = self.path_for(id)?;
        let mut sidecar = self.read_sidecar(id).unwrap_or_else(|| Sidecar {
            title: path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            created_unix_ms: now_ms(),
            ..Sidecar::default()
        });
        sidecar.remote_id = Some(remote_id.to_owned());
        self.write_sidecar(id, &sidecar)
    }

    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord> {
        let path = self.path_for(id)?;
        if !path.is_file() {
            return Err(Error::NotFound(format!("clip {id}")));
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
        self.record(new_id, new_path)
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
    async fn allocate_add_list_rename_delete() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let meta = ClipMetadata {
            game: Some("Half: Life".into()),
            created_unix_ms: 1_700_000_000_000,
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
}
