//! Every program on its own track: which process trees to record, which track they get and the
//! sum of their streams on one time line. No system calls, so all of it can be tested.
//!
//! Windows gives the sound of a whole process tree. Two trees may contain each other, a browser
//! opened from Discord for example, so the trees are chosen in a way that none of them overlap
//! and every process with a sound session is in exactly one.
use crate::{catalog::sound_category, processes::Row};
use medalcraft_core::{
    audio::{SHARED_SOUND, SOUND_IS_MISSING},
    config::{ProgramSounds, SoundPlace, plain_name},
    programs::{Category, Heard, PROGRAM_TRACKS, Program, SHARED_TRACK, TrackNames},
};
use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    path::PathBuf,
    time::{Duration, Instant},
};

pub const RATE: usize = 48_000;
pub const CHANNELS: usize = 2;
/// The sum goes out this late, so that every program has delivered its part.
const LAG: Duration = Duration::from_millis(100);
/// A stream that delivers nothing for so long does not hold up the others.
pub const PATIENCE: Duration = Duration::from_secs(1);
const BLOCK: usize = RATE / 100;
/// A program that played counts as playing for so long, so that a launcher with a few clicks
/// does not change the streams all the time.
const RECENT: Duration = Duration::from_secs(10);
/// Pause before a program that could not be opened is tried again.
const RETRY: Duration = Duration::from_secs(1);

/// They start everything else, so their tree is the whole computer.
const SHELL: &[&str] = &[
    "explorer", "services", "sihost", "svchost", "system", "userinit", "wininit", "winlogon",
];
/// Windows of other programs made by Edge. Their sound belongs to the program.
const HELPERS: &[&str] = &["msedgewebview2", "cefsharp.browsersubprocess"];

/// Number and birth of a process: numbers are used again.
pub type Id = (u32, u64);

/// A process tree to record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub root: Id,
    /// The process that says whose sound it is.
    pub owner: u32,
    pub file: String,
    /// Other programs in the tree whose sound cannot be told apart.
    pub inside: Vec<String>,
}

struct Forest<'a> {
    rows: HashMap<u32, &'a Row>,
    children: HashMap<u32, Vec<u32>>,
}

impl<'a> Forest<'a> {
    fn new(all: &'a [Row]) -> Self {
        let rows: HashMap<u32, &Row> = all.iter().map(|r| (r.pid, r)).collect();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for r in all {
            if parent(&rows, r).is_some() {
                children.entry(r.parent).or_default().push(r.pid);
            }
        }
        Self { rows, children }
    }

    fn parent(&self, pid: u32) -> Option<&'a Row> {
        parent(&self.rows, self.rows.get(&pid)?)
    }

    fn tree(&self, root: u32) -> HashSet<u32> {
        let mut found = HashSet::from([root]);
        let mut next = vec![root];
        while let Some(pid) = next.pop() {
            for child in self.children.get(&pid).into_iter().flatten() {
                if found.insert(*child) {
                    next.push(*child);
                }
            }
        }
        found
    }

    /// The process whose name tells whose sound it is.
    fn owner(&self, pid: u32) -> u32 {
        let mut at = pid;
        for _ in 0..16 {
            let helper = |r: &&Row| HELPERS.contains(&plain_name(&r.file).as_str());
            if self.rows.get(&at).filter(|r| helper(r)).is_none() {
                return at;
            }
            match self.parent(at).filter(|p| !is_shell(&p.file)) {
                Some(p) => at = p.pid,
                None => return at,
            }
        }
        at
    }

    fn name(&self, pid: u32) -> String {
        self.rows
            .get(&self.owner(pid))
            .map_or_else(String::new, |r| plain_name(&r.file))
    }
}

/// The number of a parent that ended may belong to a younger process by now.
fn parent<'a>(rows: &HashMap<u32, &'a Row>, r: &Row) -> Option<&'a Row> {
    let p = rows.get(&r.parent).copied()?;
    let unknown = p.started_at_unix_ms == 0 || r.started_at_unix_ms == 0;
    (p.pid != r.pid && p.pid != 0 && (unknown || p.started_at_unix_ms <= r.started_at_unix_ms))
        .then_some(p)
}

fn is_shell(file: &str) -> bool {
    SHELL.contains(&plain_name(file).as_str())
}

/// Trees to record, none inside of another. `sounds`: processes with a sound session, `true` =
/// it plays. `expected`: programs that will probably play; their stream waits for them, so
/// not even the first moment is lost.
pub fn trees(
    all: &[Row],
    sounds: &HashMap<u32, bool>,
    category: impl Fn(&str) -> Category,
    expected: impl Fn(&str) -> bool,
) -> Vec<Tree> {
    let forest = Forest::new(all);
    let loud: HashMap<u32, String> = sounds
        .keys()
        .filter(|pid| forest.rows.contains_key(pid))
        .map(|pid| (*pid, forest.name(*pid)))
        .collect();
    let row = |pid: u32| forest.rows[&pid];
    let clean = |pid: u32, name: &str| {
        let tree = forest.tree(pid);
        loud.iter().all(|(p, n)| n == name || !tree.contains(p))
    };
    // The top of the program, as long as nobody else plays in the tree: a new process of the
    // program is then recorded from its first sample.
    let top = |pid: u32, name: &str| {
        let mut top = pid;
        while let Some(p) = forest.parent(top)
            && forest.name(p.pid) == name
            && !is_shell(&p.file)
            && clean(p.pid, name)
        {
            top = p.pid;
        }
        top
    };
    let make = |root: u32, owner: u32, inside: Vec<String>| {
        let owner = forest.owner(owner);
        Tree {
            root: (root, row(root).started_at_unix_ms),
            owner,
            file: row(owner).file.clone(),
            inside,
        }
    };
    let mut found: Vec<Tree> = Vec::new();
    let mut pids: Vec<(&u32, &String)> = loud.iter().collect();
    pids.sort_unstable();
    for (pid, name) in pids {
        if clean(*pid, name) {
            let root = top(*pid, name);
            if found.iter().all(|t| t.root.0 != root) {
                found.push(make(root, *pid, Vec::new()));
            }
        } else if sounds[pid] && !is_shell(&row(*pid).file) {
            // It plays and so may the others in its tree: only the sum can be had. It goes to
            // the most important of them.
            let tree = forest.tree(*pid);
            let mut members: Vec<u32> = loud.keys().copied().filter(|p| tree.contains(p)).collect();
            members.sort_by_key(|p| (category(&row(forest.owner(*p)).file), p != pid, *p));
            let owner = members[0];
            let mut inside: Vec<String> = Vec::new();
            for p in &members {
                let file = &row(forest.owner(*p)).file;
                if loud[p] != loud[&owner] && !inside.contains(file) {
                    inside.push(file.clone());
                }
            }
            found.push(make(*pid, owner, inside));
        }
    }
    let covered: Vec<(u32, HashSet<u32>)> = found
        .iter()
        .map(|t| (t.root.0, forest.tree(t.root.0)))
        .collect();
    let inside = |pid: u32| {
        covered
            .iter()
            .any(|(root, tree)| *root != pid && tree.contains(&pid))
    };
    found.retain(|t| !inside(t.root.0));
    let mut waiting: Vec<u32> = all
        .iter()
        .filter(|r| expected(&r.file) && !is_shell(&r.file))
        .map(|r| {
            let name = forest.name(r.pid);
            top(r.pid, &name)
        })
        .collect();
    waiting.sort_unstable();
    waiting.dedup();
    let mut kept: Vec<HashSet<u32>> = found.iter().map(|t| forest.tree(t.root.0)).collect();
    for pid in waiting {
        let tree = forest.tree(pid);
        let free = kept.iter().all(|k| k.is_disjoint(&tree));
        if free && loud.keys().all(|p| !tree.contains(p)) {
            found.push(make(pid, pid, Vec::new()));
            kept.push(tree);
        }
    }
    found
}

/// Remembers for a moment who has just played.
#[derive(Default)]
pub struct Recent(HashMap<u32, Instant>);

impl Recent {
    pub fn update(&mut self, sounds: &mut HashMap<u32, bool>, now: Instant) {
        self.0.retain(|pid, at| {
            sounds.contains_key(pid) && now.saturating_duration_since(*at) < RECENT
        });
        for (pid, plays) in sounds {
            if *plays {
                self.0.insert(*pid, now);
            } else {
                *plays = self.0.contains_key(pid);
            }
        }
    }
}

/// A tree and what the system says about its program.
#[derive(Clone, Debug)]
pub struct Found {
    pub tree: Tree,
    /// As its maker calls it.
    pub name: Option<String>,
    pub path: Option<PathBuf>,
}

/// Which program is what, and which track it has. A track is given with the first sound and
/// stays with the program until `names` are new, also when the program starts again.
pub struct Tracks {
    sounds: ProgramSounds,
    names: TrackNames,
    owners: Vec<String>,
    /// Running games as (file name, name).
    games: Vec<(String, String)>,
}

impl Tracks {
    pub fn new(sounds: ProgramSounds, names: TrackNames) -> Self {
        let known = names.all();
        let own = known.iter().filter(|(n, _)| **n < SHARED_TRACK);
        Self {
            sounds,
            owners: own.map(|(_, h)| plain_name(&h.program.file)).collect(),
            names,
            games: Vec::new(),
        }
    }

    pub fn category(&self, file: &str) -> Category {
        category(&self.sounds, &self.games, file)
    }

    /// The program may have been heard before anybody knew that it is a game.
    pub fn set_games(&mut self, games: Vec<(String, String)>) {
        if games == self.games {
            return;
        }
        self.games = games;
        for (number, mut heard) in self.names.all() {
            if let Some(name) = self
                .game(&heard.program.file)
                .filter(|_| !heard.program.is_shared())
            {
                heard.program = Program::new(Category::Game, &name, &heard.program.file);
                self.names.set(number, heard);
            }
        }
    }

    fn game(&self, file: &str) -> Option<String> {
        let name = plain_name(file);
        let found = self.games.iter().find(|g| plain_name(&g.0) == name)?;
        Some(found.1.clone())
    }

    /// `None`: not to be recorded.
    fn number(&mut self, found: &Found) -> Option<u8> {
        self.track_of(&found.tree.file, found.name.as_deref(), found.path.clone())
    }

    /// The track of a program by its file name. `None`: not to be recorded.
    pub fn track_of(
        &mut self,
        file: &str,
        name: Option<&str>,
        path: Option<PathBuf>,
    ) -> Option<u8> {
        let category = self.category(file);
        let key = plain_name(file);
        match self.sounds.place(category, file) {
            SoundPlace::Nowhere => None,
            SoundPlace::Own => {
                if let Some(at) = self.owners.iter().position(|o| *o == key) {
                    return Some(at as u8);
                }
                if self.owners.len() >= usize::from(SHARED_TRACK) {
                    return Some(self.shared());
                }
                let number = self.owners.len() as u8;
                self.owners.push(key);
                let name = self.game(file).or_else(|| name.map(str::to_owned));
                let program = Program::new(category, &name.unwrap_or_default(), file);
                self.names.set(number, Heard { program, path });
                Some(number)
            }
            SoundPlace::Shared => Some(self.shared()),
        }
    }

    fn shared(&self) -> u8 {
        self.names.set(SHARED_TRACK, Heard::default());
        SHARED_TRACK
    }
}

pub fn category(sounds: &ProgramSounds, games: &[(String, String)], file: &str) -> Category {
    let name = plain_name(file);
    if games.iter().any(|g| plain_name(&g.0) == name) {
        Category::Game
    } else if sounds.is_voice(file) {
        Category::Voice
    } else {
        sound_category(file)
    }
}

/// Sum of several streams on one time line, with silence where nobody plays. It has `tracks`
/// pairs of channels.
pub struct Mixer<K> {
    /// Time of the first sample of `sum`.
    start: Duration,
    /// Frames given out so far, to keep the time without rounding.
    given: usize,
    width: usize,
    sum: Vec<f32>,
    /// End of what each stream has delivered, in frames since `start`.
    ends: HashMap<K, usize>,
}

impl<K: Copy + Eq + Hash> Mixer<K> {
    pub fn new(start: Duration, tracks: usize) -> Self {
        Self {
            start,
            given: 0,
            width: tracks * CHANNELS,
            sum: Vec::new(),
            ends: HashMap::new(),
        }
    }

    fn frame(&self, at: Duration) -> isize {
        let frames = |d: Duration| (d.as_nanos() * RATE as u128 / 1_000_000_000) as isize;
        let from_start = match at.checked_sub(self.start) {
            Some(later) => frames(later),
            None => -frames(self.start - at),
        };
        from_start - self.given as isize
    }

    /// `track` `None`: only the time of the stream goes on.
    pub fn add(&mut self, id: K, track: Option<usize>, pts: Duration, samples: &[f32]) {
        let mut at = self.frame(pts);
        // The time of a packet is not exact; the packets of a stream touch each other.
        if let Some(end) = self.ends.get(&id).map(|e| *e as isize)
            && (at - end).abs() < (RATE / 50) as isize
        {
            at = end;
        }
        let skip = (-at).max(0) as usize * CHANNELS;
        let from = at.max(0) as usize;
        let Some(samples) = samples.get(skip..).filter(|s| !s.is_empty()) else {
            return;
        };
        let to = from + samples.len() / CHANNELS;
        self.ends.insert(id, to);
        let Some(track) = track else { return };
        if self.sum.len() < to * self.width {
            self.sum.resize(to * self.width, 0.0);
        }
        let place = track * CHANNELS;
        let rows = self.sum[from * self.width..].chunks_exact_mut(self.width);
        for (row, frame) in rows.zip(samples.as_chunks::<CHANNELS>().0) {
            for (sum, s) in row[place..place + CHANNELS].iter_mut().zip(frame) {
                *sum += s;
            }
        }
    }

    /// Samples that no stream will add to any more.
    pub fn take(
        &mut self,
        now: Duration,
        streams: impl Iterator<Item = K>,
    ) -> Option<(Duration, Vec<f32>)> {
        let streams: HashSet<K> = streams.collect();
        self.ends.retain(|id, _| streams.contains(id));
        let late = self.frame(now.saturating_sub(LAG));
        let ready = streams
            .iter()
            .map(|id| self.ends.get(id).map_or(late, |e| *e as isize))
            .min()
            .unwrap_or(late)
            .max(self.frame(now.saturating_sub(PATIENCE)));
        let frames = ready.max(0) as usize / BLOCK * BLOCK;
        if frames == 0 {
            return None;
        }
        let pts = self.start + time_of(self.given);
        let samples = frames * self.width;
        let mut rest = self.sum.split_off(self.sum.len().min(samples));
        std::mem::swap(&mut rest, &mut self.sum);
        rest.resize(samples, 0.0);
        self.given += frames;
        for end in self.ends.values_mut() {
            *end = end.saturating_sub(frames);
        }
        Some((pts, rest))
    }
}

pub fn time_of(frames: usize) -> Duration {
    Duration::from_nanos((frames * 1_000_000_000 / RATE) as u64)
}

/// Compares the tracks with everything that the computer plays. Sound that no session tells
/// about would otherwise be missing without a word.
#[derive(Default)]
struct Guard {
    whole: f64,
    ours: f64,
    frames: usize,
    bad: u32,
}

impl Guard {
    /// Seconds in a row that count. A program that has just started needs a moment.
    const LONG: u32 = 5;
    /// A quieter difference cannot be heard: -60 dB.
    const QUIET: f64 = 1e-6;

    fn whole(&mut self, samples: &[f32]) {
        self.whole += samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
    }

    fn ours(&mut self, samples: &[f32], width: usize) {
        for row in samples.chunks_exact(width) {
            for side in 0..CHANNELS {
                let sum: f32 = row.iter().skip(side).step_by(CHANNELS).sum();
                self.ours += f64::from(sum).powi(2);
            }
        }
        self.frames += samples.len() / width;
    }

    /// `judge`: nothing is left out on purpose.
    fn is_missing(&mut self, judge: bool) -> bool {
        if self.frames >= RATE {
            let of = |sum: f64| sum / (self.frames * CHANNELS) as f64;
            // The moments that are compared are not exactly the same ones.
            let lacks = judge && of(self.whole) > 4.0 * of(self.ours) + Self::QUIET;
            self.bad = if lacks { self.bad + 1 } else { 0 };
            (self.whole, self.ours, self.frames) = (0.0, 0.0, 0);
        }
        self.bad >= Self::LONG
    }
}

/// The sound of one process tree, or of the whole computer.
pub trait Source {
    /// The next waiting packet: its time on the session clock and the samples.
    fn read(&mut self) -> Result<Option<(Duration, Vec<f32>)>, String>;
}

struct Stream<S> {
    found: Found,
    source: S,
}

/// Follows the programs and puts their sound on the tracks.
pub struct Router<S> {
    streams: HashMap<Id, Stream<S>>,
    failed: HashMap<Id, Instant>,
    mixer: Mixer<Id>,
    pub tracks: Tracks,
    guard: Guard,
    whole: Option<S>,
    /// A program that is not to be recorded played since the last look.
    left_out: bool,
}

pub const WIDTH: usize = PROGRAM_TRACKS as usize * CHANNELS;

impl<S: Source> Router<S> {
    /// `whole`: everything that the computer plays, only to compare.
    pub fn new(start: Duration, tracks: Tracks, whole: Option<S>) -> Self {
        Self {
            streams: HashMap::new(),
            failed: HashMap::new(),
            mixer: Mixer::new(start, usize::from(PROGRAM_TRACKS)),
            tracks,
            guard: Guard::default(),
            whole,
            left_out: false,
        }
    }

    pub fn first(&self) -> Option<&S> {
        self.streams.values().next().map(|s| &s.source)
    }

    /// Closes what is gone and opens at most one new stream, because that takes a moment in
    /// which nobody reads the others. True when there is more to open.
    pub fn follow(
        &mut self,
        found: &[Found],
        mut open: impl FnMut(&Found) -> Result<S, String>,
    ) -> bool {
        self.streams.retain(|id, s| {
            let now = found.iter().find(|f| f.tree.root == *id);
            if let Some(now) = now {
                s.found = now.clone();
            }
            now.is_some()
        });
        self.failed.retain(|_, at| at.elapsed() < RETRY);
        let (streams, failed) = (&self.streams, &self.failed);
        let mut new = found
            .iter()
            .filter(|f| !streams.contains_key(&f.tree.root) && !failed.contains_key(&f.tree.root));
        let Some(next) = new.next() else { return false };
        let more = new.next().is_some();
        let id = next.tree.root;
        match open(next) {
            Ok(source) => {
                let found = next.clone();
                self.streams.insert(id, Stream { found, source });
            }
            // It may have just ended; the next look tells.
            Err(e) => {
                tracing::debug!(error = %e, "a program was not opened");
                self.failed.insert(id, Instant::now());
            }
        }
        more
    }

    /// Reads all that waits; gives the tracks up to the moment that every program has reached.
    pub fn pump(&mut self, now: Duration) -> Option<(Duration, Vec<f32>)> {
        let Self {
            streams,
            mixer,
            tracks,
            ..
        } = self;
        let mut left_out = false;
        streams.retain(|id, stream| {
            loop {
                match stream.source.read() {
                    Ok(Some((pts, samples))) => {
                        // Only a program that is heard gets a track.
                        let heard = samples.iter().any(|s| *s != 0.0);
                        let track = heard.then(|| tracks.number(&stream.found)).flatten();
                        left_out |= heard && track.is_none();
                        mixer.add(*id, track.map(usize::from), pts, &samples);
                    }
                    Ok(None) => return true,
                    Err(e) => {
                        tracing::debug!(error = %e, "a program was lost");
                        return false;
                    }
                }
            }
        });
        self.left_out |= left_out;
        while let Some(whole) = &mut self.whole {
            match whole.read() {
                Ok(Some((_, samples))) => self.guard.whole(&samples),
                Ok(None) => break,
                Err(_) => self.whole = None,
            }
        }
        let out = self.mixer.take(now, self.streams.keys().copied())?;
        self.guard.ours(&out.1, WIDTH);
        Some(out)
    }

    /// What the user should know now.
    pub fn problem(&mut self) -> Option<String> {
        let judge = self.whole.is_some() && !self.left_out;
        let whole_second = self.guard.frames >= RATE;
        let missing = self.guard.is_missing(judge);
        if whole_second {
            self.left_out = false;
        }
        let mut shared: Vec<&str> = Vec::new();
        for s in self
            .streams
            .values()
            .filter(|s| !s.found.tree.inside.is_empty())
        {
            let files = s.found.tree.inside.iter().chain([&s.found.tree.file]);
            shared.extend(files.map(String::as_str));
        }
        shared.sort_unstable();
        shared.dedup();
        if !shared.is_empty() {
            return Some(SHARED_SOUND.to_owned() + &format!("\"{}\"", shared.join(", ")));
        }
        missing.then(|| SOUND_IS_MISSING.to_owned())
    }
}

#[cfg(test)]
mod tests;
