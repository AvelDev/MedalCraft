//! The programs for talking apart from everything else.
//!
//! Windows gives the sound of one process tree per stream, or of everything except one tree.
//! So the conversation is the sum of a stream for each running program, and the track of the
//! game leaves out the program that is talking. Both follow programs that start and end.
use super::processes;
use super::wasapi::{DEVICE_CHECK, Ready, Sink, Stream, capture_thread};
use crate::{
    processes::Row as Process,
    programs::{CHANNELS, Mixer, PATIENCE, RATE, time_of},
};
use ::wasapi::{AudioClient, DeviceEnumerator, Direction, SessionState};
use medalcraft_core::{
    audio::{AudioSource, NO_VOICE_TRACK, VOICE_IN_GAME},
    clock::SessionClock,
    config::plain_name,
    label,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// How often the list of processes is read. A program needs longer to start talking.
const PROCESS_CHECK: Duration = Duration::from_millis(400);
/// How often a stream looks at the list.
const LIST_CHECK: Duration = Duration::from_millis(100);
/// Leaves out nobody: process IDs are multiples of four and never that high.
pub(super) const NOBODY: u32 = u32::MAX - 3;

pub(super) type Problem = Arc<Mutex<Option<String>>>;

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A process tree with nothing in it but one program for talking.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Target {
    pid: u32,
    file: String,
    /// Plays now. Known only when there is more than one target.
    active: bool,
}

/// Processes with a sound session: `true` = playing at this moment.
pub(super) fn sessions() -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    let mut read = || -> Result<(), ::wasapi::WasapiError> {
        for device in &DeviceEnumerator::new()?.get_device_collection(Direction::Render)? {
            let list = device?
                .get_iaudiosessionmanager()?
                .get_audiosessionenumerator()?;
            for i in 0..list.get_count()? {
                let session = list.get_session(i)?;
                let (Ok(pid), Ok(state)) = (session.get_process_id(), session.get_state()) else {
                    continue;
                };
                if state != SessionState::Expired {
                    *out.entry(pid).or_default() |= state == SessionState::Active;
                }
            }
        }
        Ok(())
    };
    if let Err(e) = read() {
        tracing::debug!(error = %e, "no list of sound sessions");
    }
    out
}

fn tree(all: &[Process], root: u32) -> HashSet<u32> {
    let mut found = HashSet::from([root]);
    loop {
        let before = found.len();
        for p in all {
            if p.pid != 0 && found.contains(&p.parent) {
                found.insert(p.pid);
            }
        }
        if found.len() == before {
            return found;
        }
    }
}

/// Trees to record. A game or a browser opened from Discord belongs to its tree; then the
/// parts of Discord are taken one by one, without the stranger.
fn targets(
    all: &[Process],
    names: &[String],
    sessions: impl FnOnce() -> HashMap<u32, bool>,
) -> Vec<Target> {
    let names: Vec<String> = names.iter().map(|n| plain_name(n)).collect();
    let named = |p: &Process| names.contains(&plain_name(&p.file));
    let voice: Vec<&Process> = all.iter().filter(|p| named(p)).collect();
    let trees: HashMap<u32, HashSet<u32>> =
        voice.iter().map(|p| (p.pid, tree(all, p.pid))).collect();
    let roots: Vec<&&Process> = voice
        .iter()
        .filter(|p| {
            let above = |(pid, tree): (&u32, &HashSet<u32>)| *pid != p.pid && tree.contains(&p.pid);
            !trees.iter().any(above)
        })
        .collect();
    let strangers: HashSet<u32> = all
        .iter()
        .filter(|p| !named(p) && roots.iter().any(|r| trees[&r.pid].contains(&p.pid)))
        .map(|p| p.pid)
        .collect();
    if roots.len() < 2 && strangers.is_empty() {
        return roots.into_iter().map(|p| target(p, false)).collect();
    }
    let sessions = sessions();
    let loud: HashSet<u32> = strangers
        .into_iter()
        .filter(|pid| sessions.contains_key(pid))
        .collect();
    let mut out = Vec::new();
    for root in roots {
        let clean = |pid: u32| trees[&pid].is_disjoint(&loud);
        let parts: Vec<&Process> = if clean(root.pid) {
            vec![root]
        } else {
            voice
                .iter()
                .filter(|p| p.parent == root.pid && p.pid != root.pid && clean(p.pid))
                .filter(|p| trees[&p.pid].iter().any(|pid| sessions.contains_key(pid)))
                .copied()
                .collect()
        };
        out.extend(parts.into_iter().map(|p| {
            let playing = |pid| sessions.get(pid).copied().unwrap_or(false);
            target(p, trees[&p.pid].iter().any(playing))
        }));
    }
    out
}

fn target(p: &Process, active: bool) -> Target {
    Target {
        pid: p.pid,
        file: p.file.clone(),
        active,
    }
}

/// Which tree the track of the game leaves out, and the names of those it cannot.
fn left_out(targets: &[Target], current: u32) -> (u32, Vec<String>) {
    let active = || targets.iter().filter(|t| t.active);
    let chosen = active()
        .find(|t| t.pid == current)
        .or_else(|| active().next())
        .or_else(|| targets.iter().find(|t| t.pid == current))
        .or_else(|| targets.first())
        .map_or(NOBODY, |t| t.pid);
    let mut others: Vec<String> = Vec::new();
    for t in active().filter(|t| t.pid != chosen) {
        if !others.contains(&t.file) {
            others.push(t.file.clone());
        }
    }
    (chosen, others)
}

/// The list of programs, one for both tracks: they must agree on it. A thread of its own
/// reads it, because that can take longer than the buffer of a stream lasts.
#[derive(Default)]
pub(super) struct Watch(Mutex<Vec<Target>>);

impl Watch {
    /// The list is there when this returns.
    pub(super) fn start(names: Vec<String>, stop: CancellationToken) -> Arc<Self> {
        let watch = Arc::new(Self::default());
        let (ready, first) = std::sync::mpsc::channel();
        let shared = Arc::clone(&watch);
        std::thread::spawn(move || {
            let _ = ::wasapi::initialize_mta();
            while !stop.is_cancelled() {
                let found = targets(&processes::list(), &names, sessions);
                *lock(&shared.0) = found;
                let _ = ready.send(());
                std::thread::sleep(PROCESS_CHECK);
            }
        });
        let _ = first.recv_timeout(Duration::from_secs(3));
        watch
    }

    fn targets(&self) -> Vec<Target> {
        lock(&self.0).clone()
    }
}

pub(super) fn open(pid: u32, include: bool) -> Result<Stream, String> {
    AudioClient::new_application_loopback_client(pid, include)
        .map_err(|e| e.to_string())
        .and_then(Stream::start)
}

/// Track of the conversation: never ends and never breaks, whatever the programs do.
pub(super) fn record_programs(watch: &Watch, sink: &Sink, stop: &CancellationToken, ready: &Ready) {
    let _ = ::wasapi::initialize_mta();
    let _ = ready.send(Ok(()));
    let mut streams: HashMap<u32, Stream> = HashMap::new();
    let mut mixer = Mixer::new(SessionClock::now(), 1);
    let mut checked: Option<Instant> = None;
    while !stop.is_cancelled() {
        if checked.is_none_or(|c| c.elapsed() > LIST_CHECK) {
            checked = Some(Instant::now());
            let found = watch.targets();
            streams.retain(|pid, _| {
                let runs = found.iter().any(|t| t.pid == *pid);
                if !runs {
                    tracing::info!(pid, "a voice program is gone");
                }
                runs
            });
            for t in found {
                if let std::collections::hash_map::Entry::Vacant(slot) = streams.entry(t.pid) {
                    match open(t.pid, true) {
                        Ok(stream) => {
                            let program = label::program(&t.file);
                            tracing::info!(pid = t.pid, %program, "recording a voice program");
                            slot.insert(stream);
                        }
                        // It may have just ended; the next check tells.
                        Err(e) => tracing::debug!(error = %e, "voice program not opened"),
                    }
                }
            }
        }
        match streams.values().next() {
            Some(stream) => stream.wait(),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
        streams.retain(|pid, stream| {
            loop {
                match stream.read() {
                    Ok(Some((pts, samples))) => mixer.add(*pid, Some(0), pts, &samples),
                    Ok(None) => return true,
                    Err(e) => {
                        tracing::debug!(error = %e, "voice program lost");
                        return false;
                    }
                }
            }
        });
        if let Some((pts, samples)) = mixer.take(SessionClock::now(), streams.keys().copied())
            && !sink.send(pts, samples)
        {
            return;
        }
    }
}

/// The first packet of a stream that takes over from another one, moved to touch its end.
fn joined(end: Duration, pts: Duration, samples: Vec<f32>) -> (Duration, Vec<f32>) {
    let frames = |d: Duration| (d.as_nanos() * RATE as u128 / 1_000_000_000) as usize * CHANNELS;
    if pts >= end {
        // Longer holes are left to the encoder.
        let hole = frames((pts - end).min(PATIENCE));
        let mut out = vec![0.0; hole];
        out.extend(samples);
        return (end, out);
    }
    let skip = frames(end - pts).min(samples.len());
    (end, samples[skip..].to_vec())
}

/// Everything except the program that is talking.
pub(super) fn record_the_rest(
    watch: &Watch,
    sink: Sink,
    stop: CancellationToken,
    ready: Ready,
    problem: &Problem,
) {
    let _ = ::wasapi::initialize_mta();
    let mut current = left_out(&watch.targets(), NOBODY).0;
    let mut stream = match open(current, false) {
        Ok(stream) => Some(stream),
        Err(e) => {
            tracing::warn!(error = %e, "the voice programs cannot be left out");
            *lock(problem) = Some(NO_VOICE_TRACK.into());
            return capture_thread(AudioSource::SystemOutput, sink, stop, ready);
        }
    };
    let _ = ready.send(Ok(()));
    let mut next: Option<(u32, Stream)> = None;
    let mut end: Option<Duration> = None;
    let mut joining = false;
    let mut checked = Instant::now();
    let mut opened = Instant::now();
    while !stop.is_cancelled() {
        if checked.elapsed() > LIST_CHECK {
            checked = Instant::now();
            let (pid, others) = left_out(&watch.targets(), current);
            let text =
                (!others.is_empty()).then(|| format!("{VOICE_IN_GAME}\"{}\"", others.join(", ")));
            *lock(problem) = text;
            let lost = stream.is_none() && opened.elapsed() > DEVICE_CHECK;
            if (pid != current || lost) && next.is_none() {
                opened = Instant::now();
                match open(pid, false) {
                    Ok(new) => next = Some((pid, new)),
                    Err(e) => tracing::debug!(error = %e, "sound of the system not opened"),
                }
            }
        }
        match &stream {
            Some(stream) => stream.wait(),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
        let mut lost = false;
        while let Some(old) = &mut stream {
            match old.read() {
                Ok(Some((pts, mut samples))) => {
                    let mut pts = pts;
                    if joining && let Some(end) = end {
                        (pts, samples) = joined(end, pts, samples);
                        joining = samples.is_empty();
                    }
                    end = Some(pts + time_of(samples.len() / CHANNELS));
                    if !samples.is_empty() && !sink.send(pts, samples) {
                        return;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::debug!(error = %e, "sound of the system lost");
                    lost = true;
                    break;
                }
            }
        }
        if lost {
            stream = None;
        }
        // The old stream goes on until the new one delivers: no hole in the sound of the game.
        if let Some((pid, mut new)) = next.take() {
            match new.read() {
                Ok(Some((pts, samples))) => {
                    tracing::info!(pid, "leaving out another voice program");
                    let (pts, samples) = match end {
                        Some(end) if pts < end + PATIENCE => joined(end, pts, samples),
                        _ => (pts, samples),
                    };
                    joining = samples.is_empty();
                    end = Some(pts + time_of(samples.len() / CHANNELS));
                    if !samples.is_empty() && !sink.send(pts, samples) {
                        return;
                    }
                    (current, stream) = (pid, Some(new));
                }
                Ok(None) => next = Some((pid, new)),
                Err(e) => tracing::debug!(error = %e, "sound of the system not read"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(all: &[(u32, u32, &str)]) -> Vec<Process> {
        all.iter()
            .map(|(pid, parent, file)| Process {
                pid: *pid,
                parent: *parent,
                file: file.to_string(),
                started_at_unix_ms: 0,
            })
            .collect()
    }

    fn names() -> Vec<String> {
        medalcraft_core::config::AudioSettings::default().voice_programs
    }

    fn found(all: &[(u32, u32, &str)], sound: &[(u32, bool)]) -> Vec<(u32, bool)> {
        targets(&list(all), &names(), || sound.iter().copied().collect())
            .into_iter()
            .map(|t| (t.pid, t.active))
            .collect()
    }

    #[test]
    fn finds_the_top_of_every_voice_program() {
        assert!(
            processes::list()
                .iter()
                .any(|p| p.pid == std::process::id())
        );
        assert!(found(&[(4, 0, "System"), (8, 4, "game.exe")], &[]).is_empty());
        let discord = [
            (10, 4, "explorer.exe"),
            (20, 10, "Discord.exe"),
            (21, 20, "Discord.exe"),
            (22, 20, "Discord.exe"),
            (30, 10, "game.exe"),
        ];
        assert_eq!(found(&discord, &[]), [(20, false)]);
        let mut two = discord.to_vec();
        two.push((40, 10, "discordptb.EXE"));
        assert_eq!(
            found(&two, &[(22, true), (40, false)]),
            [(20, true), (40, false)]
        );
        // The game was started from Discord: its sound is not a conversation.
        let mut inside = discord.to_vec();
        inside[4] = (30, 20, "game.exe");
        assert_eq!(found(&inside, &[(22, true)]), [(20, true)]);
        assert_eq!(found(&inside, &[(22, true), (30, true)]), [(22, true)]);
        assert_eq!(found(&inside, &[(30, true)]), []);
    }

    #[test]
    fn leaves_out_the_one_that_talks_and_names_the_others() {
        let t = |pid, active| Target {
            pid,
            file: format!("{pid}.exe"),
            active,
        };
        assert_eq!(left_out(&[], 5), (NOBODY, vec![]));
        assert_eq!(left_out(&[t(1, false)], NOBODY), (1, vec![]));
        assert_eq!(left_out(&[t(1, false), t(2, false)], 2), (2, vec![]));
        assert_eq!(left_out(&[t(1, false), t(2, true)], 1), (2, vec![]));
        let both = left_out(&[t(1, true), t(2, true)], 2);
        assert_eq!(both, (2, vec!["1.exe".to_owned()]));
    }

    #[test]
    fn a_stream_takes_over_without_a_hole_or_a_repeat() {
        let ms = Duration::from_millis;
        let sound = |n: usize| vec![1.0f32; n * CHANNELS];
        assert_eq!(joined(ms(100), ms(95), sound(480)), (ms(100), sound(240)));
        assert_eq!(joined(ms(100), ms(80), sound(480)), (ms(100), vec![]));
        let (at, later) = joined(ms(100), ms(110), sound(480));
        assert_eq!((at, later.len()), (ms(100), 960 * CHANNELS));
        assert_eq!((later[0], later[959 * CHANNELS]), (0.0, 1.0));
    }

    #[test]
    fn the_sum_has_no_holes() {
        let ms = Duration::from_millis;
        let none = std::iter::empty;
        let mut m = Mixer::new(ms(1_000), 1);
        assert!(m.take(ms(1_050), none()).is_none());
        let (at, silence) = m.take(ms(1_200), none()).unwrap();
        assert_eq!((at, silence.len()), (ms(1_000), 4_800 * CHANNELS));
        assert!(silence.iter().all(|s| *s == 0.0));
        // Two programs; the time of the second packet is a little off.
        m.add(1, Some(0), ms(1_090), &[0.25; 960 * CHANNELS]);
        m.add(1, Some(0), ms(1_113), &[0.25; 480 * CHANNELS]);
        m.add(2, Some(0), ms(1_110), &[0.5; 480 * CHANNELS]);
        let (at, sum) = m.take(ms(1_230), none()).unwrap();
        assert_eq!((at, sum.len()), (ms(1_100), 1_440 * CHANNELS));
        assert_eq!((sum[0], sum[480 * CHANNELS]), (0.25, 0.75));
        assert_eq!(sum[960 * CHANNELS..].iter().sum::<f32>(), 0.0);
        assert_eq!(m.take(ms(1_240), none()).unwrap().0, ms(1_130));
    }
}
