//! Local clip library contract. Clips stay on disk; metadata is a sidecar, never remote.
use crate::{
    Result,
    detection::ProcessInfo,
    edit::{ClipEdit, RenderProgress},
    events::MarkKind,
    media::{Clip, Sound},
    programs::Program,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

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

/// A small picture of a program or a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    /// Rows from the top, 4 bytes for a pixel.
    pub rgba: Vec<u8>,
}

/// Icons kept with the clips, so they stay when the program is gone. A key says whose the icon
/// is, for example `program_icon_key`.
pub trait IconStore: Send + Sync {
    /// Take the icon from the file of a program unless a fresh one is there. It takes a moment:
    /// not for the thread of the window.
    fn keep(&self, key: &str, program: &Path);
    /// The same for a game, under its name. The first good icon stays, so that a game looks the
    /// same whatever happens to its program. True when there is something new to show.
    fn keep_game(&self, game: &ProcessInfo) -> bool;
    /// Look on this computer for the icons of games recorded before icons were kept. Each game
    /// is looked for once in the life of the library. True as above.
    fn find_games(&self, names: &[String]) -> bool;
    /// Names of games by `plain_name` of their programs, without programs of many games.
    fn game_names(&self) -> HashMap<String, String>;
}

/// The name is what a game is known by in the whole library, so the icon goes with it: another
/// place or version of the program changes nothing, and two games can have the same program.
pub fn game_icon_key(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    format!("game:{}", words.join(" ").to_lowercase())
}

pub fn program_icon_key(file: &str) -> String {
    format!("program:{}", crate::config::plain_name(file))
}

/// The same on every computer and in every version of this program.
pub fn icon_number(key: &str) -> u64 {
    key.bytes().fold(0xcbf2_9ce4_8422_2325, |n, b| {
        (n ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Where the icon with this key is or would be. `library`: the folder with the clips.
pub fn icon_path(library: &Path, key: &str) -> PathBuf {
    // Different keys must not meet in one file, whatever characters they have.
    let number = icon_number(key);
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let name: String = key.chars().take(40).map(plain).collect();
    let folder = library.join(".medalcraft").join("icons");
    folder.join(format!("{name}-{number:016x}.png"))
}

/// Extension of a file with exported clips.
pub const ARCHIVE: &str = "medalcraft";

/// Two files recorded together: the game and the second picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pair {
    /// The same in both files.
    pub id: String,
    /// This is the file of the second picture.
    pub second: bool,
    /// How much later than the game this file begins.
    pub offset_ms: u64,
}

/// Stands in for the game of what was recorded with `Command::RecordScreen`. The interface
/// translates it.
pub const SCREEN: &str = "Screen";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipMetadata {
    pub game: Option<String>,
    pub created_unix_ms: u64,
    pub kind: ClipKind,
    /// Moments marked by the player, in milliseconds from the start of the file.
    pub marks: Vec<u64>,
    /// What they stand for, one for each; the ones that lack were made by the player.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mark_kinds: Vec<MarkKind>,
    /// Instead of the name of the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Saved by itself after an event of the game.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<Pair>,
    /// See `ClipRecord::shrink`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shrink: bool,
    /// Whose the tracks of a recording are, by their numbers, in case it has to be repaired.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub slots: BTreeMap<u8, Program>,
    /// What it gets over the picture from the beginning. A length of 0 means all of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<ClipEdit>,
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
    /// `Sound::Program(n)` is the n-th of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<Program>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mark_kinds: Vec<MarkKind>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<Pair>,
    /// Waits to be made smaller. Kept with the clip, so that it survives a restart.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shrink: bool,
    /// The second picture recorded with this clip. It is a file of its own, but the user sees
    /// one clip. Without it, or without the game, the other file is an ordinary clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<Box<ClipRecord>>,
}

impl ClipRecord {
    /// The marks with what they stand for.
    pub fn marked(&self) -> impl Iterator<Item = (u64, MarkKind)> {
        with_kinds(&self.marks, &self.mark_kinds)
    }

    /// This clip and its second picture.
    pub fn files(&self) -> impl Iterator<Item = &ClipRecord> {
        std::iter::once(self).chain(self.second.as_deref())
    }

    /// Space taken on the disk.
    pub fn bytes(&self) -> u64 {
        self.files().map(|c| c.size_bytes).sum()
    }

    /// The file with this id: this one or the second picture.
    pub fn file(&self, id: &str) -> Option<&ClipRecord> {
        self.files().find(|c| c.id == id)
    }

    /// How much later than the game this file begins.
    pub fn offset_ms(&self) -> u64 {
        self.pair.as_ref().map_or(0, |p| p.offset_ms)
    }
}

/// Marks with their kinds; see `ClipMetadata::mark_kinds`.
pub fn with_kinds(marks: &[u64], kinds: &[MarkKind]) -> impl Iterator<Item = (u64, MarkKind)> {
    let kinds = kinds
        .iter()
        .copied()
        .chain(std::iter::repeat(MarkKind::Hand));
    marks.iter().copied().zip(kinds)
}

/// The other way round. Without marks of games the kinds are empty, as in older files.
pub fn split_kinds(marks: impl Iterator<Item = (u64, MarkKind)>) -> (Vec<u64>, Vec<MarkKind>) {
    let (marks, mut kinds): (Vec<_>, Vec<_>) = marks.unzip();
    if kinds.iter().all(|k| *k == MarkKind::Hand) {
        kinds.clear();
    }
    (marks, kinds)
}

/// The marks with one more of the player at this moment, or without the ones that are there.
pub fn change_mark(
    marks: &[u64],
    kinds: &[MarkKind],
    at_ms: u64,
    on: bool,
) -> (Vec<u64>, Vec<MarkKind>) {
    let others = with_kinds(marks, kinds).filter(|m| m.0 != at_ms);
    let mut all: Vec<_> = others
        .chain(on.then_some((at_ms, MarkKind::Hand)))
        .collect();
    all.sort_by_key(|m| m.0);
    split_kinds(all.into_iter())
}

/// Puts the second pictures into the clips they were recorded with.
pub fn join_pairs(records: Vec<ClipRecord>) -> Vec<ClipRecord> {
    let is_second = |r: &ClipRecord| r.pair.as_ref().is_some_and(|p| p.second);
    let (seconds, mut clips): (Vec<_>, Vec<_>) = records.into_iter().partition(is_second);
    if seconds.is_empty() {
        return clips;
    }
    let mut places: std::collections::HashMap<String, usize> = clips
        .iter()
        .enumerate()
        .filter_map(|(i, c)| Some((c.pair.as_ref()?.id.clone(), i)))
        .collect();
    for second in seconds {
        let place = second.pair.as_ref().and_then(|p| places.remove(&p.id));
        match place {
            Some(i) => clips[i].second = Some(Box::new(second)),
            // The game was deleted from outside, or this is a copy of the file.
            None => clips.push(second),
        }
    }
    clips
}

/// Time of the last change and size of a file: a file that has been replaced or written to has
/// another one.
pub type FileStamp = (Option<std::time::SystemTime>, u64);

/// An edited version of a clip that is to take the place of its file.
#[derive(Clone, Debug)]
pub struct Remade {
    pub id: String,
    /// The new file, checked, with what it holds.
    pub clip: Clip,
    /// What was done to the old one.
    pub edit: ClipEdit,
    /// The old one as it was when the work began.
    pub was: FileStamp,
}

/// `Pair::offset_ms` after these edits became the files themselves; `None` = that file stays as
/// it is. No answer when the pictures would not match any more: another speed, other cuts, or a
/// game that begins later than its second picture.
pub fn offset_after(
    offset_ms: u64,
    game: Option<&ClipEdit>,
    second: Option<&ClipEdit>,
) -> Option<u64> {
    // About one picture; rounding must not refuse anything.
    const NEAR: u64 = 50;
    let edit = |e: Option<&ClipEdit>| {
        let whole = || ClipEdit::whole(u64::MAX / 4);
        e.cloned().unwrap_or_else(whole).tight()
    };
    let (game, second) = (edit(game), edit(second));
    let begins = offset_ms + second.start_ms;
    if game.speed != second.speed || begins + NEAR < game.start_ms {
        return None;
    }
    // Where both have something to show, they have to show the same moments.
    let ends = game.end_ms.min(offset_ms + second.end_ms);
    let cuts = |edit: &ClipEdit, later: u64| -> Vec<(u64, u64)> {
        let cuts = edit
            .cuts
            .iter()
            .map(|c| (c.start_ms + later, c.end_ms + later));
        let seen = |(start, end): (u64, u64)| (start.max(begins), end.min(ends));
        let cuts = cuts.map(seen).filter(|(start, end)| start + NEAR < *end);
        cuts.collect()
    };
    let (cuts, same) = (cuts(&game, 0), cuts(&second, offset_ms));
    let near = |a: u64, b: u64| a.abs_diff(b) <= NEAR;
    let alike = |((a, b), (c, d)): (&(u64, u64), &(u64, u64))| near(*a, *c) && near(*b, *d);
    if cuts.len() != same.len() || !cuts.iter().zip(&same).all(alike) {
        return None;
    }
    Some(game.output_at(begins as f64) as u64)
}

/// One metadata change. For two files recorded together, favourites and albums change in both;
/// the rest belongs to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipPatch {
    Favorite(bool),
    Album {
        name: String,
        member: bool,
    },
    /// Saving an edit drops the draft; a changed edit also forgets the uploaded copy. An edited
    /// clip does not wait to be made smaller any more: its copies are made of the full quality.
    /// Without an edit the clip is as it was recorded, together with its layers.
    Edit(Option<ClipEdit>),
    Draft(Option<ClipEdit>),
    Link(Option<String>),
    /// See `ClipRecord::shrink`.
    Shrink(bool),
    /// See `change_mark`. The time is that of the file.
    Mark {
        at_ms: u64,
        on: bool,
    },
}

#[async_trait]
pub trait ClipLibrary: Send + Sync {
    /// Unique destination for a new clip; the parent directory exists afterwards.
    fn allocate(&self, metadata: &ClipMetadata) -> Result<PathBuf>;
    /// Register a finished clip: write sidecar metadata and (best effort) a thumbnail.
    async fn add(&self, clip: &Clip, metadata: ClipMetadata) -> Result<ClipRecord>;
    /// Place for a new film of the camera, see `layers`; clips keep only its name.
    fn film_path(&self) -> Result<PathBuf>;
    /// Copies an own picture to the library once; the answer is its name there.
    fn keep_picture(&self, picture: &Path) -> Result<String>;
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
    /// Newest first. Two files recorded together are one clip, here and in the operations
    /// below: `trash`, `restore`, `purge`, `delete` and `rename` take the other file along.
    async fn list(&self) -> Result<Vec<ClipRecord>>;
    /// Delete permanently, without the trash.
    async fn delete(&self, id: &str) -> Result<()>;
    async fn set_remote_id(&self, id: &str, remote_id: &str) -> Result<()>;
    async fn rename(&self, id: &str, title: &str) -> Result<ClipRecord>;
    async fn patch(&self, id: &str, patch: ClipPatch) -> Result<()>;
    /// Copy a foreign video into the library.
    async fn import(&self, source: &Path) -> Result<ClipRecord>;
    /// Write these clips with their edits, marks and albums to one file (`ARCHIVE`). It appears
    /// there whole or not at all.
    async fn export(
        &self,
        ids: &[String],
        to: &Path,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()>;
    /// Add everything from such a file as new clips, with an answer for each of its files. The
    /// file may come from anybody.
    async fn import_archive(&self, source: &Path) -> Result<Vec<Result<ClipRecord>>>;
    /// Where the rendered version of an edited clip is cached until the edit changes.
    fn render_path(&self, id: &str) -> PathBuf;

    /// Space taken by everything but the clips and the trash: prepared files, thumbnails,
    /// metadata and recordings in progress.
    fn work_bytes(&self) -> u64;
    /// The part of it that `clear_renders` can free.
    fn render_bytes(&self) -> u64;
    /// Delete the prepared files of all clips but these.
    fn clear_renders(&self, keep: &[String]) -> Result<()>;

    /// Work file for a smaller version of the clip, on the same disk.
    fn smaller_path(&self, id: &str) -> PathBuf;
    fn stamp(&self, id: &str) -> Result<FileStamp>;
    /// Put `made` in the place of the file of this clip, in one step: there is always one of
    /// them, complete. Everything known about the clip stays, but it does not wait any more.
    /// Refused, with nothing changed, when the clip is not the one with this stamp or `made`
    /// is not smaller.
    async fn replace(&self, id: &str, made: &Path, was: FileStamp) -> Result<()>;

    /// Work file for an edited version of the clip, on the same disk.
    fn remade_path(&self, id: &str) -> PathBuf;
    /// Put edited versions in the place of their originals, all of them or none: one file, or
    /// both files of a clip. The old files go to the trash as clips of their own. The name, the
    /// date, albums and favourites stay, the marks move with the picture, and the edit, the
    /// draft and the uploaded copy are forgotten. After an error everything is as it was,
    /// together with the new files, so it can be tried again.
    async fn overwrite(&self, files: &[Remade]) -> Result<Vec<ClipRecord>>;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_pictures_match_after_their_edits_are_made() {
        let edit = |start_ms, speed| ClipEdit {
            start_ms,
            speed,
            ..ClipEdit::whole(30_000)
        };
        let of = |offset, game: Option<ClipEdit>, second: Option<ClipEdit>| {
            offset_after(offset, game.as_ref(), second.as_ref())
        };
        assert_eq!(of(2_000, None, None), Some(2_000));
        assert_eq!(of(2_000, Some(edit(500, 100)), None), Some(1_500));
        assert_eq!(of(2_000, None, Some(edit(500, 100))), Some(2_500));
        // The same moment in both, also at another speed.
        let both = (Some(edit(5_000, 200)), Some(edit(3_000, 200)));
        assert_eq!(of(2_000, both.0, both.1), Some(0));
        let early = (Some(edit(500, 50)), Some(edit(0, 50)));
        assert_eq!(of(2_000, early.0, early.1), Some(3_000));
        assert_eq!(of(0, Some(edit(30, 100)), None), Some(0), "one picture");
        assert_eq!(of(0, Some(edit(4_000, 100)), None), None);
        assert_eq!(of(0, None, Some(edit(0, 200))), None);
        // The same cut in both moves what comes after it; in one of them they part.
        let cut = |start_ms| ClipEdit {
            cuts: vec![crate::edit::Cut {
                start_ms,
                end_ms: start_ms + 1_000,
            }],
            ..ClipEdit::whole(30_000)
        };
        assert_eq!(of(2_000, Some(cut(5_000)), Some(cut(3_020))), Some(2_000));
        assert_eq!(of(2_000, Some(cut(5_000)), Some(cut(5_000))), None);
        assert_eq!(of(2_000, Some(cut(5_000)), None), None);
        // Before the second one begins only the game loses something.
        assert_eq!(of(2_000, Some(cut(500)), None), Some(1_000));
    }

    #[test]
    fn marks_and_their_kinds_change_together() {
        let (marks, kinds) = change_mark(&[1_000, 3_000], &[MarkKind::Kill], 2_000, true);
        assert_eq!(marks, [1_000, 2_000, 3_000]);
        assert_eq!(kinds, [MarkKind::Kill, MarkKind::Hand, MarkKind::Hand]);
        // Without the mark of the game all are of the player, so there are no kinds.
        let (marks, kinds) = change_mark(&marks, &kinds, 1_000, false);
        assert_eq!((marks, kinds), (vec![2_000, 3_000], vec![]));
        let first = change_mark(&[2_000], &[MarkKind::Death], 500, true);
        assert_eq!(
            first,
            (vec![500, 2_000], vec![MarkKind::Hand, MarkKind::Death])
        );
    }

    #[test]
    fn two_files_recorded_together_are_one_clip() {
        let file = |id: &str, pair: Option<(&str, bool)>| ClipRecord {
            id: id.into(),
            size_bytes: 10,
            pair: pair.map(|(id, second)| Pair {
                id: id.into(),
                second,
                offset_ms: 0,
            }),
            ..ClipRecord::default()
        };
        let clips = join_pairs(vec![
            file("b", Some(("1", true))),
            file("alone", None),
            file("a", Some(("1", false))),
            file("lost game", Some(("2", true))),
            file("lost second", Some(("3", false))),
            file("copy of b", Some(("1", true))),
        ]);
        let ids: Vec<_> = clips.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["alone", "a", "lost second", "lost game", "copy of b"]);
        assert_eq!(clips[1].bytes(), 20);
        assert_eq!(clips[1].file("b").unwrap().id, "b");
        assert!(clips[2..].iter().all(|c| c.second.is_none()));
        // Clips of the older versions and those without a pair look the same as before.
        let text = serde_json::to_string(&clips[0]).unwrap();
        assert!(!text.contains("pair") && !text.contains("second"));
    }
}
