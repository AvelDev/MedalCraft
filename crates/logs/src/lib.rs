//! What the application writes about itself, for whoever repairs it.
//!
//! Entries of `tracing` wait in a bounded queue, and one thread cleans them of private
//! things ([`filter`]), quiets repetitions and writes them. The caller never waits for a
//! disk. Nothing here is ever sent anywhere; the user makes a [`report`] by hand.

mod crash;
mod files;
pub mod filter;
mod queue;
mod repeats;
pub mod report;
mod run;
mod session;

pub use files::Limits;
pub use run::Ended;

use filter::Filter;
use queue::{Entry, Queue};
use std::{
    fmt::{self, Write},
    path::Path,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};
use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{EnvFilter, Layer, layer::Context, prelude::*};

/// Our crates tell a lot, the libraries only what is wrong.
const TO_FILE: &str = "warn,medalcraft=debug,ffmpeg=debug";
const TO_TERMINAL: &str = "warn,medalcraft=info";

/// How long the end of the program and a panic wait for the disk.
const PATIENCE: Duration = Duration::from_secs(2);

static LOGS: OnceLock<Logs> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    Output,
    Errors,
}

/// Collects entries from now on. They stay in the memory until [`open`] gives a folder, so
/// a second copy of the program that only wakes the first one leaves no file.
///
/// `RUST_LOG` chooses what goes to the terminal and `MEDALCRAFT_LOG` what goes to a file.
pub fn start(terminal: Terminal, about: &str) {
    let logs = LOGS.get_or_init(|| {
        let filter = Filter::of_this_computer();
        Logs::new(filter, about, Limits::default(), Some(terminal))
    });
    let filter = |name, default| {
        let chosen = std::env::var(name).ok();
        let chosen = chosen.and_then(|f| EnvFilter::try_new(f).ok());
        chosen.unwrap_or_else(|| EnvFilter::new(default))
    };
    let _ = tracing_subscriber::registry()
        .with(
            logs.layer(false)
                .with_filter(filter("MEDALCRAFT_LOG", TO_FILE)),
        )
        .with(
            logs.layer(true)
                .with_filter(filter("RUST_LOG", TO_TERMINAL)),
        )
        .try_init();
    crash::hook(logs.queue.clone());
}

/// Writes to this folder and tells how the run before this one ended, when not as usual.
pub fn open(folder: &Path) -> Option<Ended> {
    let previous = LOGS.get()?.open(folder);
    if let Some((run, how)) = &previous {
        match how {
            Ended::WithSystem => tracing::info!(run, "the previous run ended with the system"),
            Ended::Panic => tracing::warn!(run, "there was a panic in the previous run"),
            Ended::Suddenly => tracing::warn!(run, "the previous run ended suddenly"),
            Ended::Exception(what) => tracing::warn!(run, what, "the previous run crashed"),
        }
    }
    previous.map(|(_, how)| how)
}

/// Waits a moment until everything said so far is written.
pub fn flush() {
    if let Some(logs) = LOGS.get() {
        logs.queue.flush(PATIENCE);
    }
}

/// The usual end of the program.
pub fn finish() {
    if let Some(logs) = LOGS.get() {
        logs.finish();
    }
}

struct Logs {
    queue: Arc<Queue>,
    run: String,
    note: Mutex<Option<run::Note>>,
}

impl Logs {
    fn new(filter: Filter, about: &str, limits: Limits, terminal: Option<Terminal>) -> Self {
        let now = chrono::Local::now();
        let run = format!("{}-{:06x}", now.format("%Y%m%d-%H%M%S"), number());
        let started = now.format("%Y-%m-%d %H:%M:%S");
        let header = format!("{about}\nrun {run}\nstarted {started}\n\n");
        let queue = Arc::new(Queue::default());
        queue::write(queue.clone(), filter, run.clone(), header, limits, terminal);
        Self {
            queue,
            run,
            note: Mutex::default(),
        }
    }

    fn layer(&self, terminal: bool) -> Entries {
        Entries {
            queue: self.queue.clone(),
            terminal,
        }
    }

    fn open(&self, folder: &Path) -> Option<(String, Ended)> {
        let (previous, note) = run::Note::start(folder, &self.run, &session::name());
        self.queue.open(folder);
        if let Some(note) = &note {
            crash::watch(note);
        }
        *self.note.lock().unwrap_or_else(PoisonError::into_inner) = note;
        previous
    }

    fn finish(&self) {
        self.queue.stop(PATIENCE);
        let mut note = self.note.lock().unwrap_or_else(PoisonError::into_inner);
        // After a panic the note stays, and the next run offers a report.
        if let Some(note) = note.take()
            && !crash::happened()
        {
            crash::unwatch();
            note.remove();
        }
    }
}

/// Tells runs of the same second apart.
fn number() -> u32 {
    use std::hash::{BuildHasher, RandomState};
    let random = RandomState::new().hash_one(std::process::id());
    (random & 0xff_ffff) as u32
}

/// Puts entries into the queue; everything slow is done on the other side.
struct Entries {
    queue: Arc<Queue>,
    terminal: bool,
}

impl<S: Subscriber> Layer<S> for Entries {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut text = Text::default();
        event.record(&mut text);
        let meta = event.metadata();
        self.queue.push(Entry::new(
            *meta.level(),
            meta.target(),
            text.message,
            text.fields,
            self.terminal,
        ));
    }
}

#[derive(Default)]
struct Text {
    message: String,
    fields: Vec<(&'static str, String)>,
}

impl Visit for Text {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let mut text = String::new();
        let _ = write!(text, "{value:?}");
        match field.name() {
            "message" => self.message = text,
            // Source files of libraries, added to the entries of the `log` crate.
            name if name.starts_with("log.") => {}
            name => self.fields.push((name, text)),
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        let mut text = value.to_string();
        let mut cause = value.source();
        while let Some(e) = cause {
            let _ = write!(text, ": {e}");
            cause = e.source();
        }
        self.record_debug(field, &format_args!("{text}"));
    }
}

fn is_urgent(level: Level) -> bool {
    level == Level::ERROR
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn logs() -> Logs {
        let mut filter = Filter::default();
        filter.hide("Hiddenuser", "<user>");
        Logs::new(filter, "MedalCraft test", Limits::default(), None)
    }

    fn all(folder: &Path) -> String {
        let read = |(path, _)| fs::read_to_string(path).unwrap();
        files::list(folder).into_iter().map(read).collect()
    }

    fn with(logs: &Logs, run: impl FnOnce()) {
        let layers = tracing_subscriber::registry().with(logs.layer(false));
        tracing::subscriber::with_default(layers, run);
    }

    #[test]
    fn entries_are_clean_and_wait_for_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let logs = logs();
        with(&logs, || {
            tracing::info!(frames = 12, "before the folder");
            assert!(logs.queue.flush(PATIENCE));
            logs.open(dir.path());
            let file = std::path::PathBuf::from(r"C:\Users\Hiddenuser\My game\x.mp4");
            tracing::warn!(file = ?file, name = "hiddenuser", code = 5, "lost\nsecond line");
            tracing::error!("cannot open {}: broken", file.display());
        });
        logs.finish();
        let text = all(dir.path());
        assert!(text.starts_with("MedalCraft test\nrun "), "{text}");
        assert!(text.contains("before the folder frames=12"), "{text}");
        assert!(
            text.contains("file=\"<path>\" name=<user> code=5"),
            "{text}"
        );
        assert!(text.contains("cannot open <path>: broken"), "{text}");
        let clean = !text.to_lowercase().contains("hiddenuser") && !text.contains("game");
        assert!(clean, "{text}");
        let left = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 1, "the note is gone");
    }

    #[test]
    fn a_folder_in_which_nothing_can_be_written_is_no_trouble() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        fs::write(&folder, "").unwrap();
        let logs = logs();
        logs.open(&folder);
        with(&logs, || {
            for n in 0..10_000 {
                tracing::error!("{}", "x".repeat(n % 97));
            }
        });
        logs.finish();
        assert_eq!(fs::read(&folder).unwrap(), b"");
    }

    #[test]
    fn numbers_in_repeated_entries_do_not_fill_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let logs = logs();
        logs.open(dir.path());
        with(&logs, || {
            for n in 0..1000 {
                tracing::warn!(n, "lost packet");
            }
        });
        logs.finish();
        let text = all(dir.path());
        assert_eq!(text.matches("lost packet n=").count(), 6, "{text}");
        assert!(text.contains("repeated 995 more times"), "{text}");
    }
}
