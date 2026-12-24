//! Entries on their way to the disk.
use crate::{
    Terminal,
    files::{Files, Limits},
    filter::Filter,
    is_urgent,
    repeats::Repeats,
};
use chrono::{DateTime, Local};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::Write as _,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tracing::Level;

const LONGEST: usize = 4096;
/// Errors have some more places when the queue is full.
const FOR_ERRORS: usize = 256;
/// Lines kept in the memory while there is no file to write to.
const KEPT: usize = 2000;
/// How often a folder that does not work is tried and repeats are summed up.
const RETRY: Duration = Duration::from_secs(20);
pub(crate) const THREAD: &str = "logs";

pub(crate) struct Entry {
    level: Level,
    at: DateTime<Local>,
    target: String,
    message: String,
    fields: Vec<(&'static str, String)>,
    terminal: bool,
}

impl Entry {
    pub fn new(
        level: Level,
        target: &str,
        message: String,
        fields: Vec<(&'static str, String)>,
        terminal: bool,
    ) -> Self {
        Self {
            level,
            at: Local::now(),
            target: target.to_owned(),
            message,
            fields,
            terminal,
        }
    }

    /// Every value is cleaned alone, so a path in one of them does not eat the next one.
    fn text(&self, filter: &Filter) -> String {
        let clean = || {
            let mut text = filter.clean(&self.message);
            for (name, value) in &self.fields {
                let _ = write!(text, " {}", filter.clean(&format!("{name}={value}")));
            }
            text.trim_end().replace('\n', "\n    ")
        };
        catch_unwind(AssertUnwindSafe(clean)).unwrap_or_else(|_| "<unreadable>".into())
    }
}

#[derive(Default)]
struct State {
    entries: VecDeque<Entry>,
    lost: u64,
    folder: Option<PathBuf>,
    stop: bool,
    pushed: u64,
    written: u64,
}

#[derive(Default)]
pub(crate) struct Queue {
    state: Mutex<State>,
    wake: Condvar,
    done: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Never waits; what does not fit is counted.
    pub fn push(&self, entry: Entry) {
        let more = if is_urgent(entry.level) {
            FOR_ERRORS
        } else {
            0
        };
        let mut state = self.lock();
        if state.entries.len() >= LONGEST + more {
            state.lost += 1;
            return;
        }
        state.entries.push_back(entry);
        state.pushed += 1;
        drop(state);
        self.wake.notify_one();
    }

    pub fn open(&self, folder: &Path) {
        self.lock().folder = Some(folder.into());
        self.wake.notify_one();
    }

    /// True when everything pushed before is written.
    pub fn flush(&self, patience: Duration) -> bool {
        if std::thread::current().name() == Some(THREAD) {
            return false;
        }
        let state = self.lock();
        let wanted = state.pushed;
        let waited = self
            .done
            .wait_timeout_while(state, patience, |s| s.written < wanted);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }

    /// Writes also the summaries of repeats. Later entries are written as before.
    pub fn stop(&self, patience: Duration) {
        let mut state = self.lock();
        state.stop = true;
        state.pushed += 1;
        drop(state);
        self.wake.notify_one();
        self.flush(patience);
    }
}

/// Starts the only thread that touches the files.
pub(crate) fn write(
    queue: Arc<Queue>,
    filter: Filter,
    run: String,
    header: String,
    limits: Limits,
    terminal: Option<Terminal>,
) {
    let mut writer = Writer {
        filter,
        started: Local::now(),
        repeats: Repeats::default(),
        kept: VecDeque::new(),
        lost: 0,
        files: None,
        retry: None,
        terminal,
    };
    let work = move || {
        loop {
            let mut state = queue.lock();
            let nothing = |s: &mut State| s.entries.is_empty() && !s.stop && s.folder.is_none();
            state = if writer.repeats.waiting() || writer.retry.is_some() {
                let waited = queue.wake.wait_timeout_while(state, RETRY, nothing);
                waited.unwrap_or_else(PoisonError::into_inner).0
            } else {
                let waited = queue.wake.wait_while(state, nothing);
                waited.unwrap_or_else(PoisonError::into_inner)
            };
            let entries = std::mem::take(&mut state.entries);
            let lost = std::mem::take(&mut state.lost);
            let stop = std::mem::take(&mut state.stop);
            let folder = state.folder.take();
            let pushed = state.pushed;
            drop(state);
            if let Some(folder) = folder {
                let files = Files::new(folder, run.clone(), header.clone(), limits);
                writer.files = Some(files);
                writer.retry = None;
            }
            writer.write(entries, lost, stop);
            queue.lock().written = pushed;
            queue.done.notify_all();
        }
    };
    // Without the thread the queue fills up and nothing else happens.
    let _ = std::thread::Builder::new().name(THREAD.into()).spawn(work);
}

struct Writer {
    filter: Filter,
    started: DateTime<Local>,
    repeats: Repeats,
    /// Lines that are not in a file yet.
    kept: VecDeque<String>,
    lost: u64,
    files: Option<Files>,
    /// The folder does not work; the time of the next attempt.
    retry: Option<Instant>,
    terminal: Option<Terminal>,
}

impl Writer {
    fn write(&mut self, entries: VecDeque<Entry>, lost: u64, stop: bool) {
        let mut urgent = stop;
        for entry in entries {
            let text = entry.text(&self.filter);
            let line = self.line(entry.at, entry.level, &entry.target, &text);
            if entry.terminal {
                self.print(&line);
            } else if self.repeats.passes(entry.level, &text, Instant::now()) {
                urgent |= is_urgent(entry.level);
                self.keep(line);
            }
        }
        for text in self.repeats.finished(Instant::now(), stop) {
            let line = self.line(Local::now(), Level::INFO, "logs", &text);
            self.keep(line);
        }
        self.lost += lost;
        self.save(urgent);
    }

    fn line(&self, at: DateTime<Local>, level: Level, target: &str, text: &str) -> String {
        let passed = (at - self.started).as_seconds_f64();
        let target = target.strip_prefix("medalcraft_").unwrap_or(target);
        let clock = at.format("%H:%M:%S%.3f");
        format!("{clock} {passed:+.3} {level:<5} {target}: {text}\n")
    }

    fn print(&self, line: &str) {
        let bytes = line.as_bytes();
        let _ = match self.terminal {
            Some(Terminal::Output) => std::io::stdout().write_all(bytes),
            Some(Terminal::Errors) => std::io::stderr().write_all(bytes),
            None => Ok(()),
        };
    }

    fn keep(&mut self, line: String) {
        if self.kept.len() >= KEPT {
            self.kept.pop_front();
            self.lost += 1;
        }
        self.kept.push_back(line);
    }

    fn save(&mut self, urgent: bool) {
        let Some(files) = &mut self.files else {
            return;
        };
        let soon = self.retry.is_some_and(|at| Instant::now() < at);
        if soon || self.kept.is_empty() && self.lost == 0 {
            return;
        }
        let mut text = String::new();
        if self.lost > 0 {
            let _ = writeln!(text, "({} entries lost)", self.lost);
        }
        text.extend(self.kept.iter().map(String::as_str));
        if files.write(&text).is_err() {
            self.retry = Some(Instant::now() + RETRY);
            return;
        }
        if urgent {
            files.sync();
        }
        self.kept.clear();
        self.lost = 0;
        self.retry = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(level: Level) -> Entry {
        Entry::new(level, "medalcraft_x", "text".into(), vec![], false)
    }

    #[test]
    fn a_full_queue_counts_what_it_drops_and_has_places_for_errors() {
        // Nobody writes, as with a disk that hangs.
        let queue = Queue::default();
        let begin = Instant::now();
        for _ in 0..LONGEST + 1000 {
            queue.push(entry(Level::DEBUG));
        }
        queue.push(entry(Level::ERROR));
        assert!(begin.elapsed() < Duration::from_secs(2));
        let state = queue.lock();
        assert_eq!((state.entries.len(), state.lost), (LONGEST + 1, 1000));
        drop(state);
        assert!(!queue.flush(Duration::from_millis(10)));
    }

    #[test]
    fn lost_entries_are_written_down() {
        let dir = tempfile::tempdir().unwrap();
        let queue = Arc::new(Queue::default());
        for _ in 0..LONGEST + 7 {
            queue.push(entry(Level::DEBUG));
        }
        queue.open(dir.path());
        write(
            queue.clone(),
            Filter::default(),
            "20261224-120000-abcdef".into(),
            "head\n".into(),
            Limits::default(),
            None,
        );
        queue.stop(Duration::from_secs(5));
        let files = crate::files::list(dir.path());
        let text = std::fs::read_to_string(&files[0].0).unwrap();
        assert!(text.starts_with("head\n(7 entries lost)\n"), "{text}");
        assert!(text.contains("DEBUG x: text\n"), "{text}");
    }
}
