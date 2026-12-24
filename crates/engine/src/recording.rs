//! Long recordings: the engine hands every encoded packet to a writer thread. A recording
//! outlives the capture session, so a restarted source continues it.
use crate::{
    Engine, EngineEvent, Saved, now_unix_ms, policy,
    saving::{Tail, note},
};
use medalcraft_core::{
    Error, Result,
    clock::SessionClock,
    label,
    library::{ClipKind, ClipLibrary, ClipMetadata},
    media::{Clip, EncodedPacket, RecordingRequest, StreamRecorder, TrackId},
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

/// Packets on the way to the disk; about half a minute.
const QUEUE: usize = 4096;
/// A recording ends when the picture has been gone for this long.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// Free space below which a recording ends: the system and other programs need some too.
pub const RESERVE: u64 = 1 << 30;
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
}

pub(crate) struct Recording {
    id: u64,
    packets: mpsc::Sender<EncodedPacket>,
    started: Instant,
    bytes: Arc<AtomicU64>,
    /// Name for the finished file; a game may start after the recording.
    label: Arc<Mutex<Option<String>>>,
    /// The recording ends with this game.
    game: Option<medalcraft_core::media::ProcessIdentity>,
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

fn metadata(label: &Mutex<Option<String>>, created_unix_ms: u64) -> ClipMetadata {
    let game = label.lock().unwrap_or_else(PoisonError::into_inner).clone();
    ClipMetadata {
        game,
        created_unix_ms,
        kind: ClipKind::Recording,
    }
}

impl Engine {
    pub(crate) fn on_packet(&mut self, packet: EncodedPacket) {
        self.counters.packet(&packet);
        self.late_sound(&packet);
        if let Some(session) = &mut self.session
            && !packet.codec.is_video()
        {
            session.heard.insert(packet.track);
        }
        if let Some(r) = &mut self.recording {
            r.push(&packet);
        }
        if let Err(e) = self.video.replay_buffer().push(packet) {
            tracing::warn!(error = %e, "replay push failed");
        }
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
                self.manual = borrowed.flatten();
                self.reconcile().await;
                let reason = self.status.last_error.clone().unwrap_or_default();
                self.recording_failed(format!("capture did not start: {reason}"));
                return;
            }
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        let game = self.current_game().cloned();
        self.recordings += 1;
        let mut recording = Recording {
            id: self.recordings,
            packets: tx,
            started: Instant::now(),
            bytes: Arc::default(),
            label: Arc::new(Mutex::new(game.as_ref().map(|g| g.name.clone()))),
            game: game.map(|g| g.identity),
            borrowed,
            lost: None,
            skipping: false,
            video_end: Duration::ZERO,
            sound: HashMap::new(),
            ticks: 0,
        };
        // Begin with the last keyframe, not with the next one.
        for p in self
            .video
            .replay_buffer()
            .snapshot(Duration::ZERO)
            .unwrap_or_default()
        {
            recording.push(&p);
        }
        self.spawn_writer(&recording, rx);
        self.recording = Some(recording);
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
        let starts: Arc<Mutex<Vec<(std::path::PathBuf, u64)>>> = Arc::default();
        let request = RecordingRequest {
            tracks: self
                .session
                .as_ref()
                .map_or_else(Vec::new, |s| s.audio.clone()),
            options: policy::mux_options(&self.settings),
            next_file: {
                let (library, label) = (Arc::clone(&library), Arc::clone(&recording.label));
                let starts = Arc::clone(&starts);
                Box::new(move |at| {
                    let created = calendar(at);
                    let path = library.recording_path(&metadata(&label, created))?;
                    starts
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((path.clone(), created));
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
        let writer = tokio::task::spawn_blocking(move || recorder.record(request, packets));
        tokio::spawn(async move {
            let mut files = 0;
            while let Some(clip) = parts.recv().await {
                let created = starts
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .find(|(path, _)| *path == clip.path)
                    .map_or_else(now_unix_ms, |(_, at)| *at);
                files += 1;
                let result = library.adopt(clip, metadata(&label, created)).await;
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
        let borrowed = recording.borrowed;
        if self.session.is_some() {
            let tail = Tail::new(recording.video_end, recording.sound.clone());
            self.closing.push((recording, tail));
            self.finish_tails(false);
        }
        self.give_back_capture(borrowed).await;
        self.refresh_state();
        self.publish();
    }

    /// Capturing that was started only for a recording ends with it.
    async fn give_back_capture(&mut self, borrowed: Option<Option<bool>>) {
        if let Some(manual) = borrowed {
            self.manual = manual;
            self.reconcile().await;
        }
    }

    /// Nothing may start again while the engine stops.
    pub(crate) async fn end_recording_for_good(&mut self) {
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

    pub(crate) fn recording_follows(&mut self, game: &medalcraft_core::detection::ProcessInfo) {
        let by_hand = self.settings.detection.trigger == medalcraft_core::config::Trigger::Manual;
        if let Some(r) = &mut self.recording {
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
        self.recording
            .as_ref()
            .is_some_and(|r| r.game.as_ref() == Some(game))
    }

    fn show_recording(&mut self) {
        self.status.recording = self.recording.as_ref().map(|r| RecordingStatus {
            seconds: r.started.elapsed().as_secs(),
            bytes: r.bytes.load(Ordering::Relaxed),
        });
    }

    pub(crate) async fn watch_recording(&mut self) {
        let captured = self.session.is_some();
        let Some(r) = &mut self.recording else { return };
        r.ticks += 1;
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
        } else if self.recording.as_ref().is_some_and(|r| r.id == id) {
            // The writer gave up on its own.
            self.status.recording = None;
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
            for (path, metadata) in left {
                let size = |p: &std::path::Path| std::fs::metadata(p).map_or(0, |m| m.len());
                let before = size(&path);
                tokio::time::sleep(Duration::from_millis(500)).await;
                if size(&path) != before {
                    let clip = label::clip(&path);
                    tracing::info!(%clip, "recording in use; left alone");
                    continue;
                }
                let (worker, file) = (Arc::clone(&recorder), path.clone());
                let repaired = tokio::task::spawn_blocking(move || worker.repair(&file))
                    .await
                    .unwrap_or_else(|e| Err(Error::backend(e.to_string())));
                let result = match repaired {
                    Ok(clip) => library.adopt(clip, metadata).await,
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
