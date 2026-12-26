//! The page "What's new" and the mark in the side bar after an update. The mark is all there
//! is: no window and no message of the system.
//!
//! The version whose changes were read is kept in a file of its own and not in the settings:
//! an older version refuses settings with a key it does not know, and a mark must not stop
//! anybody from going back.
use super::{
    Gui, MainWindow, News, NewsGroup, NewsItem, NewsRelease, Place, lang, model,
    releases::{Change, RELEASES, Release},
    text, with,
};
use chrono::NaiveDate;
use semver::Version;
use slint::{ComponentHandle, Model};
use std::{
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Of the file; no version is longer.
const LONGEST: u64 = 100;

enum Kept {
    Missing,
    Damaged,
    Read(Version),
}

fn kept(file: &Path) -> Kept {
    let mut text = String::new();
    let result = std::fs::File::open(file).and_then(|f| f.take(LONGEST).read_to_string(&mut text));
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Kept::Missing,
        Err(_) => Kept::Damaged,
        Ok(_) => Version::parse(text.trim()).map_or(Kept::Damaged, Kept::Read),
    }
}

fn keep(file: &Path, version: &Version) {
    let write = || {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("tmp");
        std::fs::write(&new, format!("{version}\n"))?;
        std::fs::rename(&new, file)
    };
    if let Err(e) = write() {
        tracing::warn!(error = %e, "the version with read news is not kept");
    }
}

/// Which changes the user has read.
pub struct Reading {
    file: PathBuf,
    current: Version,
    /// The version read last; `None` when nobody knows.
    last: Option<Version>,
    unread: bool,
}

impl Reading {
    /// `newcomer`: nobody has used the application on this computer yet.
    pub fn open(file: PathBuf, newcomer: bool) -> Self {
        let current = Version::parse(CURRENT).expect("the version from Cargo.toml");
        Self::of(file, newcomer, current)
    }

    fn of(file: PathBuf, newcomer: bool, current: Version) -> Self {
        let (last, unread) = match kept(&file) {
            // Up to 0.1.0-alpha.4 there was no such file.
            Kept::Missing if !newcomer => (None, true),
            Kept::Read(v) => {
                // After a return to an older version nothing is new, and the file stays.
                let newer = current > v;
                (Some(v), newer)
            }
            // A damaged file is mended quietly.
            Kept::Missing | Kept::Damaged => {
                keep(&file, &current);
                (Some(current.clone()), false)
            }
        };
        Self {
            file,
            current,
            last,
            unread,
        }
    }

    fn done(&mut self) {
        if std::mem::take(&mut self.unread) {
            keep(&self.file, &self.current);
        }
    }

    /// The newest one, and all that came since the last reading.
    fn unfolds(&self, at: usize, version: &str) -> bool {
        let since = |last: &Version| Version::parse(version).is_ok_and(|v| v > *last);
        at == 0 || (self.unread && self.last.as_ref().is_some_and(since))
    }
}

fn groups(r: &Release) -> [(&'static str, &'static [Change]); 3] {
    [
        ("added", r.added),
        ("changed", r.changed),
        ("fixed", r.fixed),
    ]
}

fn day((year, month, day): (i32, u32, u32)) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day)
}

/// Only what is out: a build between two versions says nothing about the next one.
fn show(ui: &MainWindow, unfolded: impl Fn(usize, &str) -> bool) {
    let item = |c: &Change| NewsItem {
        text: lang::get("", c.text).into(),
        section: c.section.into(),
    };
    let group = |(kind, changes): (&str, &[Change])| NewsGroup {
        kind: kind.into(),
        items: model(changes.iter().map(item).collect()),
    };
    let out = RELEASES.iter().filter_map(|r| Some((r, r.out?)));
    let all = out.enumerate().map(|(at, (r, (version, date)))| {
        let filled = groups(r).into_iter().filter(|(_, c)| !c.is_empty());
        NewsRelease {
            version: version.into(),
            date: day(date).map(text::date).unwrap_or_default().into(),
            installed: version == CURRENT,
            open: unfolded(at, version),
            groups: model(filled.map(group).collect()),
        }
    });
    ui.global::<News>().set_releases(model(all.collect()));
}

impl Gui {
    pub(super) fn show_news(&self) {
        show(&self.ui, |at, version| self.reading.unfolds(at, version));
        self.ui.global::<News>().set_unread(self.reading.unread);
    }

    /// In another language, with the same versions unfolded.
    pub(super) fn relabel_news(&self) {
        let news = self.ui.global::<News>();
        let old = news.get_releases();
        show(&self.ui, |at, _| old.row_data(at).is_some_and(|r| r.open));
        news.set_at(0.0);
    }

    pub(super) fn read_news(&mut self) {
        self.reading.done();
        self.ui.global::<News>().set_unread(false);
    }
}

pub fn connect(ui: &MainWindow) {
    ui.global::<News>().on_open_settings(|section| {
        with(|g| {
            g.go(Place::new("settings", ""));
            g.ui.global::<super::Form>().set_section(section);
        });
    });
}
