//! The second picture: another monitor, a program or a part of the screen, recorded next to
//! the game. It has its own FFmpeg, its own buffer and its own problems, and none of them
//! touches the recording of the game.
use crate::{Engine, EngineEvent, journal, policy};
use medalcraft_core::{
    Result,
    config::{Blend, Region, SecondChoice, SecondSource, Settings},
    media::{Codec, EncodedPacket},
    video::{
        CaptureTarget, EncoderConfig, Monitor, ReplayBuffer, ReplayConfig, Screens, VideoCapturer,
        VideoConfig, select_encoder,
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct SecondServices {
    pub video: Box<dyn VideoCapturer>,
    /// Apart from the capturer, which is away while it starts and stops.
    pub buffer: Box<dyn ReplayBuffer>,
    pub screens: Arc<dyn Screens>,
}

/// Why the chosen second picture is not being recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoSecond {
    /// The monitor is not connected.
    Monitor,
    /// The program does not run or has no window.
    Window,
    Minimized,
    /// The region is not on the monitor, whose size changed.
    Region,
    /// The game already fills this monitor, or it is the window of the game.
    SameAsGame,
    Unsupported(String),
    /// The graphics card makes as many recordings as it can already.
    Encoder,
    /// The recording did not start or ended by itself.
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SecondStatus {
    /// Not chosen, or nothing is being recorded.
    #[default]
    Off,
    Starting,
    Recording,
    Missing(NoSecond),
}

/// How often the monitors and windows are looked at.
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2000 });
const FIRST_BACKOFF: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2000 });
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const STABLE: Duration = Duration::from_secs(30);
/// How `Error::PermissionDenied` begins.
const REFUSED: &str = "permission denied";
const PACKET_QUEUE: usize = 1024;
/// Smallest step between two pictures in a file: more than a tick of its clock.
const STEP: Duration = Duration::from_micros(12);

pub(crate) struct Running {
    pub config: VideoConfig,
    cancel: CancellationToken,
    /// `None` after the source ended.
    pub packets: Option<mpsc::Receiver<EncodedPacket>>,
    pub since: Instant,
    /// The capturer is back from its start.
    pub started: bool,
}

pub(crate) type Returned = (Box<dyn VideoCapturer>, Option<Result<()>>);

/// Also carries the camera, see `camera::CameraPart`.
pub(crate) struct Second {
    /// Away while a task starts or stops it.
    pub video: Option<Box<dyn VideoCapturer>>,
    pub buffer: Box<dyn ReplayBuffer>,
    limits: Option<ReplayConfig>,
    pub screens: Arc<dyn Screens>,
    pub running: Option<Running>,
    pub back_tx: mpsc::Sender<Returned>,
    back_rx: mpsc::Receiver<Returned>,
    pub look_at: Instant,
    pub backoff: Duration,
    /// The user did not agree to share this one. Asked again with the next recording.
    refused: Option<SecondChoice>,
    /// The user knows.
    told: Option<NoSecond>,
    /// End of the newest picture.
    pub seen: Duration,
}

pub(crate) enum SecondWake {
    Packet(EncodedPacket),
    /// The source ended.
    Ended,
    Returned(Box<dyn VideoCapturer>, Option<Result<()>>),
}

impl Second {
    pub fn new(services: SecondServices) -> Self {
        let (back_tx, back_rx) = mpsc::channel(4);
        Self {
            video: Some(services.video),
            buffer: services.buffer,
            limits: None,
            screens: services.screens,
            running: None,
            back_tx,
            back_rx,
            look_at: Instant::now(),
            backoff: FIRST_BACKOFF,
            refused: None,
            told: None,
            seen: Duration::ZERO,
        }
    }

    /// `only_more`: nothing that is in the buffer now may go because of it.
    pub fn limit(&mut self, mut limits: ReplayConfig, only_more: bool) -> Result<()> {
        if let Some(old) = self.limits.as_ref().filter(|_| only_more) {
            limits.duration = limits.duration.max(old.duration);
            limits.max_bytes = limits.max_bytes.max(old.max_bytes);
        }
        self.limits = Some(limits.clone());
        self.buffer.configure(limits)
    }

    pub async fn next(&mut self) -> SecondWake {
        let running = &mut self.running;
        tokio::select! {
            Some((video, result)) = self.back_rx.recv() => SecondWake::Returned(video, result),
            p = async {
                match running.as_mut().and_then(|r| r.packets.as_mut()) {
                    Some(packets) => packets.recv().await,
                    None => std::future::pending().await,
                }
            } => p.map_or(SecondWake::Ended, SecondWake::Packet),
        }
    }

    pub fn unsupported(&self) -> Option<&'static str> {
        self.screens.unsupported()
    }

    pub fn is_running(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.started)
    }

    /// The capturer comes back through `next`, so nothing waits for FFmpeg.
    pub fn start(&mut self, config: VideoConfig, parent: &CancellationToken) {
        let Some(mut video) = self.video.take() else {
            return;
        };
        let (tx, packets) = mpsc::channel(PACKET_QUEUE);
        let cancel = parent.child_token();
        self.running = Some(Running {
            config: config.clone(),
            cancel: cancel.clone(),
            packets: Some(packets),
            since: Instant::now(),
            started: false,
        });
        let back = self.back_tx.clone();
        tokio::spawn(async move {
            let result = video.start(config, tx, cancel).await;
            let _ = back.send((video, Some(result))).await;
        });
    }

    pub fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        running.cancel.cancel();
        // One that is just starting ends because of the token and comes back by itself.
        if let Some(mut video) = self.video.take() {
            let back = self.back_tx.clone();
            tokio::spawn(async move {
                if let Err(e) = video.stop().await {
                    tracing::warn!(error = %e, "second picture stop");
                }
                let _ = back.send((video, None)).await;
            });
        }
    }

    /// Waits for FFmpeg, at the end of the engine.
    pub async fn stop_for_good(&mut self) {
        self.stop();
        if self.video.is_none() {
            let back = self.back_rx.recv();
            if let Ok(Some((mut video, _))) =
                tokio::time::timeout(Duration::from_secs(12), back).await
            {
                let _ = video.stop().await;
            }
        }
    }

    /// The second picture for a file from `start` to `end`; empty when there is none.
    pub fn pictures(&self, start: Duration, end: Duration) -> Vec<EncodedPacket> {
        // What ended before the clip began is not in it. A picture that does not change is.
        if !self.is_running() && self.seen <= start {
            return Vec::new();
        }
        fit(self.buffer.video_between(start, end), start, end)
    }
}

/// Makes the pictures last exactly from `start` to `end`. The first of them have to be decoded
/// although they are older than `start`, so they pass in no time; a first one that came later
/// is shown from the beginning, and the last one until the end.
pub(crate) fn fit(
    mut packets: Vec<EncodedPacket>,
    start: Duration,
    end: Duration,
) -> Vec<EncodedPacket> {
    let Some(first) = packets.iter().position(|p| p.keyframe) else {
        return Vec::new();
    };
    packets.drain(..first);
    let mut at = start;
    for (i, p) in packets.iter_mut().enumerate() {
        if i > 0 {
            at = p.pts.max(at + STEP);
        }
        (p.pts, p.dts) = (at, at);
    }
    // The steps of a long run of old pictures may reach the end of a very short clip.
    let end = end.max(at + STEP);
    let next: Vec<Duration> = packets.iter().skip(1).map(|p| p.pts).chain([end]).collect();
    for (p, next) in packets.iter_mut().zip(next) {
        p.duration = next.saturating_sub(p.pts);
    }
    packets
}

/// What is to be recorded now. `game` is the source of the first picture.
fn find(
    choice: &SecondChoice,
    game: &CaptureTarget,
    screens: &dyn Screens,
) -> std::result::Result<CaptureTarget, NoSecond> {
    // Tests and trials must never see the real screen.
    if *game == CaptureTarget::TestPattern {
        return Ok(CaptureTarget::SecondPattern);
    }
    let own_window = policy::window_handle(game);
    if choice.source == SecondSource::Window {
        let window = screens.window_of(&choice.program).ok_or(NoSecond::Window)?;
        if own_window == Some(window.handle) {
            return Err(NoSecond::SameAsGame);
        }
        let (w, h) = window.size.ok_or(NoSecond::Minimized)?;
        return Ok(CaptureTarget::Window(format!(
            "id:{}:{w}x{h}",
            window.handle
        )));
    }
    let monitors = screens.monitors();
    let part = (choice.source == SecondSource::Region).then_some(choice.region);
    let target = on_monitor(&monitors, &choice.monitor, part)?;
    let CaptureTarget::Monitor { handle, area, part } = target else {
        return Ok(target);
    };
    let size = (area.width, area.height);
    let whole = part.is_none_or(|p| (p.width, p.height) == (size.0 & !1, size.1 & !1));
    let game_fills_it = || match game {
        CaptureTarget::Display(index) => {
            let shown = index.parse().ok().and_then(|i: usize| monitors.get(i));
            shown.is_some_and(|m| (m.handle, m.area) == (handle, area))
        }
        CaptureTarget::Monitor {
            area: shown, part, ..
        } => part.is_none() && *shown == area,
        _ => own_window.is_some_and(|w| {
            let filled = screens.filled_by(w);
            filled.is_some_and(|id| {
                let mut all = monitors.iter();
                all.any(|m| m.id == id && (m.handle, m.area) == (handle, area))
            })
        }),
    };
    if whole && game_fills_it() {
        return Err(NoSecond::SameAsGame);
    }
    Ok(CaptureTarget::Monitor { handle, area, part })
}

/// A connected monitor or the part of it that is on it now.
pub(crate) fn on_monitor(
    monitors: &[Monitor],
    id: &str,
    part: Option<Region>,
) -> std::result::Result<CaptureTarget, NoSecond> {
    let monitor = same_monitor(monitors, id).ok_or(NoSecond::Monitor)?;
    let size = (monitor.area.width, monitor.area.height);
    let part = match part {
        Some(part) => Some(part.within(size).ok_or(NoSecond::Region)?),
        None => None,
    };
    Ok(CaptureTarget::Monitor {
        handle: monitor.handle,
        area: monitor.area,
        part,
    })
}

/// The chosen monitor. In another socket its identity ends differently; it is still found when
/// there is only one of its model.
pub fn same_monitor<'a>(monitors: &'a [Monitor], id: &str) -> Option<&'a Monitor> {
    if let Some(exact) = monitors.iter().find(|m| m.id == id) {
        return Some(exact);
    }
    let model = |id: &str| id.split_once('#').map(|(model, _)| model.to_owned());
    let wanted = model(id)?;
    let mut alike = monitors
        .iter()
        .filter(|m| model(&m.id).as_ref() == Some(&wanted));
    alike.next().filter(|_| alike.next().is_none())
}

fn config(settings: &Settings, target: CaptureTarget) -> VideoConfig {
    let s = &settings.second;
    VideoConfig {
        canvas: None,
        sparse: target != CaptureTarget::SecondPattern,
        target,
        width: s.width,
        height: s.height,
        fps: s.fps,
        encoder: EncoderConfig {
            // Replaced when it is known what works here.
            backend: medalcraft_core::video::EncoderBackend::Software,
            codec: Codec::H264,
            bitrate: s.bitrate,
            keyframe_interval: Duration::from_secs(u64::from(
                settings.capture.keyframe_interval_seconds,
            )),
        },
        draw_cursor: settings.capture.draw_cursor,
        // Its pictures come only when something changes.
        blend: Blend::Off,
        hdr: false,
        paired: true,
    }
}

fn same_config(a: &VideoConfig, b: &VideoConfig) -> bool {
    let key = |c: &VideoConfig| {
        (
            (c.width, c.height, c.fps),
            (c.encoder.bitrate, c.encoder.keyframe_interval),
            c.draw_cursor,
        )
    };
    key(a) == key(b)
}

impl Engine {
    /// The recording of the game has to keep the common time.
    pub(crate) fn is_paired(&self) -> bool {
        self.settings.second.is_used()
            && self
                .second
                .as_ref()
                .is_some_and(|s| s.unsupported().is_none())
    }

    /// Follows the settings, the game, the monitors and the windows.
    pub(crate) fn watch_second(&mut self) {
        if self.second.is_none() {
            return;
        }
        let choice = {
            let file = self.current_game().map(|g| g.file.as_str());
            self.settings.second.choice_for(file).clone()
        };
        let Some(session) = self
            .session
            .as_ref()
            .filter(|_| choice.source != SecondSource::Off && self.only_screen.is_none())
        else {
            return self.stop_second();
        };
        let (game, parent) = (session.video.target.clone(), session.cancel.clone());
        let paired = session.video.paired;
        let resize_waits = self.recording.is_some();
        let Some(second) = &mut self.second else {
            return;
        };
        if second.look_at > Instant::now() {
            return;
        }
        if second.refused.as_ref() == Some(&choice) {
            // A closed window ends the sharing too, and it may be opened again.
            let closed = choice.source == SecondSource::Window
                && second.screens.window_of(&choice.program).is_none();
            if !closed {
                second.look_at = Instant::now() + LOOK_EVERY;
                return;
            }
        }
        second.refused = None;
        second.look_at = Instant::now() + LOOK_EVERY;
        if let Some(why) = second
            .unsupported()
            .or((!paired).then_some("the game is recorded through the desktop"))
        {
            return self.no_second(NoSecond::Unsupported(why.into()));
        }
        let target = match find(&choice, &game, &*second.screens) {
            Ok(target) => target,
            Err(why) => return self.no_second(why),
        };
        let mut wanted = config(&self.settings, target);
        if let Some(running) = &second.running {
            let old = &running.config;
            let same_window = policy::same_window(&old.target, &wanted.target);
            let same = old.target == wanted.target || (same_window && resize_waits);
            if same && same_config(old, &wanted) {
                if running.since.elapsed() > STABLE {
                    second.backoff = FIRST_BACKOFF;
                }
                return;
            }
            if old.target != wanted.target && !same_window {
                // Another picture must not end up in the same clip.
                second.buffer.clear();
            }
            second.stop();
        }
        if second.video.is_none() {
            // Still ending. Looks again at the next tick.
            second.look_at = Instant::now();
            return;
        }
        let backend = self.encoder_capabilities().and_then(|caps| {
            let c = &self.settings.capture;
            select_encoder(c.encoder, Codec::H264, c.allow_software_fallback, &caps)
        });
        wanted.encoder.backend = match backend {
            Ok(backend) => backend,
            Err(e) => return self.no_second(NoSecond::Failed(e.to_string())),
        };
        let (_, replay) = policy::buffers(&self.settings, self.room());
        tracing::info!(source = %journal::target(&wanted.target), "second picture starts");
        if let Some(second) = &mut self.second {
            if let Err(e) = second.limit(replay, false) {
                tracing::warn!(error = %e, "second buffer");
            }
            second.start(wanted, &parent);
        }
        self.show_second(SecondStatus::Starting);
    }

    /// With the session, or when the user does not want it any more.
    pub(crate) fn stop_second(&mut self) {
        if let Some(second) = &mut self.second {
            second.stop();
            second.refused = None;
            second.told = None;
            second.backoff = FIRST_BACKOFF;
            second.look_at = Instant::now();
        }
        self.show_second(SecondStatus::Off);
    }

    fn show_second(&mut self, status: SecondStatus) {
        if self.status.second != status {
            self.status.second = status;
            self.publish();
        }
    }

    fn no_second(&mut self, why: NoSecond) {
        let Some(second) = &mut self.second else {
            return;
        };
        second.stop();
        if second.told.as_ref() != Some(&why) {
            let what = journal::no_second(&why);
            tracing::warn!("second picture: {what}");
            second.told = Some(why.clone());
            self.emit(EngineEvent::SecondMissing(why.clone()));
        }
        self.show_second(SecondStatus::Missing(why));
    }

    fn second_failed(&mut self, message: String) {
        let refused = message.starts_with(REFUSED).then(|| {
            let file = self.current_game().map(|g| g.file.as_str());
            self.settings.second.choice_for(file).clone()
        });
        if let Some(second) = &mut self.second {
            second.refused = refused;
            second.look_at = Instant::now() + second.backoff;
            second.backoff = (second.backoff * 2).min(MAX_BACKOFF);
        }
        self.no_second(if no_encoder_left(&message) {
            NoSecond::Encoder
        } else {
            NoSecond::Failed(message)
        });
    }

    pub(crate) fn on_second(&mut self, wake: SecondWake) {
        match wake {
            SecondWake::Packet(p) => self.on_second_packet(p),
            SecondWake::Ended => self.on_second_end(),
            SecondWake::Returned(mut video, result) => {
                let Some(second) = &mut self.second else {
                    return;
                };
                let wanted = second.running.is_some();
                let started = matches!(result, Some(Ok(())));
                if started && !wanted {
                    // Not needed any more since it was asked to start.
                    let back = second.back_tx.clone();
                    tokio::spawn(async move {
                        let _ = video.stop().await;
                        let _ = back.send((video, None)).await;
                    });
                    return;
                }
                let pipeline = video.health().pipeline;
                second.video = Some(video);
                match result {
                    Some(Ok(())) => {
                        if let Some(r) = &mut second.running {
                            r.started = true;
                        }
                        second.told = None;
                        tracing::info!(%pipeline, "second picture recorded");
                        self.show_second(SecondStatus::Recording);
                    }
                    Some(Err(e)) if wanted => self.second_failed(e.to_string()),
                    _ => {}
                }
            }
        }
    }

    /// The window was closed, the monitor unplugged or FFmpeg failed. What it was is seen at
    /// the next look, which is now.
    fn on_second_end(&mut self) {
        let Some(second) = &mut self.second else {
            return;
        };
        let Some(running) = &mut second.running else {
            return;
        };
        running.packets = None;
        if !running.started {
            return; // the start reports the reason
        }
        let message = second
            .video
            .as_ref()
            .and_then(|v| v.health().last_error)
            .unwrap_or_else(|| "the picture ended".into());
        tracing::info!(%message, "the second picture ended");
        let quick = running.since.elapsed() < STABLE;
        second.stop();
        if message.starts_with(REFUSED) {
            return self.second_failed(message);
        }
        if quick {
            second.look_at = Instant::now() + second.backoff;
            second.backoff = (second.backoff * 2).min(MAX_BACKOFF);
        } else {
            second.look_at = Instant::now();
        }
        self.show_second(SecondStatus::Starting);
    }

    fn on_second_packet(&mut self, packet: EncodedPacket) {
        if let Some(second) = &mut self.second {
            second.seen = second.seen.max(packet.end());
            if let Err(e) = second.buffer.push(packet.clone()) {
                tracing::warn!(error = %e, "second buffer push failed");
            }
        }
        self.record_second(&packet);
        self.finish_tails(false);
    }
}

/// What NVENC says when it has no free session.
pub(crate) fn no_encoder_left(message: &str) -> bool {
    message
        .to_lowercase()
        .contains("openencodesessionex failed")
}
