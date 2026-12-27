//! Edited versions in the place of their originals. Every original goes to the trash first, in
//! one step, and comes back when anything after that fails: at no moment is there a way to lose
//! it. When the power goes out in between, it is in the trash.
use super::{FsClipLibrary, Sidecar, now_ms};
use medalcraft_core::{
    Error, Result,
    edit::ClipEdit,
    library::{ClipLibrary, Pair, Remade, offset_after, split_kinds, with_kinds},
    media::Sound,
};
use std::path::{Path, PathBuf};

/// A file that has been exchanged, with all that it takes to undo it.
struct Exchanged<'a> {
    remade: &'a Remade,
    old: (PathBuf, Option<Sidecar>),
    /// Its name in the trash.
    key: String,
    new: (String, PathBuf),
}

/// Marks of the old file that the new one still has, at the same pictures.
fn move_marks(sidecar: &mut Sidecar, edit: &ClipEdit, duration_ms: u64) {
    let part = edit.start_ms..=edit.end_ms;
    let place = |m: u64| (m - edit.start_ms) * 100 / u64::from(edit.speed.max(1));
    let marks = with_kinds(&sidecar.marks, &sidecar.mark_kinds);
    let kept = marks.filter(|(m, _)| part.contains(m));
    let moved = split_kinds(kept.map(|(m, kind)| (place(m).min(duration_ms), kind)));
    (sidecar.marks, sidecar.mark_kinds) = moved;
}

impl FsClipLibrary {
    /// The ids and the places of the new files.
    pub(super) fn take_places(&self, files: &[Remade]) -> Result<Vec<(String, PathBuf)>> {
        let offset = self.new_offset(files)?;
        let _guard = self.lock();
        // The same in both files, so that the old ones are one clip in the trash.
        let old_pair = (files.len() > 1).then(now_ms);
        let mut done: Vec<Exchanged> = Vec::new();
        for remade in files {
            match self.exchange(remade, old_pair, offset.as_ref()) {
                Ok(one) => done.push(one),
                Err(e) => {
                    for one in done.iter().rev() {
                        self.undo(one);
                    }
                    return Err(e);
                }
            }
        }
        // The second picture stays, but the game begins at another moment now.
        if let Some((id, offset_ms)) = &offset
            && !files.iter().any(|f| f.id == *id)
        {
            let moved = self.read_sidecar(id).and_then(|sidecar| {
                let mut sidecar = sidecar.unwrap_or_default();
                if let Some(pair) = &mut sidecar.pair {
                    pair.offset_ms = *offset_ms;
                }
                self.write_sidecar(id, &sidecar)
            });
            if let Err(e) = moved {
                for one in done.iter().rev() {
                    self.undo(one);
                }
                return Err(e);
            }
        }
        let made = done.into_iter().map(|one| {
            let id = &one.remade.id;
            // Only now, because the old picture is enough while something may still fail.
            let _ = std::fs::rename(self.thumb_path(id), self.thumb_path(&one.key));
            let _ = std::fs::remove_dir_all(self.render_dir(id));
            if one.new.0 != *id {
                let _ = std::fs::remove_file(self.meta_path(id));
            }
            one.new
        });
        Ok(made.collect())
    }

    /// The second picture of this clip and how much later than the game it begins afterwards.
    fn new_offset(&self, files: &[Remade]) -> Result<Option<(String, u64)>> {
        let Some(first) = files.first() else {
            return Ok(None);
        };
        let Some(other) = self.other_file(&first.id) else {
            return Ok(None);
        };
        let pair = |id: &str| Ok::<_, Error>(self.read_sidecar(id)?.and_then(|s| s.pair));
        let (game, second, offset_ms) = match (pair(&first.id)?, pair(&other)?) {
            (Some(p), _) if p.second => (other, first.id.clone(), p.offset_ms),
            (_, Some(p)) => (first.id.clone(), other, p.offset_ms),
            _ => return Ok(None),
        };
        let edit = |id: &str| files.iter().find(|f| f.id == id).map(|f| &f.edit);
        let offset = offset_after(offset_ms, edit(&game), edit(&second))
            .ok_or(Error::InvalidState("the two pictures would not match"))?;
        Ok(Some((second, offset)))
    }

    /// One file. After an error it is as it was.
    fn exchange<'a>(
        &self,
        remade: &'a Remade,
        old_pair: Option<u64>,
        offset: Option<&(String, u64)>,
    ) -> Result<Exchanged<'a>> {
        let (id, clip) = (&remade.id, &remade.clip);
        let path = self.path_for(id)?;
        if self.stamp(id)? != remade.was {
            return Err(Error::InvalidState("the clip has changed in the meantime"));
        }
        if std::fs::metadata(&clip.path)?.len() == 0 {
            return Err(Error::format("the new file is empty"));
        }
        // The date of the file tells when the clip was made; not knowing it stops nothing.
        let file = std::fs::OpenOptions::new().write(true).open(&clip.path)?;
        if let Some(time) = remade.was.0 {
            let _ = file.set_modified(time);
        }
        file.sync_all()?;
        drop(file);

        let old = self.read_sidecar(id)?;
        let mut sidecar = match &old {
            Some(sidecar) => sidecar.clone(),
            None => Self::foreign_sidecar(&path, &std::fs::metadata(&path)?),
        };
        let mut trashed = sidecar.clone();
        trashed.trashed_unix_ms = now_ms();
        trashed.trashed_id.clone_from(id);
        trashed.shrink = false;
        // It is not a part of this clip any more.
        trashed.pair = trashed.pair.zip(old_pair).map(|(p, number)| Pair {
            id: format!("{}-{number}", p.id),
            ..p
        });
        let key = self.trash_key(id, trashed.trashed_unix_ms);
        // The new file is always an MP4, and its name must not say anything else.
        let is_mp4 = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        let new = if is_mp4 {
            path.clone()
        } else {
            let wanted = path.with_extension("mp4");
            if self.is_taken(&wanted) {
                self.free_path(&wanted)
            } else {
                wanted
            }
        };
        let new_id = self
            .id_for(&new)
            .ok_or_else(|| Error::Storage("the new clip escaped the root".into()))?;

        let duration_ms = clip.duration.as_millis() as u64;
        move_marks(&mut sidecar, &remade.edit, duration_ms);
        sidecar.duration_ms = duration_ms;
        sidecar.audio_tracks = clip.tracks.len().saturating_sub(1) as u32;
        sidecar.sounds = clip.tracks.iter().filter_map(|t| Sound::of(*t)).collect();
        sidecar.programs.clone_from(&clip.programs);
        (sidecar.edit, sidecar.draft) = (None, None);
        (sidecar.remote_id, sidecar.link) = (None, None);
        sidecar.shrink = false;
        if let (Some(pair), Some((second, offset_ms))) = (&mut sidecar.pair, offset)
            && second == id
        {
            pair.offset_ms = *offset_ms;
        }

        self.write_sidecar(&key, &trashed)?;
        // The system refuses it while a player reads the clip, and then nothing has happened.
        if let Err(e) = std::fs::rename(&path, self.trash_path(&key)) {
            let _ = std::fs::remove_file(self.meta_path(&key));
            return Err(e.into());
        }
        let one = Exchanged {
            remade,
            old: (path, old),
            key,
            new: (new_id, new),
        };
        let finish = || -> Result<()> {
            std::fs::rename(&clip.path, &one.new.1)?;
            self.write_sidecar(&one.new.0, &sidecar)
        };
        match finish() {
            Ok(()) => Ok(one),
            Err(e) => {
                self.undo(&one);
                Err(e)
            }
        }
    }

    /// The original is back in its place, and the new file where it was made.
    fn undo(&self, one: &Exchanged) {
        let (path, old) = &one.old;
        if one.new.1.exists() {
            put_back(&one.new.1, &one.remade.clip.path);
        }
        if let Err(e) = std::fs::rename(self.trash_path(&one.key), path) {
            // It is still in the trash, with its description.
            tracing::error!(error = %e, "an original stays in the trash");
            return;
        }
        let _ = std::fs::remove_file(self.meta_path(&one.key));
        if one.new.0 != one.remade.id {
            let _ = std::fs::remove_file(self.meta_path(&one.new.0));
        }
        let described = match old {
            Some(sidecar) => self.write_sidecar(&one.remade.id, sidecar),
            None => std::fs::remove_file(self.meta_path(&one.remade.id)).or_else(|e| {
                let gone = e.kind() == std::io::ErrorKind::NotFound;
                if gone { Ok(()) } else { Err(e.into()) }
            }),
        };
        if let Err(e) = described {
            tracing::warn!(error = %e, "the description of an original is not back");
        }
    }
}

/// The new file must not stand in the way of the old one.
fn put_back(new: &Path, made: &Path) {
    if std::fs::rename(new, made).is_err() {
        let _ = std::fs::remove_file(new);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, put_pair};
    use super::*;
    use medalcraft_core::{
        events::MarkKind,
        library::{ClipPatch, ClipRecord},
        media::{Clip, TrackId},
    };
    use std::{fs, time::Duration};

    fn remade(lib: &FsClipLibrary, id: &str, content: &str, edit: ClipEdit) -> Remade {
        let path = lib.remade_path(id);
        fs::write(&path, content).unwrap();
        Remade {
            id: id.into(),
            clip: Clip {
                path,
                duration: Duration::from_millis(edit.output_ms()),
                tracks: vec![TrackId::VIDEO, TrackId::GAME_AUDIO],
                ..Clip::default()
            },
            edit,
            was: lib.stamp(id).unwrap(),
        }
    }

    fn part(start_ms: u64, end_ms: u64) -> ClipEdit {
        ClipEdit {
            start_ms,
            end_ms,
            ..ClipEdit::default()
        }
    }

    async fn only(lib: &FsClipLibrary) -> ClipRecord {
        let mut list = lib.list().await.unwrap();
        assert_eq!(list.len(), 1, "{list:?}");
        list.remove(0)
    }

    fn text(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[tokio::test]
    async fn the_new_version_takes_the_place_and_the_old_one_can_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let id = put(&lib, "Game", "oryginał").await.id;
        let mut sidecar = lib.read_sidecar(&id).unwrap().unwrap();
        sidecar.marks = vec![500, 1_000, 2_000, 4_500];
        sidecar.mark_kinds = vec![MarkKind::Hand, MarkKind::Kill];
        lib.write_sidecar(&id, &sidecar).unwrap();
        fs::write(lib.thumb_path(&id), "old thumbnail").unwrap();
        lib.set_remote_id(&id, "zdalny").await.unwrap();
        let album = ClipPatch::Album {
            name: "Best".into(),
            member: true,
        };
        let draft = ClipPatch::Draft(Some(part(1_000, 4_000)));
        for patch in [ClipPatch::Favorite(true), album, draft] {
            lib.patch(&id, patch).await.unwrap();
        }
        let was = only(&lib).await;
        let edit = ClipEdit {
            speed: 200,
            ..part(1_000, 4_000)
        };
        let made = lib
            .overwrite(&[remade(&lib, &id, "new version", edit)])
            .await
            .unwrap();
        let now = only(&lib).await;
        assert_eq!(made[..], *std::slice::from_ref(&now));
        let wanted = ClipRecord {
            duration_ms: 1_500,
            size_bytes: 11,
            audio_tracks: 1,
            sounds: vec![Sound::Game],
            marks: vec![0, 500],
            mark_kinds: vec![MarkKind::Kill, MarkKind::Hand],
            thumbnail: None,
            draft: None,
            remote_id: None,
            ..was.clone()
        };
        assert_eq!(
            now, wanted,
            "the name, the date, the album and the star stay"
        );
        assert_eq!(text(&now.path), "new version");
        assert_eq!(
            lib.stamp(&id).unwrap().0,
            fs::metadata(&now.path).unwrap().modified().ok()
        );
        assert!(!lib.remade_path(&id).exists());

        // The old one waits with everything that was known about it.
        let trash = lib.trashed().await.unwrap();
        assert_eq!(
            (trash.len(), text(&trash[0].path).as_str()),
            (1, "oryginał")
        );
        assert_eq!((trash[0].duration_ms, trash[0].marks.len()), (5_000, 4));
        assert_eq!(text(trash[0].thumbnail.as_ref().unwrap()), "old thumbnail");
        lib.restore(&trash[0].id).await.unwrap();
        let list = lib.list().await.unwrap();
        let back = list.iter().find(|c| c.id != id).unwrap();
        assert_eq!((list.len(), text(&back.path).as_str()), (2, "oryginał"));
        assert!(back.draft.is_some() && back.remote_id.is_some());
        assert_eq!(text(&now.path), "new version");
    }

    /// Everything about the clips, to compare with later.
    async fn state(lib: &FsClipLibrary) -> (Vec<ClipRecord>, Vec<String>, usize) {
        let list = lib.list().await.unwrap();
        let files = list.iter().flat_map(ClipRecord::files);
        let files = files.map(|c| text(&c.path)).collect();
        (list, files, lib.trashed().await.unwrap().len())
    }

    #[tokio::test]
    async fn an_error_in_the_middle_brings_everything_back() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let card = put_pair(&lib).await;
        let (game, second) = (card.id.clone(), card.second.unwrap().id);
        for id in [&game, &second] {
            fs::write(lib.thumb_path(id), "thumbnail").unwrap();
        }
        let before = state(&lib).await;
        assert_eq!(before.1, ["game", "second"]);
        let both = || [&game, &second].map(|id| remade(&lib, id, "new file", part(1_000, 4_000)));
        let metas = || {
            fs::read_dir(dir.path().join(".medalcraft/meta"))
                .unwrap()
                .count()
        };
        let known = metas();

        // The description of the second file cannot be written: the first one is exchanged by
        // then, and the second one too.
        let blocked = lib.meta_path(&second).with_added_extension("tmp");
        fs::create_dir(&blocked).unwrap();
        let files = both();
        assert!(lib.overwrite(&files).await.is_err());
        fs::remove_dir(&blocked).unwrap();
        assert_eq!(state(&lib).await, before);
        assert_eq!(metas(), known, "nothing is left of the attempt");
        assert!(
            files.iter().all(|f| text(&f.clip.path) == "new file"),
            "for another try"
        );

        // The second new file is missing or empty.
        fs::write(&files[1].clip.path, "").unwrap();
        assert!(lib.overwrite(&files).await.is_err());
        fs::remove_file(&files[1].clip.path).unwrap();
        assert!(lib.overwrite(&files).await.is_err());
        assert_eq!(state(&lib).await, before);

        // Somebody wrote to it after the work began.
        let mut files = both();
        files[1].was.1 += 1;
        assert!(lib.overwrite(&files).await.is_err());
        assert_eq!(state(&lib).await, before);

        // A player reads the second one.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let mut open = fs::OpenOptions::new();
            let held = open
                .read(true)
                .share_mode(1)
                .open(&before.0[0].second.as_ref().unwrap().path);
            let held = held.unwrap();
            assert!(lib.overwrite(&both()).await.is_err());
            assert_eq!(state(&lib).await, before);
            assert_eq!(metas(), known);
            drop(held);
        }

        lib.overwrite(&both()).await.unwrap();
        let after = state(&lib).await;
        assert_eq!(after.1, ["new file", "new file"]);
        assert_eq!(
            (after.0.len(), after.2),
            (1, 1),
            "one clip, and one in the trash"
        );
        assert!(after.0[0].second.is_some());
        // The old pair comes back as another clip with two files.
        lib.restore(&lib.trashed().await.unwrap()[0].id)
            .await
            .unwrap();
        let list = lib.list().await.unwrap();
        assert!(
            list.len() == 2 && list.iter().all(|c| c.second.is_some()),
            "{list:?}"
        );
    }

    #[tokio::test]
    async fn two_pictures_stay_together_only_when_they_match() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        let card = put_pair(&lib).await;
        let (game, second) = (card.id.clone(), card.second.unwrap().id);
        let later = remade(&lib, &game, "game 2", part(2_000, 5_000));
        assert!(lib.overwrite(&[later]).await.is_err());
        assert_eq!(state(&lib).await.1, ["game", "second"]);

        let offset = |c: &ClipRecord| c.second.as_ref().unwrap().offset_ms();
        lib.overwrite(&[remade(&lib, &second, "second 2", part(2_000, 5_000))])
            .await
            .unwrap();
        assert_eq!(offset(&only(&lib).await), 2_000);
        // The old file alone is an ordinary clip.
        assert!(lib.trashed().await.unwrap()[0].pair.is_none());
        lib.overwrite(&[remade(&lib, &game, "game 2", part(1_500, 5_000))])
            .await
            .unwrap();
        assert_eq!(offset(&only(&lib).await), 500);
        assert_eq!(state(&lib).await.1, ["game 2", "second 2"]);
    }

    #[tokio::test]
    async fn a_file_of_another_kind_becomes_an_mp4() {
        let dir = tempfile::tempdir().unwrap();
        let lib = FsClipLibrary::new(dir.path(), None).unwrap();
        fs::create_dir(dir.path().join("Imported")).unwrap();
        for name in ["film.mkv", "film.mp4"] {
            fs::write(dir.path().join("Imported").join(name), name).unwrap();
        }
        let id = "Imported/film.mkv";
        lib.patch(id, ClipPatch::Favorite(true)).await.unwrap();
        let files = [remade(&lib, id, "new", part(0, 2_000))];
        let made = lib.overwrite(&files).await.unwrap().remove(0);
        assert!(
            made.id != id && made.id.ends_with(".mp4") && made.favorite,
            "{made:?}"
        );
        assert_eq!(text(&made.path), "new");
        assert_eq!(text(&dir.path().join("Imported/film.mp4")), "film.mp4");
        assert_eq!(lib.list().await.unwrap().len(), 2);
        assert_eq!(text(&lib.trashed().await.unwrap()[0].path), "film.mkv");
        assert!(!lib.meta_path(id).exists());
    }
}
