//! Polling game detector. Runs with normal user rights: no injection, hooks or driver
//! access. A process is examined once, when it appears; later only its window and its use of
//! the graphics card may change what is known about it.
use crate::{
    catalog::{Classification, GameCatalog, ProcessFacts, Verdict, plain_unreal},
    processes::{Row, Table},
    stores::Stores,
    traces::{self, Hint, Judgement, Load, Traces},
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    detection::{Evidence, GameDetector, GameEvent, GameWindow, ProcessInfo, Unsure},
    media::ProcessIdentity,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::gpu::Meter;
#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
use drm::Meter;

/// A game installed a moment ago is missing in lists read earlier.
const STORES_AGE: Duration = Duration::from_secs(60);
/// How far up a window looks for the game it belongs to.
const GENERATIONS: usize = 4;

pub struct ProcessGameDetector {
    poll: Duration,
    state: Arc<Mutex<Watcher>>,
}

impl ProcessGameDetector {
    pub fn new(catalog: GameCatalog, poll: Duration) -> Result<Self> {
        Ok(Self {
            poll,
            state: Arc::new(Mutex::new(Watcher::new(catalog)?)),
        })
    }

    async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Watcher) -> T + Send + 'static,
    ) -> Result<T> {
        let state = Arc::clone(&self.state);
        tokio::task::spawn_blocking(move || {
            let mut state = state
                .lock()
                .map_err(|_| Error::InvalidState("process table poisoned"))?;
            Ok(question(&mut state))
        })
        .await
        .map_err(|e| Error::backend(format!("process scan: {e}")))?
    }
}

/// A window of any program.
#[derive(Clone, Copy, Debug)]
struct Shown {
    pid: u32,
    window: GameWindow,
    area: u64,
    whole_screen: bool,
}

/// `None` where nobody may ask about the windows of others (Wayland) or there are none.
fn windows() -> Option<Vec<Shown>> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    let list = crate::windows::game_windows::list();
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    let list = match crate::linux::kwin::windows() {
        Some(windows) => windows.iter().map(Into::into).collect(),
        None => crate::linux::x11::windows(),
    };
    #[cfg(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    ))]
    {
        let shown = list.iter().map(|w| Shown {
            pid: w.pid,
            window: w.window,
            area: w.area,
            whole_screen: w.whole_screen,
        });
        (!list.is_empty()).then(|| shown.collect())
    }
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    None
}

fn foreground_pid() -> Option<u32> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    return crate::windows::foreground_pid();
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    return crate::linux::kwin::active_pid().or_else(crate::linux::x11::active_pid);
    #[cfg(not(any(
        all(target_os = "linux", feature = "linux-native"),
        all(target_os = "windows", feature = "windows-native")
    )))]
    None
}

/// Lower-case paths of the programs that Windows took for games.
pub(crate) fn marked() -> HashSet<String> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    return crate::windows::stores::marked();
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    HashSet::new()
}

/// What the program calls itself.
fn title(program: &Path, traces: &Traces) -> Option<String> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    let product = || crate::windows::stores::product(&program.to_string_lossy());
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    let product = || {
        let _ = program;
        None
    };
    traces.title.clone().or_else(product)
}

/// Whether the program has the graphics card open at all.
fn opened_card(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        #[cfg(feature = "linux-native")]
        if crate::linux::sandbox::inside() {
            return false;
        }
        let files = std::fs::read_dir(format!("/proc/{pid}/fd"));
        files.is_ok_and(|files| {
            let mut places = files.flatten().filter_map(|f| f.path().read_link().ok());
            places.any(|p| is_card(&p))
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        false
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_card(file: &Path) -> bool {
    let file = file.to_string_lossy();
    file.starts_with("/dev/dri/") || file.starts_with("/dev/nvidia")
}

/// Use of the graphics card by one process, from `/proc`.
#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
mod drm {
    use super::{HashMap, Instant, Load};

    #[derive(Debug)]
    pub struct Meter {
        pid: u32,
        last: (Instant, u64, u64),
    }

    fn time(pid: u32) -> Option<(u64, u64)> {
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        if crate::linux::sandbox::inside() {
            return None;
        }
        let files = std::fs::read_dir(format!("/proc/{pid}/fdinfo")).ok()?;
        // A client may have many descriptors, and each one tells all its time.
        let clients: HashMap<String, (u64, u64)> = files
            .flatten()
            .filter_map(|f| crate::traces::drm_time(&std::fs::read_to_string(f.path()).ok()?))
            .map(|(client, draws, decodes)| (client, (draws, decodes)))
            .collect();
        (!clients.is_empty()).then(|| {
            let all = clients.values();
            all.fold((0, 0), |sum, c| (sum.0 + c.0, sum.1 + c.1))
        })
    }

    impl Meter {
        pub fn new(pid: u32) -> Option<Self> {
            let (draws, decodes) = time(pid)?;
            Some(Self {
                pid,
                last: (Instant::now(), draws, decodes),
            })
        }

        pub fn read(&mut self) -> Option<Load> {
            let (draws, decodes) = time(self.pid)?;
            let (at, old_draws, old_decodes) = self.last;
            self.last = (Instant::now(), draws, decodes);
            let nanoseconds = at.elapsed().as_nanos().max(1) as f32;
            let part = |new: u64, old: u64| new.saturating_sub(old) as f32 * 100. / nanoseconds;
            Some(Load {
                draws: part(draws, old_draws),
                decodes: part(decodes, old_decodes),
            })
        }
    }
}

/// A program that nobody knows, but that has a window.
#[derive(Debug)]
struct Suspect {
    traces: Traces,
    marked: bool,
    meter: Option<Meter>,
    /// Scans in a row in which it looked like a game.
    likely: u32,
    /// Its name, once the user has to say. Stays until the program ends.
    ask: Option<String>,
}

#[derive(Debug)]
struct Entry {
    row: Row,
    exe: Option<String>,
    verdict: Verdict,
    suspect: Option<Suspect>,
}

impl Entry {
    fn identity(&self) -> ProcessIdentity {
        ProcessIdentity {
            pid: self.row.pid,
            started_at_unix_ms: self.row.started_at_unix_ms,
        }
    }

    fn game(&self) -> Option<&Classification> {
        match &self.verdict {
            Verdict::Game(c) => Some(c),
            _ => None,
        }
    }
}

struct Watcher {
    catalog: GameCatalog,
    table: Table,
    stores: Stores,
    stores_read: Instant,
    entries: HashMap<u32, Entry>,
    /// Games reported before, so that one keeps its process while it runs.
    reported: Vec<ProcessInfo>,
}

impl Watcher {
    fn new(catalog: GameCatalog) -> Result<Self> {
        Ok(Self {
            catalog,
            table: Table::new()?,
            stores: Stores::load(),
            stores_read: Instant::now(),
            entries: HashMap::new(),
            reported: Vec::new(),
        })
    }

    fn refresh_stores(&mut self) {
        if self.stores_read.elapsed() > STORES_AGE {
            self.stores = Stores::load();
            self.stores_read = Instant::now();
        }
    }

    fn scan(&mut self) -> (Vec<ProcessInfo>, Vec<Unsure>) {
        self.follow_processes();
        let shown = windows();
        self.examine(shown.as_deref());
        let games = self.games(shown.as_deref());
        self.reported.clone_from(&games);
        (games, self.unsure())
    }

    fn unsure(&self) -> Vec<Unsure> {
        let asked = self.entries.values().filter_map(|e| {
            let name = e.suspect.as_ref()?.ask.clone()?;
            match &e.verdict {
                Verdict::Open { file, .. } => Some(Unsure {
                    file: file.clone(),
                    name,
                }),
                _ => None,
            }
        });
        let mut unsure: Vec<Unsure> = asked.collect();
        unsure.sort_by(|a, b| a.file.cmp(&b.file));
        unsure.dedup_by(|a, b| a.file == b.file);
        unsure
    }

    fn follow_processes(&mut self) {
        let rows = self.table.refresh();
        self.follow(rows);
    }

    fn follow(&mut self, rows: Vec<Row>) {
        // This program runs too, so the system did not answer: the games did not end.
        if rows.is_empty() {
            tracing::warn!("the system gave no list of programs");
            return;
        }
        let mut old = std::mem::take(&mut self.entries);
        for row in rows {
            let same =
                |e: &Entry| e.row == row && (e.game().is_some() || self.table.is_settled(&row));
            let entry = old.remove(&row.pid).filter(same);
            let entry = entry.unwrap_or_else(|| self.meet(row));
            self.entries.insert(entry.row.pid, entry);
        }
    }

    /// Everything that can be said about a new process without its window.
    fn meet(&self, row: Row) -> Entry {
        let facts = self.table.describe(&row);
        let mut entry = Entry {
            verdict: self.catalog.classify(&facts, &self.stores),
            exe: crate::catalog::real_program(&facts),
            suspect: None,
            row,
        };
        let identity = entry.identity();
        match &mut entry.verdict {
            // A program that behaved like a game before the detector was started again.
            Verdict::Open { file, runtime, .. } => {
                let mut known = self.reported.iter();
                if let Some(known) = known.find(|g| g.identity == identity && g.why.is_behaviour())
                {
                    entry.verdict = Verdict::Game(Classification {
                        name: known.name.clone(),
                        why: known.why,
                        file: file.clone(),
                        runtime: *runtime,
                        steam_app_id: None,
                    });
                }
            }
            Verdict::Game(c) => better_name(c, &facts),
            _ => {}
        }
        entry
    }

    fn examine(&mut self, shown: Option<&[Shown]>) {
        let mut seen: HashMap<u32, bool> = HashMap::new();
        match shown {
            Some(windows) => {
                for w in windows.iter().filter(|w| !w.window.minimized) {
                    *seen.entry(w.pid).or_default() |= w.whole_screen;
                }
            }
            None => seen.extend(self.entries.keys().map(|pid| (*pid, false))),
        }
        for (pid, whole_screen) in seen {
            let Some(mut entry) = self.entries.remove(&pid) else {
                continue;
            };
            if matches!(entry.verdict, Verdict::Open { .. }) {
                self.examine_one(&mut entry, shown.is_some().then_some(whole_screen));
            }
            self.entries.insert(pid, entry);
        }
    }

    fn examine_one(&mut self, entry: &mut Entry, whole_screen: Option<bool>) {
        let Verdict::Open {
            name,
            file,
            runtime,
            real,
        } = entry.verdict.clone()
        else {
            return;
        };
        let game = |name: Option<String>, own: String, why| {
            Verdict::Game(Classification {
                name: name.unwrap_or(own),
                why,
                file,
                runtime,
                steam_app_id: None,
            })
        };
        if entry.suspect.is_none() {
            let place = real.to_string_lossy().replace('\\', "/");
            let traces = traces::look(&real);
            if let Some(found) = crate::stores::beside(&real) {
                let title = found.name.or_else(|| title(&real, &traces));
                entry.verdict = game(title, name, found.why);
                return;
            }
            if traces.web {
                entry.verdict = Verdict::No;
                return;
            }
            let marked = marked().contains(&place.to_lowercase());
            // It may be new in its store. The first look compared it with the older lists.
            if traces.engine || marked || whole_screen == Some(true) {
                self.refresh_stores();
                if let Some(found) = self.stores.owner(&place) {
                    entry.verdict = game(found.name, name, found.why);
                    return;
                }
            }
            entry.suspect = Some(Suspect {
                traces,
                marked,
                meter: None,
                likely: 0,
                ask: None,
            });
        }
        let Some(suspect) = entry.suspect.as_mut().filter(|s| s.ask.is_none()) else {
            return;
        };
        let hint = if suspect.traces.engine {
            Hint::Engine
        } else if suspect.marked {
            Hint::Marked
        } else {
            Hint::None
        };
        if hint == Hint::None && whole_screen != Some(true) {
            suspect.meter = None;
            suspect.likely = 0;
            return;
        }
        let mut load = match &mut suspect.meter {
            Some(meter) => meter.read(),
            None => {
                suspect.meter = Meter::new(entry.row.pid);
                None
            }
        };
        // Wayland with a driver that does not tell the use: an open card has to do.
        if hint == Hint::Engine
            && whole_screen.is_none()
            && suspect.meter.is_none()
            && opened_card(entry.row.pid)
        {
            load = Some(Load {
                draws: 100.,
                decodes: 0.,
            });
        }
        match traces::judge(hint, whole_screen, load) {
            Judgement::Game => {
                let why = match hint {
                    Hint::Engine => Evidence::Engine,
                    _ => Evidence::Windows,
                };
                entry.verdict = game(title(&real, &suspect.traces), name, why);
                entry.suspect = None;
            }
            Judgement::Maybe => {
                suspect.likely += 1;
                if suspect.likely >= traces::SURE_AFTER {
                    suspect.ask = Some(title(&real, &suspect.traces).unwrap_or(name));
                    suspect.meter = None;
                }
            }
            Judgement::No => suspect.likely = 0,
        }
    }

    /// The process itself or the closest one above it that is a part of a game.
    fn part_of(&self, pid: u32) -> Option<&Entry> {
        let mut at = pid;
        for _ in 0..GENERATIONS {
            let entry = self.entries.get(&at)?;
            if entry.game().is_some() {
                return Some(entry);
            }
            at = entry.row.parent;
        }
        None
    }

    fn descends(&self, pid: u32, from: u32) -> bool {
        let mut at = Some(pid);
        for _ in 0..=GENERATIONS {
            if at == Some(from) {
                return true;
            }
            at = at.and_then(|p| self.entries.get(&p)).map(|e| e.row.parent);
        }
        false
    }

    /// One entry for each title. Many games consist of a few programs.
    fn games(&self, shown: Option<&[Shown]>) -> Vec<ProcessInfo> {
        let mut best: HashMap<u32, &Shown> = HashMap::new();
        for w in shown.unwrap_or_default() {
            if let Some(owner) = self.part_of(w.pid) {
                let old = best.entry(owner.row.pid).or_insert(w);
                if w.area > old.area {
                    *old = w;
                }
            }
        }
        let parts = self.entries.values();
        let mut parts: Vec<Part> = parts.filter_map(|e| Some((e, e.game()?))).collect();
        parts.sort_by_key(|(e, _)| (e.row.started_at_unix_ms, e.row.pid));
        let mut titles: Vec<(String, Vec<Part>)> = Vec::new();
        for part in parts {
            let title = part.1.name.to_lowercase();
            match titles.iter_mut().find(|(t, _)| *t == title) {
                Some((_, parts)) => parts.push(part),
                None => titles.push((title, vec![part])),
            }
        }
        let main = |parts: &[Part]| {
            let index = self.main_part(parts, |e| best.get(&e.row.pid).map_or(0, |w| w.area));
            // A program of a store that works in the background has no window.
            if index.is_none()
                && cfg!(windows)
                && shown.is_some()
                && parts.iter().all(|(_, c)| c.why != Evidence::Added)
            {
                return None;
            }
            Some(index.unwrap_or(0))
        };
        let mut games = Vec::new();
        for (_, parts) in titles {
            let Some((entry, class)) = main(&parts).map(|i| parts[i]) else {
                continue;
            };
            let window = parts
                .iter()
                .filter(|(e, _)| self.descends(e.row.pid, entry.row.pid))
                .filter_map(|(e, _)| best.get(&e.row.pid))
                .max_by_key(|w| w.area);
            games.push(ProcessInfo {
                identity: entry.identity(),
                name: class.name.clone(),
                file: class.file.clone(),
                why: class.why,
                executable: entry.exe.clone().map(PathBuf::from).unwrap_or_default(),
                parent: self.entries.get(&entry.row.parent).map(Entry::identity),
                runtime: class.runtime,
                protected: self.is_protected(entry, class),
                steam_app_id: class.steam_app_id.clone(),
                window: window.map(|w| w.window),
            });
        }
        games
    }

    /// The disk is asked once for each game.
    fn is_protected(&self, entry: &Entry, class: &Classification) -> bool {
        let identity = entry.identity();
        let mut reported = self.reported.iter();
        match reported.find(|g| g.identity == identity) {
            Some(known) => known.protected,
            None => {
                let program = Path::new(entry.exe.as_deref().unwrap_or_default());
                crate::catalog::is_protected(&class.file, program)
            }
        }
    }

    /// The program that draws, not the one that started it. It stays the same as long as it
    /// has a window. `None` when no part has or had one.
    fn main_part(&self, parts: &[Part], area: impl Fn(&Entry) -> u64) -> Option<usize> {
        let before = parts.iter().position(|(e, _)| {
            let mut reported = self.reported.iter();
            reported.any(|g| g.identity == e.identity())
        });
        if before.is_some_and(|i| area(parts[i].0) > 0) {
            return before;
        }
        let mut drawing = Vec::from_iter(0..parts.len());
        drawing.retain(|i| area(parts[*i].0) > 0);
        // Ties go to the oldest.
        drawing.sort_by_key(|i| std::cmp::Reverse(area(parts[*i].0)));
        drawing.first().copied().or(before)
    }

    /// The game in front, or just the program in front.
    fn foreground(&self) -> Option<ProcessIdentity> {
        let pid = foreground_pid()?;
        let game = self.part_of(pid).and_then(|part| {
            let name = &part.game()?.name;
            let same = |g: &&ProcessInfo| g.name.eq_ignore_ascii_case(name);
            self.reported.iter().find(same).map(|g| g.identity.clone())
        });
        game.or_else(|| self.entries.get(&pid).map(Entry::identity))
    }
}

type Part<'a> = (&'a Entry, &'a Classification);

/// The folder in a store or the file picked by the user is not always a good name, and the
/// program may have a better one for itself.
fn better_name(c: &mut Classification, facts: &ProcessFacts) {
    let Some(exe) = facts.exe.as_deref().map(Path::new) else {
        return;
    };
    // Under Wine this is the loader.
    if exe.file_name().is_none_or(|f| *f != *c.file) || c.why == Evidence::Known {
        return;
    }
    let file = c.file.strip_suffix(".exe").unwrap_or(&c.file);
    let own = c.why == Evidence::Added && c.name == plain_unreal(file);
    let title = title(exe, &traces::look(exe));
    let plain = |name: &str| {
        name.to_lowercase()
            .replace(|c: char| !c.is_alphanumeric(), "")
    };
    if let Some(title) = title.filter(|t| own || plain(t) == plain(&c.name)) {
        c.name = title;
    }
}

/// Programs the user may want to add as a game, sorted by name. On Windows only those with
/// a window, elsewhere those of the same user.
pub fn running_programs() -> Vec<String> {
    let mut table = match Table::new() {
        Ok(table) => table,
        Err(e) => {
            tracing::warn!(error = %e, "process table unavailable");
            return Vec::new();
        }
    };
    let me = std::process::id();
    let mut rows = table.refresh();
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        let shown: HashSet<u32> = windows().iter().flatten().map(|w| w.pid).collect();
        rows.retain(|r| shown.contains(&r.pid));
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    rows.retain(|r| table.is_mine(r));
    let found = rows
        .iter()
        .filter(|r| r.pid != me)
        .filter_map(|r| crate::catalog::program(&table.describe(r)));
    in_order(found.collect())
}

fn in_order(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup_by_key(|n| n.to_lowercase());
    names
}

/// Diff two scans into ordered start/exit events.
pub fn diff(previous: &[ProcessInfo], current: &[ProcessInfo]) -> Vec<GameEvent> {
    let before: HashSet<&ProcessIdentity> = previous.iter().map(|g| &g.identity).collect();
    let after: HashSet<&ProcessIdentity> = current.iter().map(|g| &g.identity).collect();
    let mut events: Vec<GameEvent> = previous
        .iter()
        .filter(|g| !after.contains(&g.identity))
        .map(|g| GameEvent::GameExited(g.identity.clone()))
        .collect();
    events.extend(
        current
            .iter()
            .filter(|g| !before.contains(&g.identity))
            .map(|g| GameEvent::GameStarted(g.clone())),
    );
    events.extend(
        current
            .iter()
            .filter(|g| {
                previous
                    .iter()
                    .any(|p| p.identity == g.identity && p.window != g.window)
            })
            .map(|g| GameEvent::WindowChanged(g.clone())),
    );
    events
}

#[async_trait]
impl GameDetector for ProcessGameDetector {
    async fn get_process_info(&self, process: &ProcessIdentity) -> Result<Option<ProcessInfo>> {
        let games = self.snapshot().await?;
        Ok(games.into_iter().find(|g| &g.identity == process))
    }

    async fn snapshot(&self) -> Result<Vec<ProcessInfo>> {
        self.ask(|w| w.scan().0).await
    }

    async fn watch(
        &mut self,
        known: Vec<ProcessInfo>,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let mut previous = known.clone();
        self.ask(|w| w.reported = known).await?;
        let mut unsure = Vec::new();
        let mut foreground: Option<ProcessIdentity> = None;
        let mut failures = 0;
        loop {
            let mut news = Vec::new();
            match self.ask(|w| (w.scan(), w.foreground())).await {
                Ok(((current, asked), front)) => {
                    news.extend(diff(&previous, &current));
                    previous = current;
                    if asked != unsure {
                        news.push(GameEvent::Unsure(asked.clone()));
                        unsure = asked;
                    }
                    if front != foreground {
                        news.push(GameEvent::ForegroundChanged(front.clone()));
                        foreground = front;
                    }
                }
                Err(e) => {
                    failures += 1;
                    tracing::warn!(error = %e, "process scan failed");
                    if failures == 3 {
                        news.push(GameEvent::RescanRequired);
                    }
                }
            }
            for event in news {
                if events.send(event).await.is_err() {
                    return Ok(());
                }
            }
            tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                _ = tokio::time::sleep(self.poll) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::detection::Runtime;

    fn game(pid: u32, name: &str) -> ProcessInfo {
        ProcessInfo {
            identity: ProcessIdentity {
                pid,
                started_at_unix_ms: 1000 + u64::from(pid),
            },
            name: name.into(),
            file: format!("{name}.exe"),
            executable: PathBuf::new(),
            parent: None,
            why: Evidence::Known,
            runtime: Runtime::Native,
            protected: false,
            steam_app_id: None,
            window: None,
        }
    }

    #[test]
    fn diff_reports_exits_then_starts() {
        let a = game(1, "A");
        let b = game(2, "B");
        let c = game(3, "C");
        let events = diff(&[a.clone(), b.clone()], &[b, c.clone()]);
        assert_eq!(
            events,
            vec![GameEvent::GameExited(a.identity), GameEvent::GameStarted(c)]
        );
        assert!(diff(&[], &[]).is_empty());
    }

    /// Processes as (number, parent, name of the game), in the order they started.
    fn watcher(all: &[(u32, u32, Option<&str>)]) -> Watcher {
        let mut w = Watcher::new(GameCatalog::new(&[], &[])).unwrap();
        for (order, (pid, parent, game)) in (1..).zip(all) {
            let verdict = game.map_or(Verdict::No, |name| {
                Verdict::Game(Classification {
                    name: name.into(),
                    why: Evidence::Steam,
                    file: "game.exe".into(),
                    runtime: Runtime::Native,
                    steam_app_id: None,
                })
            });
            let row = Row {
                pid: *pid,
                parent: *parent,
                file: "game.exe".into(),
                started_at_unix_ms: order,
            };
            let entry = Entry {
                row,
                exe: None,
                verdict,
                suspect: None,
            };
            w.entries.insert(*pid, entry);
        }
        w
    }

    fn shown(pid: u32, area: u64) -> Shown {
        Shown {
            pid,
            window: GameWindow {
                handle: u64::from(pid) * 10,
                minimized: false,
                size: None,
            },
            area,
            whole_screen: false,
        }
    }

    /// Number of the process and handle of the window of each game.
    fn found(w: &mut Watcher, shown: Option<&[Shown]>) -> Vec<(u32, u64)> {
        w.reported = w.games(shown);
        let games = w.reported.iter();
        let mut found: Vec<_> = games
            .map(|g| (g.identity.pid, g.window.map_or(0, |w| w.handle)))
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_launcher_gives_way_to_the_game() {
        // The launcher shows a splash screen, starts the game and hides.
        let mut w = watcher(&[(1, 0, Some("Forest")), (2, 1, Some("Forest")), (3, 2, None)]);
        assert_eq!(found(&mut w, Some(&[shown(1, 50)])), [(1, 10)]);
        assert_eq!(
            found(&mut w, Some(&[shown(1, 50), shown(2, 900)])),
            [(1, 20)]
        );
        assert_eq!(found(&mut w, Some(&[shown(2, 900)])), [(2, 20)]);
        // The window of a helper counts as the one of the game that started it.
        assert_eq!(found(&mut w, Some(&[shown(3, 10)])), [(2, 30)]);
        // Between two windows, and then only in the taskbar, it is still the same game.
        assert_eq!(found(&mut w, Some(&[shown(9, 10)])), [(2, 0)]);
        let mut hidden = shown(2, 900);
        hidden.window.minimized = true;
        assert_eq!(found(&mut w, Some(&[hidden])), [(2, 20)]);
        w.entries.clear();
        assert!(found(&mut w, Some(&[])).is_empty());
    }

    #[test]
    fn a_missing_list_of_programs_ends_no_game() {
        let mut w = watcher(&[(1, 0, Some("Forest"))]);
        w.follow(Vec::new());
        assert_eq!(found(&mut w, Some(&[shown(1, 50)])), [(1, 10)]);
        let other = Row {
            pid: 2,
            parent: 0,
            file: "a.exe".into(),
            started_at_unix_ms: 5,
        };
        w.follow(vec![other]);
        assert!(found(&mut w, Some(&[shown(1, 50)])).is_empty());
    }

    #[test]
    fn games_that_run_together_are_apart() {
        let mut w = watcher(&[(1, 0, Some("Forest")), (2, 0, Some("Sea"))]);
        let both = [shown(1, 50), shown(2, 60)];
        assert_eq!(found(&mut w, Some(&both)), [(1, 10), (2, 20)]);
        assert_eq!(found(&mut w, None), [(1, 0), (2, 0)]); // Wayland
    }

    #[cfg(windows)]
    #[test]
    fn a_store_program_without_a_window_is_not_a_game_yet() {
        let mut w = watcher(&[(1, 0, Some("Forest"))]);
        assert!(found(&mut w, Some(&[shown(7, 50)])).is_empty());
        assert_eq!(found(&mut w, Some(&[shown(1, 50)])), [(1, 10)]);
    }

    /// An unknown program with a window: files next to it and the whole screen decide.
    #[test]
    fn examines_unknown_programs() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = watcher(&[]);
        let mut check = |name: &str, file: Option<&str>, whole| {
            let folder = dir.path().join("games").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            if let Some(file) = file {
                std::fs::write(folder.join(file), "").unwrap();
            }
            let mut entry = Entry {
                row: Row {
                    pid: std::process::id(),
                    parent: 0,
                    file: "a.exe".into(),
                    started_at_unix_ms: 1,
                },
                exe: None,
                verdict: Verdict::Open {
                    name: "a".into(),
                    file: "a.exe".into(),
                    runtime: Runtime::Native,
                    real: folder.join("a.exe"),
                },
                suspect: None,
            };
            for _ in 0..5 {
                w.examine_one(&mut entry, Some(whole));
            }
            let asked = entry.suspect.as_ref().is_some_and(|s| s.ask.is_some());
            assert!(!asked, "{name}");
            entry.game().map(|g| g.why)
        };
        assert_eq!(
            check("unity", Some("UnityPlayer.dll"), true),
            Some(Evidence::Engine)
        );
        assert_eq!(check("window", Some("UnityPlayer.dll"), false), None);
        assert_eq!(check("film", Some("libcef.dll"), true), None);
        assert_eq!(check("show", None, true), None);
    }

    #[test]
    fn a_card_is_told_from_other_files() {
        for card in ["/dev/dri/renderD128", "/dev/nvidia0", "/dev/nvidiactl"] {
            assert!(is_card(Path::new(card)));
        }
        assert!(!is_card(Path::new("/dev/null")) && !is_card(Path::new("socket:[7]")));
    }

    #[test]
    fn programs_are_sorted_and_named_once() {
        let names = ["b.exe", "A.exe", "B.EXE"].map(String::from).to_vec();
        assert_eq!(in_order(names), ["A.exe", "b.exe"]);
    }

    /// The detector starts again when the user changes the lists.
    #[tokio::test]
    async fn an_ignored_game_exits_and_an_added_one_starts() {
        let me = std::env::current_exe().unwrap();
        let file = me.file_name().unwrap().to_string_lossy().into_owned();
        let poll = Duration::from_millis(250);
        let list = std::slice::from_ref(&file);
        let own = |e: &GameEvent| match e {
            GameEvent::GameStarted(g) => g.identity.pid == std::process::id(),
            GameEvent::GameExited(i) => i.pid == std::process::id(),
            _ => false,
        };
        let mut known = Vec::new();
        for (extra, ignored) in [(list, &[][..]), (&[], list)] {
            let catalog = GameCatalog::new(extra, ignored);
            let mut detector = ProcessGameDetector::new(catalog, poll).unwrap();
            let (tx, mut rx) = mpsc::channel(64);
            let cancel = CancellationToken::new();
            let token = cancel.clone();
            let before = known.clone();
            let task = tokio::spawn(async move { detector.watch(before, tx, token).await });
            let event = loop {
                let event = rx.recv().await.unwrap();
                if own(&event) {
                    break event;
                }
            };
            cancel.cancel();
            drop(rx);
            task.await.unwrap().unwrap();
            match event {
                GameEvent::GameStarted(game) => {
                    assert_eq!((game.file.as_str(), known.len()), (file.as_str(), 0));
                    known.push(game);
                }
                GameEvent::GameExited(_) => assert_eq!(known.len(), 1),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn diff_reports_a_late_window_once() {
        let before = game(1, "A");
        let mut after = before.clone();
        after.window = Some(medalcraft_core::detection::GameWindow {
            handle: 5,
            minimized: false,
            size: None,
        });
        assert_eq!(
            diff(&[before], std::slice::from_ref(&after)),
            vec![GameEvent::WindowChanged(after.clone())]
        );
        assert!(diff(&[after.clone()], &[after]).is_empty());
    }

    #[tokio::test]
    async fn scan_runs_and_finds_user_listed_test_process() {
        // The test binary itself is declared a game through the user list.
        let me = std::env::current_exe().unwrap();
        let file = me.file_name().unwrap().to_string_lossy().into_owned();
        let detector = ProcessGameDetector::new(
            GameCatalog::new(std::slice::from_ref(&file), &[]),
            Duration::from_millis(250),
        )
        .unwrap();
        let games = detector.snapshot().await.unwrap();
        let found = games
            .iter()
            .find(|g| g.identity.pid == std::process::id())
            .expect("test process classified via extra_games");
        assert!(found.identity.started_at_unix_ms > 0);
        assert!(
            detector
                .get_process_info(&found.identity)
                .await
                .unwrap()
                .is_some()
        );
    }
}
