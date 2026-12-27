//! Ring of encoded GOPs plus the audio packets that overlap them. It is in the memory; the
//! older part of a long one goes to the disk, see `spill`.
use crate::{
    bitstream,
    spill::{Job, SEGMENT, Spill},
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    media::{Clip, ClipMuxer, EncodedPacket, MuxOptions, PacketData},
    video::{ReplayBuffer, ReplayConfig, ReplayStats},
};
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};

struct Gop {
    start: Duration,
    end: Duration,
    bytes: usize,
    packets: Vec<EncodedPacket>,
    /// On the disk or on its way there.
    sent: bool,
}

impl Gop {
    fn is_stored(&self) -> bool {
        let head = self.packets.first();
        head.is_some_and(|p| is_stored(&p.data))
    }
}

fn is_stored(data: &PacketData) -> bool {
    matches!(data, PacketData::File { .. })
}

/// Keeps whole GOPs so every snapshot starts on a keyframe. Eviction keeps at least
/// `duration` of video when the byte budget allows it; the byte limit always wins.
pub struct GopReplayBuffer {
    config: ReplayConfig,
    gops: VecDeque<Gop>,
    /// Number of the first one, counted from the start of the buffer.
    first_gop: u64,
    audio: VecDeque<EncodedPacket>,
    first_audio: u64,
    /// Number of the first sound that did not go to the disk.
    unsent_audio: u64,
    /// In the memory.
    audio_bytes: usize,
    video_bytes: usize,
    /// The part of them that is being written to the disk.
    sent_bytes: usize,
    disk_bytes: usize,
    folder: Option<PathBuf>,
    spill: Option<Spill>,
    /// The disk is full or broken.
    no_disk: bool,
    /// The files were this big when removing the oldest pictures did not help: a clip that is
    /// being saved holds them.
    held: Option<u64>,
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
            max_disk: 0,
        })
    }
}

impl GopReplayBuffer {
    pub fn new(config: ReplayConfig) -> Self {
        Self {
            config,
            gops: VecDeque::new(),
            first_gop: 0,
            audio: VecDeque::new(),
            first_audio: 0,
            unsent_audio: 0,
            audio_bytes: 0,
            video_bytes: 0,
            sent_bytes: 0,
            disk_bytes: 0,
            folder: None,
            spill: None,
            no_disk: false,
            held: None,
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

    /// Where the older part goes when `ReplayConfig::max_disk` allows it.
    pub fn with_folder(mut self, folder: PathBuf) -> Self {
        self.folder = Some(folder);
        self
    }

    /// In the memory.
    fn total_bytes(&self) -> usize {
        self.audio_bytes + self.video_bytes
    }

    fn uses_disk(&self) -> bool {
        self.config.max_disk > 0 && self.folder.is_some() && !self.no_disk
    }

    /// What the memory may hold: a slow disk gets some time.
    fn most(&self) -> usize {
        self.config
            .max_bytes
            .saturating_mul(if self.uses_disk() { 2 } else { 1 })
    }

    /// Takes over what has been written.
    fn collect(&mut self) {
        while let Some(done) = self.spill.as_ref().and_then(Spill::done) {
            match done {
                Ok(job) => self.stored(job),
                Err(e) => {
                    tracing::warn!(error = %e, "the replay buffer stays in the memory");
                    self.no_disk = true;
                }
            }
        }
    }

    fn stored(&mut self, job: Job) {
        // Some of it may have been removed meanwhile.
        if let Some(i) = job.gop.checked_sub(self.first_gop)
            && let Some(gop) = self.gops.get_mut(i as usize)
        {
            for (p, data) in gop.packets.iter_mut().zip(job.video) {
                p.data = data;
            }
            self.video_bytes -= gop.bytes;
            self.sent_bytes -= gop.bytes;
            self.disk_bytes += gop.bytes;
        }
        for (number, data) in (job.sound..).zip(job.audio) {
            let place = number.checked_sub(self.first_audio);
            if let Some(p) = place.and_then(|i| self.audio.get_mut(i as usize)) {
                let size = data.len();
                p.data = data;
                self.audio_bytes -= size;
                self.sent_bytes -= size;
                self.disk_bytes += size;
            }
        }
    }

    /// Sends the oldest pictures of the memory, with their sound, to the disk.
    fn spill(&mut self) {
        while self.uses_disk() && self.total_bytes() - self.sent_bytes > self.config.max_bytes {
            // The last one is still growing.
            let last = self.gops.len().saturating_sub(1);
            let Some(i) = self.gops.iter().take(last).position(|g| !g.sent) else {
                return;
            };
            if !self.has_place(self.gops[i].bytes as u64) {
                return;
            }
            if self.spill.is_none() {
                let folder = self.folder.clone().unwrap_or_default();
                match Spill::new(folder) {
                    Ok(spill) => self.spill = Some(spill),
                    Err(e) => {
                        tracing::warn!(error = %e, "the replay buffer stays in the memory");
                        self.no_disk = true;
                        return;
                    }
                }
            }
            // Removing the oldest pictures moves the others.
            let Some(i) = self.gops.iter().position(|g| !g.sent) else {
                return;
            };
            let gop = &mut self.gops[i];
            gop.sent = true;
            let end = gop.end;
            let skipped = (self.unsent_audio - self.first_audio) as usize;
            let sound = self.audio.iter().skip(skipped);
            let audio: Vec<PacketData> = sound
                .take_while(|a| a.pts < end)
                .map(|a| a.data.clone())
                .collect();
            let job = Job {
                gop: self.first_gop + i as u64,
                video: gop.packets.iter().map(|p| p.data.clone()).collect(),
                sound: self.unsent_audio,
                audio,
            };
            self.unsent_audio += job.audio.len() as u64;
            self.sent_bytes += gop.bytes + job.audio.iter().map(PacketData::len).sum::<usize>();
            if let Some(spill) = &self.spill {
                spill.send(job);
            }
        }
    }

    /// Makes place for so much on the disk by removing the oldest pictures there.
    fn has_place(&mut self, bytes: u64) -> bool {
        // Together with the sound of the same time, and what is on its way.
        let wanted = bytes + bytes / 4 + self.sent_bytes as u64;
        let live = |b: &Self| b.spill.as_ref().map_or(0, Spill::live);
        while live(self) + wanted > self.config.max_disk {
            if self.held.is_some_and(|size| live(self) >= size) {
                return false;
            }
            let (before, mut removed) = (live(self), 0);
            // A file goes away with the last packet in it.
            while live(self) == before {
                if removed > 2 * SEGMENT || !self.gops.front().is_some_and(Gop::is_stored) {
                    self.held = Some(before);
                    return false;
                }
                removed += self.gops[0].bytes as u64;
                self.pop_gop();
                self.drop_old_audio();
            }
            self.held = None;
        }
        true
    }

    fn drop_old_audio(&mut self) {
        let floor = self.gops.front().map_or(Duration::ZERO, |g| g.start);
        while self.audio.front().is_some_and(|a| a.end() <= floor) {
            self.pop_audio();
        }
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
            let unwanted = |b: &Self| {
                let stored = b.config.max_disk == 0 && b.gops[0].is_stored();
                stored || b.total_bytes() > b.most()
            };
            while self.gops.len() > 1 && unwanted(self) {
                self.pop_gop();
            }
            self.drop_old_audio();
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
        while self.total_bytes() > self.most() && !self.audio.is_empty() {
            self.pop_audio();
        }
    }

    /// A restarted source may encode another picture size; older video is then useless.
    fn follow_format(&mut self, keyframe: &EncodedPacket) -> Result<()> {
        let data = keyframe.data.bytes()?;
        if !bitstream::has_parameter_sets(keyframe.codec, &data) {
            return Ok(());
        }
        let sets = bitstream::parameter_sets(keyframe.codec, &data);
        if sets != self.parameter_sets {
            if !self.gops.is_empty() {
                tracing::info!("picture format changed; the replay buffer starts again");
                while !self.gops.is_empty() {
                    self.pop_gop();
                }
            }
            self.parameter_sets = sets;
        }
        Ok(())
    }

    fn pop_gop(&mut self) {
        if let Some(g) = self.gops.pop_front() {
            self.first_gop += 1;
            if g.is_stored() {
                self.disk_bytes -= g.bytes;
                return;
            }
            self.video_bytes -= g.bytes;
            if g.sent {
                self.sent_bytes -= g.bytes;
            }
        }
    }

    fn pop_audio(&mut self) {
        if let Some(a) = self.audio.pop_front() {
            let (size, sent) = (a.data.len(), self.first_audio < self.unsent_audio);
            self.first_audio += 1;
            self.unsent_audio = self.unsent_audio.max(self.first_audio);
            if is_stored(&a.data) {
                self.disk_bytes -= size;
                return;
            }
            self.audio_bytes -= size;
            if sent {
                self.sent_bytes -= size;
            }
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
        self.no_disk = false;
        self.collect();
        self.evict();
        self.spill();
        Ok(())
    }

    fn push(&mut self, packet: EncodedPacket) -> Result<()> {
        let size = packet.data.len();
        if packet.codec.is_video() {
            if packet.keyframe {
                self.follow_format(&packet)?;
                self.gops.push_back(Gop {
                    start: packet.pts.min(packet.dts),
                    end: packet.end(),
                    bytes: size,
                    packets: vec![packet],
                    sent: false,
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
        self.collect();
        self.spill();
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
        while !self.gops.is_empty() {
            self.pop_gop();
        }
        while !self.audio.is_empty() {
            self.pop_audio();
        }
        self.no_disk = false;
        if let Some(spill) = &self.spill {
            spill.close();
        }
    }

    fn stats(&self) -> ReplayStats {
        let buffered = match (self.gops.front(), self.newest_end()) {
            (Some(first), Some(end)) => end.saturating_sub(first.start),
            _ => Duration::ZERO,
        };
        ReplayStats {
            buffered,
            bytes: self.total_bytes(),
            disk: self.spill.as_ref().map_or(0, Spill::live),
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
            max_disk: 0,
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
            max_disk: 0,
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
        s.clips.clip_seconds = 20 * 60;
        let length = Duration::from_secs(20 * 60);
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

    /// Waits for the thread that writes.
    fn settle(b: &mut GopReplayBuffer) {
        for _ in 0..500 {
            b.collect();
            if b.sent_bytes == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the disk does not end");
    }

    /// Every packet has its own number in it.
    fn numbered(p: EncodedPacket, i: u64, size: usize) -> EncodedPacket {
        let data: Vec<u8> = i.to_le_bytes().into_iter().cycle().take(size).collect();
        EncodedPacket {
            data: data.into(),
            ..p
        }
    }

    #[test]
    fn the_older_part_waits_on_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = GopReplayBuffer::new(ReplayConfig {
            duration: Duration::from_secs(3600),
            max_bytes: 1_000_000,
            max_disk: 1 << 30,
        })
        .with_folder(dir.path().join("buffer"));
        let mut all = Vec::new();
        for i in 0..1000 {
            all.push(numbered(video(i, i % 10 == 0, 0), i, 20_000));
            all.push(numbered(audio(i * 100), i, 200));
        }
        for p in &all {
            b.push(p.clone()).unwrap();
            if b.sent_bytes > 0 {
                settle(&mut b);
            }
        }
        let s = b.stats();
        assert_eq!((s.gops, s.packets), (100, 2000), "nothing is lost");
        assert!(s.bytes <= 1_300_000, "{s:?}");
        assert!(s.disk > 18_000_000, "{s:?}");
        let clip = b.snapshot(Duration::from_secs(3600)).unwrap();
        all.sort_by_key(|p| p.dts);
        // The last sound is as long as the pictures.
        assert_eq!(clip.len(), all.len());
        for (got, sent) in clip.iter().zip(&all) {
            assert_eq!((got.track, got.pts), (sent.track, sent.pts));
            assert_eq!(got.data.bytes().unwrap(), sent.data.bytes().unwrap());
        }
        // A clip being saved keeps its packets when the buffer starts again.
        let read = |p: &EncodedPacket| p.data.bytes().unwrap().len();
        b.clear();
        assert_eq!((b.stats().bytes, b.stats().gops), (0, 0));
        assert_eq!(clip.iter().map(read).sum::<usize>(), 1000 * 20_200);
        assert!(b.stats().disk > 0);
        drop(clip);
        let gone = || {
            std::fs::read_dir(dir.path().join("buffer"))
                .unwrap()
                .count()
                == 0
        };
        for _ in 0..200 {
            if gone() && b.stats().disk == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the files stay");
    }

    #[test]
    fn the_disk_never_gets_more_than_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        const LIMIT: u64 = 200 << 20;
        let mut b = GopReplayBuffer::new(ReplayConfig {
            duration: Duration::from_secs(3600),
            max_bytes: 4 << 20,
            max_disk: LIMIT,
        })
        .with_folder(dir.path().into());
        let push = |b: &mut GopReplayBuffer, range: std::ops::Range<u64>| {
            for i in range {
                b.push(video(i, i % 10 == 0, 200_000)).unwrap();
                settle(b);
                assert!(b.stats().disk <= LIMIT, "{:?}", b.stats());
                assert!(b.stats().bytes <= 8 << 20, "{:?}", b.stats());
            }
        };
        push(&mut b, 0..2000);
        let kept = b.stats().buffered;
        assert!(kept > Duration::from_secs(60) && kept < Duration::from_secs(110));
        // A slow save of everything: the new pictures have no place there for a while.
        let clip = b.snapshot(Duration::from_secs(3600)).unwrap();
        push(&mut b, 2000..2030);
        assert!(
            b.stats().buffered > Duration::from_secs(40),
            "{:?}",
            b.stats()
        );
        assert!(clip.iter().all(|p| p.data.bytes().is_ok()));
        drop(clip);
        push(&mut b, 2030..3000);
        assert!(
            b.stats().buffered > Duration::from_secs(60),
            "{:?}",
            b.stats()
        );
        // Without the permission everything returns to the memory.
        b.configure(ReplayConfig {
            duration: Duration::from_secs(3600),
            max_bytes: 4 << 20,
            max_disk: 0,
        })
        .unwrap();
        assert!(b.stats().bytes <= 4 << 20);
        assert!(!b.gops[0].is_stored() && b.disk_bytes == 0);
    }

    #[test]
    fn a_broken_disk_leaves_the_memory() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let mut b = GopReplayBuffer::new(ReplayConfig {
            duration: Duration::from_secs(60),
            max_bytes: 2500,
            max_disk: 1 << 30,
        })
        .with_folder(file);
        for i in 0..200 {
            b.push(video(i, i % 10 == 0, 100)).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        let s = b.stats();
        assert!(b.no_disk && s.gops == 2 && s.bytes <= 2500, "{s:?}");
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
