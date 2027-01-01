//! What the front end knows about the clip folder, and the same change of many clips.
use crate::{Engine, jobs::Job};
use medalcraft_core::{
    Error, Result, label,
    library::{ClipLibrary, ClipPatch, ClipRecord, SCREEN},
};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// Files that others add, change and delete show up after this time at the latest.
const LOOK_EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 20 });
/// The same while a game runs: the folder may be on the disk that the game reads from.
const LOOK_EVERY_IN_GAME: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });

#[derive(Debug)]
pub(crate) struct Listed {
    clips: Vec<ClipRecord>,
    trash: Vec<ClipRecord>,
    albums: Vec<String>,
    work: u64,
    renders: u64,
}

pub(crate) async fn read(library: &dyn ClipLibrary) -> Result<Listed> {
    Ok(Listed {
        clips: library.list().await?,
        trash: library.trashed().await?,
        albums: library.albums().await?,
        work: library.work_bytes(),
        renders: library.render_bytes(),
    })
}

/// Looks for changes made outside of this program.
#[derive(Default)]
pub(crate) struct Watch {
    /// Listings shown so far. One that began before the latest of them is out of date.
    shown: u64,
    looking: bool,
    /// Something changed during the first, slow look.
    again: bool,
    last: Option<Instant>,
}

const BUSY: Error = Error::InvalidState("the clip is being prepared or uploaded");

pub(crate) enum Change {
    Trash,
    Restore,
    Patch(Box<ClipPatch>),
}

impl Engine {
    pub(crate) fn show_library(&mut self, listed: Result<Listed>) {
        self.library_watch.shown += 1;
        self.library_watch.last = Some(Instant::now());
        self.status.library_ready = true;
        match listed {
            Ok(listed) => {
                if self.status.library_problem.take().is_some() {
                    tracing::info!("the clip folder is back");
                }
                self.status.clips = listed.clips;
                self.status.trash = listed.trash;
                self.status.albums = listed.albums;
                self.status.usage.work = listed.work;
                self.status.usage.renders = listed.renders;
            }
            Err(e) => {
                let message = format!("cannot read clip library: {e}");
                // Told once; the status shows it all the time.
                if self
                    .status
                    .library_problem
                    .replace(message.clone())
                    .is_none()
                {
                    self.warn(message);
                }
            }
        }
        self.refresh_usage();
    }

    /// Reading a big folder takes a while, so the recording does not wait for it.
    pub(crate) fn watch_library(&mut self) {
        let every = match self.status.game {
            Some(_) => LOOK_EVERY_IN_GAME,
            None => LOOK_EVERY,
        };
        let watch = &mut self.library_watch;
        if watch.looking || watch.last.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        watch.looking = true;
        let (at, library, tx) = (watch.shown, Arc::clone(&self.library), self.jobs_tx.clone());
        tokio::spawn(async move {
            let listed = read(&*library).await;
            let _ = tx.send(Job::Listed(at, listed)).await;
        });
    }

    /// The first look at a big folder takes seconds, and nothing waits for it.
    pub(crate) fn is_reading_first(&mut self) -> bool {
        let watch = &mut self.library_watch;
        watch.again |= watch.looking && !self.status.library_ready;
        watch.again
    }

    pub(crate) fn on_listed(&mut self, at: u64, listed: Result<Listed>) {
        self.library_watch.looking = false;
        self.library_watch.last = Some(Instant::now());
        if at == self.library_watch.shown {
            if let (false, Ok(listed)) = (self.status.library_ready, &listed) {
                tracing::info!(clips = listed.clips.len(), "library read");
                self.find_older_icons(&listed.clips);
            }
            self.show_library(listed);
        }
        if std::mem::take(&mut self.library_watch.again) {
            self.library_watch.last = None;
        }
    }

    /// Clips from before icons were kept; what was looked for once costs only a look at a list.
    fn find_older_icons(&self, clips: &[ClipRecord]) {
        let games = clips.iter().filter_map(|c| c.game.as_ref());
        let games: BTreeSet<&String> = games.filter(|g| *g != SCREEN).collect();
        let games: Vec<String> = games.into_iter().cloned().collect();
        self.with_icons(move |icons| {
            let found = icons.find_games(&games);
            // The names from earlier days have to be told at every start.
            found || !icons.game_names().is_empty()
        });
    }

    /// A clip that fails does not stop the others. Returns those that were changed.
    pub(crate) async fn change(&mut self, ids: &[String], change: Change) -> Vec<ClipRecord> {
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for id in ids {
            // These need the file that is just being read.
            let edited = matches!(&change, Change::Patch(p) if matches!(**p, ClipPatch::Edit(_)));
            if edited || matches!(&change, Change::Trash) {
                let files = self.ids_of(id);
                self.stop_shrinking(&files).await;
            }
            let library = &self.library;
            let result = match &change {
                Change::Trash if self.is_clip_busy(id) => Err(BUSY),
                Change::Patch(_) if edited && self.is_busy(id) => Err(BUSY),
                Change::Trash => library.trash(id).await,
                Change::Restore => library.restore(id).await,
                Change::Patch(patch) => library.patch(id, (**patch).clone()).await,
            };
            match result {
                Ok(()) => done.extend(self.clip(id)),
                Err(e) => {
                    tracing::debug!(clip = %label::clip(id), "not changed");
                    failed.push(e);
                }
            }
        }
        if let Some(e) = failed.first() {
            let what = match change {
                Change::Trash => "cannot delete clip",
                Change::Restore => "cannot restore clip",
                Change::Patch(_) => "cannot change clip",
            };
            let many = match ids.len() {
                1 => String::new(),
                all => format!("{} of {all}: ", failed.len()),
            };
            self.warn(format!("{many}{what}: {e}"));
        }
        self.refresh_library().await;
        done
    }
}
