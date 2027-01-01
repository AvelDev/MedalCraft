//! The camera of the player: recorded next to the game like the second picture, with its own
//! FFmpeg and buffer, and laid over the clip only when that is played or copied. See
//! `medalcraft_core::layers`. Nothing that happens to it touches the recording of the game.
use crate::{
    Engine, EngineEvent, policy,
    recording::{Moments, QUEUE},
    second::{Second, SecondServices, SecondWake, no_encoder_left},
};
use medalcraft_core::{
    clock::SessionClock,
    config::Settings,
    edit::{ClipEdit, ClipEditor},
    label,
    layers::{Film, Layer, LayerSettings, Shown, folder_of},
    library::ClipLibrary,
    media::{ClipMuxer, Codec, EncodedPacket, MuxOptions, RecordingRequest, StreamRecorder},
    programs::TrackNames,
    video::{
        Camera, CaptureTarget, EncoderBackend, EncoderConfig, Monitor, ProgramWindow, ReplayBuffer,
        Screens, VideoCapturer, VideoConfig, select_encoder,
    },
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, atomic::AtomicU64},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

pub struct CameraServices {
    pub video: Box<dyn VideoCapturer>,
    /// Apart from the capturer, which is away while it starts and stops.
    pub buffer: Box<dyn ReplayBuffer>,
}

/// Why the chosen camera is not being recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoCamera {
    NotConnected,
    /// Another program has it.
    Busy,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CameraStatus {
    /// Not chosen, or nothing is being recorded.
    #[default]
    Off,
    Starting,
    Recording,
    Missing(NoCamera),
}

const FIRST_BACKOFF: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2000 });
/// Short, because the camera should be back soon after it was plugged in again.
const MAX_BACKOFF: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 10_000 });
const STABLE: Duration = Duration::from_secs(30);
/// A camera that another program took over may stay open and silent.
const SILENT: Duration = Duration::from_secs(10);
/// A longer pause means that the camera was gone.
const GAP: Duration = Duration::from_secs(1);
/// How long a finished recording waits for the end of its films.
const PATIENCE: Duration = Duration::from_secs(10);

/// A camera shows no screen.
struct NoScreens;

impl Screens for NoScreens {
    fn monitors(&self) -> Vec<Monitor> {
        Vec::new()
    }
    fn window_of(&self, _: &str) -> Option<ProgramWindow> {
        None
    }
    fn filled_by(&self, _: u64) -> Option<String> {
        None
    }
}

/// A film of a long recording on its way to the disk.
struct Filming {
    packets: mpsc::Sender<EncodedPacket>,
    /// Files of the game when it began: each of them gets films of its own.
    parts: usize,
    skipping: bool,
}

pub(crate) struct CameraPart {
    pub source: Second,
    filming: Option<Filming>,
    /// End of what the films of this recording have.
    filmed: Duration,
    heard: Instant,
    told: Option<NoCamera>,
    /// It failed since it worked last.
    failed: bool,
    /// The graphics card makes as many recordings as it can already.
    on_processor: bool,
}

impl CameraPart {
    pub fn new(services: CameraServices) -> Self {
        Self {
            source: Second::new(SecondServices {
                video: services.video,
                buffer: services.buffer,
                screens: Arc::new(NoScreens),
            }),
            filming: None,
            filmed: Duration::ZERO,
            heard: Instant::now(),
            told: None,
            failed: false,
            on_processor: false,
        }
    }

    /// The camera from `start` to `end`, one list for every time that it was there without a
    /// break. The first pictures may be older: they have to be decoded for the next ones.
    pub fn runs(&self, start: Duration, end: Duration) -> Vec<Vec<EncodedPacket>> {
        runs(self.source.buffer.video_between(start, end), start)
    }
}

fn runs(packets: Vec<EncodedPacket>, start: Duration) -> Vec<Vec<EncodedPacket>> {
    let mut all: Vec<Vec<EncodedPacket>> = Vec::new();
    for p in packets {
        let last = all.last().and_then(|run| run.last());
        let goes_on = last.is_some_and(|l| p.pts <= l.end() + GAP);
        match all.last_mut() {
            Some(run) if goes_on => run.push(p),
            // Nothing can be seen before the first keyframe.
            _ if p.keyframe => all.push(vec![p]),
            _ => {}
        }
    }
    all.retain(|run| run.last().is_some_and(|p| p.end() > start));
    all
}

/// How much later one moment is than another one, in milliseconds.
fn later(at: Duration, than: Duration) -> i64 {
    (at.as_micros() as i64 - than.as_micros() as i64) / 1000
}

/// A film of a long recording.
pub(crate) struct FilmPart {
    path: PathBuf,
    at: Duration,
    /// Unknown until its file is complete.
    end: Option<Duration>,
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Moments {
    fn next_part(&self, part: usize) -> Duration {
        self.parts.get(part + 1).map_or(Duration::MAX, |p| p.at)
    }

    /// The films that show something in a file of the game.
    fn films_of(&self, part: usize) -> Vec<Film> {
        let Some(at) = self.parts.get(part).map(|p| p.at) else {
            return Vec::new();
        };
        let next = self.next_part(part);
        self.films
            .iter()
            .filter(|f| f.at < next && f.end.is_none_or(|end| end > at))
            .map(|f| Film {
                file: name_of(&f.path),
                offset_ms: later(f.at, at),
            })
            .collect()
    }

    fn has_open_films(&self, part: usize) -> bool {
        let next = self.next_part(part);
        self.films.iter().any(|f| f.at < next && f.end.is_none())
    }
}

/// The first edit of something new. A picture that is gone must not stop a clip.
pub(crate) fn first_edit(
    library: &dyn ClipLibrary,
    settings: &LayerSettings,
    films: Vec<Film>,
) -> Option<ClipEdit> {
    let picture = settings.picture.enabled.then(|| {
        library
            .keep_picture(&settings.picture.file)
            .inspect_err(|e| {
                let why = label::without_names(&e.to_string()).to_string();
                tracing::warn!(error = %why, "the own picture is not in the clip");
            })
            .ok()
    });
    settings.edit(films, picture.flatten())
}

/// The layers of a file of a finished recording, when their files are complete.
pub(crate) async fn edit_of_part(
    moments: &Mutex<Moments>,
    part: usize,
    library: &dyn ClipLibrary,
    settings: &LayerSettings,
) -> Option<ClipEdit> {
    let until = Instant::now() + PATIENCE;
    let lock = || moments.lock().unwrap_or_else(PoisonError::into_inner);
    while lock().has_open_films(part) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let films = lock().films_of(part);
    first_edit(library, settings, films)
}

/// For the note that a crash leaves behind.
pub(crate) fn noted_edit(
    moments: &Moments,
    part: usize,
    library: &dyn ClipLibrary,
    settings: &LayerSettings,
) -> Option<ClipEdit> {
    first_edit(library, settings, moments.films_of(part))
}

/// Finishes the films of a recording whose application was killed; those without a picture go.
pub(crate) fn repair_films(recorder: &dyn StreamRecorder, clip: &Path, edit: &mut ClipEdit) {
    let Some(folder) = folder_of(clip) else {
        return;
    };
    for layer in &mut edit.layers {
        if let Shown::Camera(films) = &mut layer.what {
            films.retain(|f| {
                let path = folder.join(&f.file);
                recorder.repair(&path, &TrackNames::default()).is_ok()
            });
        }
    }
    let empty = |l: &Layer| matches!(&l.what, Shown::Camera(films) if films.is_empty());
    edit.layers.retain(|l| !empty(l));
}

/// Writes the camera of a clip into films next to it. A film that cannot be written is
/// missing; the clip is worth more.
pub(crate) async fn write_films(
    runs: &[Vec<EncodedPacket>],
    start: Duration,
    muxer: &dyn ClipMuxer,
    library: &dyn ClipLibrary,
) -> Vec<Film> {
    let mut films = Vec::new();
    for run in runs {
        let Some(first) = run.first() else { continue };
        let path = match library.film_path() {
            Ok(path) => path,
            Err(e) => {
                tracing::warn!(error = %label::without_names(&e.to_string()), "no place for a film");
                break;
            }
        };
        let written = muxer.write(run.clone(), path.clone(), MuxOptions::default());
        match written.await {
            Ok(_) => films.push(Film {
                file: name_of(&path),
                offset_ms: later(first.pts, start),
            }),
            Err(e) => {
                let why = label::without_names(&e.to_string()).to_string();
                tracing::warn!(error = %why, "the camera is not in the clip");
            }
        }
    }
    films
}

/// The layers of a screenshot become a part of it: a picture has no copies made later. After
/// an error the plain picture stays.
pub(crate) async fn onto_screenshot(
    shot: &Path,
    camera: Vec<EncodedPacket>,
    settings: &LayerSettings,
    (muxer, library, editor): (&dyn ClipMuxer, &dyn ClipLibrary, &dyn ClipEditor),
) {
    // The film ends now: its newest picture is the one that is shown.
    let end = camera.last().map_or(Duration::ZERO, |p| p.pts);
    let films = write_films(&[camera], end, muxer, library).await;
    let files: Vec<String> = films.iter().map(|f| f.file.clone()).collect();
    if let Some(edit) = first_edit(library, settings, films)
        && let Err(e) = editor
            .frame(shot.to_owned(), edit, 0, shot.to_owned())
            .await
    {
        tracing::warn!(error = %label::without_names(&e.to_string()), "a plain screenshot");
    }
    if let Some(folder) = folder_of(shot) {
        for file in files {
            let _ = std::fs::remove_file(folder.join(file));
        }
    }
}

fn why_missing(message: &str) -> NoCamera {
    let text = message.to_lowercase();
    let says = |all: &[&str]| all.iter().any(|t| text.contains(t));
    if says(&[
        "could not find video device",
        "no such file",
        "no such device",
    ]) {
        NoCamera::NotConnected
    } else if says(&[
        "could not run graph",
        "resource busy",
        "already in use",
        "no video frames",
    ]) {
        NoCamera::Busy
    } else {
        NoCamera::Failed
    }
}

fn config(settings: &Settings, target: CaptureTarget, backend: EncoderBackend) -> VideoConfig {
    let c = &settings.layers.camera;
    let keyframes = settings.capture.keyframe_interval_seconds;
    VideoConfig {
        canvas: None,
        target,
        width: c.width,
        height: c.height,
        fps: c.fps,
        encoder: EncoderConfig {
            backend,
            codec: Codec::H264,
            bitrate: c.bitrate,
            keyframe_interval: Duration::from_secs(keyframes.into()),
        },
        draw_cursor: false,
        blend: Default::default(),
        hdr: false,
        paired: true,
        sparse: false,
    }
}

fn is_same(a: &VideoConfig, b: &VideoConfig) -> bool {
    let key = |c: &VideoConfig| {
        let size = (c.width, c.height, c.fps);
        let e = &c.encoder;
        (c.target.clone(), size, e.bitrate, e.keyframe_interval)
    };
    key(a) == key(b)
}

impl Engine {
    /// The recording of the game has to keep the common time.
    pub(crate) fn films_camera(&self) -> bool {
        self.camera.is_some() && self.settings.layers.camera.enabled
    }

    pub(crate) fn camera_runs(&self, start: Duration, end: Duration) -> Vec<Vec<EncodedPacket>> {
        let camera = self.camera.as_ref();
        camera.map_or_else(Vec::new, |c| c.runs(start, end))
    }

    /// The pictures that lead to the newest one; none when the camera is not recorded now.
    pub(crate) fn camera_now(&self) -> Vec<EncodedPacket> {
        let now = SessionClock::now();
        let mut runs = self.camera_runs(now.saturating_sub(GAP), now);
        let mut last = runs.pop().unwrap_or_default();
        let begins = last.iter().rposition(|p| p.keyframe).unwrap_or(0);
        last.split_off(begins)
    }

    /// Follows the settings and the recording.
    pub(crate) fn watch_camera(&mut self) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let wanted = &self.settings.layers.camera;
        let session = self.session.as_ref();
        let Some(session) = session.filter(|s| wanted.enabled && s.video.paired) else {
            return self.stop_camera();
        };
        // Tests and trials must never open the real camera.
        let id = match session.video.target {
            CaptureTarget::TestPattern => Camera::PATTERN,
            _ => &wanted.device,
        };
        let target = CaptureTarget::Camera(id.to_owned());
        let parent = session.cancel.clone();
        if let Some(running) = &camera.source.running {
            let backend = running.config.encoder.backend;
            if is_same(
                &running.config,
                &config(&self.settings, target.clone(), backend),
            ) {
                if running.since.elapsed() > STABLE {
                    camera.source.backoff = FIRST_BACKOFF;
                }
                if running.started && camera.heard.elapsed() > SILENT {
                    self.camera_failed("no video frames");
                }
                return;
            }
            if running.config.target != target {
                // Another camera must not end up in the same clip.
                camera.source.buffer.clear();
            }
            camera.filming = None;
            camera.source.stop();
            camera.source.look_at = Instant::now();
        }
        if camera.source.look_at > Instant::now() || camera.source.video.is_none() {
            return;
        }
        let on_processor = camera.on_processor;
        // Another recording of the graphics card costs the game less than the processor, which
        // is still better for a small picture than no camera.
        let backend = self.encoder_capabilities().ok().and_then(|caps| {
            select_encoder(self.settings.capture.encoder, Codec::H264, true, &caps).ok()
        });
        let backend = backend
            .filter(|_| !on_processor)
            .unwrap_or(EncoderBackend::Software);
        let limits = policy::camera_buffer(&self.settings, self.room());
        let wanted = config(&self.settings, target, backend);
        tracing::info!(?backend, "the camera starts");
        if let Some(camera) = &mut self.camera {
            if let Err(e) = camera.source.limit(limits, false) {
                tracing::warn!(error = %e, "buffer of the camera");
            }
            camera.heard = Instant::now();
            camera.source.start(wanted, &parent);
            if camera.told.is_some() {
                return; // it stays missing until there are pictures
            }
        }
        self.show_camera(CameraStatus::Starting);
    }

    /// With the session, or when the user does not want it any more.
    pub(crate) fn stop_camera(&mut self) {
        if let Some(camera) = &mut self.camera {
            camera.filming = None;
            camera.source.stop();
            camera.source.backoff = FIRST_BACKOFF;
            camera.source.look_at = Instant::now();
            camera.told = None;
            camera.failed = false;
            camera.on_processor = false;
        }
        self.show_camera(CameraStatus::Off);
    }

    fn show_camera(&mut self, status: CameraStatus) {
        if self.status.camera != status {
            self.status.camera = status;
            self.publish();
        }
    }

    fn camera_failed(&mut self, message: &str) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        camera.filming = None;
        camera.source.stop();
        if no_encoder_left(message) && !camera.on_processor {
            tracing::info!("the camera is encoded by the processor");
            camera.on_processor = true;
            camera.source.look_at = Instant::now();
            return;
        }
        let why = why_missing(message);
        camera.source.look_at = Instant::now() + camera.source.backoff.min(MAX_BACKOFF);
        camera.source.backoff = (camera.source.backoff * 2).min(MAX_BACKOFF);
        // The preview of the settings may still hold it: nobody is told about the first time.
        if !std::mem::replace(&mut camera.failed, true) {
            return;
        }
        if camera.told.as_ref() != Some(&why) {
            // The message has the name of the camera.
            tracing::warn!(?why, "the camera is not recorded");
            camera.told = Some(why.clone());
            self.emit(EngineEvent::CameraMissing(why.clone()));
        }
        self.show_camera(CameraStatus::Missing(why));
    }

    pub(crate) fn on_camera(&mut self, wake: SecondWake) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        match wake {
            SecondWake::Packet(p) => self.on_camera_packet(p),
            SecondWake::Ended => {
                let Some(running) = &mut camera.source.running else {
                    return;
                };
                running.packets = None;
                if !running.started {
                    return; // the start reports the reason
                }
                let video = camera.source.video.as_ref();
                let message = video.and_then(|v| v.health().last_error);
                self.camera_failed(&message.unwrap_or_default());
            }
            SecondWake::Returned(mut video, result) => {
                let wanted = camera.source.running.is_some();
                if matches!(result, Some(Ok(()))) && !wanted {
                    // Not needed any more since it was asked to start.
                    let back = camera.source.back_tx.clone();
                    tokio::spawn(async move {
                        let _ = video.stop().await;
                        let _ = back.send((video, None)).await;
                    });
                    return;
                }
                camera.source.video = Some(video);
                match result {
                    Some(Ok(())) => {
                        if let Some(running) = &mut camera.source.running {
                            running.started = true;
                        }
                        (camera.told, camera.failed) = (None, false);
                        tracing::info!("the camera is recorded");
                        self.show_camera(CameraStatus::Recording);
                    }
                    Some(Err(e)) if wanted => self.camera_failed(&e.to_string()),
                    _ => {}
                }
            }
        }
    }

    fn on_camera_packet(&mut self, packet: EncodedPacket) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        camera.heard = Instant::now();
        camera.source.seen = camera.source.seen.max(packet.end());
        if let Err(e) = camera.source.buffer.push(packet.clone()) {
            tracing::warn!(error = %e, "buffer of the camera");
        }
        self.film(&packet);
    }

    /// A long recording gets the camera into films of its own while it lasts.
    fn film(&mut self, packet: &EncodedPacket) {
        let (Some(camera), Some(recording)) = (&mut self.camera, &self.recording) else {
            return self.end_film();
        };
        let moments = Arc::clone(&recording.moments);
        let (parts, begun) = {
            let m = moments.lock().unwrap_or_else(PoisonError::into_inner);
            (m.parts.len(), m.parts.last().map(|p| p.at))
        };
        // The game has another file now.
        if packet.keyframe && camera.filming.as_ref().is_some_and(|f| f.parts != parts) {
            camera.filming = None;
        }
        let filmed = std::mem::replace(&mut camera.filmed, packet.end());
        if let Some(filming) = &mut camera.filming {
            if filming.skipping && !packet.keyframe {
                return;
            }
            // Never waits; a slow disk leaves a gap.
            let sent = filming.packets.try_send(packet.clone());
            filming.skipping = matches!(sent, Err(mpsc::error::TrySendError::Full(_)));
            return;
        }
        let Some(begun) = begun else {
            camera.filmed = Duration::ZERO;
            return;
        };
        // From the beginning of the file, as far as the camera was there.
        let Some(run) = camera.runs(begun.max(filmed), Duration::MAX).pop() else {
            return;
        };
        let (packets, rx) = mpsc::channel(QUEUE.max(run.len() + 1));
        for p in run {
            let _ = packets.try_send(p);
        }
        camera.filming = Some(Filming {
            packets,
            parts,
            skipping: false,
        });
        self.spawn_film(moments, rx);
    }

    /// The writer ends its film when nothing can come any more.
    pub(crate) fn end_film(&mut self) {
        if let Some(camera) = &mut self.camera {
            camera.filming = None;
            camera.filmed = Duration::ZERO;
        }
    }

    fn spawn_film(&self, moments: Arc<Mutex<Moments>>, packets: mpsc::Receiver<EncodedPacket>) {
        let (recorder, library) = (Arc::clone(&self.recorder), Arc::clone(&self.library));
        let (begins, ends) = (Arc::clone(&moments), Arc::clone(&moments));
        let made: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let paths = Arc::clone(&made);
        let request = RecordingRequest {
            tracks: Vec::new(),
            options: MuxOptions::default(),
            next_file: Box::new(move |at| {
                let path = library.film_path()?;
                let mut paths = paths.lock().unwrap_or_else(PoisonError::into_inner);
                paths.push(path.clone());
                let mut m = begins.lock().unwrap_or_else(PoisonError::into_inner);
                m.films.push(FilmPart {
                    path: path.clone(),
                    at,
                    end: None,
                });
                Ok(path)
            }),
            finished: Arc::new(move |clip| {
                let mut m = ends.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(film) = m.films.iter_mut().find(|f| f.path == clip.path) {
                    film.end = Some(film.at + clip.duration);
                }
            }),
            bytes: Arc::new(AtomicU64::new(0)),
        };
        tokio::task::spawn_blocking(move || {
            if let Err(e) = recorder.record(request, packets) {
                let why = label::without_names(&e.to_string()).to_string();
                tracing::warn!(error = %why, "a film of the camera is not complete");
            }
            // One that never ended cannot be read.
            let made = made.lock().unwrap_or_else(PoisonError::into_inner);
            let mut m = moments.lock().unwrap_or_else(PoisonError::into_inner);
            m.films
                .retain(|f| f.end.is_some() || !made.contains(&f.path));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::media::TrackId;

    fn picture(ms: u64, keyframe: bool) -> EncodedPacket {
        EncodedPacket {
            track: TrackId::VIDEO,
            codec: Codec::H264,
            pts: Duration::from_millis(ms),
            dts: Duration::from_millis(ms),
            duration: Duration::from_millis(33),
            keyframe,
            data: vec![0].into(),
        }
    }

    #[test]
    fn an_unplugged_camera_makes_two_films() {
        let packets = [0, 33, 66, 5_000, 5_033, 5_066];
        let packets = packets.map(|ms| picture(ms, ms % 5_000 == 0)).to_vec();
        let all = runs(packets.clone(), Duration::ZERO);
        let starts: Vec<_> = all.iter().map(|r| r[0].pts.as_millis()).collect();
        assert_eq!(starts, [0, 5_000]);
        assert_eq!(all[0].len(), 3);
        // What ended before the clip is not in it.
        assert_eq!(runs(packets.clone(), Duration::from_secs(2)).len(), 1);
        assert_eq!(runs(packets[1..3].to_vec(), Duration::ZERO).len(), 0);
        let (a, b) = (Duration::from_millis(5), Duration::from_millis(45));
        assert_eq!(later(a, b), -40);
    }

    #[test]
    fn tells_why_there_is_no_camera() {
        use NoCamera::*;
        for (message, why) in [
            (
                "Could not find video device with name [x] among source devices",
                NotConnected,
            ),
            ("/dev/video0: No such file or directory", NotConnected),
            ("Could not run graph (sometimes caused by", Busy),
            ("/dev/video0: Device or resource busy", Busy),
            ("ffmpeg exited", Failed),
        ] {
            assert_eq!(why_missing(message), why, "{message}");
        }
    }
}
