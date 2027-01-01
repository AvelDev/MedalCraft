//! Long recordings: the engine hands every encoded packet to a writer thread. A recording
//! outlives the capture session, so a restarted source continues it.
use crate::{
    Engine, EngineEvent, Saved, camera, now_unix_ms, policy,
    saving::{Tail, new_pair_id, note},
};
use medalcraft_core::{
    Error, Result,
    clock::SessionClock,
    config::SaveScreens,
    detection::ProcessInfo,
    events::MarkKind,
    label,
    library::{ClipKind, ClipLibrary, ClipMetadata, Pair, SCREEN, split_kinds},
    media::{Clip, EncodedPacket, MuxOptions, RecordingRequest, StreamRecorder, TrackId},
    programs::{Program, TrackNames},
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

/// Packets on the way to the disk; about half a minute.
pub(crate) const QUEUE: usize = 4096;
/// A recording ends when the picture has been gone for this long.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// A game that comes back so soon was only missed in the list of programs, or it changed its
/// process: its recording goes on.
const RETURN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 6 });
/// Free space below which a recording ends: the system and other programs need some too.
pub const RESERVE: u64 = 1 << 30;
/// More than a day of a busy game.
const MOST_MARKS: usize = 10_000;
/// How often the free space is checked, in ticks of the engine.
const SPACE_TICKS: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Asked for by the user, or the application ends.
    User,
    GameEnded,
    LowSpace,
    /// The picture did not come back.
    CaptureLost,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingStatus {
    pub seconds: u64,
    pub bytes: u64,
    /// Moments marked by the player so far.
    pub marks: usize,
    /// The screen without a game, asked for with `Command::RecordScreen`.
    pub screen: bool,
}

/// A file of a recording: one, or more when the format of the picture changes on the way.
pub(crate) struct Part {
    path: std::path::PathBuf,
    created_unix_ms: u64,
    /// Its beginning in the time of the session, like that of the marks.
    pub at: Duration,
    pair: Option<Pair>,
    /// A file of the second picture belongs to this one already.
    taken: bool,
}

#[derive(Default)]
pub(crate) struct Moments {
    /// Files of the game.
    pub parts: Vec<Part>,
    /// Those of the second picture, which has the same marks.
    seconds: Vec<Part>,
    marks: Vec<(Duration, MarkKind)>,
    /// The camera, for the files of the game.
    pub films: Vec<camera::FilmPart>,
}

impl Moments {
    fn parts(&mut self, second: bool) -> &mut Vec<Part> {
        if second {
            &mut self.seconds
        } else {
            &mut self.parts
        }
    }

    /// The file of the game that a second picture from this time belongs to.
    fn pair_at(&mut self, at: Duration) -> Option<Pair> {
        let game = self.parts.iter_mut().rev().find(|p| p.at <= at)?;
        if std::mem::replace(&mut game.taken, true) {
            return None;
        }
        Some(Pair {
            second: true,
            offset_ms: (at - game.at).as_millis() as u64,
            ..game.pair.clone()?
        })
    }

    /// Marks of one file, in milliseconds from its beginning. A mark belongs to the file
    /// that was being written then.
    fn of(&self, second: bool, part: usize) -> (Vec<u64>, Vec<MarkKind>) {
        let parts = if second { &self.seconds } else { &self.parts };
        let Some(at) = parts.get(part).map(|p| p.at) else {
            return Default::default();
        };
        let next = parts.get(part + 1).map_or(Duration::MAX, |p| p.at);
        // A game can say something later than the player.
        let mut marks: Vec<_> = self
            .marks
            .iter()
            .filter(|m| (at..next).contains(&m.0))
            .collect();
        marks.sort_by_key(|m| m.0);
        split_kinds(marks.iter().map(|m| ((m.0 - at).as_millis() as u64, m.1)))
    }
}

pub(crate) struct Recording {
    id: u64,
    second: bool,
    /// The user may want only the game.
    wants_second: bool,
    packets: mpsc::Sender<EncodedPacket>,
    started: Instant,
    bytes: Arc<AtomicU64>,
    /// Name for the finished file; a game may start after the recording.
    label: Arc<Mutex<Option<String>>>,
    /// Those of the capture it began with; a restarted one keeps them.
    programs: TrackNames,
    /// How they were in the last note for a crash.
    noted: BTreeMap<u8, Program>,
    pub moments: Arc<Mutex<Moments>>,
    /// Films of the camera in the note for a crash.
    noted_films: usize,
    /// The recording ends with this game.
    game: Option<medalcraft_core::media::ProcessIdentity>,
    /// Name of the game that ended and since when; see `RETURN`.
    left: Option<(String, Instant)>,
    /// Capturing was off before; holds the manual switch to bring back.
    pub(crate) borrowed: Option<Option<bool>>,
    lost: Option<Instant>,
    /// The disk did not keep up: wait for the next keyframe.
    skipping: bool,
    /// End of the video and of every track of sound so far.
    video_end: Duration,
    sound: HashMap<TrackId, Duration>,
    ticks: u32,
}

impl Recording {
    /// Never waits, because the same task also feeds the replay buffer.
    pub(crate) fn push(&mut self, packet: &EncodedPacket) {
        if self.left.is_some() {
            // Without the game it could be the desktop.
            self.skipping = true;
            return;
        }
        note(packet, &mut self.video_end, &mut self.sound);
        let key = packet.codec.is_video() && packet.keyframe;
        if self.skipping && !key {
            return;
        }
        self.skipping = match self.packets.try_send(packet.clone()) {
            Err(mpsc::error::TrySendError::Full(_)) => {
                if !self.skipping {
                    tracing::warn!("the disk does not keep up with the recording");
                }
                true
            }
            // A failed writer reports itself.
            _ => false,
        };
    }
}

fn metadata(
    label: &Mutex<Option<String>>,
    created_unix_ms: u64,
    pair: Option<Pair>,
) -> ClipMetadata {
    let game = label.lock().unwrap_or_else(PoisonError::into_inner).clone();
    ClipMetadata {
        game,
        created_unix_ms,
        kind: ClipKind::Recording,
        pair,
        ..ClipMetadata::default()
    }
}

/// Both writers begin at once, and the file of the game has to be there to be joined. Only the
/// thread that writes the second picture waits, while its packets wait in the queue.
fn wait_for_game(moments: &Mutex<Moments>, at: Duration) {
    for _ in 0..500 {
        let there = {
            let m = moments.lock().unwrap_or_else(PoisonError::into_inner);
            m.parts.iter().any(|p| p.at <= at)
        };
        if there {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Engine {
    pub(crate) fn on_packet(&mut self, packet: EncodedPacket) {
        self.counters.packet(&packet);
        self.late_sound(&packet);
        let mut wanted = true;
        if let Some(session) = &mut self.session
            && !packet.codec.is_video()
        {
            session.heard.insert(packet.track);
            // Most tracks for programs wait for one the whole time.
            if packet.track.program_number().is_some() {
                wanted = session.loud.contains(&packet.track)
                    || (!packet.is_silence() && session.loud.insert(packet.track));
            }
        }
        self.push_live(&packet);
        if let Some(r) = &mut self.recording {
            r.push(&packet);
        }
        if let Some(r) = &mut self.second_recording
            && !packet.codec.is_video()
        {
            r.push(&packet);
        }
        if wanted && let Err(e) = self.video.replay_buffer().push(packet) {
            tracing::warn!(error = %e, "replay push failed");
        }
    }

    /// The second picture of a recording begins with the first one that can start a file.
    pub(crate) fn record_second(&mut self, packet: &EncodedPacket) {
        for (r, tail) in self.closing.iter_mut().filter(|(r, _)| r.second) {
            if tail.has_time(packet.pts) {
                r.push(packet);
            }
        }
        if let Some(r) = &mut self.second_recording {
            r.push(packet);
            return;
        }
        if !packet.keyframe {
            return;
        }
        // Not from before it, when the game has not given its first picture yet.
        let start = self.recording.as_ref().filter(|r| r.wants_second);
        let start = start.and_then(|r| {
            let moments = r.moments.lock().unwrap_or_else(PoisonError::into_inner);
            moments.parts.last().map(|p| p.at)
        });
        if start.is_some_and(|at| packet.pts >= at) {
            self.start_second_recording(vec![packet.clone()]);
        }
    }

    fn start_second_recording(&mut self, pictures: Vec<EncodedPacket>) {
        let (Some(game), Some(first)) = (&self.recording, pictures.first()) else {
            return;
        };
        let start = first.pts;
        let (tx, rx) = mpsc::channel(QUEUE);
        self.recordings += 1;
        let mut recording = Recording {
            id: self.recordings,
            second: true,
            wants_second: false,
            packets: tx,
            started: Instant::now(),
            bytes: Arc::default(),
            label: Arc::clone(&game.label),
            programs: game.programs.clone(),
            noted: BTreeMap::new(),
            moments: Arc::clone(&game.moments),
            noted_films: 0,
            game: None,
            left: None,
            borrowed: None,
            lost: None,
            skipping: false,
            video_end: Duration::ZERO,
            sound: HashMap::new(),
            ticks: 0,
        };
        let mut packets = self.video.replay_buffer().sound_from(start);
        packets.extend(pictures);
        packets.sort_by_key(|p| (p.dts, !p.codec.is_video()));
        for p in &packets {
            recording.push(p);
        }
        self.spawn_writer(&recording, rx);
        self.second_recording = Some(recording);
        tracing::info!("the second picture is recorded too");
    }

    pub(crate) async fn toggle_recording(&mut self) {
        if self.recording.is_some() {
            self.end_recording(StopReason::User).await;
        } else if self.screen.recording_waits() {
            self.forget_waiting_recording().await;
        } else {
            self.start_recording().await;
        }
    }

    pub(crate) async fn start_recording(&mut self) {
        if self.recording.is_some() {
            return;
        }
        if self.library.space().is_ok_and(|s| s.free < RESERVE) {
            self.give_back_capture(None).await;
            self.recording_failed("not enough free disk space to record".into());
            return;
        }
        let mut borrowed = self.screen.waiting_recording();
        if self.session.is_none() {
            borrowed = borrowed.or(Some(self.manual));
            self.manual = Some(true);
            self.restart_at = None;
            self.reconcile().await;
            if self.screen.is_asking() {
                self.screen.record_later(borrowed.flatten());
                return;
            }
            if self.session.is_none() {
                self.give_back_capture(borrowed).await;
                let reason = self.status.last_error.clone().unwrap_or_default();
                self.recording_failed(format!("capture did not start: {reason}"));
                return;
            }
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        let alone = self.only_screen.is_some();
        let game = self.current_game().filter(|_| !alone).cloned();
        self.recordings += 1;
        let mut recording = Recording {
            id: self.recordings,
            second: false,
            wants_second: !alone && self.settings.second.save != SaveScreens::Game,
            packets: tx,
            started: Instant::now(),
            bytes: Arc::default(),
            label: Arc::new(Mutex::new(match alone {
                true => Some(SCREEN.into()),
                false => game.as_ref().map(|g| g.name.clone()),
            })),
            programs: self.audio.programs(),
            noted: BTreeMap::new(),
            moments: Arc::default(),
            noted_films: 0,
            game: game.map(|g| g.identity),
            left: None,
            borrowed,
            lost: None,
            skipping: false,
            video_end: Duration::ZERO,
            sound: HashMap::new(),
            ticks: 0,
        };
        // Begin with the last keyframe, not with the next one.
        let begun = self.first_moments().unwrap_or_default();
        for p in &begun {
            recording.push(p);
        }
        self.spawn_writer(&recording, rx);
        let wants_second = recording.wants_second;
        self.recording = Some(recording);
        if let (true, Some(first), Some(second)) = (wants_second, begun.first(), &self.second) {
            // Both files begin at the same moment.
            let end = second.seen.max(first.pts);
            let pictures = second.pictures(first.pts, end);
            self.start_second_recording(pictures);
        }
        self.show_recording();
        self.emit(EngineEvent::RecordingStarted);
        tracing::info!("recording started");
    }

    fn spawn_writer(&self, recording: &Recording, packets: mpsc::Receiver<EncodedPacket>) {
        let (recorder, library): (Arc<dyn StreamRecorder>, Arc<dyn ClipLibrary>) =
            (Arc::clone(&self.recorder), Arc::clone(&self.library));
        let (parts_tx, mut parts) = mpsc::unbounded_channel::<Clip>();
        // Start of a file, from the session clock to the calendar.
        let calendar = |at: Duration| {
            now_unix_ms().saturating_sub(SessionClock::now().saturating_sub(at).as_millis() as u64)
        };
        let moments = Arc::clone(&recording.moments);
        let second = recording.second;
        // The game writes its files without a pair when there cannot be a second picture.
        let paired = self.is_paired() && recording.wants_second;
        let request = RecordingRequest {
            tracks: self
                .session
                .as_ref()
                .map_or_else(Vec::new, |s| s.audio.clone()),
            options: MuxOptions {
                programs: recording.programs.clone(),
                held_fps: match second {
                    true => Some(self.settings.second.fps),
                    false => self.held,
                },
                ..policy::mux_options(&self.settings)
            },
            next_file: {
                let (library, label) = (Arc::clone(&library), Arc::clone(&recording.label));
                let moments = Arc::clone(&moments);
                Box::new(move |at| {
                    let created = calendar(at);
                    if second {
                        wait_for_game(&moments, at);
                    }
                    let mut moments = moments.lock().unwrap_or_else(PoisonError::into_inner);
                    let pair = match second {
                        true => moments.pair_at(at),
                        false => paired.then(|| Pair {
                            id: new_pair_id(),
                            ..Pair::default()
                        }),
                    };
                    let path = library.recording_path(&metadata(&label, created, pair.clone()))?;
                    moments.parts(second).push(Part {
                        path: path.clone(),
                        created_unix_ms: created,
                        at,
                        pair,
                        taken: false,
                    });
                    Ok(path)
                })
            },
            finished: Arc::new(move |clip| {
                let _ = parts_tx.send(clip);
            }),
            bytes: Arc::clone(&recording.bytes),
        };
        let (tx, label, id) = (
            self.save_tx.clone(),
            Arc::clone(&recording.label),
            recording.id,
        );
        let layers = self.settings.layers.clone();
        let writer = tokio::task::spawn_blocking(move || recorder.record(request, packets));
        tokio::spawn(async move {
            let mut files = 0;
            while let Some(clip) = parts.recv().await {
                let (created, pair, marks, part) = {
                    let mut m = moments.lock().unwrap_or_else(PoisonError::into_inner);
                    let parts = m.parts(second);
                    match parts.iter().position(|p| p.path == clip.path) {
                        Some(i) => {
                            let part = &parts[i];
                            let (created, pair) = (part.created_unix_ms, part.pair.clone());
                            (created, pair, m.of(second, i), Some(i))
                        }
                        None => (now_unix_ms(), None, Default::default(), None),
                    }
                };
                files += 1;
                let mut metadata = metadata(&label, created, pair);
                (metadata.marks, metadata.mark_kinds) = marks;
                if let Some(part) = part.filter(|_| !second) {
                    metadata.edit = camera::edit_of_part(&moments, part, &*library, &layers).await;
                }
                let result = library.adopt(clip, metadata).await;
                let _ = tx.send(Saved::Recording(result)).await;
            }
            let result = match writer.await {
                Ok(Ok(())) if files == 0 => Err(Error::format("the recording is empty")),
                Ok(result) => result,
                Err(e) => Err(Error::backend(format!("recorder panicked: {e}"))),
            };
            let _ = tx.send(Saved::RecordingEnded(id, result)).await;
        });
    }

    /// The writer finishes in the background and reports every file.
    pub(crate) async fn end_recording(&mut self, reason: StopReason) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        tracing::info!(
            ?reason,
            seconds = recording.started.elapsed().as_secs(),
            bytes = recording.bytes.load(Ordering::Relaxed),
            "recording ends"
        );
        self.status.recording = None;
        self.status.saving += 1;
        self.finishing.insert(recording.id);
        self.emit(EngineEvent::RecordingStopped(reason));
        self.end_film();
        let borrowed = recording.borrowed;
        let second = self.second_recording.take();
        if let Some(second) = &second {
            self.status.saving += 1;
            self.finishing.insert(second.id);
        }
        if self.session.is_some() {
            let end = match self.held {
                Some(_) => SessionClock::now(),
                None => recording.video_end,
            };
            let tail = |r: &Recording| Tail::new(end, r.sound.clone());
            if let Some(second) = second {
                let tail = tail(&second).with_second_picture();
                self.closing.push((second, tail));
            }
            let tail = tail(&recording);
            self.closing.push((recording, tail));
            self.finish_tails(false);
        }
        self.give_back_capture(borrowed).await;
        self.refresh_state();
        self.publish();
    }

    /// Nothing may start again while the engine stops.
    pub(crate) async fn end_recording_for_good(&mut self) {
        self.only_screen = None;
        if let Some(r) = &mut self.recording {
            r.borrowed = None;
        }
        self.end_recording(StopReason::User).await;
    }

    /// After a game ended or the settings changed.
    pub(crate) async fn end_recording_without_capture(&mut self, reason: StopReason) {
        if !self.wants_capture() {
            self.end_recording(reason).await;
        }
    }

    pub(crate) fn recording_follows(&mut self, game: &ProcessInfo) {
        let by_hand = self.settings.detection.trigger == medalcraft_core::config::Trigger::Manual;
        let alone = self.only_screen.is_some();
        if let Some(r) = &mut self.recording {
            if alone {
                // It goes on as it is. The game is recorded after it.
                if !by_hand {
                    r.borrowed = Some(None);
                }
                return;
            }
            if !by_hand {
                r.borrowed = None; // the capture belongs to the game now
            }
            if r.game.is_none() {
                r.game = Some(game.identity.clone());
                *r.label.lock().unwrap_or_else(PoisonError::into_inner) = Some(game.name.clone());
            }
        }
    }

    pub(crate) fn recording_ends_with(
        &self,
        game: &medalcraft_core::media::ProcessIdentity,
    ) -> bool {
        use medalcraft_core::config::{TargetMode, Trigger};
        // The whole screen is recorded all the time, with a game or without one.
        if self.settings.detection.trigger == Trigger::Always
            && self.settings.capture.target != TargetMode::GameWindow
        {
            return false;
        }
        self.recording
            .as_ref()
            .is_some_and(|r| r.game.as_ref() == Some(game))
    }

    /// The game of the recording is not among the running programs any more.
    pub(crate) async fn recorded_game_left(&mut self, game: Option<&ProcessInfo>) {
        let returns = game.filter(|g| {
            // Another game would get into the recording.
            self.games.is_empty() && !self.settings.detection.ignores(&g.file)
        });
        match (returns, &mut self.recording) {
            (Some(game), Some(r)) => {
                tracing::info!("the game of the recording is gone; waiting for it");
                r.left = Some((game.name.clone(), Instant::now()));
            }
            _ => self.end_recording(StopReason::GameEnded).await,
        }
    }

    /// Before a game that has just started is recorded.
    pub(crate) async fn recorded_game_returns(&mut self, game: &ProcessInfo) {
        let Some(r) = &mut self.recording else { return };
        match r.left.take() {
            Some((name, since)) if name == game.name => {
                let ms = since.elapsed().as_millis() as u64;
                tracing::info!(ms, "the game of the recording is back");
                r.game = Some(game.identity.clone());
            }
            Some(_) => self.end_recording(StopReason::GameEnded).await,
            None => {}
        }
    }

    pub(crate) fn waits_for_its_game(&self) -> bool {
        self.recording.as_ref().is_some_and(|r| r.left.is_some())
    }

    fn show_recording(&mut self) {
        let screen = self.only_screen.is_some();
        self.status.recording = self.recording.as_ref().map(|r| RecordingStatus {
            seconds: r.started.elapsed().as_secs(),
            bytes: r.bytes.load(Ordering::Relaxed),
            marks: r
                .moments
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .marks
                .iter()
                .filter(|m| m.1 == MarkKind::Hand)
                .count(),
            screen,
        });
    }

    /// Mark this moment of the recording, also in the note that a crash leaves behind.
    pub(crate) fn add_mark(&mut self) {
        let Some(r) = &self.recording else {
            self.emit(EngineEvent::NothingToMark);
            return;
        };
        let seconds = r.started.elapsed().as_secs();
        self.push_mark(SessionClock::now(), MarkKind::Hand);
        self.keep_note();
        tracing::info!(seconds, "moment marked");
        self.show_recording();
        self.emit(EngineEvent::MarkAdded { seconds });
        self.publish();
    }

    /// False without a recording.
    pub(crate) fn push_mark(&self, at: Duration, kind: MarkKind) -> bool {
        let Some(r) = &self.recording else {
            return false;
        };
        let moments = r.moments.lock();
        let mut moments = moments.unwrap_or_else(PoisonError::into_inner);
        let more = moments.marks.len() < MOST_MARKS;
        if more {
            moments.marks.push((at, kind));
        }
        more
    }

    /// What a crash would lose: the marks, and whose the tracks are.
    pub(crate) fn keep_note(&self) {
        let Some(r) = &self.recording else { return };
        let (moments, label) = (Arc::clone(&r.moments), Arc::clone(&r.label));
        let (library, programs) = (Arc::clone(&self.library), r.programs.clone());
        let layers = self.settings.layers.clone();
        tokio::task::spawn_blocking(move || {
            // Held to the end: a later mark must not be overwritten by an earlier note.
            let m = moments.lock().unwrap_or_else(PoisonError::into_inner);
            for (second, parts) in [(false, &m.parts), (true, &m.seconds)] {
                let Some(part) = parts.last() else {
                    continue;
                };
                let mut metadata = metadata(&label, part.created_unix_ms, part.pair.clone());
                (metadata.marks, metadata.mark_kinds) = m.of(second, parts.len() - 1);
                metadata.slots = programs.slots();
                if !second {
                    metadata.edit = camera::noted_edit(&m, parts.len() - 1, &*library, &layers);
                }
                if let Err(e) = library.note_recording(&part.path, &metadata) {
                    tracing::warn!(error = %e, "nothing kept for a crash");
                }
            }
        });
    }

    pub(crate) async fn watch_recording(&mut self) {
        let captured = self.session.is_some();
        let Some(r) = &mut self.recording else { return };
        if r.left.as_ref().is_some_and(|l| l.1.elapsed() > RETURN) {
            self.end_recording(StopReason::GameEnded).await;
            return;
        }
        r.ticks += 1;
        // The first file is there only after the first pictures.
        let (begun, films) = {
            let moments = r.moments.lock().unwrap_or_else(PoisonError::into_inner);
            (!moments.parts.is_empty(), moments.films.len())
        };
        let slots = r.programs.slots();
        if begun && (slots != r.noted || films > r.noted_films) {
            (r.noted, r.noted_films) = (slots, films);
            self.keep_note();
        }
        let Some(r) = &mut self.recording else { return };
        let check = r.ticks.is_multiple_of(SPACE_TICKS);
        if captured {
            r.lost = None;
        } else if r.lost.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
            self.end_recording(StopReason::CaptureLost).await;
            return;
        }
        if check && self.library.space().is_ok_and(|s| s.free < RESERVE) {
            self.end_recording(StopReason::LowSpace).await;
            return;
        }
        self.show_recording();
    }

    pub(crate) fn recording_failed(&mut self, message: String) {
        let message_only = label::without_names(&message);
        tracing::error!(message = %message_only, "recording failed");
        self.emit(EngineEvent::RecordingFailed(message));
    }

    pub(crate) async fn on_recording_ended(&mut self, id: u64, result: Result<()>) {
        if self.finishing.remove(&id) {
            self.status.saving = self.status.saving.saturating_sub(1);
        } else if self.second_recording.as_ref().is_some_and(|r| r.id == id) {
            // The game goes on without it. Another try would only fill the same disk.
            self.second_recording = None;
            if let Some(r) = &mut self.recording {
                r.wants_second = false;
            }
            if let Err(e) = result {
                self.warn(format!("the second picture is not recorded any more: {e}"));
            }
            return;
        } else if self.recording.as_ref().is_some_and(|r| r.id == id) {
            // The writer gave up on its own.
            self.status.recording = None;
            self.second_recording = None;
            if let Some(r) = self.recording.take() {
                self.give_back_capture(r.borrowed).await;
            }
        }
        if let Err(e) = result {
            self.recording_failed(e.to_string());
        }
        self.refresh_state();
        self.publish();
    }

    /// Recordings of an application that was killed go to the library.
    pub(crate) fn recover_recordings(&self) {
        let left = self.library.unfinished();
        if left.is_empty() {
            return;
        }
        tracing::info!(files = left.len(), "recordings to repair");
        let (recorder, library, tx) = (
            Arc::clone(&self.recorder),
            Arc::clone(&self.library),
            self.save_tx.clone(),
        );
        tokio::spawn(async move {
            // FFmpeg may still be finishing a file after its parent died.
            tokio::time::sleep(Duration::from_secs(if cfg!(test) { 0 } else { 5 })).await;
            for (path, mut metadata) in left {
                let size = |p: &std::path::Path| std::fs::metadata(p).map_or(0, |m| m.len());
                let before = size(&path);
                tokio::time::sleep(Duration::from_millis(500)).await;
                if size(&path) != before {
                    let clip = label::clip(&path);
                    tracing::info!(%clip, "recording in use; left alone");
                    continue;
                }
                let (worker, file) = (Arc::clone(&recorder), path.clone());
                let programs = TrackNames::from_slots(&metadata.slots);
                let mut edit = metadata.edit.take();
                let work = move || {
                    let clip = worker.repair(&file, &programs)?;
                    if let Some(edit) = &mut edit {
                        camera::repair_films(&*worker, &file, edit);
                    }
                    Ok((clip, edit))
                };
                let repaired = tokio::task::spawn_blocking(work)
                    .await
                    .unwrap_or_else(|e| Err(Error::backend(e.to_string())));
                let result = match repaired {
                    Ok((clip, edit)) => {
                        metadata.edit = edit;
                        library.adopt(clip, metadata).await
                    }
                    Err(e) => {
                        // Only when there is really nothing in it. FFmpeg may be missing now.
                        if matches!(e, Error::Format(_)) {
                            library.give_up(&path);
                        }
                        Err(e)
                    }
                };
                match result {
                    Ok(record) => {
                        let _ = tx.send(Saved::Recovered(record)).await;
                    }
                    Err(e) => {
                        let clip = label::clip(&path);
                        tracing::warn!(%clip, error = %e, "recording not recovered");
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_belongs_to_one_file() {
        let part = |name: &str, seconds| Part {
            path: name.into(),
            created_unix_ms: 0,
            at: Duration::from_secs(seconds),
            pair: Some(Pair {
                id: name.into(),
                ..Pair::default()
            }),
            taken: false,
        };
        let mut moments = Moments {
            parts: vec![part("a", 100), part("b", 160)],
            seconds: vec![part("c", 130)],
            marks: [160, 110, 159, 200]
                .map(|s| (Duration::from_secs(s), MarkKind::Hand))
                .to_vec(),
            films: Vec::new(),
        };
        assert_eq!(moments.of(false, 0), (vec![10_000, 59_000], vec![]));
        assert_eq!(moments.of(false, 1).0, [0, 40_000]);
        assert!(moments.of(false, 2).0.is_empty());
        assert_eq!(moments.of(true, 0).0, [29_000, 30_000, 70_000]);
        moments.marks[1].1 = MarkKind::Kill;
        assert_eq!(moments.of(false, 0).1, [MarkKind::Kill, MarkKind::Hand]);

        // A second picture belongs to the file that was being written, once.
        let mut pair = |seconds| moments.pair_at(Duration::from_secs(seconds));
        assert_eq!(pair(99), None);
        let first = pair(130).unwrap();
        assert!(first.second);
        assert_eq!((first.id.as_str(), first.offset_ms), ("a", 30_000));
        assert_eq!(pair(140), None);
        assert_eq!(pair(160).unwrap().offset_ms, 0);
    }
}
