//! Clips on their way to the disk: waiting for the last sound, written, or kept after an
//! error so that the user can try again.
use crate::{Engine, EngineEvent, Saved, now_unix_ms, policy, storage};
use medalcraft_core::{
    label,
    library::ClipMetadata,
    media::{EncodedPacket, TrackId},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// How long a finished video waits for its sound. Usually it is a part of a second; on a
/// computer that a game keeps busy the encoder of the sound can be seconds late.
const SOUND_PATIENCE: Duration = Duration::from_secs(10);
/// How long a clip that could not be written stays in the memory.
const KEEP_FAILED: Duration = Duration::from_secs(600);

/// The sound that a video still lacks.
pub(crate) struct Tail {
    /// End of the video.
    end: Duration,
    /// End of the sound so far, for every track in the video.
    sound: HashMap<TrackId, Duration>,
    patience: Instant,
}

impl Tail {
    pub(crate) fn new(end: Duration, sound: HashMap<TrackId, Duration>) -> Self {
        let patience = Instant::now() + SOUND_PATIENCE;
        Self {
            end,
            sound,
            patience,
        }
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

    /// Nothing more to wait for.
    pub(crate) fn is_complete(&self) -> bool {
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
    packets: Vec<EncodedPacket>,
    metadata: ClipMetadata,
    seconds: u32,
}

/// Clips that are not being written yet, or not any more.
#[derive(Default)]
pub(crate) struct Waiting {
    for_sound: Vec<(Unsaved, Tail)>,
    failed: Option<(Unsaved, Instant)>,
}

impl Engine {
    pub(crate) fn save_clip(&mut self, seconds: Option<u32>) {
        let seconds = seconds.unwrap_or(self.settings.clips.clip_seconds).max(1);
        let packets = match self
            .video
            .replay_buffer()
            .snapshot(Duration::from_secs(u64::from(seconds)))
        {
            Ok(p) => p,
            Err(e) => return self.save_failed(format!("nothing to save yet: {e}")),
        };
        let metadata = ClipMetadata {
            game: self
                .current_game()
                .or(self.last_game.as_ref())
                .map(|g| g.name.clone()),
            created_unix_ms: now_unix_ms(),
            ..ClipMetadata::default()
        };
        let tail = match &self.session {
            Some(session) => Tail::of(&packets, &session.heard),
            None => Tail::of(&packets, &HashSet::new()),
        };
        let clip = Unsaved {
            packets,
            metadata,
            seconds,
        };
        self.status.saving += 1;
        if self.session.is_none() || tail.is_complete() {
            self.write_clip(clip);
        } else {
            self.waiting.for_sound.push((clip, tail));
        }
        self.refresh_state();
        self.publish();
    }

    /// Sound that comes late for clips and recordings that already have their video.
    pub(crate) fn late_sound(&mut self, p: &EncodedPacket) {
        if p.codec.is_video() || (self.waiting.for_sound.is_empty() && self.closing.is_empty()) {
            return;
        }
        for (clip, tail) in &mut self.waiting.for_sound {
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
        self.closing.retain(|(_, tail)| !now && !tail.is_complete());
        for (clip, tail) in std::mem::take(&mut self.waiting.for_sound) {
            if now || tail.is_complete() {
                self.write_clip(clip);
            } else {
                self.waiting.for_sound.push((clip, tail));
            }
        }
        let kept = &mut self.waiting.failed;
        if kept.as_ref().is_some_and(|f| f.1.elapsed() > KEEP_FAILED) {
            *kept = None;
        }
    }

    /// Already counted in `status.saving`.
    fn write_clip(&mut self, clip: Unsaved) {
        // Checked first: a disk that fills up on the way costs the time of the whole clip.
        let bytes = clip.packets.iter().map(|p| p.data.len() as u64).sum();
        let destination = if self.has_space(bytes) {
            self.library
                .allocate(&clip.metadata)
                .map_err(|e| format!("cannot create clip file: {e}"))
        } else {
            Err("not enough free disk space to save".into())
        };
        let destination = match destination {
            Ok(path) => path,
            Err(message) => {
                self.status.saving = self.status.saving.saturating_sub(1);
                return self.keep_failed(clip, message);
            }
        };
        let (muxer, library, tx) = (
            Arc::clone(&self.muxer),
            Arc::clone(&self.library),
            self.save_tx.clone(),
        );
        let options = policy::mux_options(&self.settings);
        let label = label::clip(&destination);
        tracing::info!(
            clip = %label,
            seconds = clip.seconds,
            bytes,
            packets = clip.packets.len(),
            "saving clip"
        );
        tokio::spawn(async move {
            let begun = Instant::now();
            // The packets share their data, so this copy is small.
            let packets = clip.packets.clone();
            let result = async {
                let made = muxer.write(packets, destination, options).await?;
                let write_ms = begun.elapsed().as_millis() as u64;
                let length_ms = made.duration.as_millis() as u64;
                let record = library.add(&made, clip.metadata.clone()).await?;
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
            }
            .await;
            let _ = tx.send(Saved::Clip(result.map_err(|e| (clip, e)))).await;
        });
    }

    pub(crate) fn keep_failed(&mut self, clip: Unsaved, message: String) {
        self.waiting.failed = Some((clip, Instant::now()));
        self.save_failed(message);
    }

    /// The clip that could not be written, once again.
    pub(crate) fn retry_clip(&mut self) {
        let Some((clip, _)) = self.waiting.failed.take() else {
            return self.save_failed("nothing to save again".into());
        };
        self.status.saving += 1;
        self.write_clip(clip);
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
        assert!(!tail.is_complete());
        assert!(!tail.takes(&sound(game, 40)), "it is there already");
        assert!(tail.takes(&sound(game, 60)) && tail.takes(&sound(game, 80)));
        assert!(!tail.is_complete());
        for ms in [20, 40, 60, 80] {
            assert!(tail.takes(&sound(mic, ms)));
        }
        assert!(tail.is_complete());
        assert!(!tail.takes(&sound(mic, 100)), "after the end of the video");
        // A track that was never heard would never come.
        assert!(!tail.takes(&sound(TrackId::VOICE, 60)));
        assert!(Tail::of(&video, &HashSet::new()).is_complete());
        // Heard before, but all of its sound for this video is late.
        assert!(!Tail::of(&video, &HashSet::from([game])).is_complete());
    }
}
