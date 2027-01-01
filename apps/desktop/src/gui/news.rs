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

fn groups(r: &Release) -> [(&'static str, &'static [Change]); 4] {
    [
        ("added", r.added),
        ("changed", r.changed),
        ("fixed", r.fixed),
        ("thanks", r.thanks),
    ]
}

fn day((year, month, day): (i32, u32, u32)) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day)
}

fn card(r: &Release, (version, date): (&str, (i32, u32, u32)), open: bool) -> NewsRelease {
    let item = |c: &Change| NewsItem {
        text: lang::get("", c.text).into(),
        section: c.section.into(),
    };
    let group = |(kind, changes): (&str, &[Change])| NewsGroup {
        kind: kind.into(),
        items: model(changes.iter().map(item).collect()),
    };
    let filled = groups(r).into_iter().filter(|(_, c)| !c.is_empty());
    NewsRelease {
        version: version.into(),
        date: day(date).map(text::date).unwrap_or_default().into(),
        installed: version == CURRENT,
        open,
        groups: model(filled.map(group).collect()),
    }
}

/// Only what is out: a build between two versions says nothing about the next one.
fn show(ui: &MainWindow, unfolded: impl Fn(usize, &str) -> bool) {
    let out = RELEASES.iter().filter_map(|r| Some((r, r.out?)));
    let all = out
        .enumerate()
        .map(|(at, (r, out))| card(r, out, unfolded(at, out.0)));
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

/// With the changes that are not out, as they will look after the next update.
#[cfg(test)]
pub fn show_next(ui: &MainWindow) {
    show(ui, |_, _| false);
    let news = ui.global::<News>();
    let mut all: Vec<NewsRelease> = news.get_releases().iter().collect();
    all.iter_mut().for_each(|r| r.installed = false);
    if let Some(next) = RELEASES.iter().find(|r| r.out.is_none()) {
        all.insert(0, card(next, ("0.1.0-alpha.5", (2027, 1, 5)), true));
    }
    if let Some(first) = all.first_mut() {
        (first.installed, first.open) = (true, true);
    }
    news.set_releases(model(all));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{App, T, offscreen::Offscreen};
    use medalcraft_core::config::LANGUAGES;
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};

    fn version(text: &str) -> Version {
        Version::parse(text).expect(text)
    }

    fn changes() -> impl Iterator<Item = &'static Change> {
        RELEASES.iter().flat_map(groups).flat_map(|(_, c)| c)
    }

    #[test]
    fn the_installed_version_is_the_newest_and_older_ones_follow() {
        let out: Vec<_> = RELEASES.iter().filter_map(|r| r.out).collect();
        assert_eq!(
            out[0].0, CURRENT,
            "the version changed: give the first entry of RELEASES its version and day"
        );
        for pair in out.windows(2) {
            assert!(version(pair[0].0) > version(pair[1].0), "{pair:?}");
            assert!(day(pair[0].1) >= day(pair[1].1), "{pair:?}");
        }
        assert!(out.iter().all(|(_, date)| day(*date).is_some()));
        assert!(
            RELEASES[1..].iter().all(|r| r.out.is_some()),
            "only the first can wait"
        );
    }

    #[test]
    fn entries_are_short_and_lead_to_real_pages() {
        for r in RELEASES {
            let count: usize = groups(r).iter().map(|(_, c)| c.len()).sum();
            assert!((1..=15).contains(&count), "{:?}: {count}", r.out);
        }
        let pages = include_str!("../../ui/settings.slint");
        let mut texts = std::collections::BTreeSet::new();
        for c in changes() {
            assert!(
                c.text.ends_with(['.', '!']) && c.text.len() > 10,
                "{}",
                c.text
            );
            assert!(c.text.chars().count() <= 110, "too long: {}", c.text);
            assert!(texts.insert(c.text), "twice: {}", c.text);
            let page = format!("{{ id: \"{}\"", c.section);
            assert!(c.section.is_empty() || pages.contains(&page), "{page}");
        }
    }

    #[test]
    fn every_entry_is_in_polish_and_short_everywhere() {
        for code in &LANGUAGES[1..] {
            lang::use_language(code);
            for c in changes() {
                let text = lang::get("", c.text);
                // A missing text shows in English.
                assert!(*code != "pl" || text != c.text, "{text}");
                assert!(text.chars().count() <= 150, "{code}, too long: {text}");
            }
        }
    }

    /// The file for people and for the page of a release.
    fn changelog() -> String {
        lang::use_language("en");
        let mut out = String::from(
            "\
# Changelog

This file is made from `apps/desktop/src/gui/releases.rs`, like the page \"What's new\" in the program. Do not edit it by hand;
[docs/development.md](docs/development.md#release) says how to refresh it.
The version number is only in `Cargo.toml` (`workspace.package`); the program, the exe file and the installer take it from there.
",
        );
        for r in RELEASES {
            out += &match r.out {
                Some((version, (y, m, d))) => format!("\n## [{version}] - {y}-{m:02}-{d:02}\n"),
                None => "\n## [Unreleased]\n".into(),
            };
            let titles = ["Added", "Changed", "Fixed", "Thanks"];
            for (title, (_, changes)) in titles.iter().zip(groups(r)) {
                if !changes.is_empty() {
                    out += &format!("\n### {title}\n\n");
                }
                for c in changes {
                    out += &format!("- {}\n", lang::get("", c.text));
                }
            }
        }
        out
    }

    /// `MEDALCRAFT_WRITE_CHANGELOG=1` writes the file anew.
    #[test]
    fn the_changelog_says_the_same() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md");
        let text = changelog();
        if std::env::var_os("MEDALCRAFT_WRITE_CHANGELOG").is_some() {
            std::fs::write(&file, &text).unwrap();
        }
        let now = std::fs::read_to_string(&file).unwrap().replace('\r', "");
        assert!(now == text, "make CHANGELOG.md again: docs/development.md");
    }

    #[test]
    fn the_mark_comes_with_an_update_and_goes_after_reading() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("data/news.txt");
        let start = |newcomer, now: &str| Reading::of(file.clone(), newcomer, version(now));
        // From alpha.4, which left no trace; closing without reading changes nothing.
        for _ in 0..2 {
            assert!(start(false, "0.1.0-alpha.5").unread);
            assert!(!file.exists());
        }
        let mut reading = start(false, "0.1.0-alpha.5");
        reading.done();
        assert!(!reading.unread);
        assert!(
            !start(false, "0.1.0-alpha.5").unread,
            "also after a restart"
        );
        // The tenth is newer than the ninth; what came since is unfolded.
        let next = start(false, "0.1.0-alpha.10");
        assert!(next.unread && next.unfolds(1, "0.1.0-alpha.9"));
        assert!(next.unfolds(0, "0.1.0-alpha.10") && !next.unfolds(5, "0.1.0-alpha.5"));
        // Back to an older version, and to the newer one again
        start(false, "0.1.0-alpha.10").done();
        let mut older = start(false, "0.1.0-alpha.5");
        assert!(!older.unread);
        older.done();
        assert!(!start(false, "0.1.0-alpha.10").unread);
        assert!(start(false, "0.1.0").unread, "after the last alpha");
    }

    #[test]
    fn a_newcomer_sees_no_mark_until_the_next_version() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("news.txt");
        assert!(!Reading::of(file.clone(), true, version("1.0.0")).unread);
        assert!(!Reading::of(file.clone(), false, version("1.0.0")).unread);
        assert!(Reading::of(file, false, version("1.1.0")).unread);
    }

    #[test]
    fn a_damaged_file_is_mended_without_a_mark() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("news.txt");
        let long = "9".repeat(100_000);
        for bad in [&b""[..], b"soon", b"\xff\xfe\0", long.as_bytes()] {
            std::fs::write(&file, bad).unwrap();
            assert!(!Reading::of(file.clone(), false, version("1.0.0")).unread);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "1.0.0\n");
        }
        // Nothing can be written there, and nothing breaks.
        let mut folder = Reading::of(dir.path().into(), false, version("1.0.0"));
        assert!(!folder.unread);
        folder.done();
    }

    /// A build between two versions must not tell about what the version on it does not have.
    #[test]
    fn what_is_not_out_is_not_shown() {
        let o = Offscreen::new(960, 620);
        show(&o.ui, |at, _| at == 0);
        let shown: Vec<_> = o.ui.global::<News>().get_releases().iter().collect();
        assert_eq!(
            shown.len(),
            RELEASES.iter().filter(|r| r.out.is_some()).count()
        );
        assert_eq!(shown[0].version, CURRENT);
        assert!(shown[0].installed && shown[0].open && !shown[1].installed);
        let last = shown.last().unwrap();
        assert_eq!(
            (last.version.as_str(), last.groups.row_count()),
            ("0.1.0-alpha.1", 1)
        );
    }

    #[test]
    fn the_side_bar_fits_with_the_largest_sizes() {
        let o = Offscreen::new(960, 620);
        let (app, t) = (o.ui.global::<App>(), o.ui.global::<T>());
        let went = Rc::new(RefCell::new(Vec::new()));
        let to = went.clone();
        app.on_go(move |view| to.borrow_mut().push(view.to_string()));
        o.ui.global::<News>().set_unread(true);
        o.ui.global::<crate::gui::Season>()
            .set_event("winter".into());
        for (text, density, rail, online) in [
            (1.0, 1.0, 72.0, false),
            (0.9, 0.86, 56.0, false),
            (1.4, 1.16, 104.0, false),
            (1.4, 1.16, 104.0, true),
        ] {
            t.set_text(text);
            t.set_density(density);
            t.set_rail(rail);
            app.set_online(online);
            app.set_community(online);
            o.press_nothing();
            o.picture(&format!("rail-{text}-{rail}-{online}"));
            // From the bottom: the profile, the settings and the news
            let items = if online { 7.0 } else { 5.0 };
            let room = (620.0 - 56.0 * text * density - 23.0 - (items + 1.0) * 8.0) / items;
            let item = (rail - 24.0_f32).min(room.floor()).clamp(40.0, 64.0);
            went.borrow_mut().clear();
            let from = if online { item + 8.0 } else { 0.0 };
            for step in 0..2_u8 {
                let y = 620.0 - 12.0 - from - (item + 8.0) * f32::from(step);
                // Both edges, so that nothing lies over it
                o.click(rail / 2.0, y - 3.0);
                o.click(rail / 2.0, y - item + 3.0);
            }
            assert_eq!(
                *went.borrow(),
                ["settings", "settings", "news", "news"],
                "{text} {rail} {online}"
            );
        }
    }

    #[test]
    fn the_page_is_read_with_the_keys_alone() {
        let o = Offscreen::new(960, 620);
        show_next(&o.ui);
        let news = o.ui.global::<News>();
        let opened = Rc::new(RefCell::new(String::new()));
        let to = opened.clone();
        news.on_open_settings(move |s| *to.borrow_mut() = s.into());
        o.ui.global::<App>().set_view("news".into());
        o.press_nothing();
        assert!(news.get_whole() > news.get_page() && news.get_page() > 400.0);
        o.press(Key::DownArrow);
        assert_eq!(news.get_at(), -60.0);
        o.press(Key::End);
        let end = news.get_page() - news.get_whole();
        assert_eq!(news.get_at(), end);
        o.press(Key::PageDown);
        assert_eq!(news.get_at(), end);
        o.press(Key::Home);
        assert_eq!(news.get_at(), 0.0);
        // The newest version folds and unfolds; its first entry leads to the settings.
        let is_open = || news.get_releases().row_data(0).unwrap().open;
        o.press(Key::Tab);
        o.press(Key::Return);
        assert!(!is_open());
        o.press(Key::Return);
        assert!(is_open());
        o.press(Key::Tab);
        o.press(Key::Return);
        let newest = &RELEASES[0];
        let entries = [newest.added, newest.changed, newest.fixed, newest.thanks].concat();
        let links: Vec<&str> = entries.iter().map(|c| c.section).collect();
        let links: Vec<&str> = links.into_iter().filter(|s| !s.is_empty()).collect();
        assert_eq!(*opened.borrow(), links[0]);
        // The focus is never out of sight.
        // The other links of the newest version, then the headings to the oldest one.
        let last = news.get_releases().row_count() - 1;
        for _ in 0..links.len() - 1 + last {
            o.press(Key::Tab);
        }
        o.press(Key::Return);
        assert!(news.get_releases().row_data(last).unwrap().open);
        assert!(news.get_at() < 0.0);
    }
}
