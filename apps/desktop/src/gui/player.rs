//! Clip playback: FFmpeg decodes into pipes, pictures go to the UI and sound to cpal.
//!
//! The wall clock started with the first picture paces the video; the audio callback drops
//! samples whenever it falls behind that clock. Single pictures while paused or scrubbing
//! come from a worker that only ever renders the latest request.
use super::{lang::tr, limiter::Limiter};
use medalcraft_capture::{
    edit::{self, MediaInfo},
    ffmpeg::Ffmpeg,
};
use medalcraft_core::{
    audio::{SILENT_OUTPUT, no_test_output, test_output},
    edit::{ClipEdit, Ratio, VolumePart, join_gain, part_gain, source_time},
    media::Sound,
};
use slint::{Rgb8Pixel, SharedPixelBuffer};
use std::{
    any::Any,
    collections::VecDeque,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant, SystemTime},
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
/// Sound later than 1/25 s skips ahead to the picture.
const MAX_LAG: u32 = 25;
const DEVICE_RETRY: Duration = Duration::from_secs(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The sound of an edit and the volume of the player; changes apply while playing.
#[derive(Default)]
pub struct Levels {
    volume: AtomicU32,
    edit: Mutex<Arc<ClipEdit>>,
}

/// The player starts from the volumes of the edit, `ms` is the time in the clip.
struct TrackVolume<'a> {
    whole: f32,
    parts: Vec<&'a VolumePart>,
}

impl<'a> TrackVolume<'a> {
    fn new(edit: &'a ClipEdit, sound: Sound) -> Self {
        Self {
            whole: edit.gain(sound),
            parts: edit.parts_of(sound).collect(),
        }
    }
    fn at(&self, ms: f64) -> f32 {
        if self.parts.is_empty() {
            return self.whole;
        }
        self.whole * part_gain(self.parts.iter().copied(), ms) as f32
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
    _worker: Arc<()>,
}

/// What was read from files before: the editor opens the clip that the player has just shown.
/// A file with another size or date is read again.
#[derive(Default)]
struct Known(VecDeque<(Stamp, MediaInfo)>);

type Stamp = (PathBuf, u64, SystemTime);

impl Known {
    const KEEP: usize = 64;

    fn stamp(path: &Path) -> Option<Stamp> {
        let meta = path.metadata().ok()?;
        Some((path.to_path_buf(), meta.len(), meta.modified().ok()?))
    }

    fn find(&self, stamp: &Stamp) -> Option<MediaInfo> {
        let (_, info) = self.0.iter().find(|(s, _)| s == stamp)?;
        Some(info.clone())
    }

    fn keep(&mut self, stamp: Stamp, info: MediaInfo) {
        self.0.retain(|(s, _)| s.0 != stamp.0);
        if self.0.len() >= Self::KEEP {
            self.0.pop_front();
        }
        self.0.push_back((stamp, info));
    }
}

/// Starts FFmpeg only for a file that is not known yet.
fn inspect(known: &Mutex<Known>, ffmpeg: &Ffmpeg, path: &Path) -> Result<MediaInfo, String> {
    let stamp = Known::stamp(path);
    if let Some(mut info) = stamp.as_ref().and_then(|s| lock(known).find(s)) {
        // The first layer of the library makes this folder, and the clip stays as it was.
        info.layers = medalcraft_core::layers::folder_of(path);
        return Ok(info);
    }
    let info = edit::inspect(ffmpeg, path).map_err(|e| super::text::translate(&e.to_string()))?;
    if let Some(stamp) = stamp {
        lock(known).keep(stamp, info.clone());
    }
    Ok(info)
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
    output: Arc<dyn Output>,
    stills: Arc<(Mutex<Option<Still>>, Condvar)>,
    /// Set while a picture waits for the UI thread; later ones are skipped.
    busy: Arc<AtomicBool>,
    /// Everything that may start a decoder holds a copy.
    workers: Arc<()>,
    known: Arc<Mutex<Known>>,
}

/// A process that ends while it starts a decoder leaves that decoder behind for good.
/// Starting one can take seconds on a busy machine; the window is already gone by then.
impl Drop for Viewer {
    fn drop(&mut self) {
        self.close();
        let end = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&self.workers) > 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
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
            output: Arc::new(DeviceOutput::new()),
            stills,
            busy: Arc::default(),
            workers: Arc::default(),
            known: Arc::default(),
        }
    }

    pub fn set_ffmpeg(&mut self, ffmpeg: Option<Ffmpeg>) {
        self.ffmpeg = ffmpeg;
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
        let (ffmpeg, worker) = (self.ffmpeg.clone(), Arc::clone(&self.workers));
        let known = Arc::clone(&self.known);
        std::thread::spawn(move || {
            let _worker = worker;
            let info = match ffmpeg {
                None => Err(tr!("FFmpeg is missing. See the settings for details.").into()),
                Some(_) if !path.is_file() => Err(tr!("The file is no longer on the disk.").into()),
                Some(f) => inspect(&known, &f, &path),
            };
            sink(Signal::Loaded { epoch, info });
        });
    }

    /// Where a clip that is still loading begins.
    pub fn start_at(&mut self, position: f64, play: bool) {
        self.position = position;
        self.autoplay = play;
    }

    /// Show the first picture of a clip that is still loading, without playing it.
    pub fn hold(&mut self) {
        self.autoplay = false;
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
                let (from, to) = self.range();
                self.position = self.position.clamp(from, to);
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
                self.position = self.edit.clone().tight().end_ms as f64 / 1000.0;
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

    /// A place in the source as the time line shows it, in seconds: that of the finished clip,
    /// without its cuts and at its speed. The editor shows the source.
    pub fn shown(&self, position: f64) -> f64 {
        if self.trimmed {
            self.edit.output_at(position * 1000.0) / 1000.0
        } else {
            position
        }
    }

    /// The other way round.
    pub fn source_of(&self, shown: f64) -> f64 {
        if self.trimmed {
            self.edit.source_at(shown * 1000.0) / 1000.0
        } else {
            shown
        }
    }

    /// Not a part of what is shown.
    pub fn is_hidden(&self, position: f64) -> bool {
        self.trimmed && self.edit.is_cut((position * 1000.0) as u64)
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
            // The decoders run with the cuts they were started with.
            let other_cuts = self.edit.cuts != edit.cuts;
            self.edit = edit;
            self.apply_gains();
            if self.is_playing() && other_cuts {
                self.play();
            } else if !self.is_playing() {
                self.refresh();
            }
        }
    }

    /// `percent` of the volume slider; the curve follows perceived loudness.
    pub fn set_volume(&self, percent: f32) {
        let volume = (percent / 100.0).clamp(0.0, 1.0).powi(2);
        self.levels
            .volume
            .store(volume.to_bits(), Ordering::Relaxed);
    }

    fn apply_gains(&self) {
        *lock(&self.levels.edit) = Arc::new(self.edit.clone());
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
            _worker: Arc::clone(&self.workers),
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
        let step = f64::from(frames) / fps;
        self.seek(if self.trimmed {
            // Over the cuts.
            self.source_of(self.shown(self.position) + step / self.edit.speed_factor())
        } else {
            self.position + step
        });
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
        let mut left = self.edit.clone().tight();
        let (start, end) = (left.start_ms as f64 / 1000.0, left.end_ms as f64 / 1000.0);
        if self.position < start || self.position > end - 0.1 {
            self.position = start;
        }
        // What will be played: from here on, or from the end of the cut that begins here.
        let here = (self.position * 1000.0) as u64;
        left.start_ms = here;
        let left = left.tight();
        if left.start_ms != here {
            self.position = left.start_ms as f64 / 1000.0;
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
            audio_ready: AtomicBool::new(info.sounds.is_empty()),
            origin: Mutex::new(None),
            queue: Mutex::default(),
            levels: Arc::clone(&self.levels),
        });
        let task = Task {
            ffmpeg,
            path: source.path.clone(),
            from: self.position,
            to: end,
            speed: self.edit.speed_factor(),
            edit: Arc::new(left.clone()),
            kept: left.kept(),
            held: info.held,
            shared: Arc::clone(&shared),
            _worker: Arc::clone(&self.workers),
        };
        if !info.sounds.is_empty() {
            let (task, tracks) = (task.clone(), info.sounds.clone());
            let output = Arc::clone(&self.output);
            std::thread::spawn(move || task.keep_audio(output.as_ref(), &tracks));
        }
        let fps = info.fps.clamp(1.0, MAX_FPS);
        let filters = edit::playing_filters(&self.edit, &info, size, left.start_ms);
        let filters = if self.edit.speed == 100 && left.cuts.is_empty() {
            format!("fps={fps:.3},{filters}")
        } else {
            // Texts follow the time of the source, so the time changes after them.
            let shown = MediaInfo {
                fps,
                ..info.clone()
            };
            filters + &edit::time_filter(&left, &shown, left.start_ms)
        };
        let length = ((end - self.position).max(0.05) * 1000.0) as u64;
        let filters = edit::held_filter(&info, length) + &filters;
        let (epoch, sink, busy) = (self.epoch, Arc::clone(&self.sink), Arc::clone(&self.busy));
        std::thread::spawn(move || {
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
    /// Seconds of the source in one second of playing.
    speed: f64,
    /// From here on.
    edit: Arc<ClipEdit>,
    kept: Vec<(u64, u64)>,
    held: bool,
    shared: Arc<Shared>,
    _worker: Arc<()>,
}

impl Task {
    /// Without the cuts, in seconds of the source.
    fn length(&self) -> f64 {
        match self.kept.len() {
            0 | 1 => self.to - self.from,
            _ => self.edit.length_ms() as f64 / 1000.0,
        }
    }

    /// The place in the source after this many seconds of it.
    fn place(&self, played: f64) -> f64 {
        match self.kept.len() {
            0 | 1 => self.from + played,
            _ => source_time(&self.kept, played * 1000.0) / 1000.0,
        }
    }

    /// `skipped` is time of the source without its cuts, what comes out is played.
    fn decode(&self, skipped: f64, seek: &[&str], args: &[&str]) -> std::io::Result<Decoder> {
        self.ffmpeg
            .command()
            .args(["-loglevel", "error", "-nostdin"])
            .args(seek)
            .arg(format!("{:.3}", self.place(skipped)))
            .arg("-i")
            .arg(&self.path)
            .arg("-t")
            .arg(format!(
                "{:.3}",
                ((self.length() - skipped) / self.speed).max(0.05)
            ))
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
        // Between two pictures the one before is shown, see `edit::held_input`.
        let seek: &[&str] = match self.held {
            true => &["-noaccurate_seek", "-ss"],
            false => &["-ss"],
        };
        let mut decoder = self.decode(
            0.0,
            seek,
            &[
                "-map", "0:v:0", "-vf", filters, "-f", "rawvideo", "-pix_fmt", "rgb24",
            ],
        )?;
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
                    at: Some(self.place(time * self.speed)),
                    picture,
                });
            }
        }
        Ok(())
    }

    /// Sound for the whole playback. A lost or changed output device only interrupts it:
    /// the picture goes on and sound returns at the current place on the next device.
    fn keep_audio(&self, output: &dyn Output, tracks: &[Sound]) {
        let mut reported = false;
        while !self.shared.stopped() {
            let skipped = self.shared.elapsed().unwrap_or(0.0) * self.speed;
            if skipped >= self.length() {
                break;
            }
            match self.play_audio(output, tracks, skipped) {
                Ok(true) => break,
                Ok(false) => tracing::info!("audio output changed"),
                Err(e) => {
                    if !std::mem::replace(&mut reported, true) {
                        tracing::warn!(error = %e, "no sound");
                    }
                    self.shared.audio_ready.store(true, Ordering::Release);
                    let failed = Instant::now();
                    while !self.shared.stopped() && failed.elapsed() < DEVICE_RETRY {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        }
        self.shared.audio_ready.store(true, Ordering::Release);
    }

    /// Returns false when the device went away before the end.
    fn play_audio(
        &self,
        output: &dyn Output,
        tracks: &[Sound],
        skipped: f64,
    ) -> Result<bool, BoxError> {
        let (rate, channels) = output.format()?;
        let channels = channels.max(1);
        let per_frame = tracks.len() * 2;
        let shared = Arc::clone(&self.shared);
        lock(&shared.queue).clear();
        let mut consumed = (skipped / self.speed * f64::from(rate)) as u64;
        let (task, sounds) = (self.clone(), tracks.to_vec());
        let mut limiter = Limiter::new(rate);
        let fill = move |data: &mut [f32]| {
            data.fill(0.0);
            let Some(elapsed) = shared.elapsed() else {
                return;
            };
            if shared.stopped() {
                return;
            }
            let mut queue = lock(&shared.queue);
            let behind = ((elapsed * f64::from(rate)) as u64).saturating_sub(consumed);
            if behind > u64::from(rate / MAX_LAG) {
                let drop = (behind as usize).min(queue.len() / per_frame);
                queue.drain(..drop * per_frame);
                consumed += drop as u64;
            }
            let edit = Arc::clone(&lock(&shared.levels.edit));
            let gains: Vec<TrackVolume> =
                sounds.iter().map(|s| TrackVolume::new(&edit, *s)).collect();
            let volume = f32::from_bits(shared.levels.volume.load(Ordering::Relaxed));
            for frame in data.chunks_mut(channels) {
                if queue.len() < per_frame {
                    break;
                }
                let mut mix = [0.0f32; 2];
                let ms = task.place(consumed as f64 / f64::from(rate) * task.speed) * 1000.0;
                let join = join_gain(&task.edit.cuts, ms) as f32;
                for gain in &gains {
                    let g = gain.at(ms) * join;
                    for side in &mut mix {
                        *side += queue.pop_front().unwrap_or(0.0) * g;
                    }
                }
                consumed += 1;
                let mix = limiter.push(mix).map(|v| v * volume);
                if channels == 1 {
                    frame[0] = (mix[0] + mix[1]) / 2.0;
                } else {
                    frame[..2].copy_from_slice(&mix);
                }
            }
        };
        let lost = Arc::new(AtomicBool::new(false));
        // The stream plays only while it exists.
        let _stream = output.start(Box::new(fill), Arc::clone(&lost))?;
        let finished = || self.shared.stopped() || lost.load(Ordering::Acquire);

        let rate_text = rate.to_string();
        let tidy = "aresample=async=1:first_pts=0,aformat=channel_layouts=stereo";
        let cuts = edit::cut_sound(&self.edit, (self.place(skipped) * 1000.0) as u64);
        let first = if cuts.is_empty() {
            ""
        } else {
            ",aresample=48000"
        };
        let tempo = format!("{first}{cuts}{}", edit::tempo_filter(&self.edit));
        let graph = if tracks.len() == 1 {
            format!("[0:a:0]{tidy}{tempo}[m]")
        } else {
            let each = |i| format!("[0:a:{i}]{tidy},apad[t{i}];");
            let names: String = (0..tracks.len()).map(|i| format!("[t{i}]")).collect();
            let each: String = (0..tracks.len()).map(each).collect();
            format!("{each}{names}amerge=inputs={}{tempo}[m]", tracks.len())
        };
        let mut decoder = self.decode(
            skipped,
            &["-ss"],
            &[
                "-filter_complex",
                &graph,
                "-map",
                "[m]",
                "-ar",
                &rate_text,
                "-f",
                "f32le",
            ],
        )?;
        let mut out = decoder.0.stdout.take().ok_or("no pipe")?;
        let limit = rate as usize * per_frame;
        let mut buffer = vec![0u8; 4 * per_frame * 1024];
        let mut kept = 0;
        while !finished() {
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
            while lock(&self.shared.queue).len() > limit && !finished() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.shared.audio_ready.store(true, Ordering::Release);
        while !finished() && !lock(&self.shared.queue).is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(!lost.load(Ordering::Acquire))
    }
}

pub(super) type Fill = Box<dyn FnMut(&mut [f32]) + Send>;

/// Where the sound goes; tests replace the real device.
pub(super) trait Output: Send + Sync {
    /// Sample rate and number of channels.
    fn format(&self) -> Result<(u32, usize), BoxError>;
    /// Plays until the returned value is dropped; sets `lost` when a new start is needed.
    fn start(&self, fill: Fill, lost: Arc<AtomicBool>) -> Result<Box<dyn Any>, BoxError>;
}

/// The default output device at the moment of each start, or only the one named by a test.
pub(super) struct DeviceOutput {
    test: Option<String>,
}

impl DeviceOutput {
    pub(super) fn new() -> Self {
        let test = test_output();
        // Tests are run next to somebody who may wear headphones.
        #[cfg(test)]
        let test = test.or_else(|| Some(SILENT_OUTPUT.into()));
        Self { test }
    }

    fn silent(&self) -> bool {
        self.test.as_deref() == Some(SILENT_OUTPUT)
    }

    fn device(&self) -> Result<cpal::Device, BoxError> {
        use cpal::traits::{DeviceTrait, HostTrait};
        let host = cpal::default_host();
        let Some(id) = &self.test else {
            return Ok(host.default_output_device().ok_or("no audio output")?);
        };
        // Windows shows the same id in capitals in some places and not in others.
        let wanted = |d: &cpal::Device| d.id().is_ok_and(|d| d.id().eq_ignore_ascii_case(id));
        host.output_devices()?
            .find(wanted)
            .ok_or_else(|| no_test_output(id).into())
    }
}

impl Output for DeviceOutput {
    fn format(&self) -> Result<(u32, usize), BoxError> {
        use cpal::traits::DeviceTrait;
        if self.silent() {
            return Ok((48_000, 2));
        }
        let config = self.device()?.default_output_config()?.config();
        Ok((config.sample_rate, usize::from(config.channels)))
    }

    fn start(&self, mut fill: Fill, lost: Arc<AtomicBool>) -> Result<Box<dyn Any>, BoxError> {
        use cpal::traits::{DeviceTrait, StreamTrait};
        if self.silent() {
            return Ok(Box::new(SilentStream::start(fill)));
        }
        let device = self.device()?;
        let config = device.default_output_config()?.config();
        let stream = device.build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| fill(data),
            move |e| {
                use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
                tracing::debug!(error = %e, "audio output");
                // After any other error, also a new default device, the stream is of no use.
                if !matches!(e.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                    lost.store(true, Ordering::Release);
                }
            },
            None,
        )?;
        stream.play()?;
        Ok(Box::new(stream))
    }
}

/// Takes samples as fast as a device would and throws them away.
struct SilentStream(Arc<AtomicBool>);

impl SilentStream {
    fn start(mut fill: Fill) -> Self {
        const FRAMES: u32 = 480;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut next = Instant::now();
            while !stopped.load(Ordering::Acquire) {
                fill(&mut [0.0; FRAMES as usize * 2]);
                next += Duration::from_secs(1) * FRAMES / 48_000;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Self(stop)
    }
}

impl Drop for SilentStream {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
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
    use std::ffi::OsString;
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

    type Block = (Instant, Vec<f32>);

    /// Pulls sound in real time like a device and keeps it with the time of each block.
    #[derive(Default)]
    struct FakeOutput {
        missing: AtomicBool,
        unplug: AtomicBool,
        starts: AtomicU32,
        heard: Arc<Mutex<Vec<Block>>>,
    }

    impl FakeOutput {
        /// Usual loudness of a tone between two moments, measured in 50 ms pieces: a small
        /// jump that keeps sound with the picture must not cancel the tone out.
        fn tone(&self, from: Instant, to: Instant, hz: f32) -> f32 {
            let samples: Vec<f32> = lock(&self.heard)
                .iter()
                .filter(|(t, _)| (from..to).contains(t))
                .flat_map(|(_, s)| s.iter().step_by(2).copied())
                .collect();
            let mut pieces: Vec<f32> = samples
                .as_chunks::<2400>()
                .0
                .iter()
                .map(|piece| {
                    let (mut re, mut im) = (0.0, 0.0);
                    for (i, s) in piece.iter().enumerate() {
                        let a = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
                        re += s * a.cos();
                        im += s * a.sin();
                    }
                    2.0 * re.hypot(im) / piece.len() as f32
                })
                .collect();
            pieces.sort_by(f32::total_cmp);
            pieces.get(pieces.len() / 2).copied().unwrap_or(0.0)
        }
    }

    struct Running(Arc<AtomicBool>);
    impl Drop for Running {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    impl Output for FakeOutput {
        fn format(&self) -> Result<(u32, usize), BoxError> {
            if self.missing.load(Ordering::Acquire) {
                return Err("no audio output".into());
            }
            Ok((48_000, 2))
        }
        fn start(&self, mut fill: Fill, lost: Arc<AtomicBool>) -> Result<Box<dyn Any>, BoxError> {
            self.starts.fetch_add(1, Ordering::AcqRel);
            // Unplugged after 0.6 s of sound, however long the decoder takes to start.
            let unplug = self.unplug.swap(false, Ordering::AcqRel);
            let done = Arc::new(AtomicBool::new(false));
            let (stop, heard) = (Arc::clone(&done), Arc::clone(&self.heard));
            std::thread::spawn(move || {
                let begin = Instant::now();
                let mut audible = 0;
                for n in 1u32.. {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let mut block = vec![0.0; 960];
                    fill(&mut block);
                    audible += u32::from(block.iter().any(|s| *s != 0.0));
                    if unplug && audible == 60 {
                        lost.store(true, Ordering::Release);
                    }
                    lock(&heard).push((Instant::now(), block));
                    let due = begin + Duration::from_millis(10) * n;
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                }
            });
            Ok(Box::new(Running(done)))
        }
    }

    /// Without a device, unless one is named for the tests.
    #[test]
    fn default_output_asks_for_samples() {
        let output = DeviceOutput::new();
        let (rate, channels) = match output.format() {
            Ok(format) => format,
            Err(e) => {
                assert!(output.test.is_none(), "{e}");
                eprintln!("skipped: no audio output");
                return;
            }
        };
        assert!(rate > 0 && channels > 0);
        let asked = Arc::new(AtomicU32::new(0));
        let (count, lost) = (Arc::clone(&asked), Arc::new(AtomicBool::new(false)));
        let fill = move |data: &mut [f32]| {
            data.fill(0.0);
            count.fetch_add(1, Ordering::AcqRel);
        };
        let Ok(_stream) = output.start(Box::new(fill), Arc::clone(&lost)) else {
            eprintln!("skipped: the audio output is busy");
            return;
        };
        std::thread::sleep(Duration::from_millis(400));
        assert!(asked.load(Ordering::Acquire) > 5);
        assert!(!lost.load(Ordering::Acquire));
    }

    #[test]
    fn a_missing_test_output_is_never_replaced() {
        for id in ["", "default", "{0.0.0.00000000}.{0}"] {
            if cfg!(target_os = "linux") && id == "default" {
                continue; // the name of a real device in ALSA
            }
            let output = DeviceOutput {
                test: Some(id.into()),
            };
            let error = output.format().unwrap_err().to_string();
            assert!(error.contains("MEDALCRAFT_TEST_AUDIO_OUTPUT"), "{error}");
            let started = output.start(Box::new(|_| ()), Arc::default());
            assert!(started.is_err(), "{id}");
        }
        use cpal::traits::{DeviceTrait, HostTrait};
        let devices = cpal::default_host().output_devices();
        for device in devices.into_iter().flatten() {
            let id = device.id().unwrap().id().to_owned();
            let output = DeviceOutput {
                test: Some(id.to_uppercase()),
            };
            assert_eq!(output.device().unwrap().id().unwrap().id(), id);
        }
    }

    /// A 3 s clip with 440 Hz on the game track and 880 Hz on the microphone track.
    fn tones(ffmpeg: &Ffmpeg, dir: &Path) -> PathBuf {
        let path = dir.join("tones.mp4");
        let made = ffmpeg
            .command()
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=30:duration=3")
            .args(["-f", "lavfi", "-i", "sine=440:duration=3:sample_rate=48000"])
            .args(["-f", "lavfi", "-i", "sine=880:duration=3:sample_rate=48000"])
            .args(["-map", "0", "-map", "1", "-map", "2"])
            .args(["-c:v", "mpeg4", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        path
    }

    /// Plays to the end; returns the time of the first picture and the number of pictures.
    fn watch(v: &mut Viewer, rx: &mpsc::Receiver<Signal>) -> (Instant, u32) {
        let (mut first, mut frames) = (None, 0);
        loop {
            let s = rx.recv_timeout(Duration::from_secs(20)).unwrap();
            if !v.accept(&s) {
                continue;
            }
            match s {
                Signal::Frame { at: Some(at), .. } => {
                    let now = Instant::now();
                    let first = *first.get_or_insert(now);
                    let late = (now - first).as_secs_f64() - at;
                    assert!(late.abs() < 0.25, "picture {at} is {late} s off");
                    frames += 1;
                }
                Signal::Ended { .. } => return (first.unwrap(), frames),
                _ => {}
            }
        }
    }

    #[test]
    fn missing_audio_device_does_not_stop_the_picture() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = tones(&ffmpeg, dir.path());
        let (mut v, rx) = viewer(Some(ffmpeg));
        let output = Arc::new(FakeOutput::default());
        output.missing.store(true, Ordering::Release);
        v.output = Arc::clone(&output) as Arc<dyn Output>;
        v.set_viewport((160, 160));
        v.load(&path, ClipEdit::whole(3000), true, true);
        let (_, frames) = watch(&mut v, &rx);
        assert!(frames >= 60, "{frames} pictures");
        assert_eq!(output.starts.load(Ordering::Acquire), 0);
    }

    #[test]
    fn sound_follows_a_new_device_and_the_track_gains() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = tones(&ffmpeg, dir.path());
        let (mut v, rx) = viewer(Some(ffmpeg));
        let output = Arc::new(FakeOutput::default());
        output.unplug.store(true, Ordering::Release);
        v.output = Arc::clone(&output) as Arc<dyn Output>;
        v.set_viewport((160, 160));
        v.set_volume(100.0);
        let edit = ClipEdit {
            mic_muted: true,
            game_volume: 50,
            ..ClipEdit::whole(3000)
        };
        v.load(&path, edit, true, true);
        let (start, _) = watch(&mut v, &rx);
        assert_eq!(output.starts.load(Ordering::Acquire), 2, "opened again");
        let at = |s: f32| start + Duration::from_secs_f32(s);
        let before = output.tone(at(0.1), at(0.5), 440.0);
        let after = output.tone(at(2.0), at(2.8), 440.0);
        // lavfi's mono sine has an amplitude of 1/8, 3 dB less on each side in stereo.
        assert!((before - 0.0442).abs() < 0.01, "{before}");
        assert!((after - 0.0442).abs() < 0.01, "{after}");
        assert!(output.tone(at(2.0), at(2.8), 880.0) < 0.002, "muted track");
    }

    #[test]
    fn playing_skips_what_is_cut_out() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = tones(&ffmpeg, dir.path());
        let (mut v, rx) = viewer(Some(ffmpeg));
        let output = Arc::new(FakeOutput::default());
        v.output = Arc::clone(&output) as Arc<dyn Output>;
        v.set_viewport((160, 160));
        let cut = |start_ms, end_ms| medalcraft_core::edit::Cut { start_ms, end_ms };
        let edit = ClipEdit {
            cuts: vec![cut(500, 1_500), cut(2_500, 3_000)],
            ..ClipEdit::whole(3_000)
        };
        v.load(&path, edit, false, false);
        while v.info().is_none() {
            let signal = rx.recv_timeout(Duration::from_secs(20)).unwrap();
            v.accept(&signal);
        }
        assert_eq!(
            (v.shown(2.0), v.range().1),
            (2.0, 3.0),
            "the editor shows all of it"
        );
        // In a cut: it begins after it.
        for (from, first, pictures) in [(0.0, 0.0, 40..=48), (1.0, 1.5, 26..=32)] {
            v.seek(from);
            v.play();
            assert!((v.position - first).abs() < 0.001, "{}", v.position);
            let mut times = Vec::new();
            loop {
                let signal = rx.recv_timeout(Duration::from_secs(20)).unwrap();
                if !v.accept(&signal) {
                    continue;
                }
                match signal {
                    Signal::Frame { at: Some(at), .. } => times.push(at),
                    Signal::Ended { .. } => break,
                    _ => {}
                }
            }
            assert!(
                times.iter().all(|t| !v.edit.is_cut((t * 1000.0) as u64)),
                "{times:?}"
            );
            assert!(pictures.contains(&times.len()), "{from}: {}", times.len());
            assert_eq!(v.position, 2.5);
        }
        v.trimmed = true;
        assert_eq!(
            (v.shown(2.0), v.shown(3.0), v.source_of(1.0)),
            (1.0, 1.5, 2.0)
        );
        v.seek(v.source_of(0.5));
        v.step(-1);
        assert!(v.position < 0.5, "over the cut: {}", v.position);
        assert!(v.is_hidden(0.7) && !v.is_hidden(1.5));
    }

    /// Loud tracks of different noise: how far what is heard here is from what the finished
    /// file has, in dB.
    fn difference_from_the_file(ffmpeg: Ffmpeg, titles: &[&str], edit: ClipEdit) -> f32 {
        let dir = tempfile::tempdir().unwrap();
        let (path, made) = (dir.path().join("in.mp4"), dir.path().join("out.mp4"));
        let picture = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=5";
        let mut args: Vec<OsString> = picture.split(' ').map(Into::into).collect();
        for seed in 1..=titles.len() {
            let noise = format!("anoisesrc=d=5:r=48000:a=0.5:c=brown:seed={seed}");
            args.extend(["-f", "lavfi", "-i", &noise].map(Into::into));
        }
        for i in 0..=titles.len() {
            args.extend(["-map".into(), i.to_string().into()]);
        }
        for (i, title) in titles.iter().enumerate() {
            args.push(format!("-metadata:s:a:{i}").into());
            args.push(format!("handler_name={title}").into());
        }
        let coding = "-af aformat=channel_layouts=stereo -c:v mpeg4 -pix_fmt yuv420p -b:a 256k";
        args.extend(coding.split(' ').map(OsString::from));
        args.push(path.clone().into());
        ffmpeg.run(args).unwrap();
        let editor = medalcraft_capture::edit::FfmpegClipEditor::new(ffmpeg.clone());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(medalcraft_core::edit::ClipEditor::render(
                &editor,
                path.clone(),
                edit.clone(),
                made.clone(),
                Arc::new(|_| {}),
                tokio_util::sync::CancellationToken::new(),
            ))
            .unwrap();
        let mut args: Vec<OsString> = vec!["-loglevel".into(), "error".into(), "-i".into()];
        args.push(made.into());
        args.extend("-map 0:a -ac 2 -f f32le -".split(' ').map(Into::into));
        let file: Vec<f32> = ffmpeg
            .run(args)
            .unwrap()
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();

        let (mut v, rx) = viewer(Some(ffmpeg));
        let output = Arc::new(FakeOutput::default());
        v.output = Arc::clone(&output) as Arc<dyn Output>;
        v.set_viewport((160, 160));
        v.set_volume(100.0);
        v.load(&path, edit, true, true);
        loop {
            let signal = rx.recv_timeout(Duration::from_secs(20)).unwrap();
            if v.accept(&signal) && matches!(signal, Signal::Ended { .. }) {
                break;
            }
        }
        let heard: Vec<f32> = lock(&output.heard)
            .iter()
            .flat_map(|(_, s)| s.iter().step_by(2).copied())
            .collect();
        let begin = heard.iter().position(|s| *s != 0.0).unwrap();
        // Piece by piece, because the player may skip a little to stay with the picture.
        let piece = 4_800;
        let (mut worst, mut near) = (f32::MIN, 0..4_800);
        for at in (piece..file.len() - 2 * piece).step_by(3 * piece) {
            let wanted = &file[at..at + piece];
            let energy: f32 = wanted.iter().map(|s| s * s).sum();
            let error = |shift: usize| -> f32 {
                let from = begin + at + shift;
                let Some(ours) = heard.get(from - 2_400..from - 2_400 + piece) else {
                    return f32::MAX;
                };
                wanted.iter().zip(ours).map(|(a, b)| (a - b).powi(2)).sum()
            };
            let (shift, least) = near
                .clone()
                .map(|shift| (shift, error(shift)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            near = shift.saturating_sub(480)..shift + 480;
            let difference = 10.0 * (least / energy.max(1e-9)).log10();
            worst = worst.max(difference);
        }
        worst
    }

    fn part(sound: Sound, start_ms: u64, end_ms: u64, volume: u16) -> VolumePart {
        VolumePart {
            sound,
            start_ms,
            end_ms,
            volume,
        }
    }

    #[test]
    fn the_preview_sounds_like_the_finished_file() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let edit = ClipEdit {
            start_ms: 500,
            game_volume: 150,
            voice_volume: 150,
            mic_volume: 60,
            volume_parts: vec![
                part(Sound::Game, 1000, 2000, 0),
                part(Sound::Voice, 1500, 2500, 30),
                part(Sound::Microphone, 3000, 3500, 150),
            ],
            ..ClipEdit::whole(5000)
        };
        let titles = ["Gra", "Rozmowa", "Mikrofon"];
        let worst = difference_from_the_file(ffmpeg.clone(), &titles, edit.clone());
        assert!(worst < -20.0, "{worst} dB");
        // And with parts cut out of the middle.
        let cut = |start_ms, end_ms| medalcraft_core::edit::Cut { start_ms, end_ms };
        let edit = ClipEdit {
            cuts: vec![cut(1_200, 1_900), cut(3_100, 3_437)],
            ..edit
        };
        let worst = difference_from_the_file(ffmpeg, &titles, edit);
        assert!(worst < -20.0, "with cuts: {worst} dB");
    }

    /// The same with as many tracks as a recording can have.
    #[test]
    fn the_preview_of_many_programs_sounds_like_the_finished_file() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let mut titles: Vec<String> = (0..12).map(|n| format!("Inne: P{n} [p{n}.exe]")).collect();
        titles[0] = "Gra: Hades II [Hades2.exe]".into();
        titles[3] = "Przeglądarka: Google Chrome [chrome.exe]".into();
        titles.push("Mikrofon".into());
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let mut edit = ClipEdit {
            start_ms: 500,
            volume_parts: vec![
                part(Sound::Program(3), 1000, 2000, 0),
                part(Sound::Program(11), 2500, 3500, 150),
            ],
            ..ClipEdit::whole(5000)
        };
        for n in 0..12 {
            edit.set_volume(Sound::Program(n), 20 + 5 * u16::from(n));
        }
        edit.set_muted(Sound::Program(5), true);
        let worst = difference_from_the_file(ffmpeg.clone(), &titles, edit.clone());
        assert!(worst < -20.0, "{worst} dB");
        // Two programs alone.
        edit.hear_only(&[Sound::Program(3), Sound::Program(5)]);
        edit.set_volume(Sound::Program(5), 100);
        let worst = difference_from_the_file(ffmpeg, &titles, edit);
        assert!(worst < -20.0, "{worst} dB");
    }

    #[test]
    fn plays_at_another_speed_with_the_same_pitch() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = tones(&ffmpeg, dir.path());
        for (speed, wanted) in [(50, 4.0), (200, 1.0)] {
            let output = Arc::new(FakeOutput::default());
            let (mut v, rx) = viewer(Some(ffmpeg.clone()));
            v.output = Arc::clone(&output) as Arc<dyn Output>;
            v.set_volume(100.0);
            v.set_viewport((160, 160));
            let edit = ClipEdit {
                start_ms: 500,
                end_ms: 2500,
                speed,
                ..ClipEdit::whole(3000)
            };
            v.load(&path, edit, true, true);
            let (mut begin, mut last) = (None, (0.0, 0.0));
            loop {
                let s = rx.recv_timeout(Duration::from_secs(20)).unwrap();
                assert!(v.accept(&s));
                match s {
                    Signal::Frame { at: Some(at), .. } => {
                        let begin = *begin.get_or_insert_with(Instant::now);
                        last = (begin.elapsed().as_secs_f64(), at);
                    }
                    Signal::Ended { .. } => break,
                    _ => {}
                }
            }
            // The time of the source runs faster or slower than the clock.
            let (wall, at) = last;
            assert!((wall - wanted).abs() < 0.4, "{speed}: {wall} s");
            let from = at - wall * f64::from(speed) / 100.0;
            assert!((from - 0.5).abs() < 0.4, "{speed}: {at} after {wall}");
            let begin = begin.unwrap() + Duration::from_millis(300);
            let end = begin + Duration::from_secs_f64(wanted - 0.5);
            let [game, wrong] = [440.0, 220.0].map(|hz| output.tone(begin, end, hz));
            assert!(game > 0.05 && wrong < game / 3.0, "{speed}: {game} {wrong}");
        }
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
