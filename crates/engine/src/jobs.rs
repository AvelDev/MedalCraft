//! Library work that outlives one command: rendering edits, imports and share links.
//! Everything slow runs in its own task and reports back through `Wake::Job`.
use crate::{Engine, EngineEvent, Saved, library::Listed, uploads::UploadPhase};
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, Composition, Layout, RenderProgress},
    library::{ARCHIVE, ClipKind, ClipMetadata, ClipPatch, ClipRecord, join_pairs},
    media::{Clip, TrackId},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// A clip being rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderStatus {
    pub clip_id: String,
    pub title: String,
    pub percent: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Hand the finished file to the front-end (`EngineEvent::FileReady`).
    File,
    /// One of two files that go out together, see `Together`.
    Both,
    /// Two pictures in one film (`EngineEvent::FilmReady`).
    Film,
    /// One of the files in `Dragged`.
    Drag,
    Upload,
}

/// Two files that are handed over when both are ready.
pub(crate) struct Together {
    game: (String, Option<PathBuf>),
    second: (String, Option<PathBuf>),
    megabytes: u32,
}

/// Files that are wanted for a drag, with those that are ready.
pub(crate) type Dragged = Vec<(String, Option<PathBuf>)>;

pub(crate) struct Render {
    clip_id: String,
    title: String,
    percent: Arc<AtomicU32>,
    cancel: CancellationToken,
}

#[derive(Debug)]
pub(crate) enum Job {
    Imported {
        file: String,
        result: Result<ClipRecord>,
    },
    /// The clips of an archive, each with its own answer.
    Unpacked {
        file: String,
        result: Result<Vec<Result<ClipRecord>>>,
    },
    Exported {
        ids: Vec<String>,
        result: Result<PathBuf>,
    },
    /// A separate clip made from an edit.
    Copied {
        source: String,
        result: Result<ClipRecord>,
    },
    /// Edited versions in the place of these files.
    Overwritten {
        ids: Vec<String>,
        result: Result<Vec<ClipRecord>>,
    },
    Prepared {
        clip_id: String,
        purpose: Purpose,
        megabytes: u32,
        result: Result<PathBuf>,
    },
    Linked {
        clip_id: String,
        result: Result<String>,
    },
    /// The library as it was at this number of changes.
    Listed(u64, Result<Listed>),
    /// There are new icons or names of games; these are all names.
    Icons(HashMap<String, String>),
    Live(u64, Result<crate::live::Started>),
}

/// Edit applied to files that leave the library; `None` = the original is fine. Players and
/// Discord play only the first track, so several tracks leave as one mix.
fn pending_edit(clip: &ClipRecord) -> Option<ClipEdit> {
    let mut edit = clip
        .edit
        .clone()
        .unwrap_or_else(|| ClipEdit::whole(clip.duration_ms));
    edit.separate_tracks = false;
    let changed = clip.edit.is_some() && (clip.duration_ms == 0 || !edit.is_noop(clip.duration_ms));
    (changed || clip.sounds.len() > 1).then_some(edit)
}

/// The same for a file that has to stay below a size. A small file with one track is fine.
fn limited_edit(clip: &ClipRecord, megabytes: u32) -> Option<ClipEdit> {
    let edit = pending_edit(clip);
    if edit.is_none() && clip.size_bytes > 0 && clip.size_bytes <= u64::from(megabytes) * 1_000_000
    {
        return None;
    }
    Some(ClipEdit {
        max_megabytes: megabytes,
        ..edit.unwrap_or_else(|| ClipEdit::whole(clip.duration_ms))
    })
}

/// Shows the progress as a number of percent.
pub(crate) fn percent_of(percent: &Arc<AtomicU32>) -> RenderProgress {
    let percent = Arc::clone(percent);
    Arc::new(move |f| percent.store((f * 100.0) as u32, Ordering::Relaxed))
}

impl Engine {
    pub(crate) fn clip(&self, id: &str) -> Option<ClipRecord> {
        self.status.clips.iter().find_map(|c| c.file(id)).cloned()
    }

    /// The clip and its second picture, by the id of any of the two.
    pub(crate) fn ids_of(&self, id: &str) -> Vec<String> {
        let mut all = self.status.clips.iter().chain(&self.status.trash);
        match all.find(|c| c.file(id).is_some()) {
            Some(clip) => clip.files().map(|c| c.id.clone()).collect(),
            None => vec![id.to_owned()],
        }
    }

    /// Something is being done with one of the files of the clip.
    pub(crate) fn is_clip_busy(&self, id: &str) -> bool {
        self.ids_of(id).iter().any(|id| self.is_busy(id))
    }

    /// Queued or running upload of this clip: its file must stay where it is.
    pub(crate) fn is_uploading(&self, id: &str) -> bool {
        self.uploads.as_ref().is_some_and(|u| {
            u.state()
                .uploads
                .iter()
                .any(|u| u.clip_id == id && u.is_active())
        })
    }

    fn is_rendering(&self, id: &str) -> bool {
        self.renders.iter().any(|r| r.clip_id == id)
    }

    pub(crate) fn is_busy(&self, id: &str) -> bool {
        self.is_uploading(id) || self.is_rendering(id)
    }

    pub(crate) fn render_status(&self) -> Vec<RenderStatus> {
        self.renders
            .iter()
            .map(|r| RenderStatus {
                clip_id: r.clip_id.clone(),
                title: r.title.clone(),
                percent: r.percent.load(Ordering::Relaxed),
            })
            .collect()
    }

    fn track_render(&mut self, clip: &ClipRecord) -> (RenderProgress, CancellationToken) {
        self.track_renders(&[clip])
    }

    /// One work on a few files: they have the same progress and end together.
    pub(crate) fn track_renders(
        &mut self,
        clips: &[&ClipRecord],
    ) -> (RenderProgress, CancellationToken) {
        let percent = Arc::new(AtomicU32::new(0));
        let cancel = self.shutdown.child_token();
        self.renders.extend(clips.iter().map(|clip| Render {
            clip_id: clip.id.clone(),
            title: clip.title.clone(),
            percent: Arc::clone(&percent),
            cancel: cancel.clone(),
        }));
        (percent_of(&percent), cancel)
    }

    pub(crate) fn forget_renders(&mut self, ids: &[String]) {
        self.renders.retain(|r| !ids.contains(&r.clip_id));
    }

    pub(crate) fn cancel_renders(&mut self, id: &str) {
        for r in self.renders.iter().filter(|r| r.clip_id == id) {
            r.cancel.cancel();
        }
    }

    /// One after another: each of them reads the whole file.
    pub(crate) fn import(&mut self, paths: Vec<PathBuf>) {
        let (library, tx) = (Arc::clone(&self.library), self.jobs_tx.clone());
        self.status.making += paths.len();
        tokio::spawn(async move {
            for path in paths {
                let file = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let archive = path.extension();
                let archive = archive.is_some_and(|e| e.eq_ignore_ascii_case(ARCHIVE));
                let job = if archive {
                    let result = library.import_archive(&path).await;
                    Job::Unpacked { file, result }
                } else {
                    let result = library.import(&path).await;
                    Job::Imported { file, result }
                };
                let _ = tx.send(job).await;
            }
        });
    }

    /// The files are only read, but they must not go away in the meantime.
    pub(crate) fn export(&mut self, ids: &[String], path: PathBuf) {
        let mut ids: Vec<String> = ids.iter().flat_map(|id| self.ids_of(id)).collect();
        ids.dedup();
        if ids.iter().any(|id| self.is_rendering(id)) {
            self.warn("the clip is already being prepared".into());
            return;
        }
        let clips: Vec<ClipRecord> = ids.iter().filter_map(|id| self.clip(id)).collect();
        let (progress, cancel) = self.track_renders(&clips.iter().collect::<Vec<_>>());
        let (library, tx) = (Arc::clone(&self.library), self.jobs_tx.clone());
        tokio::spawn(async move {
            let done = library.export(&ids, &path, progress, cancel).await;
            let result = done.map(|()| path);
            let _ = tx.send(Job::Exported { ids, result }).await;
        });
    }

    /// Ends like an export: the file goes out of the library.
    pub(crate) fn save_sound(&mut self, id: &str, path: PathBuf) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        if self.is_rendering(id) {
            self.warn("the clip is already being prepared".into());
            return;
        }
        let whole = || ClipEdit::whole(clip.duration_ms);
        let edit = clip.edit.clone().unwrap_or_else(whole);
        let (progress, cancel) = self.track_render(&clip);
        let (editor, tx) = (Arc::clone(&self.editor), self.jobs_tx.clone());
        tokio::spawn(async move {
            let made = editor.sound(clip.path, edit, path.clone(), progress, cancel);
            let result = made.await.map(|()| path);
            let ids = vec![clip.id];
            let _ = tx.send(Job::Exported { ids, result }).await;
        });
    }

    async fn on_unpacked(&mut self, file: &str, result: Result<Vec<Result<ClipRecord>>>) {
        let done = match result {
            Ok(done) => done,
            Err(e) => return self.warn(format!("cannot import \"{file}\": {e}")),
        };
        self.refresh_library().await;
        let all = done.len();
        let (mut clips, mut failed) = (Vec::new(), Vec::new());
        for one in done {
            match one {
                Ok(clip) => clips.push(clip),
                Err(e) => failed.push(e),
            }
        }
        for clip in &clips {
            crate::note_saved("import", clip);
        }
        if let Some(why) = failed.first() {
            let failed = failed.len();
            self.warn(format!(
                "{failed} of {all}: cannot import \"{file}\": {why}"
            ));
        }
        // A pair is one clip.
        let count = join_pairs(clips.clone()).len();
        match clips.pop() {
            Some(clip) if clips.is_empty() => self.emit(EngineEvent::ClipImported(clip)),
            Some(_) => self.emit(EngineEvent::ClipsImported(count)),
            None => {}
        }
    }

    /// Render `edit` of a clip into a new clip of the library.
    pub(crate) fn save_copy(&mut self, id: &str, edit: ClipEdit) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        let metadata = ClipMetadata {
            game: clip.game.clone(),
            created_unix_ms: crate::now_unix_ms(),
            ..ClipMetadata::default()
        };
        let destination = match self.library.allocate(&metadata) {
            Ok(d) => d,
            Err(e) => {
                self.warn(format!("cannot create clip file: {e}"));
                return;
            }
        };
        let (progress, cancel) = self.track_render(&clip);
        self.status.making += 1;
        let (editor, library, tx) = (
            Arc::clone(&self.editor),
            Arc::clone(&self.library),
            self.jobs_tx.clone(),
        );
        tokio::spawn(async move {
            let result = async {
                let made = editor
                    .render(clip.path, edit, destination, progress, cancel)
                    .await?;
                library.add(&made, metadata).await
            }
            .await;
            let source = clip.id;
            let _ = tx.send(Job::Copied { source, result }).await;
        });
    }

    /// A picture of a clip goes the same way as one of the screen.
    pub(crate) fn save_frame(&mut self, id: &str, edit: ClipEdit, at_ms: u64) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        if !self.has_space(0) {
            let message = "not enough free disk space to save".to_owned();
            self.emit(EngineEvent::ScreenshotFailed(message));
            return;
        }
        let metadata = ClipMetadata {
            game: clip.game,
            created_unix_ms: crate::now_unix_ms(),
            kind: ClipKind::Screenshot,
            ..ClipMetadata::default()
        };
        let (editor, library, tx) = (
            Arc::clone(&self.editor),
            Arc::clone(&self.library),
            self.save_tx.clone(),
        );
        self.grabbing += 1;
        tokio::spawn(async move {
            let result = async {
                let path = library.allocate(&metadata)?;
                editor.frame(clip.path, edit, at_ms, path.clone()).await?;
                let picture = Clip {
                    path,
                    duration: Duration::ZERO,
                    tracks: vec![TrackId::VIDEO],
                    ..Clip::default()
                };
                library.add(&picture, metadata).await
            }
            .await;
            let _ = tx.send(Saved::Screenshot(result)).await;
        });
    }

    /// Produce the file that represents the clip outside the library.
    pub(crate) fn prepare(&mut self, id: &str, purpose: Purpose) {
        self.prepare_within(id, purpose, 0);
    }

    /// The second picture of a clip, or a warning.
    fn with_second(&mut self, id: &str) -> Option<(ClipRecord, ClipRecord)> {
        let pair = self.clip(id).and_then(|game| {
            let second = *game.second.clone()?;
            Some((game, second))
        });
        if pair.is_none() {
            self.warn(format!("clip \"{id}\" not found"));
        }
        pair.filter(|(game, second)| {
            let busy = self.is_rendering(&game.id) || self.is_rendering(&second.id);
            if busy {
                self.warn("the clip is already being prepared".into());
            }
            !busy
        })
    }

    /// `megabytes` is the limit for each of them.
    pub(crate) fn prepare_both(&mut self, id: &str, megabytes: u32) {
        let Some((game, second)) = self.with_second(id) else {
            return;
        };
        self.together.retain(|t| t.game.0 != game.id);
        self.together.push(Together {
            game: (game.id.clone(), None),
            second: (second.id.clone(), None),
            megabytes,
        });
        self.prepare_within(&game.id, Purpose::Both, megabytes);
        self.prepare_within(&second.id, Purpose::Both, megabytes);
    }

    /// The newest wish counts; files made for the older one stay ready.
    pub(crate) fn prepare_drag(&mut self, ids: &[String]) {
        let files = ids.iter().filter_map(|id| self.clip(id));
        let files: Vec<ClipRecord> = files
            .flat_map(|c| c.files().cloned().collect::<Vec<_>>())
            .collect();
        let ready = |clip: &ClipRecord| match pending_edit(clip) {
            None => Some(clip.path.clone()),
            Some(_) => Some(self.library.render_path(&clip.id)).filter(|p| p.is_file()),
        };
        let files = files.iter().map(|c| (c.id.clone(), ready(c)));
        self.dragged = files.collect();
        if self.dragged.iter().any(|(_, path)| path.is_none()) {
            self.emit(EngineEvent::DragPreparing);
        }
        self.next_dragged();
    }

    fn next_dragged(&mut self) {
        match self.dragged.iter().find(|(_, path)| path.is_none()) {
            // The one that is being made for something else ends the same way.
            Some((id, _)) if self.is_rendering(id) => {}
            Some((id, _)) => {
                let id = id.clone();
                self.prepare(&id, Purpose::Drag);
            }
            None if self.dragged.is_empty() => {}
            None => {
                let files = std::mem::take(&mut self.dragged);
                let files = files.into_iter().filter_map(|(_, path)| path);
                let ready = EngineEvent::DragReady(files.collect());
                self.emit(ready);
            }
        }
    }

    /// Something of this clip has been made, for a drag or not.
    fn note_dragged(&mut self, id: &str, whole: Option<&PathBuf>) {
        let Some(file) = self.dragged.iter_mut().find(|(wanted, _)| wanted == id) else {
            return;
        };
        if file.1.is_none() {
            file.1 = whole.cloned();
            self.next_dragged();
        }
    }

    fn one_of_both(&mut self, id: &str, path: PathBuf) {
        for t in &mut self.together {
            for file in [&mut t.game, &mut t.second] {
                if file.0 == id {
                    file.1 = Some(path.clone());
                }
            }
        }
        let is_ready = |t: &mut Together| t.game.1.is_some() && t.second.1.is_some();
        for t in self.together.extract_if(.., is_ready).collect::<Vec<_>>() {
            if let (clip_id, Some(game), Some(second)) = (t.game.0, t.game.1, t.second.1) {
                self.emit(EngineEvent::BothReady {
                    clip_id,
                    game,
                    second,
                    megabytes: t.megabytes,
                });
            }
        }
    }

    /// One of two files failed: nobody waits for the other one either. Says which it was.
    fn half_of_both(&mut self, id: &str) -> &'static str {
        let mut what = "the clip";
        let has = |t: &mut Together| t.game.0 == id || t.second.0 == id;
        for t in self.together.extract_if(.., has).collect::<Vec<_>>() {
            let is_game = t.game.0 == id;
            what = if is_game {
                "the file with the game"
            } else {
                "the file with the second screen"
            };
            self.cancel_renders(if is_game { &t.second.0 } else { &t.game.0 });
        }
        what
    }

    /// Not kept for later like the other files: it depends on the edits of two clips.
    pub(crate) fn prepare_film(&mut self, id: &str, layout: Layout, megabytes: u32) {
        let Some((game, second)) = self.with_second(id) else {
            return;
        };
        let mut destination = self.library.render_path(&game.id);
        let stem = destination.file_stem().unwrap_or_default();
        let limit = match megabytes {
            0 => String::new(),
            mb => format!(" ({mb} MB)"),
        };
        let name = format!("{} - both screens{limit}.mp4", stem.to_string_lossy());
        destination.set_file_name(name);
        if let Some(Err(e)) = destination.parent().map(std::fs::create_dir_all) {
            self.warn(format!("cannot prepare the clip: {e}"));
            return;
        }
        let (progress, cancel) = self.track_render(&game);
        let (editor, tx) = (Arc::clone(&self.editor), self.jobs_tx.clone());
        let edit = |c: &ClipRecord| c.edit.clone().unwrap_or_default();
        let parts = Composition {
            offset_ms: second.offset_ms(),
            game: (game.path.clone(), edit(&game)),
            second: (second.path.clone(), edit(&second)),
            layout,
            inset: self.settings.second.film.inset,
            max_megabytes: megabytes,
        };
        tokio::spawn(async move {
            let made = editor.compose(parts, destination, progress, cancel).await;
            let _ = tx
                .send(Job::Prepared {
                    clip_id: game.id,
                    purpose: Purpose::Film,
                    megabytes,
                    result: made.map(|c| c.path),
                })
                .await;
        });
    }

    /// `megabytes` is the limit of the size; 0 = any.
    pub(crate) fn prepare_within(&mut self, id: &str, purpose: Purpose, megabytes: u32) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        if self.is_rendering(id) {
            self.warn("the clip is already being prepared".into());
            return;
        }
        let tx = self.jobs_tx.clone();
        let mut destination = self.library.render_path(id);
        let edit = if megabytes == 0 {
            pending_edit(&clip)
        } else {
            let stem = destination.file_stem().unwrap_or_default();
            let name = format!("{} ({megabytes} MB).mp4", stem.to_string_lossy());
            destination.set_file_name(name);
            limited_edit(&clip, megabytes)
        };
        let ready = match edit {
            None => Some(clip.path.clone()),
            Some(_) => Some(destination.clone()).filter(|p| p.is_file()),
        };
        let clip_id = clip.id.clone();
        if let Some(path) = ready {
            tokio::spawn(async move {
                let result = Ok(path);
                let _ = tx
                    .send(Job::Prepared {
                        clip_id,
                        purpose,
                        megabytes,
                        result,
                    })
                    .await;
            });
            return;
        }
        let (progress, cancel) = self.track_render(&clip);
        let editor = Arc::clone(&self.editor);
        if let Some(Err(e)) = destination.parent().map(std::fs::create_dir_all) {
            self.renders.retain(|r| r.clip_id != id);
            self.warn(format!("cannot prepare the clip: {e}"));
            return;
        }
        tokio::spawn(async move {
            let edit = edit.unwrap_or_default();
            let result = editor
                .render(clip.path, edit, destination, progress, cancel)
                .await
                .map(|c| c.path);
            let _ = tx
                .send(Job::Prepared {
                    clip_id,
                    purpose,
                    megabytes,
                    result,
                })
                .await;
        });
    }

    /// A part of the finished clip as a GIF.
    pub(crate) fn prepare_gif(&mut self, id: &str, (start, end): (u64, u64), megabytes: u32) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        if self.is_rendering(id) {
            self.warn("the clip is already being prepared".into());
            return;
        }
        let edit = ClipEdit {
            start_ms: start,
            end_ms: end,
            max_megabytes: megabytes,
            ..clip.edit.clone().unwrap_or_default()
        };
        // A saved edit empties the folder, so the name need not tell about it.
        let mut destination = self.library.render_path(id);
        let stem = destination.file_stem().unwrap_or_default();
        let (from, to) = (start as f64 / 1000.0, end as f64 / 1000.0);
        let name = format!(
            "{} {from:.1}-{to:.1} s ({megabytes} MB).gif",
            stem.to_string_lossy()
        );
        destination.set_file_name(name);
        let clip_id = clip.id.clone();
        if destination.is_file() {
            self.emit(EngineEvent::FileReady {
                clip_id,
                path: destination,
                megabytes,
            });
            return;
        }
        if let Some(Err(e)) = destination.parent().map(std::fs::create_dir_all) {
            self.warn(format!("cannot prepare the clip: {e}"));
            return;
        }
        let (progress, cancel) = self.track_render(&clip);
        let (editor, tx) = (Arc::clone(&self.editor), self.jobs_tx.clone());
        tokio::spawn(async move {
            let made = editor.gif(clip.path, edit, destination.clone(), progress, cancel);
            let result = made.await.map(|()| destination);
            let purpose = Purpose::File;
            let _ = tx
                .send(Job::Prepared {
                    clip_id,
                    purpose,
                    megabytes,
                    result,
                })
                .await;
        });
    }

    /// Public link: reuse it, create it for an uploaded clip, or upload first.
    pub(crate) fn share(&mut self, id: &str) {
        let Some(clip) = self.clip(id) else {
            self.warn(format!("clip \"{id}\" not found"));
            return;
        };
        if let Some(url) = clip.link {
            self.emit(EngineEvent::LinkReady {
                clip_id: clip.id,
                url,
            });
            return;
        }
        let Some(uploads) = self.uploads.clone() else {
            self.warn("cloud uploads are disabled in settings".into());
            return;
        };
        if let Some(remote) = clip.remote_id {
            self.link(uploads, clip.id, remote);
            return;
        }
        self.share_wanted.insert(clip.id.clone());
        if !self.is_busy(id) {
            self.prepare(id, Purpose::Upload);
        }
    }

    fn link(&self, uploads: Arc<dyn crate::UploadSink>, clip_id: String, remote: String) {
        let tx = self.jobs_tx.clone();
        tokio::spawn(async move {
            let result = uploads.share(&remote).await;
            let _ = tx.send(Job::Linked { clip_id, result }).await;
        });
    }

    /// Links promised while the upload was still running.
    pub(crate) fn finish_shares(&mut self) {
        let Some(uploads) = self.uploads.clone() else {
            self.share_wanted.clear();
            return;
        };
        let state = uploads.state();
        for id in self.share_wanted.clone() {
            if self.is_busy(&id) {
                continue;
            }
            let Some(clip) = self.clip(&id) else {
                self.share_wanted.remove(&id);
                continue;
            };
            if let Some(remote) = clip.remote_id {
                self.share_wanted.remove(&id);
                self.link(Arc::clone(&uploads), id, remote);
            } else if let Some(last) = state.uploads.iter().rev().find(|u| u.clip_id == id) {
                match &last.phase {
                    UploadPhase::Failed(e) => {
                        self.share_wanted.remove(&id);
                        self.warn(format!("cannot upload \"{}\": {e}", clip.title));
                    }
                    UploadPhase::Cancelled => {
                        self.share_wanted.remove(&id);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(crate) async fn on_job(&mut self, job: Job) {
        if matches!(
            job,
            Job::Imported { .. }
                | Job::Unpacked { .. }
                | Job::Copied { .. }
                | Job::Overwritten { .. }
        ) {
            self.status.making = self.status.making.saturating_sub(1);
        }
        match job {
            Job::Imported {
                result: Ok(record), ..
            } => {
                self.refresh_library().await;
                crate::note_saved("import", &record);
                self.emit(EngineEvent::ClipImported(record));
            }
            Job::Imported {
                file,
                result: Err(e),
            } => self.warn(format!("cannot import \"{file}\": {e}")),
            Job::Unpacked { file, result } => self.on_unpacked(&file, result).await,
            Job::Exported { ids, result } => {
                self.forget_renders(&ids);
                match result {
                    Ok(path) => self.emit(EngineEvent::ClipsExported(path)),
                    Err(Error::Cancelled) => {}
                    Err(e) => self.warn(format!("cannot export: {e}")),
                }
            }
            Job::Copied { source, result } => {
                self.renders.retain(|r| r.clip_id != source);
                match result {
                    Ok(record) => {
                        self.refresh_library().await;
                        crate::note_saved("copy", &record);
                        self.emit(EngineEvent::CopySaved(record));
                    }
                    Err(Error::Cancelled) => {}
                    Err(e) => self.warn(format!("cannot save the copy: {e}")),
                }
            }
            Job::Overwritten { ids, result } => self.on_overwritten(ids, result).await,
            Job::Prepared {
                clip_id,
                purpose,
                megabytes,
                result,
            } => {
                self.renders.retain(|r| r.clip_id != clip_id);
                match (&result, purpose) {
                    (Ok(path), purpose) => {
                        let whole = megabytes == 0 && purpose != Purpose::Film;
                        self.note_dragged(&clip_id, whole.then_some(path));
                    }
                    (Err(_), Purpose::Drag) => self.dragged.clear(),
                    (Err(_), _) => self.note_dragged(&clip_id, None),
                }
                match (purpose, result) {
                    (Purpose::Drag, Ok(_)) => {}
                    (Purpose::File, Ok(path)) => {
                        self.emit(EngineEvent::FileReady {
                            clip_id,
                            path,
                            megabytes,
                        });
                    }
                    (Purpose::Both, Ok(path)) => self.one_of_both(&clip_id, path),
                    (Purpose::Film, Ok(path)) => {
                        self.emit(EngineEvent::FilmReady {
                            clip_id,
                            path,
                            megabytes,
                        });
                    }
                    (Purpose::Upload, Ok(path)) => self.enqueue(&clip_id, path).await,
                    (_, Err(e)) => {
                        self.share_wanted.remove(&clip_id);
                        let what = match purpose {
                            Purpose::Both => self.half_of_both(&clip_id),
                            _ => "the clip",
                        };
                        if !matches!(e, Error::Cancelled) {
                            self.warn(format!("cannot prepare {what}: {e}"));
                        }
                    }
                }
            }
            Job::Linked { clip_id, result } => match result {
                Ok(url) => {
                    let patch = ClipPatch::Link(Some(url.clone()));
                    if let Err(e) = self.library.patch(&clip_id, patch).await {
                        tracing::warn!(error = %e, "link not stored");
                    }
                    self.refresh_library().await;
                    self.emit(EngineEvent::LinkReady { clip_id, url });
                }
                Err(e) => self.warn(format!("cannot create the link: {e}")),
            },
            Job::Listed(at, listed) => self.on_listed(at, listed),
            Job::Live(id, started) => self.on_live_started(id, started).await,
            Job::Icons(names) => {
                self.status.icons += 1;
                self.status.game_names = Arc::new(names);
            }
        }
        self.publish();
    }

    async fn enqueue(&mut self, id: &str, path: PathBuf) {
        let (Some(uploads), Some(mut clip)) = (self.uploads.clone(), self.clip(id)) else {
            self.share_wanted.remove(id);
            self.warn("the clip cannot be uploaded now".into());
            return;
        };
        clip.path = path;
        if let Err(e) = uploads.upload(clip).await {
            self.share_wanted.remove(id);
            self.warn(format!("cannot queue upload: {e}"));
        } else if !uploads.state().signed_in {
            self.warn("clip queued; sign in to start uploading".into());
        }
    }

    /// Both files of a clip, whichever of them is asked about.
    pub(crate) async fn cancel_upload(&mut self, id: &str) {
        for id in self.ids_of(id) {
            self.share_wanted.remove(&id);
            self.cancel_renders(&id);
            if let Some(u) = self.uploads.clone()
                && let Err(e) = u.cancel(&id).await
            {
                self.warn(format!("cannot cancel the upload: {e}"));
            }
        }
    }
}
