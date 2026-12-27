//! Space on the disk: what takes it, when to warn, and which clips the automatic
//! clean-up may remove. The choice is a pure function, so the settings screen can show
//! it before anything happens.
use crate::{Engine, EngineEvent, now_unix_ms};
use medalcraft_core::{
    config::{GameAudio, Settings, StorageSettings},
    label,
    library::ClipRecord,
    memory::Room,
};
use std::time::{Duration, Instant};

/// Free space below which the user is warned.
pub const LOW_SPACE: u64 = 3 << 30;
/// Clips younger than this are never cleaned up: the user may be about to use them.
pub const FRESH: Duration = Duration::from_secs(3600);
const TIDY_EVERY: Duration = Duration::from_secs(600);
/// How often the free space is read, in ticks of the engine.
const SPACE_TICKS: u32 = if cfg!(test) { 1 } else { 20 };
const SETTLE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 2 });
pub(crate) const DAY_MS: u64 = 24 * 3600 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub clips: u64,
    pub trash: u64,
    /// Files prepared for sharing, thumbnails, metadata and recordings in progress.
    pub work: u64,
    /// The part of `work` that is made again when needed.
    pub renders: u64,
    pub free: u64,
    /// Files of the replay buffer, a part of `work`.
    pub buffer: u64,
    /// 0 = unknown.
    pub total: u64,
}

impl Usage {
    pub fn is_low(&self) -> bool {
        self.total > 0 && self.free < LOW_SPACE
    }
}

/// What the last moments may take. A file of theirs never fills the disk nor goes over the
/// limit of the clips.
pub fn room(u: &Usage, memory: Option<u64>, s: &StorageSettings) -> Room {
    let free = (u.free + u.buffer).saturating_sub(LOW_SPACE) / 2;
    let allowed = limit_bytes(s).map(|l| l.saturating_sub(u.clips + u.trash));
    let disk = allowed.map_or(free, |allowed| free.min(allowed));
    Room {
        memory,
        disk: if u.total > 0 { disk } else { 0 },
    }
}

pub fn limit_bytes(s: &StorageSettings) -> Option<u64> {
    (s.limit_gb > 0).then(|| u64::from(s.limit_gb) << 30)
}

/// How long a recording with these settings can get before it stops for lack of space.
pub fn time_left(free: u64, s: &Settings) -> Duration {
    let tracks = [
        s.audio.game_audio != GameAudio::Off,
        s.audio.microphone != "off",
        s.audio.voice_enabled(),
    ];
    let tracks = tracks.iter().filter(|on| **on).count() as u64;
    let bits = u64::from(s.capture.bitrate) + tracks * u64::from(s.audio.bitrate);
    Duration::from_secs(free.saturating_sub(crate::recording::RESERVE) * 8 / bits.max(1))
}

/// Space needed to save this much video: the container and metadata add a little.
pub(crate) fn needed(bytes: u64) -> u64 {
    bytes + bytes / 10 + (32 << 20)
}

/// Ids for the automatic clean-up, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleanup {
    pub to_trash: Vec<String>,
    /// Deleted for good.
    pub to_purge: Vec<String>,
}

impl Cleanup {
    pub fn is_empty(&self) -> bool {
        self.to_trash.is_empty() && self.to_purge.is_empty()
    }
}

/// Clips the user cares about and files this program did not make.
pub fn is_protected(c: &ClipRecord) -> bool {
    c.files()
        .any(|c| c.favorite || !c.albums.is_empty() || c.draft.is_some() || c.foreign)
}

/// What the clean-up would do now. `busy` = being uploaded or rendered.
pub fn plan(
    clips: &[ClipRecord],
    trash: &[ClipRecord],
    settings: &StorageSettings,
    now_ms: u64,
    busy: impl Fn(&str) -> bool,
) -> Cleanup {
    let mut plan = Cleanup::default();
    if !settings.auto_delete {
        return plan;
    }
    if let Some(limit) = limit_bytes(settings) {
        let mut used: u64 = clips.iter().map(ClipRecord::bytes).sum();
        let mut oldest: Vec<&ClipRecord> = clips.iter().collect();
        oldest.sort_by_key(|c| c.created_unix_ms);
        for c in oldest {
            if used <= limit {
                break;
            }
            let fresh = c.created_unix_ms.saturating_add(FRESH.as_millis() as u64) > now_ms;
            if is_protected(c) || fresh || c.files().any(|f| busy(&f.id)) {
                continue;
            }
            used = used.saturating_sub(c.bytes());
            plan.to_trash.push(c.id.clone());
        }
    }
    let keep = u64::from(settings.trash_days) * DAY_MS;
    let mut old: Vec<&ClipRecord> = trash
        .iter()
        // Without a date nobody knows how long the file has been there.
        .filter(|c| c.trashed_unix_ms > 0 && c.trashed_unix_ms.saturating_add(keep) <= now_ms)
        .filter(|c| !is_protected(c) && !c.files().any(|f| busy(&f.trashed_id)))
        .collect();
    old.sort_by_key(|c| c.trashed_unix_ms);
    plan.to_purge = old.into_iter().map(|c| c.id.clone()).collect();
    plan
}

/// State of the periodic checks.
pub(crate) struct Watch {
    tidy_at: Instant,
    /// Until the next reading of the free space.
    ticks: u32,
    since: Instant,
    low: bool,
    over: bool,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            tidy_at: Instant::now(),
            ticks: 0,
            since: Instant::now(),
            low: false,
            over: false,
        }
    }
}

impl Engine {
    pub(crate) fn tidy_soon(&mut self) {
        self.storage.tidy_at = Instant::now();
    }

    /// Sizes after a change in the library.
    pub(crate) fn refresh_usage(&mut self) {
        let sum = |clips: &[ClipRecord]| clips.iter().map(ClipRecord::bytes).sum();
        self.status.usage.clips = sum(&self.status.clips);
        self.status.usage.trash = sum(&self.status.trash);
        self.refresh_space();
    }

    pub(crate) fn room(&self) -> Room {
        room(&self.status.usage, self.memory, &self.settings.storage)
    }

    pub(crate) fn refresh_space(&mut self) {
        let second = self.second.as_ref().map_or(0, |s| s.buffer.stats().disk);
        let camera = self.camera.as_ref();
        let camera = camera.map_or(0, |c| c.source.buffer.stats().disk);
        self.status.usage.buffer = self.video.replay_buffer().stats().disk + second + camera;
        if let Ok(space) = self.library.space() {
            self.status.usage.free = space.free;
            self.status.usage.total = space.total;
        }
    }

    fn warn_about_space(&mut self) {
        let usage = self.status.usage;
        let low = usage.is_low();
        if low && !self.storage.low {
            tracing::warn!(free_mb = usage.free / 1_000_000, "low disk space");
            self.emit(EngineEvent::LowSpace(usage.free));
        }
        // A disk that hovers around the threshold warns once.
        self.storage.low = low || (self.storage.low && usage.free < LOW_SPACE + LOW_SPACE / 4);

        let used = usage.clips;
        let over = limit_bytes(&self.settings.storage).filter(|l| used > *l);
        // With the clean-up on, the user hears about its result instead.
        if let Some(limit) = over
            && !self.storage.over
            && !self.settings.storage.auto_delete
        {
            self.emit(EngineEvent::OverLimit { used, limit });
        }
        self.storage.over = over.is_some();
    }

    pub(crate) async fn watch_storage(&mut self) {
        if self.storage.ticks == 0 {
            self.storage.ticks = SPACE_TICKS;
            self.refresh_space();
        }
        self.storage.ticks -= 1;
        // The front end needs a moment after the start to listen.
        if self.storage.since.elapsed() < SETTLE {
            return;
        }
        self.warn_about_space();
        if Instant::now() >= self.storage.tidy_at && self.may_tidy() {
            self.storage.tidy_at = Instant::now() + TIDY_EVERY;
            self.tidy().await;
        }
    }

    /// Not while something is being written, nor before the upload queue is known.
    fn may_tidy(&self) -> bool {
        self.status.library_ready
            && self.recording.is_none()
            && self.status.saving == 0
            && (!self.settings.cloud.enabled
                || self.uploads_factory.is_none()
                || self.uploads.is_some())
    }

    async fn tidy(&mut self) {
        if !self.settings.storage.auto_delete {
            return;
        }
        // Files may have changed since the last listing.
        self.refresh_library().await;
        let plan = plan(
            &self.status.clips,
            &self.status.trash,
            &self.settings.storage,
            now_unix_ms(),
            |id| self.is_busy(id) || self.share_wanted.contains(id) || self.is_shrinking(id),
        );
        if plan.is_empty() {
            return;
        }
        let (mut trashed, mut purged) = (0, 0);
        for id in &plan.to_purge {
            match self.library.purge(Some(id)).await {
                Ok(()) => purged += 1,
                Err(e) => {
                    tracing::warn!(clip = %label::clip(id), error = %e, "clean-up left a trashed clip")
                }
            }
        }
        for id in &plan.to_trash {
            match self.library.trash(id).await {
                Ok(()) => trashed += 1,
                Err(e) => {
                    tracing::warn!(clip = %label::clip(id), error = %e, "clean-up left a clip")
                }
            }
        }
        tracing::info!(trashed, purged, "clean-up");
        self.refresh_library().await;
        if trashed + purged > 0 {
            self.emit(EngineEvent::CleanedUp { trashed, purged });
        }
    }

    /// Delete the files prepared for sharing; they are made again when needed.
    pub(crate) async fn clear_renders(&mut self) {
        let files = self.status.clips.iter().flat_map(ClipRecord::files);
        let clips = files.map(|c| c.id.clone());
        let keep: Vec<String> = clips
            .filter(|id| self.is_busy(id) || self.share_wanted.contains(id))
            .collect();
        let r = self.library.clear_renders(&keep);
        self.report(r, "cannot delete prepared files");
        self.refresh_library().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::edit::ClipEdit;

    const NOW: u64 = 1_000 * DAY_MS;

    fn clip(id: &str, days_ago: u64) -> ClipRecord {
        ClipRecord {
            id: id.into(),
            created_unix_ms: NOW - days_ago * DAY_MS,
            size_bytes: 1 << 30,
            duration_ms: 1000,
            ..ClipRecord::default()
        }
    }

    fn trashed(id: &str, days_ago: u64) -> ClipRecord {
        ClipRecord {
            trashed_unix_ms: NOW - days_ago * DAY_MS,
            trashed_id: id.into(),
            ..clip(id, 500)
        }
    }

    fn on(limit_gb: u32) -> StorageSettings {
        StorageSettings {
            limit_gb,
            auto_delete: true,
            trash_days: 30,
        }
    }

    fn protect(kind: usize, c: ClipRecord) -> ClipRecord {
        match kind {
            0 => ClipRecord {
                favorite: true,
                ..c
            },
            1 => ClipRecord {
                albums: vec!["Best".into()],
                ..c
            },
            2 => ClipRecord {
                draft: Some(ClipEdit::default()),
                ..c
            },
            _ => ClipRecord { foreign: true, ..c },
        }
    }

    #[test]
    fn free_space_tells_how_long_a_recording_can_get() {
        let mut s = Settings::default();
        s.capture.bitrate = 8_000_000;
        s.audio.game_audio = GameAudio::Off;
        assert_eq!(time_left(1 << 30, &s), Duration::ZERO, "the reserve stays");
        assert_eq!(time_left((1 << 30) + 60_000_000, &s).as_secs(), 60);
        s.audio.microphone = "default".into();
        s.audio.bitrate = 8_000_000;
        assert_eq!(time_left((1 << 30) + 60_000_000, &s).as_secs(), 30);
    }

    #[test]
    fn off_by_default() {
        let clips = [clip("a", 900), clip("b", 800)];
        let s = StorageSettings {
            limit_gb: 1,
            ..StorageSettings::default()
        };
        assert!(!s.auto_delete);
        assert!(plan(&clips, &[trashed("t", 400)], &s, NOW, |_| false).is_empty());
    }

    #[test]
    fn the_oldest_clips_go_until_the_rest_fits() {
        let clips = [clip("new", 1), clip("old", 9), clip("oldest", 99)];
        let ids = |limit| plan(&clips, &[], &on(limit), NOW, |_| false).to_trash;
        assert_eq!(ids(0), [""; 0]);
        assert_eq!(ids(3), [""; 0]);
        assert_eq!(ids(2), ["oldest"]);
        assert_eq!(ids(1), ["oldest", "old"]);
    }

    #[test]
    fn nothing_protected_is_deleted() {
        let mut clips: Vec<ClipRecord> = (0..4)
            .map(|k| protect(k, clip(&format!("p{k}"), 900)))
            .collect();
        clips.push(clip("uploading", 900));
        clips.push(clip("fresh", 0));
        clips.push(clip("usual", 2));
        let mut trash: Vec<ClipRecord> = (0..4)
            .map(|k| protect(k, trashed(&format!("t{k}"), 900)))
            .collect();
        trash.push(trashed("uploading from the trash", 900));
        trash.push(ClipRecord {
            trashed_unix_ms: 0,
            ..trashed("without a date", 1)
        });
        trash.push(trashed("in the trash", 29));
        trash.push(trashed("old", 30));
        let got = plan(&clips, &trash, &on(1), NOW, |id| {
            id.starts_with("uploading")
        });
        assert_eq!(got.to_trash, ["usual"]);
        assert_eq!(got.to_purge, ["old"]);
    }
}
