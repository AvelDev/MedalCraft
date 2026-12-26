//! In-memory ring of encoded GOPs plus the audio packets that overlap them.
use crate::bitstream;
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    media::{Clip, ClipMuxer, EncodedPacket, MuxOptions},
    video::{ReplayBuffer, ReplayConfig, ReplayStats},
};
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};

struct Gop {
    start: Duration,
    end: Duration,
    bytes: usize,
    packets: Vec<EncodedPacket>,
}

/// Keeps whole GOPs so every snapshot starts on a keyframe. Eviction keeps at least
/// `duration` of video when the byte budget allows it; the byte limit always wins.
pub struct GopReplayBuffer {
    config: ReplayConfig,
    gops: VecDeque<Gop>,
    audio: VecDeque<EncodedPacket>,
    audio_bytes: usize,
    video_bytes: usize,
    dropped: u64,
    /// SPS/PPS of the stored video. One MP4 track cannot hold two sets.
    parameter_sets: Vec<u8>,
    muxer: Option<Arc<dyn ClipMuxer>>,
    mux_options: MuxOptions,
}

impl Default for GopReplayBuffer {
    fn default() -> Self {
        Self::new(ReplayConfig {
            duration: Duration::from_secs(120),
            max_bytes: 256 * 1024 * 1024,
        })
    }
}

impl GopReplayBuffer {
    pub fn new(config: ReplayConfig) -> Self {
        Self {
            config,
            gops: VecDeque::new(),
            audio: VecDeque::new(),
            audio_bytes: 0,
            video_bytes: 0,
            dropped: 0,
            parameter_sets: Vec::new(),
            muxer: None,
            mux_options: MuxOptions::default(),
        }
    }

    /// Muxer used by `save_last`. The engine normally snapshots and muxes itself.
    pub fn with_muxer(mut self, muxer: Arc<dyn ClipMuxer>) -> Self {
        self.muxer = Some(muxer);
        self
    }

    fn total_bytes(&self) -> usize {
        self.audio_bytes + self.video_bytes
    }

    fn newest_end(&self) -> Option<Duration> {
        self.gops.back().map(|g| g.end)
    }

    fn evict(&mut self) {
        if let Some(newest) = self.newest_end() {
            while self.gops.len() > 1
                && newest.saturating_sub(self.gops[1].start) >= self.config.duration
            {
                self.pop_gop();
            }
            while self.gops.len() > 1 && self.total_bytes() > self.config.max_bytes {
                self.pop_gop();
            }
            let floor = self.gops.front().map_or(Duration::ZERO, |g| g.start);
            while self.audio.front().is_some_and(|a| a.end() <= floor) {
                self.pop_audio();
            }
        } else {
            // Audio without video: keep only the configured window. The tracks come almost in
            // step, so the last packet stands for the newest one.
            if let Some(newest) = self.audio.back().map(EncodedPacket::end) {
                let floor = newest.saturating_sub(self.config.duration);
                while self.audio.front().is_some_and(|a| a.end() <= floor) {
                    self.pop_audio();
                }
            }
        }
        while self.total_bytes() > self.config.max_bytes && !self.audio.is_empty() {
            self.pop_audio();
        }
    }

    /// A restarted source may encode another picture size; older video is then useless.
    fn follow_format(&mut self, keyframe: &EncodedPacket) {
        if !bitstream::has_parameter_sets(keyframe.codec, &keyframe.data) {
            return;
        }
        let sets = bitstream::parameter_sets(keyframe.codec, &keyframe.data);
        if sets != self.parameter_sets {
            if !self.gops.is_empty() {
                tracing::info!("picture format changed; the replay buffer starts again");
                self.gops.clear();
                self.video_bytes = 0;
            }
            self.parameter_sets = sets;
        }
    }

    fn pop_gop(&mut self) {
        if let Some(g) = self.gops.pop_front() {
            self.video_bytes -= g.bytes;
        }
    }

    fn pop_audio(&mut self) {
        if let Some(a) = self.audio.pop_front() {
            self.audio_bytes -= a.data.len();
        }
    }
}

#[async_trait]
impl ReplayBuffer for GopReplayBuffer {
    fn configure(&mut self, config: ReplayConfig) -> Result<()> {
        if config.duration.is_zero() || config.max_bytes == 0 {
            return Err(Error::config("replay duration and byte budget must be > 0"));
        }
        self.config = config;
        self.evict();
        Ok(())
    }

    fn push(&mut self, packet: EncodedPacket) -> Result<()> {
        let size = packet.data.len();
        if packet.codec.is_video() {
            if packet.keyframe {
                self.follow_format(&packet);
                self.gops.push_back(Gop {
                    start: packet.pts.min(packet.dts),
                    end: packet.end(),
                    bytes: size,
                    packets: vec![packet],
                });
            } else if let Some(gop) = self.gops.back_mut() {
                gop.end = gop.end.max(packet.end());
                gop.bytes += size;
                gop.packets.push(packet);
            } else {
                // Not decodable without its keyframe.
                self.dropped += 1;
                return Ok(());
            }
            self.video_bytes += size;
        } else {
            self.audio_bytes += size;
            self.audio.push_back(packet);
        }
        self.evict();
        Ok(())
    }

    fn snapshot(&self, duration: Duration) -> Result<Vec<EncodedPacket>> {
        let end = self
            .newest_end()
            .ok_or(Error::InvalidState("replay buffer has no video yet"))?;
        let target = end.saturating_sub(duration);
        let first = self
            .gops
            .iter()
            .rposition(|g| g.start <= target)
            .unwrap_or(0);
        let start = self.gops[first].start;
        let mut packets: Vec<EncodedPacket> = self
            .gops
            .iter()
            .skip(first)
            .flat_map(|g| g.packets.iter().cloned())
            .collect();
        packets.extend(
            self.audio
                .iter()
                .filter(|a| a.pts >= start && a.pts < end)
                .cloned(),
        );
        packets.sort_by_key(|p| p.dts);
        Ok(packets)
    }

    fn video_between(&self, start: Duration, end: Duration) -> Vec<EncodedPacket> {
        let first = self.gops.iter().rposition(|g| g.start <= start);
        self.gops
            .iter()
            .skip(first.unwrap_or(0))
            .flat_map(|g| &g.packets)
            .filter(|p| p.pts < end)
            .cloned()
            .collect()
    }

    fn sound_from(&self, start: Duration) -> Vec<EncodedPacket> {
        let sound = self.audio.iter().filter(|a| a.pts >= start);
        sound.cloned().collect()
    }

    async fn save_last(&mut self, duration: Duration, destination: PathBuf) -> Result<Clip> {
        let muxer = self
            .muxer
            .clone()
            .ok_or(Error::NotImplemented("replay buffer has no muxer attached"))?;
        let packets = self.snapshot(duration)?;
        muxer
            .write(packets, destination, self.mux_options.clone())
            .await
    }

    fn clear(&mut self) {
        self.gops.clear();
        self.audio.clear();
        self.audio_bytes = 0;
        self.video_bytes = 0;
    }

    fn stats(&self) -> ReplayStats {
        let buffered = match (self.gops.front(), self.newest_end()) {
            (Some(first), Some(end)) => end.saturating_sub(first.start),
            _ => Duration::ZERO,
        };
        ReplayStats {
            buffered,
            bytes: self.total_bytes(),
            packets: self.gops.iter().map(|g| g.packets.len()).sum::<usize>() + self.audio.len(),
            gops: self.gops.len(),
            dropped_packets: self.dropped,
        }
    }

    fn set_mux_options(&mut self, options: MuxOptions) {
        self.mux_options = options;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::media::{Codec, TrackId};

    const FRAME: Duration = Duration::from_millis(100);

    fn video(i: u64, key: bool, size: usize) -> EncodedPacket {
        EncodedPacket {
            track: TrackId::VIDEO,
            codec: Codec::H264,
            pts: FRAME * i as u32,
            dts: FRAME * i as u32,
            duration: FRAME,
            keyframe: key,
            data: vec![0u8; size].into(),
        }
    }

    fn audio(ms: u64) -> EncodedPacket {
        EncodedPacket {
            track: TrackId::GAME_AUDIO,
            codec: Codec::Aac,
            pts: Duration::from_millis(ms),
            dts: Duration::from_millis(ms),
            duration: Duration::from_millis(21),
            keyframe: true,
            data: vec![1u8; 10].into(),
        }
    }

    fn buffer(seconds: u64, max_bytes: usize) -> GopReplayBuffer {
        GopReplayBuffer::new(ReplayConfig {
            duration: Duration::from_secs(seconds),
            max_bytes,
        })
    }

    /// GOP of 10 frames (1 s) starting with a keyframe.
    fn feed(buf: &mut GopReplayBuffer, frames: u64) {
        for i in 0..frames {
            buf.push(video(i, i % 10 == 0, 100)).unwrap();
        }
    }

    #[test]
    fn drops_leading_non_keyframes() {
        let mut b = buffer(5, 1 << 20);
        b.push(video(0, false, 10)).unwrap();
        b.push(video(1, false, 10)).unwrap();
        assert_eq!(b.stats().dropped_packets, 2);
        assert!(b.snapshot(Duration::from_secs(1)).is_err());
        b.push(video(2, true, 10)).unwrap();
        assert_eq!(b.snapshot(Duration::from_secs(1)).unwrap().len(), 1);
    }

    #[test]
    fn evicts_whole_gops_by_duration() {
        let mut b = buffer(3, 1 << 20);
        feed(&mut b, 100); // 10 s
        let s = b.stats();
        // Keeps >= 3 s but less than 3 s + one GOP.
        assert!(s.buffered >= Duration::from_secs(3), "{s:?}");
        assert!(s.buffered < Duration::from_secs(4), "{s:?}");
        let snap = b.snapshot(Duration::from_secs(60)).unwrap();
        assert!(snap[0].keyframe);
    }

    #[test]
    fn byte_limit_wins_over_duration() {
        let mut b = buffer(60, 2500); // each GOP = 1000 bytes
        feed(&mut b, 100);
        let s = b.stats();
        assert!(s.bytes <= 2500, "{s:?}");
        assert_eq!(s.gops, 2);
    }

    #[test]
    fn snapshot_is_gop_aligned_and_includes_overlapping_audio() {
        let mut b = buffer(10, 1 << 20);
        feed(&mut b, 50); // 0..5 s, keyframes every 1 s
        for ms in (0..5000).step_by(500) {
            b.push(audio(ms)).unwrap();
        }
        // Request 2.5 s from end (5.0 s): target 2.5 s -> GOP starting at 2.0 s.
        let snap = b.snapshot(Duration::from_millis(2500)).unwrap();
        let first_video = snap.iter().find(|p| p.codec.is_video()).unwrap();
        assert!(first_video.keyframe);
        assert_eq!(first_video.pts, Duration::from_secs(2));
        assert!(snap.iter().all(|p| p.pts >= Duration::from_secs(2)));
        let audio_count = snap.iter().filter(|p| !p.codec.is_video()).count();
        assert_eq!(audio_count, 6); // 2000..=4500 ms
        assert!(snap.windows(2).all(|w| w[0].dts <= w[1].dts));
    }

    #[test]
    fn old_audio_is_evicted_with_its_gop() {
        let mut b = buffer(2, 1 << 20);
        b.push(audio(0)).unwrap();
        feed(&mut b, 60);
        assert!(
            b.snapshot(Duration::from_secs(100))
                .unwrap()
                .iter()
                .all(|p| p.codec.is_video())
        );
    }

    #[test]
    fn a_new_picture_format_replaces_the_old_video() {
        let mut b = buffer(10, 1 << 20);
        let key = |i: u64, sps: u8| {
            let mut p = video(i, true, 0);
            let data = [
                0, 0, 0, 1, 0x67, sps, 0, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3,
            ];
            p.data = data.to_vec().into();
            p
        };
        for i in 0..3 {
            b.push(key(i, 1)).unwrap();
        }
        assert_eq!(b.stats().gops, 3, "the same format continues");
        b.push(key(3, 9)).unwrap();
        assert_eq!((b.stats().gops, b.stats().bytes), (1, 18));
    }

    #[test]
    fn another_length_keeps_what_is_buffered() {
        let config = |seconds| ReplayConfig {
            duration: Duration::from_secs(seconds),
            max_bytes: 1 << 20,
        };
        let mut b = buffer(3, 1 << 20);
        feed(&mut b, 100); // 0..10 s, of which the last 3 are left
        let before = b.stats();
        b.configure(config(8)).unwrap();
        assert_eq!(b.stats(), before, "nothing is lost");
        for i in 100..150 {
            b.push(video(i, i % 10 == 0, 100)).unwrap();
        }
        assert_eq!(b.stats().buffered, Duration::from_secs(8));
        // A shorter one lets go only of what is too old.
        b.configure(config(5)).unwrap();
        assert_eq!(b.stats().buffered, Duration::from_secs(5));
        let kept = b.snapshot(Duration::from_secs(5)).unwrap();
        assert_eq!(kept[0].pts, Duration::from_secs(10));
        assert_eq!(kept.last().unwrap().end(), Duration::from_secs(15));
    }

    #[test]
    fn a_long_clip_has_its_whole_length_also_when_the_picture_is_hard() {
        use medalcraft_core::{config::Settings, memory};
        let mut s = Settings::default();
        s.capture.bitrate = 400_000;
        s.audio.bitrate = 32_000;
        s.audio.programs.separate = false;
        s.clips.clip_seconds = memory::LONGEST_CLIP;
        let length = Duration::from_secs(memory::LONGEST_CLIP.into());
        let limits = memory::budget(&s, Some(16 << 30));
        let mut b = buffer(length.as_secs(), limits.game as usize);
        // The most that the encoder may give out, for longer than the clip.
        let (key, other) = (30_000, (400_000 / 8 * 3 / 2 - 30_000 / 2) / 10);
        for i in 0..length.as_secs() * 10 + 600 {
            let first = i % 20 == 0;
            b.push(video(i, first, if first { key } else { other }))
                .unwrap();
            for part in 0..4 {
                let mut sound = audio(i * 100 + part * 25);
                sound.data = vec![0; 200].into();
                b.push(sound).unwrap();
            }
        }
        let clip = b.snapshot(length).unwrap();
        let end = clip.iter().map(EncodedPacket::end).max().unwrap();
        let kept = end - clip[0].pts;
        assert!(
            kept >= length && kept < length + Duration::from_secs(3),
            "{kept:?}"
        );
        assert!(b.stats().bytes < limits.game as usize);
        // With the old limit of the default settings scaled the same way it was cut.
        let mut old = buffer(length.as_secs(), limits.game as usize / 4);
        for p in clip {
            old.push(p).unwrap();
        }
        assert!(old.stats().buffered < length / 2);
    }

    #[test]
    fn clear_resets_counters() {
        let mut b = buffer(5, 1 << 20);
        feed(&mut b, 20);
        b.push(audio(100)).unwrap();
        b.clear();
        assert_eq!(b.stats().bytes, 0);
        assert_eq!(b.stats().gops, 0);
    }
}
