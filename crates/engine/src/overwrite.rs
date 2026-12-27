//! The edited version of a clip in the place of its file. The new file is made next to the
//! library and checked; only then does the old one go to the trash. Until that moment, and after
//! every error, the clip is as it was.
use crate::{Engine, EngineEvent, jobs::Job};
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, ClipEditor, RenderProgress},
    label,
    library::{ClipKind, ClipLibrary, ClipRecord, FileStamp, Remade, offset_after},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// Between attempts while something else reads the clip, for example a player.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
const TRIES: u32 = if cfg!(test) { 5 } else { 30 };
/// Both files of a clip have to change, or its two pictures would not match any more.
const APART: Error = Error::InvalidState("the two pictures would not match");
const BUSY: Error = Error::InvalidState("the clip is being prepared or uploaded");
/// The disk is full, as the system says it.
const FULL: i32 = if cfg!(windows) { 112 } else { 28 };

struct Work {
    clip: ClipRecord,
    edit: ClipEdit,
    stamp: FileStamp,
    made: PathBuf,
}

/// Another program has the file open.
fn is_held(e: &Error) -> bool {
    let Error::Io(e) = e else { return false };
    // Sharing and lock violations of Windows.
    e.kind() == std::io::ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)))
}

async fn work(
    files: Vec<Work>,
    editor: Arc<dyn ClipEditor>,
    library: Arc<dyn ClipLibrary>,
    progress: RenderProgress,
    cancel: CancellationToken,
) -> Result<Vec<ClipRecord>> {
    let made: Vec<PathBuf> = files.iter().map(|w| w.made.clone()).collect();
    let result = async {
        let count = files.len() as f32;
        let mut remade = Vec::new();
        for (i, w) in files.into_iter().enumerate() {
            // The folder may have been removed by somebody.
            if let Some(folder) = w.made.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let all = Arc::clone(&progress);
            let part: RenderProgress = Arc::new(move |f| all((i as f32 + f) / count));
            let clip = editor
                .remake(w.clip.path, w.edit.clone(), w.made, part, cancel.clone())
                .await?;
            remade.push(Remade {
                id: w.clip.id,
                clip,
                edit: w.edit,
                was: w.stamp,
            });
        }
        let mut tries = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            match library.overwrite(&remade).await {
                Err(e) if is_held(&e) && tries < TRIES => {
                    tries += 1;
                    tokio::time::sleep(AGAIN).await;
                }
                result => return result,
            }
        }
    }
    .await;
    for file in made {
        // Gone already when it took its place.
        let _ = std::fs::remove_file(file);
    }
    result
}

impl Engine {
    /// One file, or both files of a clip. The answer is an event.
    pub(crate) async fn overwrite(&mut self, files: Vec<(String, ClipEdit)>) {
        let ids: Vec<String> = files.iter().map(|(id, _)| id.clone()).collect();
        if let Err(e) = self.start_overwriting(files).await {
            self.not_overwritten(ids, &e);
        }
    }

    async fn start_overwriting(&mut self, files: Vec<(String, ClipEdit)>) -> Result<()> {
        let Some(card) = files.first().and_then(|(id, _)| self.card(id)) else {
            return Err(Error::NotFound("the clip".into()));
        };
        let edit_of = |id: &str| files.iter().find(|(i, _)| i == id).map(|(_, e)| e);
        if let Some(second) = &card.second {
            let edits = (edit_of(&card.id), edit_of(&second.id));
            offset_after(second.offset_ms(), edits.0, edits.1).ok_or(APART)?;
        }
        if card.kind == ClipKind::Screenshot || files.iter().any(|(id, _)| card.file(id).is_none())
        {
            return Err(Error::NotFound("the clip".into()));
        }
        if self.is_clip_busy(&card.id) || self.share_wanted.contains(&card.id) {
            return Err(BUSY);
        }
        self.stop_shrinking(&self.ids_of(&card.id)).await;
        let mut works = Vec::new();
        for (id, mut edit) in files {
            let Some(clip) = card.file(&id).cloned() else {
                continue;
            };
            // As many tracks as before, so that the new version can be edited further.
            edit.separate_tracks = true;
            (edit.max_megabytes, edit.max_lines, edit.max_fps) = (0, 0, 0);
            works.push(Work {
                stamp: self.library.stamp(&id)?,
                made: self.library.remade_path(&id),
                clip,
                edit,
            });
        }
        // The old files stay on the disk, in the trash.
        if !self.has_space(works.iter().map(|w| w.clip.size_bytes).sum()) {
            return Err(Error::Io(std::io::Error::from_raw_os_error(FULL)));
        }
        for w in &works {
            tracing::info!(clip = %label::clip(&w.clip.id), "overwriting a clip");
        }
        let clips: Vec<&ClipRecord> = works.iter().map(|w| &w.clip).collect();
        let (progress, cancel) = self.track_renders(&clips);
        self.status.making += 1;
        let ids = works.iter().map(|w| w.clip.id.clone()).collect();
        let (editor, library) = (Arc::clone(&self.editor), Arc::clone(&self.library));
        let tx = self.jobs_tx.clone();
        tokio::spawn(async move {
            let result = work(works, editor, library, progress, cancel).await;
            let _ = tx.send(Job::Overwritten { ids, result }).await;
        });
        Ok(())
    }

    pub(crate) async fn on_overwritten(
        &mut self,
        ids: Vec<String>,
        result: Result<Vec<ClipRecord>>,
    ) {
        self.forget_renders(&ids);
        self.refresh_library().await;
        match result {
            Ok(clips) => {
                for clip in &clips {
                    crate::note_saved("overwrite", clip);
                }
                self.emit(EngineEvent::Overwritten { ids, clips });
            }
            Err(e) => self.not_overwritten(ids, &e),
        }
    }

    fn not_overwritten(&mut self, ids: Vec<String>, e: &Error) {
        let why = (!matches!(e, Error::Cancelled)).then(|| e.to_string());
        if why.is_some() {
            tracing::warn!(error = %label::without_names(&e.to_string()), "a clip was not overwritten");
        }
        self.emit(EngineEvent::OverwriteFailed { ids, why });
    }
}
