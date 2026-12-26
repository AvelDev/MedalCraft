//! Records every program on its own track. What goes where is decided in `crate::programs`.
use super::{
    icon,
    processes::Opened,
    voice::{NOBODY, Problem, lock, sessions},
    wasapi::{Ready, Sink, Stream, capture_thread, open_program as open},
};
use crate::{
    processes::{Row, Table},
    programs::{Found, Id, Recent, Router, Tracks, category, trees},
};
use medalcraft_core::{
    audio::{AudioSource, NO_PROGRAM_TRACKS},
    clock::SessionClock,
    config::ProgramSounds,
    label,
    media::TrackId,
    programs::{Category, TrackNames},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// How often the sound sessions are read. A program that plays at the very moment it appears
/// loses at most this and the time to open its stream.
const SESSION_CHECK: Duration = Duration::from_millis(200);
/// The list of processes takes longer. A session of an unknown process asks for it at once.
const PROCESS_CHECK: Duration = Duration::from_millis(1_000);
/// How often the recording thread looks at the list.
const LIST_CHECK: Duration = Duration::from_millis(50);

/// Running games as (file name, name).
pub(super) type Games = Arc<Mutex<Vec<(String, String)>>>;

type About = (Option<String>, Option<PathBuf>);

fn describe(owner: u32) -> About {
    let path = Opened::new(owner).and_then(|o| o.path()).map(PathBuf::from);
    (path.as_deref().and_then(icon::product_name), path)
}

/// Reads who plays, on a thread of its own: it can take longer than the buffer of a stream
/// lasts.
struct Watch(Arc<Mutex<Vec<Found>>>);

impl Watch {
    /// The list is there when this returns.
    fn start(sounds: ProgramSounds, games: Games, stop: CancellationToken) -> Self {
        let list = Arc::new(Mutex::new(Vec::new()));
        let (ready, first) = std::sync::mpsc::channel();
        let shared = Arc::clone(&list);
        std::thread::spawn(move || {
            let _ = ::wasapi::initialize_mta();
            let mut table = Table::new().ok();
            let mut rows: Vec<Row> = Vec::new();
            let mut known: HashMap<Id, About> = HashMap::new();
            let mut recent = Recent::default();
            let mut listed: Option<Instant> = None;
            while !stop.is_cancelled() {
                let mut playing = sessions();
                // Signals of the system have no process.
                playing.remove(&0);
                recent.update(&mut playing, Instant::now());
                let numbers: HashSet<u32> = rows.iter().map(|r| r.pid).collect();
                let stranger = playing.keys().any(|pid| !numbers.contains(pid));
                if stranger || listed.is_none_or(|l| l.elapsed() > PROCESS_CHECK) {
                    rows = table.as_mut().map(Table::refresh).unwrap_or_default();
                    listed = Some(Instant::now());
                }
                let games = lock(&games).clone();
                let kind = |file: &str| category(&sounds, &games, file);
                let found = trees(&rows, &playing, kind, |f| kind(f) != Category::Other);
                known.retain(|id, _| found.iter().any(|t| t.root == *id));
                let found = found.into_iter().map(|tree| {
                    let about = known
                        .entry(tree.root)
                        .or_insert_with(|| describe(tree.owner));
                    let (name, path) = about.clone();
                    Found { tree, name, path }
                });
                let found = found.collect();
                *lock(&shared) = found;
                let _ = ready.send(());
                std::thread::sleep(SESSION_CHECK);
            }
        });
        let _ = first.recv_timeout(Duration::from_secs(3));
        Self(list)
    }
}

/// Never ends and never breaks, whatever the programs do.
pub(super) fn record(
    sounds: ProgramSounds,
    names: TrackNames,
    games: Games,
    sink: Sink,
    stop: CancellationToken,
    ready: Ready,
    problem: &Problem,
) {
    let _ = ::wasapi::initialize_mta();
    // It also tells whether this Windows can do it at all.
    let whole = match open(NOBODY, false) {
        Ok(whole) => whole,
        Err(e) => {
            tracing::warn!(error = %e, "the programs cannot be recorded one by one");
            *lock(problem) = Some(NO_PROGRAM_TRACKS.into());
            let sink = Sink {
                track: TrackId::GAME_AUDIO,
                ..sink
            };
            return capture_thread(AudioSource::SystemOutput, sink, stop, ready);
        }
    };
    let watch = Watch::start(sounds.clone(), Arc::clone(&games), stop.clone());
    let tracks = Tracks::new(sounds, names);
    let mut router: Router<Stream> = Router::new(SessionClock::now(), tracks, Some(whole));
    let _ = ready.send(Ok(()));
    let mut checked: Option<Instant> = None;
    while !stop.is_cancelled() {
        if checked.is_none_or(|c| c.elapsed() > LIST_CHECK) {
            let found = lock(&watch.0).clone();
            router.tracks.set_games(lock(&games).clone());
            let more = router.follow(&found, |f| {
                let program = label::program(&f.tree.file);
                tracing::info!(pid = f.tree.root.0, %program, "listening to a program");
                open(f.tree.root.0, true)
            });
            checked = if more { None } else { Some(Instant::now()) };
        }
        match router.first() {
            Some(stream) => stream.wait(),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
        if let Some((pts, samples)) = router.pump(SessionClock::now())
            && !sink.send(pts, samples)
        {
            return;
        }
        let now = router.problem();
        let mut told = lock(problem);
        if *told != now {
            *told = now;
        }
    }
}
