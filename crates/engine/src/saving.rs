//! Clips on their way to the disk: waiting for the last sound, written, or kept after an
//! error so that the user can try again.
use crate::{Engine, EngineEvent, Saved, camera, now_unix_ms, policy, storage};
use medalcraft_core::{
    config::SaveScreens,
    label,
    library::{ClipMetadata, Pair, SCREEN},
    media::{EncodedPacket, MuxOptions, TrackId},
    programs::TrackNames,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a finished video waits for its sound. Usually it is a part of a second; on a
/// computer that a game keeps busy the encoder of the sound can be seconds late.
const SOUND_PATIENCE: Duration = Duration::from_secs(10);
/// The same for the second picture, which may simply not change.
const PICTURE_PATIENCE: Duration = Duration::from_secs(1);
/// How long a clip that could not be written stays in the memory.
const KEEP_FAILED: Duration = Duration::from_secs(600);

const NO_SPACE: &str = "not enough free disk space to save";

/// The sound that a video still lacks.
pub(crate) struct Tail {
    /// End of the video.
    end: Duration,
    /// End of the sound so far, for every track in the video.
    sound: HashMap<TrackId, Duration>,
    patience: Instant,
    /// Until when to wait for the last moments of the second picture.
    picture: Option<Instant>,
}

impl Tail {
    pub(crate) fn new(end: Duration, sound: HashMap<TrackId, Duration>) -> Self {
        let patience = Instant::now() + SOUND_PATIENCE;
        Self {
            end,
            sound,
            patience,
            picture: None,
        }
    }

    pub(crate) fn with_second_picture(self) -> Self {
        Self {
            picture: Some(Instant::now() + PICTURE_PATIENCE),
            ..self
        }
    }

    /// Whether a second picture from this time belongs to the video.
    pub(crate) fn has_time(&self, at: Duration) -> bool {
        at < self.end
    }

    /// `heard`: tracks that have had any sound. Another one may never have it.
    fn of(packets: &[EncodedPacket], heard: &HashSet<TrackId>) -> Self {
        let start = packets.first().map_or(Duration::ZERO, |p| p.pts);
        let mut sound = heard.iter().map(|t| (*t, start)).collect();
        let mut end = start;
        for p in packets {
            note(p, &mut end, &mut sound);
        }
        Self::new(end, sound)
    }

    /// Whether the packet belongs to the video.
    pub(crate) fn takes(&mut self, p: &EncodedPacket) -> bool {
        let Some(end) = self.sound.get_mut(&p.track).filter(|e| p.pts >= **e) else {
            return false;
        };
        *end = p.end();
        p.pts < self.end
    }

    fn has_all(&self) -> bool {
        self.sound.values().all(|e| *e >= self.end)
    }

    /// Nothing more to wait for. `seen` is the end of the newest second picture.
    pub(crate) fn is_complete(&self, seen: Duration) -> bool {
        if self
            .picture
            .is_some_and(|until| seen < self.end && Instant::now() < until)
        {
            return false;
        }
        let late = Instant::now() >= self.patience;
        if late && !self.has_all() {
            tracing::warn!("the sound of the last moments did not come");
        }
        late || self.has_all()
    }
}

/// Keep the ends of the video and of every track of sound.
pub(crate) fn note(
    p: &EncodedPacket,
    video: &mut Duration,
    sound: &mut HashMap<TrackId, Duration>,
) {
    let end = if p.codec.is_video() {
        video
    } else {
        sound.entry(p.track).or_default()
    };
    *end = p.end().max(*end);
}

pub(crate) struct Unsaved {
    /// The game and the sound.
    packets: Vec<EncodedPacket>,
    metadata: ClipMetadata,
    /// Those of the session it comes from.
    programs: TrackNames,
    seconds: u32,
    screens: SaveScreens,
    /// The memory had less than that.
    short: bool,
    /// See `MuxOptions::held_fps`, for the file of the game.
    held: Option<u32>,
    /// The file of the game is wanted and not written yet.
    game: bool,
    second: SecondPart,
    /// Films of the camera; `None` until they are taken from its buffer.
    camera: Option<Vec<Vec<EncodedPacket>>>,
    /// The camera and the other layers belong to a file that was written before.
    layered: bool,
}

enum SecondPart {
    None,
    /// Taken from its buffer when the sound is complete.
    Wanted,
    Ready(Vec<EncodedPacket>),
}

impl Unsaved {
    fn asked(&self) -> Asked {
        (self.seconds, self.screens)
    }

    fn end(&self) -> Duration {
        let pictures = self.packets.iter().filter(|p| p.codec.is_video());
        pictures.map(EncodedPacket::end).max().unwrap_or_default()
    }

    fn start(&self) -> Duration {
        self.packets.first().map_or(Duration::ZERO, |p| p.pts)
    }

    fn bytes(&self) -> u64 {
        let sum = |packets: &[EncodedPacket], pictures: Option<bool>| -> u64 {
            let fits = |p: &&EncodedPacket| pictures.is_none_or(|v| p.codec.is_video() == v);
            let sizes = packets.iter().filter(fits).map(|p| p.data.len() as u64);
            sizes.sum()
        };
        let game = if self.game {
            sum(&self.packets, None)
        } else {
            0
        };
        let runs = self.camera.iter().flatten().filter(|_| !self.layered);
        let game = game + runs.map(|run| sum(run, None)).sum::<u64>();
        match &self.second {
            SecondPart::Ready(pictures) => {
                game + sum(pictures, None) + sum(&self.packets, Some(false))
            }
            _ => game,
        }
    }

    /// The second picture with the same sound as the game.
    fn second_packets(&self) -> Option<Vec<EncodedPacket>> {
        let SecondPart::Ready(pictures) = &self.second else {
            return None;
        };
        let sound = self.packets.iter().filter(|p| !p.codec.is_video());
        let mut packets: Vec<_> = pictures.iter().chain(sound).cloned().collect();
        packets.sort_by_key(|p| p.dts);
        Some(packets)
    }
}

/// Connects the two files of one moment.
pub(crate) fn new_pair_id() -> String {
    let mut bytes = [0u8; 16];
    // Without random numbers the time still makes it different from the others.
    if getrandom::fill(&mut bytes).is_err() {
        bytes = u128::from(now_unix_ms()).to_be_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Asked for again sooner than this, a clip that is still being written is the same one;
/// later something new may have happened.
const SAME_CLIP: Duration = Duration::from_secs(1);

/// The length of a clip and its pictures.
pub(crate) type Asked = (u32, SaveScreens);

/// A clip that was written, perhaps without one of its files.
pub(crate) struct Written {
    pub record: Option<medalcraft_core::library::ClipRecord>,
    pub asked: Asked,
    /// It is shorter than it was asked to be.
    pub short: bool,
    /// What is left to write, and why.
    pub failed: Option<(Unsaved, medalcraft_core::Error)>,
}

/// Clips that are not being written yet, or not any more.
#[derive(Default)]
pub(crate) struct Waiting {
    for_sound: Vec<(Unsaved, Tail)>,
    failed: Option<Failed>,
    /// Every clip on its way to the disk.
    asked: Vec<(Asked, Instant)>,
}

struct Failed {
    clip: Unsaved,
    at: Instant,
    /// It failed at once, so the last sound is still coming.
    tail: Option<Tail>,
}

impl Waiting {
    pub(crate) fn is_waiting(&self) -> bool {
        !self.for_sound.is_empty() || self.failed.as_ref().is_some_and(|f| f.tail.is_some())
    }

    /// A clip is on the disk, or never will be.
    pub(crate) fn answered(&mut self, asked: Asked) {
        if let Some(i) = self.asked.iter().position(|a| a.0 == asked) {
            self.asked.remove(i);
        }
    }
}

impl Engine {
    /// End of the newest second picture.
    fn second_seen(&self) -> Duration {
        self.second.as_ref().map_or(Duration::MAX, |s| s.seen)
    }

    /// `screens`: what to save instead of what is set.
    pub(crate) fn save_clip(&mut self, seconds: Option<u32>, screens: Option<SaveScreens>) {
        self.save_last(seconds, screens, false);
    }

    /// Nobody asked for it now, so the list of clips tells it apart.
    pub(crate) fn save_after_event(&mut self, seconds: u32) {
        self.save_last(Some(seconds), None, true);
    }

    fn save_last(&mut self, seconds: Option<u32>, screens: Option<SaveScreens>, automatic: bool) {
        let asked = screens;
        let screens = screens.unwrap_or(self.settings.second.save);
        let seconds = seconds.unwrap_or(self.settings.clips.clip_seconds).max(1);
        // A key pressed twice by accident would only write nearly the same clip once more.
        let again = |(asked, at): &(Asked, Instant)| {
            *asked == (seconds, screens) && at.elapsed() < SAME_CLIP
        };
        if self.waiting.asked.iter().any(again) {
            tracing::info!(seconds, "the same clip is still being saved");
            return self.emit(EngineEvent::SaveBusy);
        }
        let packets = match self.last_moments(Duration::from_secs(u64::from(seconds))) {
            Ok(p) => p,
            Err(e) => return self.save_failed(format!("nothing to save yet: {e}")),
        };
        let metadata = ClipMetadata {
            game: self
                .current_game()
                .or(self.last_game.as_ref())
                .map(|g| g.name.clone())
                .filter(|_| self.only_screen.is_none())
                .or(self.only_screen.as_ref().map(|_| SCREEN.into())),
            created_unix_ms: now_unix_ms(),
            automatic,
            ..ClipMetadata::default()
        };
        let mut tail = match &self.session {
            Some(session) => Tail::of(&packets, &session.heard),
            None => Tail::of(&packets, &HashSet::new()),
        };
        let begin = packets.first().map_or(Duration::ZERO, |p| p.pts);
        let length = tail.end.saturating_sub(begin);
        let mut clip = Unsaved {
            // Less than a second is a matter of rounding.
            short: length + Duration::from_secs(1) <= Duration::from_secs(seconds.into()),
            packets,
            metadata,
            programs: self.audio.programs(),
            seconds,
            screens,
            held: self.held,
            game: screens != SaveScreens::Second,
            second: SecondPart::None,
            camera: None,
            layered: false,
        };
        let mut more = 0;
        if screens != SaveScreens::Game
            && let Some(second) = &self.second
            && let pictures = second.pictures(clip.start(), tail.end)
            && !pictures.is_empty()
        {
            more = pictures.iter().map(|p| p.data.len() as u64).sum();
            clip.second = SecondPart::Wanted;
            if second.is_running() {
                tail = tail.with_second_picture();
            }
        } else if screens == SaveScreens::Second {
            if asked.is_some() {
                return self.save_failed("there is no second picture to save".into());
            }
            // The moment is worth more than the setting.
            clip.game = true;
            self.warn("there is no second picture; the game was saved instead".into());
        }
        let tail =
            (self.session.is_some() && !tail.is_complete(self.second_seen())).then_some(tail);
        self.accept(clip, tail, more);
    }

    /// The player hears about it now; the file is written later. `more`: bytes that the clip
    /// does not have yet.
    fn accept(&mut self, mut clip: Unsaved, tail: Option<Tail>, more: u64) {
        if !self.has_space(clip.bytes() + more) {
            if tail.is_none() {
                self.take_second(&mut clip);
            }
            self.waiting.failed = Some(Failed {
                clip,
                at: Instant::now(),
                tail,
            });
            return self.save_failed(NO_SPACE.into());
        }
        self.emit(EngineEvent::SaveStarted {
            length: clip.end().saturating_sub(clip.start()),
            game: clip.metadata.game.clone(),
            short: clip.short,
        });
        self.status.saving += 1;
        self.waiting.asked.push((clip.asked(), Instant::now()));
        match tail {
            Some(tail) => self.waiting.for_sound.push((clip, tail)),
            None => self.write_clip(clip),
        }
        self.refresh_state();
        self.publish();
    }

    /// Sound that comes late for clips and recordings that already have their video.
    pub(crate) fn late_sound(&mut self, p: &EncodedPacket) {
        let failed = self.waiting.failed.as_mut();
        let failed = failed.and_then(|f| Some((&mut f.clip, f.tail.as_mut()?)));
        let idle = self.waiting.for_sound.is_empty() && self.closing.is_empty();
        if p.codec.is_video() || (idle && failed.is_none()) {
            return;
        }
        let waiting = self.waiting.for_sound.iter_mut();
        for (clip, tail) in waiting.map(|(c, t)| (c, t)).chain(failed) {
            if tail.takes(p) {
                clip.packets.push(p.clone());
            }
        }
        for (recording, tail) in &mut self.closing {
            if tail.takes(p) {
                recording.push(p);
            }
        }
        self.finish_tails(false);
    }

    /// `now`: nothing more will come.
    pub(crate) fn finish_tails(&mut self, now: bool) {
        // The writer ends its file when the recording is dropped.
        let seen = self.second_seen();
        self.closing
            .retain(|(_, tail)| !now && !tail.is_complete(seen));
        for (clip, tail) in std::mem::take(&mut self.waiting.for_sound) {
            if now || tail.is_complete(seen) {
                self.write_clip(clip);
            } else {
                self.waiting.for_sound.push((clip, tail));
            }
        }
        if let Some(mut kept) = self.waiting.failed.take_if(|f| {
            let ends = f.tail.as_ref().is_some_and(|t| now || t.is_complete(seen));
            ends || f.at.elapsed() > KEEP_FAILED
        }) && kept.tail.take().is_some()
        {
            self.take_second(&mut kept.clip);
            self.waiting.failed = Some(kept);
        }
    }

    /// The second picture and the camera leave their buffers, which soon forget them.
    fn take_second(&self, clip: &mut Unsaved) {
        if clip.camera.is_none() {
            clip.camera = Some(self.camera_runs(clip.start(), clip.end()));
        }
        if !matches!(clip.second, SecondPart::Wanted) {
            return;
        }
        let second = self.second.as_ref();
        let pictures = second.map(|s| s.pictures(clip.start(), clip.end()));
        match pictures.filter(|p| !p.is_empty()) {
            None => {
                clip.second = SecondPart::None;
                clip.game = true;
            }
            Some(pictures) => {
                clip.second = SecondPart::Ready(pictures);
                if clip.game {
                    clip.metadata.pair = Some(Pair {
                        id: new_pair_id(),
                        ..Pair::default()
                    });
                }
            }
        }
    }

    /// Already counted in `status.saving`.
    fn write_clip(&mut self, mut clip: Unsaved) {
        self.take_second(&mut clip);
        clip.metadata.shrink = self.settings.sizes.shrink_mb > 0;
        // Checked first: a disk that fills up on the way costs the time of the whole clip.
        let bytes = clip.bytes();
        let second_metadata = ClipMetadata {
            pair: clip
                .metadata
                .pair
                .clone()
                .map(|p| Pair { second: true, ..p }),
            ..clip.metadata.clone()
        };
        let first = if clip.game {
            &clip.metadata
        } else {
            &second_metadata
        };
        let destination = if self.has_space(bytes) {
            self.library
                .allocate(first)
                .map_err(|e| format!("cannot create clip file: {e}"))
        } else {
            Err(NO_SPACE.into())
        };
        let destination = match destination {
            Ok(path) => path,
            Err(message) => {
                self.status.saving = self.status.saving.saturating_sub(1);
                self.waiting.answered(clip.asked());
                return self.keep_failed(clip, message);
            }
        };
        let (muxer, library, tx) = (
            Arc::clone(&self.muxer),
            Arc::clone(&self.library),
            self.save_tx.clone(),
        );
        let options = MuxOptions {
            programs: clip.programs.clone(),
            ..policy::mux_options(&self.settings)
        };
        let layers = self.settings.layers.clone();
        let fps = Some(self.settings.second.fps);
        let (start, end) = (clip.start(), clip.end());
        let recent = self.events.recent.clone();
        let label = label::clip(&destination);
        tracing::info!(
            clip = %label,
            seconds = clip.seconds,
            bytes,
            packets = clip.packets.len(),
            game = clip.game,
            second = matches!(clip.second, SecondPart::Ready(_)),
            camera = clip.camera.as_ref().map_or(0, Vec::len),
            "saving clip"
        );
        tokio::spawn(async move {
            let write = async |packets, destination: PathBuf, mut metadata: ClipMetadata, held| {
                let begun = Instant::now();
                let label = label::clip(&destination);
                let made = muxer
                    .write(
                        packets,
                        destination,
                        MuxOptions {
                            held_fps: held,
                            ..options.clone()
                        },
                    )
                    .await?;
                let write_ms = begun.elapsed().as_millis() as u64;
                let length_ms = made.duration.as_millis() as u64;
                recent.describe(&mut metadata, start, end);
                let record = library.add(&made, metadata).await?;
                tracing::info!(
                    clip = %label,
                    length_ms,
                    tracks = record.audio_tracks,
                    size = record.size_bytes,
                    write_ms,
                    library_ms = begun.elapsed().as_millis() as u64 - write_ms,
                    "clip saved"
                );
                Ok(record)
            };
            let (mut clip, mut destination) = (clip, Some(destination));
            let mut record = None;
            let mut failed = None;
            let mut second_metadata = second_metadata;
            if !clip.layered {
                // They lie over the game, or over the only picture that is saved.
                let runs = clip.camera.as_deref().unwrap_or_default();
                let films = camera::write_films(runs, clip.start(), &*muxer, &*library).await;
                let of = if clip.game {
                    &mut clip.metadata
                } else {
                    &mut second_metadata
                };
                of.edit = camera::first_edit(&*library, &layers, films);
            }
            if clip.game {
                // The packets share their data, so this copy is small.
                let to = destination.take().unwrap_or_default();
                match write(clip.packets.clone(), to, clip.metadata.clone(), clip.held).await {
                    Ok(made) => {
                        (record, clip.game, clip.layered) = (Some(made), false, true);
                        clip.metadata.edit = None;
                    }
                    Err(e) => failed = Some(e),
                }
            }
            if failed.is_none()
                && let Some(packets) = clip.second_packets()
            {
                let result = async {
                    let to = match destination {
                        Some(to) => to,
                        None => library.allocate(&second_metadata)?,
                    };
                    write(packets, to, second_metadata, fps).await
                };
                match (result.await, &mut record) {
                    (Ok(made), Some(game)) => game.second = Some(Box::new(made)),
                    (Ok(made), None) => record = Some(made),
                    (Err(e), _) => failed = Some(e),
                }
            }
            let (asked, short) = (clip.asked(), clip.short);
            let failed = failed.map(|e| (clip, e));
            let written = Box::new(Written {
                record,
                asked,
                short,
                failed,
            });
            let _ = tx.send(Saved::Clip(written)).await;
        });
    }

    pub(crate) fn keep_failed(&mut self, clip: Unsaved, message: String) {
        self.keep(clip);
        self.emit(EngineEvent::SaveUndone);
        self.save_failed(message);
    }

    /// The game is on the disk; the second picture waits for another try.
    pub(crate) fn keep_second(&mut self, clip: Unsaved, message: String) {
        tracing::error!(error = %label::without_names(&message), "second picture not saved");
        self.keep(clip);
        self.emit(EngineEvent::SecondNotSaved(message));
    }

    fn keep(&mut self, clip: Unsaved) {
        self.waiting.failed = Some(Failed {
            clip,
            at: Instant::now(),
            tail: None,
        });
    }

    /// The clip that could not be written, once again.
    pub(crate) fn retry_clip(&mut self) {
        let Some(Failed { clip, tail, .. }) = self.waiting.failed.take() else {
            return self.save_failed("nothing to save again".into());
        };
        self.accept(clip, tail, 0);
    }

    fn save_failed(&mut self, message: String) {
        tracing::error!("{}", label::without_names(&message));
        self.status.last_error = Some(message.clone());
        self.emit(EngineEvent::SaveFailed(message));
        self.refresh_state();
        self.publish();
    }

    /// Unknown free space does not stop a save.
    pub(crate) fn has_space(&self, bytes: u64) -> bool {
        self.library
            .space()
            .map_or(true, |s| s.free >= storage::needed(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::media::Codec;

    fn packet(track: TrackId, codec: Codec, ms: u64) -> EncodedPacket {
        EncodedPacket {
            track,
            codec,
            pts: Duration::from_millis(ms),
            dts: Duration::from_millis(ms),
            duration: Duration::from_millis(20),
            keyframe: true,
            data: vec![0].into(),
        }
    }

    #[test]
    fn a_video_waits_for_every_track_it_has() {
        let (game, mic) = (TrackId::GAME_AUDIO, TrackId::MICROPHONE);
        let sound = |track, ms| packet(track, Codec::Aac, ms);
        let video = [0, 20, 40, 60, 80].map(|ms| packet(TrackId::VIDEO, Codec::H264, ms));
        let mut packets = video.to_vec();
        packets.extend([sound(game, 40), sound(mic, 0)]);
        let mut tail = Tail::of(&packets, &HashSet::from([game, mic]));
        assert!(!tail.is_complete(Duration::ZERO));
        assert!(!tail.takes(&sound(game, 40)), "it is there already");
        assert!(tail.takes(&sound(game, 60)) && tail.takes(&sound(game, 80)));
        assert!(!tail.is_complete(Duration::ZERO));
        for ms in [20, 40, 60, 80] {
            assert!(tail.takes(&sound(mic, ms)));
        }
        assert!(tail.is_complete(Duration::ZERO));
        assert!(!tail.takes(&sound(mic, 100)), "after the end of the video");
        // A track that was never heard would never come.
        assert!(!tail.takes(&sound(TrackId::VOICE, 60)));
        assert!(Tail::of(&video, &HashSet::new()).is_complete(Duration::ZERO));
        // The second picture is a little behind the game.
        let paired = Tail::of(&video, &HashSet::new()).with_second_picture();
        assert!(!paired.is_complete(Duration::from_millis(80)));
        assert!(paired.is_complete(Duration::from_millis(100)));
        // Heard before, but all of its sound for this video is late.
        assert!(!Tail::of(&video, &HashSet::from([game])).is_complete(Duration::ZERO));
    }
}
