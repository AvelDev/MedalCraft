//! New clips made smaller in the background. A clip waits with a note in its description, so
//! nothing is forgotten after a restart. One clip at a time, and never at the cost of a game
//! or of what the user does with the clip: then the work waits or begins again later.
use crate::{Engine, RenderStatus, jobs::percent_of};
use medalcraft_core::{
    Error, Result, label,
    library::{ClipKind, ClipPatch, ClipRecord, FileStamp},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Between attempts to put a finished file in the place of a clip that something else reads.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 5_000 });
/// How many of them.
const TRIES: u32 = if cfg!(test) { 5 } else { 60 };
/// Before the whole work is done once again after an error, and how many times it is.
const LATER: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 600 });
const ERRORS: u32 = 3;

struct Work {
    clip_id: String,
    title: String,
    percent: Arc<AtomicU32>,
    cancel: CancellationToken,
    /// The clip as it was when the work began.
    stamp: FileStamp,
    made: PathBuf,
    task: Option<JoinHandle<Result<()>>>,
    tries: u32,
    next: Instant,
}

#[derive(Default)]
pub(crate) struct Shrinking {
    work: Option<Work>,
    /// Open in the player or in the editor.
    held: Option<String>,
    /// Clips with errors: how many, and when to try again.
    failed: HashMap<String, (u32, Instant)>,
}

impl Engine {
    pub(crate) fn shrink_status(&self) -> Option<RenderStatus> {
        let work = self.shrinking.work.as_ref()?;
        Some(RenderStatus {
            clip_id: work.clip_id.clone(),
            title: work.title.clone(),
            percent: work.percent.load(Ordering::Relaxed),
        })
    }

    /// The front end shows this clip now.
    pub(crate) fn hold_clip(&mut self, id: Option<String>) {
        self.shrinking.held = id;
    }

    pub(crate) fn is_shrinking(&self, id: &str) -> bool {
        let work = self.shrinking.work.as_ref();
        work.is_some_and(|w| w.clip_id == id)
    }

    /// The user does something with one of these files. The clip keeps waiting.
    pub(crate) async fn stop_shrinking(&mut self, ids: &[String]) {
        if ids.iter().any(|id| self.is_shrinking(id)) {
            self.drop_work().await;
        }
    }

    /// Returns when FFmpeg does not read the clip any more.
    pub(crate) async fn drop_work(&mut self) {
        let Some(work) = self.shrinking.work.take() else {
            return;
        };
        work.cancel.cancel();
        if let Some(task) = work.task {
            let _ = task.await;
            tracing::info!(clip = %label::clip(&work.clip_id), "making a clip smaller was interrupted");
        }
        let _ = std::fs::remove_file(&work.made);
    }

    /// The clip stays as it is.
    pub(crate) async fn keep_size(&mut self, id: &str) {
        let ids = self.ids_of(id);
        self.stop_shrinking(&ids).await;
        for id in &ids {
            self.no_more_shrinking(id).await;
        }
        self.refresh_library().await;
    }

    async fn no_more_shrinking(&mut self, id: &str) {
        self.shrinking.failed.remove(id);
        if self.clip(id).is_none_or(|c| !c.shrink) {
            return;
        }
        if let Err(e) = self.library.patch(id, ClipPatch::Shrink(false)).await {
            tracing::warn!(clip = %label::clip(id), error = %e, "the note of a clip stays");
            // Not asked again at every tick.
            self.put_off(id);
        }
    }

    fn put_off(&mut self, id: &str) -> u32 {
        let entry = self.shrinking.failed.entry(id.to_owned());
        let (errors, next) = entry.or_insert((0, Instant::now()));
        *errors += 1;
        *next = Instant::now() + LATER;
        *errors
    }

    /// Something needs the computer or the clip more.
    fn shrinking_waits(&self) -> bool {
        !self.settings.sizes.shrink_during_games
            && (!self.games.is_empty() || self.recording.is_some())
    }

    /// The user is busy with this clip, or something reads its file.
    fn is_in_use(&self, clip: &ClipRecord) -> bool {
        let held = self.shrinking.held.as_deref();
        held.is_some_and(|id| clip.file(id).is_some())
            || clip.files().any(|c| {
                c.draft.is_some() || self.is_busy(&c.id) || self.share_wanted.contains(&c.id)
            })
    }

    pub(crate) fn card(&self, id: &str) -> Option<ClipRecord> {
        let mut clips = self.status.clips.iter();
        clips.find(|c| c.file(id).is_some()).cloned()
    }

    pub(crate) async fn watch_shrinking(&mut self) {
        if !self.status.library_ready {
            return;
        }
        if self.settings.sizes.shrink_mb == 0 {
            self.drop_work().await;
            let files = self.status.clips.iter().flat_map(ClipRecord::files);
            let waiting: Vec<String> = files
                .filter(|c| c.shrink && !self.is_put_off(&c.id))
                .map(|c| c.id.clone())
                .collect();
            for id in &waiting {
                self.no_more_shrinking(id).await;
            }
            if !waiting.is_empty() {
                self.refresh_library().await;
            }
            return;
        }
        let Some(work) = &self.shrinking.work else {
            if !self.shrinking_waits() {
                self.start_shrinking().await;
            }
            return;
        };
        match &work.task {
            Some(task) if task.is_finished() => self.on_shrunk().await,
            Some(_) if self.shrinking_waits() => self.drop_work().await,
            Some(_) => {}
            None if Instant::now() >= work.next => self.take_place().await,
            None => {}
        }
    }

    fn is_put_off(&self, id: &str) -> bool {
        let failed = self.shrinking.failed.get(id);
        failed.is_some_and(|(_, next)| Instant::now() < *next)
    }

    async fn start_shrinking(&mut self) {
        // What the user asked for goes first.
        if self.status.saving > 0 || self.status.making > 0 || !self.renders.is_empty() {
            return;
        }
        let megabytes = self.settings.sizes.shrink_mb;
        let limit = u64::from(megabytes) * 1_000_000;
        let mut waiting: Vec<(ClipRecord, ClipRecord)> = Vec::new();
        for card in &self.status.clips {
            let files = card.files().filter(|c| c.shrink && !self.is_put_off(&c.id));
            waiting.extend(files.map(|c| (card.clone(), c.clone())));
        }
        waiting.sort_by_key(|(_, c)| c.created_unix_ms);
        // The camera and the other layers are not in the file, so it can be made smaller.
        let edited = |c: &ClipRecord| {
            let edit = c.edit.as_ref();
            edit.is_some_and(|e| !e.has_only_layers(c.duration_ms))
        };
        let (done, waiting): (Vec<_>, Vec<_>) = waiting
            .into_iter()
            .partition(|(_, c)| c.size_bytes <= limit || edited(c) || c.kind != ClipKind::Clip);
        for (_, clip) in &done {
            self.no_more_shrinking(&clip.id).await;
        }
        if !done.is_empty() {
            self.refresh_library().await;
        }
        let next = waiting.into_iter().find(|(card, _)| !self.is_in_use(card));
        // With a full disk the clips wait until there is space again.
        let Some((_, clip)) = next.filter(|_| self.has_space(limit)) else {
            return;
        };
        let stamp = match self.library.stamp(&clip.id) {
            Ok(stamp) => stamp,
            Err(e) => return self.not_shrunk(&clip, e).await,
        };
        let made = self.library.smaller_path(&clip.id);
        let (percent, cancel) = (Arc::new(AtomicU32::new(0)), self.shutdown.child_token());
        let editor = Arc::clone(&self.editor);
        let (source, to) = (clip.path.clone(), made.clone());
        let (progress, stop) = (percent_of(&percent), cancel.clone());
        tracing::info!(clip = %label::clip(&clip.id), megabytes, "making a clip smaller");
        let task = tokio::spawn(async move {
            // The folder may have been removed by somebody.
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            editor.shrink(source, megabytes, to, progress, stop).await
        });
        self.shrinking.work = Some(Work {
            clip_id: clip.id,
            title: clip.title,
            percent,
            cancel,
            stamp,
            made,
            task: Some(task),
            tries: 0,
            next: Instant::now(),
        });
    }

    /// The new file is ready and checked, or there will not be one.
    async fn on_shrunk(&mut self) {
        let task = self.shrinking.work.as_mut().and_then(|w| w.task.take());
        let Some(task) = task else { return };
        let result = task
            .await
            .unwrap_or_else(|e| Err(Error::backend(e.to_string())));
        match result {
            Ok(()) => self.take_place().await,
            Err(e) => self.give_up(e).await,
        }
    }

    async fn give_up(&mut self, e: Error) {
        let id = self.shrinking.work.as_ref().map(|w| w.clip_id.clone());
        self.drop_work().await;
        if let Some(clip) = id.and_then(|id| self.clip(&id)) {
            self.not_shrunk(&clip, e).await;
        }
    }

    /// The clip is as it was. An error that may pass is not the end yet.
    async fn not_shrunk(&mut self, clip: &ClipRecord, e: Error) {
        if matches!(e, Error::Cancelled) {
            return;
        }
        let errors = self.put_off(&clip.id);
        if !matches!(e, Error::Unsupported(_)) && errors < ERRORS {
            tracing::warn!(errors, error = %e, "a clip was not made smaller");
            return;
        }
        self.no_more_shrinking(&clip.id).await;
        self.warn(format!("cannot make smaller \"{}\": {e}", clip.title));
        self.refresh_library().await;
    }

    async fn take_place(&mut self) {
        let Some(work) = &self.shrinking.work else {
            return;
        };
        let id = work.clip_id.clone();
        // Deleted, renamed or edited by somebody else in the meantime.
        let Some(card) = self
            .card(&id)
            .filter(|c| c.file(&id).is_some_and(|f| f.shrink))
        else {
            return self.drop_work().await;
        };
        if self.is_in_use(&card) {
            if let Some(work) = &mut self.shrinking.work {
                work.next = Instant::now() + AGAIN;
            }
            return;
        }
        let (made, stamp) = (work.made.clone(), work.stamp);
        match self.library.replace(&id, &made, stamp).await {
            Ok(()) => {
                self.shrinking.work = None;
                self.shrinking.failed.remove(&id);
                self.refresh_library().await;
                let size = self.clip(&id).map_or(0, |c| c.size_bytes);
                tracing::info!(clip = %label::clip(&id), was = stamp.1, size, "clip made smaller");
            }
            // It is not the same clip any more; the work begins again with the new one.
            Err(Error::InvalidState(why)) => {
                tracing::warn!(clip = %label::clip(&id), why, "the smaller file is not used");
                self.drop_work().await;
                self.put_off(&id);
                self.refresh_library().await;
            }
            // Probably open in another program.
            Err(e) => {
                let Some(work) = &mut self.shrinking.work else {
                    return;
                };
                work.tries += 1;
                work.next = Instant::now() + AGAIN;
                if work.tries >= TRIES {
                    self.give_up(e).await;
                }
            }
        }
    }
}
