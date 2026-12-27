//! Clips with everything known about them in one file, for another computer or for later.
//! The file may come from a stranger: names in it are never paths, every video is decoded
//! before it becomes a clip, and nothing that is already in the library changes.
use super::{
    CLIP_EXTENSIONS, FsClipLibrary, IMPORT_FOLDER, META_DIR, PICTURE_EXTENSION, SMALLER, Sidecar,
    now_ms, reserve_import, sanitize_name, zip,
};
use crate::{
    edit::{MediaInfo, fit, frame, inspect},
    ffmpeg::Ffmpeg,
};
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, RenderProgress},
    library::{ClipKind, ClipLibrary, ClipMetadata, ClipRecord, Pair, icon_number},
    media::Clip,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufWriter, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// A newer number means that something here would be misunderstood.
const FORMAT: u32 = 1;
const LIST: &str = "clips.json";
/// Edits with many texts take a few kilobytes.
const LONGEST_LIST: u64 = 32 << 20;
const MOST_CLIPS: usize = 10_000;
/// For what a person writes: names, texts and marks.
const LONGEST_TEXT: usize = 200;
const MOST: usize = 1_000;
const DAY_MS: u64 = 24 * 3600 * 1000;

#[derive(Deserialize)]
struct Format {
    format: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct List {
    format: u32,
    clips: Vec<Item>,
}

#[derive(Default, Serialize, Deserialize)]
struct Item {
    /// Its name in the archive
    file: String,
    #[serde(flatten)]
    about: Sidecar,
}

fn short(text: &str) -> String {
    let plain = text.chars().filter(|c| !c.is_control());
    plain.take(LONGEST_TEXT).collect::<String>().trim().into()
}

/// What a program finds in a file of this kind at the beginning. Without it FFmpeg would guess,
/// and some of its formats lead to other files.
fn looks_right(extension: &str, head: &[u8]) -> bool {
    match extension {
        "mp4" | "mov" => {
            const BOXES: [&[u8]; 7] = [
                b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"pnot",
            ];
            head.get(4..8).is_some_and(|kind| BOXES.contains(&kind))
        }
        "mkv" | "webm" => head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]),
        "ts" => head.first() == Some(&0x47),
        _ => head.starts_with(b"\x89PNG\r\n\x1a\n"),
    }
}

/// A file that goes away unless it gets its place.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn write(
    files: Vec<(Item, PathBuf, u64)>,
    to: &Path,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    let part = Work(to.with_added_extension("part"));
    let mut zip = zip::Writer::new(File::create(&part.0)?);
    let total: u64 = files.iter().map(|(.., size)| size).sum();
    let mut done = 0;
    let mut step = |bytes: u64| {
        done += bytes;
        progress((done as f64 / total.max(1) as f64).min(1.0) as f32);
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(())
    };
    let (items, sources): (Vec<_>, Vec<_>) = files
        .into_iter()
        .map(|(item, path, size)| ((item.file.clone(), item), (path, size)))
        .unzip();
    let (names, clips): (Vec<_>, Vec<_>) = items.into_iter().unzip();
    let format = FORMAT;
    let list = serde_json::to_vec_pretty(&List { format, clips })
        .map_err(|e| Error::Storage(format!("serialize metadata: {e}")))?;
    zip.add(LIST, list.len() as u64, &mut &list[..], &mut |_| Ok(()))?;
    for (name, (path, size)) in names.iter().zip(sources) {
        zip.add(name, size, &mut File::open(path)?, &mut step)?;
    }
    zip.finish()?;
    std::fs::rename(&part.0, to)?;
    Ok(())
}

fn read_list(zip: &mut zip::Reader) -> Result<Vec<Item>> {
    if zip.size(LIST)? > LONGEST_LIST {
        return Err(Error::format("the archive is damaged"));
    }
    let mut text = Vec::new();
    zip.copy(LIST, &mut text, &mut |_| Ok(()))?;
    let wrong = |_| Error::format("the archive is damaged");
    let Format { format } = serde_json::from_slice(&text).map_err(wrong)?;
    if format > FORMAT {
        return Err(Error::unsupported("an archive of a newer version"));
    }
    let list: List = serde_json::from_slice(&text).map_err(wrong)?;
    let files: HashSet<&str> = list.clips.iter().map(|c| c.file.as_str()).collect();
    if list.clips.is_empty() || files.len() != list.clips.len() || files.len() > MOST_CLIPS {
        return Err(Error::format("the archive is damaged"));
    }
    Ok(list.clips)
}

/// Takes one file out and finds out whether it is what it should be.
fn take(
    zip: &mut zip::Reader,
    item: &Item,
    ffmpeg: &Ffmpeg,
    work: &Path,
) -> Result<(Work, MediaInfo, String)> {
    let extension = Path::new(&item.file).extension().unwrap_or_default();
    let extension = extension.to_string_lossy().to_ascii_lowercase();
    let picture = item.about.kind == ClipKind::Screenshot;
    let known = match picture {
        true => extension == PICTURE_EXTENSION,
        false => CLIP_EXTENSIONS.contains(&extension.as_str()),
    };
    if !known {
        return Err(Error::unsupported("this file type"));
    }
    // Another import may be going on.
    let name = |n: u32| work.join(format!("import-{n}.{extension}"));
    let made = (0..1000).find_map(|n| {
        let file = File::create_new(name(n)).ok()?;
        Some((Work(name(n)), file))
    });
    let (path, file) = made.ok_or_else(|| Error::Storage("no place for the import".into()))?;
    let mut file = BufWriter::new(file);
    zip.copy(&item.file, &mut file, &mut |_| Ok(()))?;
    let file = file.into_inner().map_err(|e| Error::from(e.into_error()))?;
    file.sync_all()?;
    drop(file);
    let mut head = Vec::new();
    File::open(&path.0)?.take(16).read_to_end(&mut head)?;
    if !looks_right(&extension, &head) {
        return Err(Error::format("no video"));
    }
    let info = if picture {
        let args = ["-loglevel", "error", "-nostdin", "-f", "png_pipe", "-i"];
        let mut args: Vec<std::ffi::OsString> = args.map(Into::into).into();
        args.push(path.0.clone().into());
        args.extend(["-f", "null", "-"].map(Into::into));
        ffmpeg.run(args)?;
        MediaInfo::default()
    } else {
        let info = inspect(ffmpeg, &path.0)?;
        let size = fit((info.width, info.height), (320, 320));
        frame(
            ffmpeg,
            &path.0,
            &ClipEdit::whole(info.duration_ms),
            &info,
            0,
            size,
        )
        .map_err(|e| Error::format(format!("unreadable picture: {e}")))?;
        info
    };
    Ok((path, info, extension))
}

/// What is taken over from a description that anybody could have written.
fn tidy(edit: Option<ClipEdit>, duration_ms: u64) -> Option<ClipEdit> {
    let mut edit = edit?.clamped(duration_ms);
    edit.texts.truncate(100);
    edit.volume_parts.truncate(MOST);
    edit.cuts.truncate(MOST);
    edit.splits.truncate(MOST);
    edit.programs.truncate(32);
    for t in &mut edit.texts {
        t.text = t.text.chars().take(MOST).collect();
    }
    Some(edit)
}

impl FsClipLibrary {
    pub(super) async fn write_archive(
        &self,
        ids: &[String],
        to: &Path,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let clips = self.list().await?;
        let wanted = |c: &&ClipRecord| c.files().any(|f| ids.contains(&f.id));
        let (mut names, mut files) = (HashSet::new(), Vec::new());
        for clip in clips.iter().filter(wanted).flat_map(ClipRecord::files) {
            let meta = std::fs::metadata(&clip.path)?;
            let known = self.read_sidecar(&clip.id)?;
            let mut about = known.unwrap_or_else(|| Self::foreign_sidecar(&clip.path, &meta));
            // Where it was sent is nobody's business.
            (about.remote_id, about.link, about.shrink) = (None, None, false);
            let extension = clip.path.extension().unwrap_or_default().to_string_lossy();
            let title = sanitize_name(&about.title);
            let file = (1..)
                .map(|n| match n {
                    1 => format!("clips/{title}.{extension}"),
                    n => format!("clips/{title} ({n}).{extension}"),
                })
                .find(|name| names.insert(name.to_lowercase()))
                .unwrap_or_default();
            files.push((Item { file, about }, clip.path.clone(), meta.len()));
        }
        if files.is_empty() {
            return Err(Error::NotFound("clips to export".into()));
        }
        let to = to.to_path_buf();
        tokio::task::spawn_blocking(move || write(files, &to, &progress, &cancel))
            .await
            .map_err(|e| Error::backend(e.to_string()))?
    }

    /// An answer for each clip of the archive, or one error when it cannot be read at all.
    pub(super) async fn read_archive(&self, source: &Path) -> Result<Vec<Result<ClipRecord>>> {
        let ffmpeg = self.ffmpeg.clone();
        let ffmpeg = ffmpeg.ok_or_else(|| Error::NotFound("ffmpeg".into()))?;
        let mut zip = zip::Reader::new(File::open(source)?)?;
        let items = read_list(&mut zip)?;
        let mut total = 0;
        for item in &items {
            total += zip.size(&item.file)?;
        }
        if self.space()?.free < total + total / 50 {
            return Err(Error::Storage("not enough free disk space".into()));
        }
        let mut done = Vec::new();
        // The same archive may be here for the second time, as other clips.
        let mut pairs: HashMap<String, Vec<String>> = HashMap::new();
        for item in items {
            let (tool, work) = (ffmpeg.clone(), self.root.join(META_DIR).join(SMALLER));
            let (back, item, taken) = tokio::task::spawn_blocking(move || {
                let taken = take(&mut zip, &item, &tool, &work);
                (zip, item, taken)
            })
            .await
            .map_err(|e| Error::backend(e.to_string()))?;
            zip = back;
            let pair = item.about.pair.clone();
            let made = match taken {
                Ok((file, info, extension)) => {
                    self.place(file, &info, &extension, item.about).await
                }
                Err(e) => Err(e),
            };
            if let (Ok(clip), Some(pair)) = (&made, pair) {
                pairs.entry(pair.id).or_default().push(clip.id.clone());
            }
            done.push(made);
        }
        for (old, ids) in pairs {
            let id = format!("{:016x}{:016x}", icon_number(&old), now_ms());
            for clip in &ids {
                let both = ids.len() == 2;
                self.modify(clip, |s| match &mut s.pair {
                    Some(pair) if both => pair.id.clone_from(&id),
                    // The other file did not come along.
                    pair => *pair = None,
                })?;
            }
        }
        Ok(done)
    }

    async fn place(
        &self,
        file: Work,
        info: &MediaInfo,
        extension: &str,
        about: Sidecar,
    ) -> Result<ClipRecord> {
        let game = about.game.as_deref().map(short).filter(|g| !g.is_empty());
        let folder = match &game {
            Some(game) => self.game_folder(&sanitize_name(game)),
            None => self.root.join(IMPORT_FOLDER),
        };
        std::fs::create_dir_all(&folder)?;
        let title = sanitize_name(&about.title);
        let (path, part) = reserve_import(&folder, &title, extension)?;
        let moved = std::fs::rename(&file.0, &path);
        let _ = std::fs::remove_file(part);
        moved?;
        let duration_ms = info.duration_ms;
        let clip = Clip {
            path,
            duration: Duration::from_millis(duration_ms),
            tracks: info.tracks(),
            programs: info.programs.clone(),
        };
        let mut marks = about.marks;
        marks.retain(|m| *m <= duration_ms);
        marks.sort_unstable();
        marks.dedup();
        marks.truncate(MOST);
        let created = about.created_unix_ms;
        let metadata = ClipMetadata {
            game,
            // A date in the future would stay at the top for ever.
            created_unix_ms: if created > now_ms() + DAY_MS {
                now_ms()
            } else {
                created
            },
            kind: about.kind,
            marks,
            pair: about.pair.map(|p| Pair {
                id: short(&p.id),
                offset_ms: p.offset_ms.min(duration_ms.max(DAY_MS)),
                ..p
            }),
            ..ClipMetadata::default()
        };
        let mut albums = Vec::new();
        for name in about.albums.iter().take(MOST).map(|a| short(a)) {
            let there = self.read_albums()?;
            let same = |a: &&String| a.to_lowercase() == name.to_lowercase();
            match there.iter().find(same) {
                Some(there) => albums.push(there.clone()),
                None if name.is_empty() => {}
                None => {
                    self.create_album(&name).await?;
                    albums.push(name);
                }
            }
        }
        albums.sort();
        albums.dedup();
        let added = self.add(&clip, metadata).await?;
        self.modify(&added.id, |s| {
            s.favorite = about.favorite;
            s.albums = albums;
            s.edit = tidy(about.edit, duration_ms);
            s.draft = tidy(about.draft, duration_ms);
            // Files of older versions do not say what their tracks are.
            if about.sounds.len() == s.sounds.len() && s.programs.is_empty() {
                s.sounds = about.sounds;
            }
        })?;
        self.record(added.id, clip.path)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::put_pair;
    use super::*;
    use medalcraft_core::{
        edit::Cut,
        library::{ClipPatch, DiskSpace},
        media::TrackId,
    };
    use std::sync::Arc;

    fn quiet() -> (RenderProgress, CancellationToken) {
        (Arc::new(|_| {}), CancellationToken::new())
    }

    fn film(ffmpeg: &Ffmpeg, path: &Path, seconds: u32) {
        let input = format!(
            "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d={seconds} \
             -f lavfi -i sine=440:d={seconds} -c:v mpeg4 -pix_fmt yuv420p -f mp4"
        );
        let mut args: Vec<std::ffi::OsString> = input.split_whitespace().map(Into::into).collect();
        args.push(path.into());
        ffmpeg.run(args).unwrap();
    }

    async fn clip(lib: &FsClipLibrary, ffmpeg: &Ffmpeg, metadata: ClipMetadata) -> ClipRecord {
        let path = lib.allocate(&metadata).unwrap();
        film(ffmpeg, &path, 3);
        let clip = Clip {
            path,
            duration: Duration::from_secs(3),
            tracks: vec![TrackId::VIDEO, TrackId(1)],
            ..Clip::default()
        };
        lib.add(&clip, metadata).await.unwrap()
    }

    /// Everything that is known about a clip, without its place.
    fn known(clip: &ClipRecord) -> ClipRecord {
        ClipRecord {
            id: String::new(),
            path: PathBuf::new(),
            thumbnail: None,
            title: String::new(),
            pair: None,
            second: None,
            sounds: Vec::new(),
            duration_ms: 0,
            ..clip.clone()
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn clips_come_back_with_all_that_was_known() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let from = FsClipLibrary::new(dir.path().join("a"), Some(ffmpeg.clone())).unwrap();
        let about = |second: Option<bool>, game: &str| ClipMetadata {
            game: Some(game.into()),
            created_unix_ms: 1_700_000_000_000,
            marks: vec![500, 1_500],
            pair: second.map(|second| Pair {
                id: "one".into(),
                second,
                offset_ms: if second { 40 } else { 0 },
            }),
            ..ClipMetadata::default()
        };
        let game = clip(&from, &ffmpeg, about(Some(false), "Gra: Żółw")).await;
        clip(&from, &ffmpeg, about(Some(true), "Gra: Żółw")).await;
        let single = clip(&from, &ffmpeg, about(None, "Other")).await;
        clip(&from, &ffmpeg, about(None, "Not exported")).await;
        let edit = ClipEdit {
            end_ms: 2_500,
            cuts: vec![Cut {
                start_ms: 1_000,
                end_ms: 1_500,
            }],
            ..ClipEdit::default()
        };
        from.create_album("Best").await.unwrap();
        for patch in [
            ClipPatch::Edit(Some(edit.clone())),
            ClipPatch::Draft(Some(ClipEdit::whole(2_000))),
            ClipPatch::Favorite(true),
            ClipPatch::Album {
                name: "Best".into(),
                member: true,
            },
            ClipPatch::Link(Some("https://example.com/private".into())),
        ] {
            from.patch(&single.id, patch).await.unwrap();
        }
        let to = dir.path().join("Clips.medalcraft");
        let ids = [game.id.clone(), single.id.clone()];
        let (progress, cancel) = quiet();
        from.export(&ids, &to, progress, cancel).await.unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(&to).unwrap()).into_owned();
        assert!(!text.contains("example.com"), "the link stays here");

        let lib = FsClipLibrary::new(dir.path().join("b"), Some(ffmpeg)).unwrap();
        // Twice: the second time next to the first ones.
        for round in 1..=2 {
            let done = lib.import_archive(&to).await.unwrap();
            assert_eq!(done.len(), 3);
            assert!(done.iter().all(Result::is_ok), "{done:?}");
            let clips = lib.list().await.unwrap();
            assert_eq!(clips.len(), 2 * round, "a pair is one clip");
        }
        assert_eq!(lib.albums().await.unwrap(), ["Best"]);
        let mut wanted = known(&from.record(single.id.clone(), single.path.clone()).unwrap());
        wanted.link = None;
        assert_eq!(wanted.edit, Some(edit));
        let clips = lib.list().await.unwrap();
        for c in clips.iter().filter(|c| c.game.as_deref() == Some("Other")) {
            assert_eq!(known(c), wanted);
            assert!(c.thumbnail.is_some() && c.title.starts_with(&single.title));
            let (new, old) = (std::fs::read(&c.path), std::fs::read(&single.path));
            assert_eq!(new.unwrap(), old.unwrap());
        }
        let pairs: Vec<_> = clips.iter().filter_map(|c| c.second.as_deref()).collect();
        assert_eq!(pairs.len(), 2);
        assert!(pairs.iter().all(|c| c.offset_ms() == 40));
        // Nothing is left behind.
        let work = lib.root.join(META_DIR).join(SMALLER);
        assert_eq!(std::fs::read_dir(work).unwrap().count(), 0);
        assert!(!to.with_added_extension("part").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_from_a_stranger_does_no_harm() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.mp4");
        film(&ffmpeg, &good, 1);
        let video = std::fs::read(&good).unwrap();
        let root = dir.path().join("deep/library");
        let lib = FsClipLibrary::new(&root, Some(ffmpeg.clone())).unwrap();
        let from = dir.path().join("a.medalcraft");
        let evil = "../../../evil";
        let list = |file: &str, more: &str| {
            format!(r#"{{"format":1,"clips":[{{"file":"{file}","title":"{evil}"{more}}}]}}"#)
        };
        let pack = |list: &str, files: &[(&str, &[u8])]| {
            let all = [&[(LIST, list.as_bytes())], files].concat();
            std::fs::write(&from, zip::tests::archive(&all)).unwrap();
        };

        // Names that lead elsewhere are only names.
        let more = r#","game":"..\\..\\evil","created_unix_ms":99999999999999,
            "albums":["../evil",""],"marks":[5,900000],"pair":{"id":"x","second":true},
            "edit":{"start_ms":700000,"end_ms":900000,"speed":9999,"volume_parts":[]}"#;
        let path = "../../evil.mp4";
        pack(&list(path, more), &[(path, &video)]);
        let done = lib.import_archive(&from).await.unwrap();
        let clip = done.into_iter().next().unwrap().unwrap();
        assert!(
            clip.path
                .canonicalize()
                .unwrap()
                .starts_with(root.canonicalize().unwrap())
        );
        let clip = lib.list().await.unwrap().remove(0);
        assert!(clip.created_unix_ms <= now_ms() && clip.pair.is_none());
        assert_eq!(clip.marks, [5]);
        assert!(clip.edit.unwrap().end_ms <= 1_100);
        let above: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert_eq!(above.len(), 3, "{above:?}");

        // What is not a clip does not get in, and the others do.
        let playlist = b"#EXTM3U\n#EXTINF:1,\nfile:///secret.ts\n";
        let two = r#"{"format":1,"clips":[{"file":"a.mp4"},{"file":"b.exe"},{"file":"c.mp4"},
            {"file":"d.png","kind":"screenshot"},{"file":"e.mp4","title":"e"}]}"#;
        let half = &video[..video.len() / 2];
        let files: [(&str, &[u8]); 5] = [
            ("a.mp4", playlist),
            ("b.exe", &video),
            ("c.mp4", half),
            ("d.png", &video),
            ("e.mp4", &video),
        ];
        pack(two, &files);
        let done = lib.import_archive(&from).await.unwrap();
        let good: Vec<bool> = done.iter().map(Result::is_ok).collect();
        assert_eq!(good, [false, false, false, false, true], "{done:?}");
        assert_eq!(lib.list().await.unwrap().len(), 2);

        // Archives that are wrong as a whole.
        for (list, files) in [
            (r#"{"format":2,"clips":"other"}"#, &files[..]),
            (r#"{"format":1,"clips":[]}"#, &[]),
            (r#"{"format":1,"clips":[{"file":"a.mp4"}]}"#, &[]),
            (
                r#"{"format":1,"clips":[{"file":"e.mp4"},{"file":"e.mp4"}]}"#,
                &files[4..],
            ),
            ("nonsense", &files[..]),
        ] {
            pack(list, files);
            assert!(lib.import_archive(&from).await.is_err(), "{list}");
        }
        assert!(lib.import_archive(&good_path(&dir)).await.is_err());
        // No space for what it holds.
        let full = Box::new(|_: &Path| {
            Ok(DiskSpace {
                free: 10,
                total: 20,
            })
        });
        let lib = FsClipLibrary::new(&root, Some(ffmpeg)).unwrap();
        let lib = lib.with_space(full);
        pack(two, &files_of(&video));
        assert!(lib.import_archive(&from).await.is_err());
        assert_eq!(lib.list().await.unwrap().len(), 2);
    }

    fn good_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("good.mp4")
    }

    fn files_of(video: &[u8]) -> [(&str, &[u8]); 5] {
        ["a.mp4", "b.exe", "c.mp4", "d.png", "e.mp4"].map(|name| (name, video))
    }

    #[tokio::test]
    async fn an_export_that_stops_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path().join("a"), None).unwrap();
        let clip = put_pair(&lib).await;
        let to = dir.path().join("a.medalcraft");
        std::fs::write(&to, "the one before").unwrap();
        let (progress, cancel) = quiet();
        cancel.cancel();
        let ids = [clip.id.clone()];
        let stopped = lib.export(&ids, &to, progress, cancel).await;
        assert!(matches!(stopped, Err(Error::Cancelled)), "{stopped:?}");
        assert_eq!(std::fs::read(&to).unwrap(), b"the one before");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        let (progress, cancel) = quiet();
        let ids = ["no such clip".into()];
        let none = lib.export(&ids, &to, progress, cancel).await;
        assert!(none.is_err());
        // Both files, by the id of any of them.
        let (progress, cancel) = quiet();
        let ids = [clip.second.unwrap().id];
        lib.export(&ids, &to, progress, cancel).await.unwrap();
        let mut zip = zip::Reader::new(File::open(&to).unwrap()).unwrap();
        assert_eq!(read_list(&mut zip).unwrap().len(), 2);
    }
}
