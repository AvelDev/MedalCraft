//! Clip playback: FFmpeg decodes into pipes, pictures go to the UI and sound to cpal.
//!
//! The wall clock started with the first picture paces the video; the audio callback drops
//! samples whenever it falls behind that clock. Single pictures while paused or scrubbing
//! come from a worker that only ever renders the latest request.
use medalcraft_capture::{
    edit::{self, MediaInfo},
    ffmpeg::Ffmpeg,
};
use medalcraft_core::edit::{ClipEdit, Ratio};
use slint::{Rgb8Pixel, SharedPixelBuffer};
use std::{
    collections::VecDeque,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

pub type Picture = SharedPixelBuffer<Rgb8Pixel>;

/// Sent from worker threads. `epoch` tells which load/play/pause it belongs to.
pub enum Signal {
    Loaded {
        epoch: u64,
        info: Result<MediaInfo, String>,
    },
    Frame {
        epoch: u64,
        /// Source time in seconds; `None` for a still picture.
        at: Option<f64>,
        picture: Picture,
    },
    Ended {
        epoch: u64,
    },
}

pub type Sink = Arc<dyn Fn(Signal) + Send + Sync>;

const MAX_FPS: f32 = 60.0;
/// Longest wait for sound before the picture starts without it.
const AUDIO_WAIT: Duration = Duration::from_millis(1500);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Loudness of the two tracks and of the player; changes apply while playing.
#[derive(Default)]
pub struct Levels([AtomicU32; 3]);

impl Levels {
    fn set(&self, i: usize, v: f32) {
        self.0[i].store(v.to_bits(), Ordering::Relaxed);
    }
    fn get(&self, i: usize) -> f32 {
        f32::from_bits(self.0[i].load(Ordering::Relaxed))
    }
}

struct Shared {
    stop: AtomicBool,
    audio_ready: AtomicBool,
    origin: Mutex<Option<Instant>>,
    queue: Mutex<VecDeque<f32>>,
    levels: Arc<Levels>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    fn elapsed(&self) -> Option<f64> {
        lock(&self.origin).map(|o| o.elapsed().as_secs_f64())
    }
}

struct Playback(Arc<Shared>);

impl Drop for Playback {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
    }
}

struct Still {
    ffmpeg: Ffmpeg,
    path: PathBuf,
    info: MediaInfo,
    edit: ClipEdit,
    at_ms: u64,
    size: (u32, u32),
    epoch: u64,
}

struct Source {
    path: PathBuf,
    info: Option<MediaInfo>,
}

pub struct Viewer {
    ffmpeg: Option<Ffmpeg>,
    sink: Sink,
    source: Option<Source>,
    pub edit: ClipEdit,
    /// Show only the kept part, as in the finished clip.
    trimmed: bool,
    autoplay: bool,
    pub position: f64,
    viewport: (u32, u32),
    playback: Option<Playback>,
    epoch: u64,
    levels: Arc<Levels>,
    stills: Arc<(Mutex<Option<Still>>, Condvar)>,
    /// Set while a picture waits for the UI thread; later ones are skipped.
    busy: Arc<AtomicBool>,
}

impl Viewer {
    pub fn new(ffmpeg: Option<Ffmpeg>, sink: Sink) -> Self {
        let stills: Arc<(Mutex<Option<Still>>, Condvar)> = Arc::default();
        let (work, out) = (Arc::clone(&stills), Arc::clone(&sink));
        std::thread::spawn(move || still_worker(&work, &out));
        Self {
            ffmpeg,
            sink,
            source: None,
            edit: ClipEdit::default(),
            trimmed: true,
            autoplay: false,
            position: 0.0,
            viewport: (0, 0),
            playback: None,
            epoch: 0,
            levels: Arc::default(),
            stills,
            busy: Arc::default(),
        }
    }

    pub fn ffmpeg(&self) -> Option<&Ffmpeg> {
        self.ffmpeg.as_ref()
    }
    pub fn is_playing(&self) -> bool {
        self.playback.is_some()
    }
    pub fn info(&self) -> Option<&MediaInfo> {
        self.source.as_ref()?.info.as_ref()
    }

    pub fn load(&mut self, path: &Path, edit: ClipEdit, trimmed: bool, autoplay: bool) {
        self.close();
        self.edit = edit;
        self.trimmed = trimmed;
        self.autoplay = autoplay;
        self.position = self.edit.start_ms as f64 / 1000.0;
        self.source = Some(Source {
            path: path.to_path_buf(),
            info: None,
        });
        let (epoch, sink, path) = (self.epoch, Arc::clone(&self.sink), path.to_path_buf());
        let ffmpeg = self.ffmpeg.clone();
        std::thread::spawn(move || {
            let info = match ffmpeg {
                None => Err("Brakuje programu FFmpeg. Szczegóły są w ustawieniach.".into()),
                Some(_) if !path.is_file() => Err("Pliku nie ma już na dysku.".into()),
                Some(f) => edit::inspect(&f, &path).map_err(|e| e.to_string()),
            };
            sink(Signal::Loaded { epoch, info });
        });
    }

    pub fn close(&mut self) {
        self.playback = None;
        self.source = None;
        *lock(&self.stills.0) = None;
        self.epoch += 1;
        self.busy.store(false, Ordering::Release);
    }

    /// Returns false for signals of an earlier state.
    pub fn accept(&mut self, signal: &Signal) -> bool {
        let (Signal::Loaded { epoch, .. } | Signal::Frame { epoch, .. } | Signal::Ended { epoch }) =
            signal;
        if let Signal::Frame { at: Some(_), .. } = signal {
            self.busy.store(false, Ordering::Release);
        }
        if *epoch != self.epoch {
            return false;
        }
        match signal {
            Signal::Loaded { info: Ok(info), .. } => {
                if let Some(s) = &mut self.source {
                    s.info = Some(info.clone());
                }
                self.edit = self.edit.clone().clamped(info.duration_ms);
                if self.autoplay {
                    self.play();
                } else {
                    self.refresh();
                }
            }
            Signal::Loaded { .. } => {}
            Signal::Frame { at, .. } => {
                if let Some(at) = at {
                    self.position = *at;
                }
            }
            Signal::Ended { .. } => {
                self.playback = None;
                self.epoch += 1;
                self.position = self.edit.end_ms as f64 / 1000.0;
            }
        }
        true
    }

    /// Visible part of the source in seconds.
    pub fn range(&self) -> (f64, f64) {
        let end = self
            .info()
            .map_or(self.edit.end_ms, |i| i.duration_ms.max(1));
        if self.trimmed {
            (
                self.edit.start_ms as f64 / 1000.0,
                self.edit.end_ms as f64 / 1000.0,
            )
        } else {
            (0.0, end as f64 / 1000.0)
        }
    }

    pub fn set_viewport(&mut self, size: (u32, u32)) {
        if self.viewport != size {
            self.viewport = size;
            if self.is_playing() {
                self.play();
            } else {
                self.refresh();
            }
        }
    }

    pub fn set_edit(&mut self, edit: ClipEdit) {
        if self.edit != edit {
            self.edit = edit;
            self.apply_gains();
            if !self.is_playing() {
                self.refresh();
            }
        }
    }

    /// `percent` of the volume slider; the curve follows perceived loudness.
    pub fn set_volume(&self, percent: f32) {
        self.levels
            .set(2, (percent / 100.0).clamp(0.0, 1.0).powi(2));
    }

    fn apply_gains(&self) {
        let gains = edit::gains(&self.edit);
        self.levels.set(0, gains[0]);
        self.levels.set(1, gains[1]);
    }

    fn picture_size(&self) -> Option<(u32, u32)> {
        let info = self.info()?;
        if self.viewport.0 < 2 || self.viewport.1 < 2 {
            return None;
        }
        let (w, h, _, _) = edit::crop_rect(&self.edit, info);
        Some(edit::fit((w, h), self.viewport))
    }

    /// Redraw the still picture at the current position.
    pub fn refresh(&mut self) {
        let (Some(ffmpeg), Some(size), Some(source)) =
            (&self.ffmpeg, self.picture_size(), &self.source)
        else {
            return;
        };
        let Some(info) = &source.info else { return };
        *lock(&self.stills.0) = Some(Still {
            ffmpeg: ffmpeg.clone(),
            path: source.path.clone(),
            info: info.clone(),
            edit: self.edit.clone(),
            at_ms: (self.position * 1000.0) as u64,
            size,
            epoch: self.epoch,
        });
        self.stills.1.notify_one();
    }

    pub fn seek(&mut self, position: f64) {
        let (from, to) = self.range();
        let playing = self.is_playing();
        self.position = position.clamp(from, to);
        if playing {
            self.play();
        } else {
            self.refresh();
        }
    }

    pub fn step(&mut self, frames: i32) {
        self.pause();
        let fps = self.info().map_or(30.0, |i| f64::from(i.fps.max(1.0)));
        self.seek(self.position + f64::from(frames) / fps);
    }

    pub fn toggle(&mut self) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn pause(&mut self) {
        if self.playback.take().is_some() {
            self.epoch += 1;
            self.refresh();
        }
    }

    pub fn play(&mut self) {
        self.playback = None;
        self.epoch += 1;
        *lock(&self.stills.0) = None;
        let (start, end) = (
            self.edit.start_ms as f64 / 1000.0,
            self.edit.end_ms as f64 / 1000.0,
        );
        if self.position < start || self.position > end - 0.1 {
            self.position = start;
        }
        self.apply_gains();
        let (Some(ffmpeg), Some(size), Some(source)) = (
            self.ffmpeg.clone(),
            self.picture_size(),
            self.source.as_ref(),
        ) else {
            return;
        };
        let Some(info) = source.info.clone() else {
            return;
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            audio_ready: AtomicBool::new(info.audio_tracks == 0),
            origin: Mutex::new(None),
            queue: Mutex::default(),
            levels: Arc::clone(&self.levels),
        });
        let task = Task {
            ffmpeg,
            path: source.path.clone(),
            from: self.position,
            to: end,
            shared: Arc::clone(&shared),
        };
        if info.audio_tracks > 0 {
            let (task, tracks) = (task.clone(), info.audio_tracks.min(2));
            std::thread::spawn(move || {
                if let Err(e) = task.play_audio(tracks) {
                    tracing::warn!(error = %e, "no sound");
                }
                task.shared.audio_ready.store(true, Ordering::Release);
            });
        }
        let filters = edit::video_filters(&self.edit, &info, size, (self.position * 1000.0) as u64);
        let (epoch, sink, busy) = (self.epoch, Arc::clone(&self.sink), Arc::clone(&self.busy));
        std::thread::spawn(move || {
            let fps = info.fps.clamp(1.0, MAX_FPS);
            if let Err(e) = task.play_video(&filters, fps, size, epoch, &sink, &busy) {
                tracing::warn!(error = %e, "playback stopped");
            }
            if !task.shared.stopped() {
                sink(Signal::Ended { epoch });
            }
        });
        self.playback = Some(Playback(shared));
    }
}

fn still_worker(work: &(Mutex<Option<Still>>, Condvar), sink: &Sink) {
    loop {
        let mut slot = lock(&work.0);
        let job = loop {
            match slot.take() {
                Some(job) => break job,
                None => slot = work.1.wait(slot).unwrap_or_else(PoisonError::into_inner),
            }
        };
        drop(slot);
        match edit::frame(
            &job.ffmpeg,
            &job.path,
            &job.edit,
            &job.info,
            job.at_ms,
            job.size,
        ) {
            Ok(data) => sink(Signal::Frame {
                epoch: job.epoch,
                at: None,
                picture: Picture::clone_from_slice(&data, job.size.0, job.size.1),
            }),
            Err(e) => tracing::warn!(error = %e, "no preview picture"),
        }
    }
}

/// Kills the decoder when playback ends early.
struct Decoder(Child);

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

type BoxError = Box<dyn std::error::Error>;

#[derive(Clone)]
struct Task {
    ffmpeg: Ffmpeg,
    path: PathBuf,
    from: f64,
    to: f64,
    shared: Arc<Shared>,
}

impl Task {
    fn decode(&self, args: &[&str]) -> std::io::Result<Decoder> {
        self.ffmpeg
            .command()
            .args(["-loglevel", "error", "-nostdin", "-ss"])
            .arg(format!("{:.3}", self.from))
            .arg("-i")
            .arg(&self.path)
            .arg("-t")
            .arg(format!("{:.3}", (self.to - self.from).max(0.05)))
            .args(args)
            .arg("-")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map(Decoder)
    }

    fn play_video(
        &self,
        filters: &str,
        fps: f32,
        size: (u32, u32),
        epoch: u64,
        sink: &Sink,
        busy: &AtomicBool,
    ) -> Result<(), BoxError> {
        let filters = format!("fps={fps:.3},{filters}");
        let mut decoder = self.decode(&[
            "-map", "0:v:0", "-vf", &filters, "-f", "rawvideo", "-pix_fmt", "rgb24",
        ])?;
        let mut out = decoder.0.stdout.take().ok_or("no pipe")?;
        for n in 0u32.. {
            let mut picture = Picture::new(size.0, size.1);
            if out.read_exact(picture.make_mut_bytes()).is_err() || self.shared.stopped() {
                break;
            }
            let time = f64::from(n) / f64::from(fps);
            if n == 0 {
                let waiting = Instant::now();
                while !self.shared.audio_ready.load(Ordering::Acquire)
                    && !self.shared.stopped()
                    && waiting.elapsed() < AUDIO_WAIT
                {
                    std::thread::sleep(Duration::from_millis(5));
                }
                *lock(&self.shared.origin) = Some(Instant::now());
            }
            loop {
                let wait = time - self.shared.elapsed().unwrap_or(time);
                if wait <= 0.0 || self.shared.stopped() {
                    break;
                }
                std::thread::sleep(Duration::from_secs_f64(wait.min(0.01)));
            }
            if self.shared.stopped() {
                break;
            }
            if !busy.swap(true, Ordering::AcqRel) {
                sink(Signal::Frame {
                    epoch,
                    at: Some(self.from + time),
                    picture,
                });
            }
        }
        Ok(())
    }

    fn play_audio(&self, tracks: u32) -> Result<(), BoxError> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output")?;
        let config = device.default_output_config()?.config();
        let (rate, channels) = (config.sample_rate, usize::from(config.channels).max(1));
        let per_frame = tracks as usize * 2;
        let shared = Arc::clone(&self.shared);
        let mut consumed = 0u64;
        let stream = device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                data.fill(0.0);
                let Some(elapsed) = shared.elapsed() else {
                    return;
                };
                if shared.stopped() {
                    return;
                }
                let mut queue = lock(&shared.queue);
                let behind = ((elapsed * f64::from(rate)) as u64).saturating_sub(consumed);
                if behind > u64::from(rate / 10) {
                    let drop = (behind as usize).min(queue.len() / per_frame);
                    queue.drain(..drop * per_frame);
                    consumed += drop as u64;
                }
                let gain: [f32; 2] = std::array::from_fn(|i| shared.levels.get(i));
                let volume = shared.levels.get(2);
                for frame in data.chunks_mut(channels) {
                    if queue.len() < per_frame {
                        break;
                    }
                    let mut mix = [0.0f32; 2];
                    for g in gain.iter().take(tracks as usize) {
                        for side in &mut mix {
                            *side += queue.pop_front().unwrap_or(0.0) * g;
                        }
                    }
                    consumed += 1;
                    let mix = mix.map(|v| (v * volume).clamp(-1.0, 1.0));
                    if channels == 1 {
                        frame[0] = (mix[0] + mix[1]) / 2.0;
                    } else {
                        frame[..2].copy_from_slice(&mix);
                    }
                }
            },
            |e| tracing::warn!(error = %e, "audio output"),
            None,
        )?;
        stream.play()?;

        let rate_text = rate.to_string();
        let one = "[0:a:0]aresample=async=1:first_pts=0,aformat=channel_layouts=stereo[m]";
        let two = "[0:a:0]aresample=async=1:first_pts=0,aformat=channel_layouts=stereo,apad[a];\
                   [0:a:1]aresample=async=1:first_pts=0,aformat=channel_layouts=stereo,apad[b];\
                   [a][b]amerge=inputs=2[m]";
        let graph = if tracks == 1 { one } else { two };
        let mut decoder = self.decode(&[
            "-filter_complex",
            graph,
            "-map",
            "[m]",
            "-ar",
            &rate_text,
            "-f",
            "f32le",
        ])?;
        let mut out = decoder.0.stdout.take().ok_or("no pipe")?;
        let limit = rate as usize * per_frame;
        let mut buffer = vec![0u8; 4 * per_frame * 1024];
        let mut kept = 0;
        while !self.shared.stopped() {
            let n = out.read(&mut buffer[kept..])?;
            if n == 0 {
                break;
            }
            let len = kept + n;
            let whole = len / 4 * 4;
            let queued = {
                let mut queue = lock(&self.shared.queue);
                queue.extend(
                    buffer[..whole]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b)),
                );
                queue.len()
            };
            buffer.copy_within(whole..len, 0);
            kept = len - whole;
            if queued > limit / 10 {
                self.shared.audio_ready.store(true, Ordering::Release);
            }
            while lock(&self.shared.queue).len() > limit && !self.shared.stopped() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.shared.audio_ready.store(true, Ordering::Release);
        // The stream plays only while it exists.
        while !self.shared.stopped() && !lock(&self.shared.queue).is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

/// Edit shown by the editor: the crop tool needs the whole picture.
pub fn for_tool(edit: &ClipEdit, tool: &str) -> ClipEdit {
    let mut e = edit.clone();
    if tool == "crop" {
        e.ratio = Ratio::Original;
        e.texts.clear();
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn viewer(ffmpeg: Option<Ffmpeg>) -> (Viewer, mpsc::Receiver<Signal>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |s| {
            let _ = lock(&tx).send(s);
        });
        (Viewer::new(ffmpeg, sink), rx)
    }

    #[test]
    fn missing_ffmpeg_is_reported() {
        let (mut v, rx) = viewer(None);
        v.load(Path::new("x.mp4"), ClipEdit::whole(1000), true, true);
        let s = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(v.accept(&s));
        assert!(matches!(s, Signal::Loaded { info: Err(_), .. }));
        assert!(!v.is_playing());
    }

    #[test]
    fn plays_a_real_clip_to_its_end() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let dir = std::env::temp_dir().join(format!("medalcraft-player-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        let made = ffmpeg
            .command()
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=30:duration=2")
            .args(["-c:v", "mpeg4", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        let (mut v, rx) = viewer(Some(ffmpeg));
        v.set_viewport((160, 160));
        let edit = ClipEdit {
            start_ms: 500,
            end_ms: 1500,
            ..ClipEdit::whole(2000)
        };
        v.load(&path, edit, true, true);
        let (mut frames, mut last, mut wall) = (0, 0.0, Instant::now());
        loop {
            let s = rx.recv_timeout(Duration::from_secs(20)).unwrap();
            assert!(v.accept(&s));
            match s {
                Signal::Loaded { info, .. } => assert_eq!(info.unwrap().width, 320),
                Signal::Frame { at, picture, .. } => {
                    if frames == 0 {
                        wall = Instant::now();
                    }
                    frames += 1;
                    assert_eq!((picture.width(), picture.height()), (160, 90));
                    let at = at.unwrap();
                    assert!((0.5..1.5).contains(&at) && at >= last);
                    last = at;
                }
                Signal::Ended { .. } => break,
            }
        }
        assert!(frames >= 20, "{frames} pictures");
        let wall = wall.elapsed().as_secs_f64();
        assert!((0.7..2.0).contains(&wall), "real time, took {wall}");
        assert!(!v.is_playing());
        // A still picture after seeking.
        v.seek(1.0);
        let s = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(v.accept(&s) && matches!(s, Signal::Frame { at: None, .. }));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
