use crate::{
    Result,
    config::{Blend, Region},
    media::{Clip, Codec, EncodedPacket, MuxOptions, ProcessIdentity},
};
use async_trait::async_trait;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncoderBackend {
    Nvenc,
    Vaapi,
    Amf,
    QuickSync,
    MediaFoundation,
    Software,
}

impl EncoderBackend {
    pub fn is_hardware(self) -> bool {
        !matches!(self, Self::Software)
    }
}

#[derive(Clone, Debug)]
pub struct EncoderCapability {
    pub backend: EncoderBackend,
    pub codecs: Vec<Codec>,
    pub gpu_import: bool,
}

/// Resolve the configured encoder against probed capabilities. Hardware first; the
/// software encoder is used only when chosen explicitly or allowed as a fallback.
pub fn select_encoder(
    choice: crate::config::EncoderChoice,
    codec: Codec,
    allow_software_fallback: bool,
    capabilities: &[EncoderCapability],
) -> Result<EncoderBackend> {
    use crate::config::EncoderChoice as C;
    let supports = |backend: EncoderBackend| {
        capabilities
            .iter()
            .any(|c| c.backend == backend && c.codecs.contains(&codec))
    };
    let wanted = match choice {
        C::AutoHardware => None,
        C::Nvenc => Some(EncoderBackend::Nvenc),
        C::Amf => Some(EncoderBackend::Amf),
        C::Qsv => Some(EncoderBackend::QuickSync),
        C::Vaapi => Some(EncoderBackend::Vaapi),
        C::MediaFoundation => Some(EncoderBackend::MediaFoundation),
        C::Software => Some(EncoderBackend::Software),
    };
    if let Some(backend) = wanted {
        if supports(backend) {
            return Ok(backend);
        }
        if !(allow_software_fallback && supports(EncoderBackend::Software)) {
            return Err(crate::Error::unsupported(format!(
                "{backend:?} encoder for {codec:?} did not pass the runtime probe"
            )));
        }
        return Ok(EncoderBackend::Software);
    }
    const ORDER: [EncoderBackend; 5] = [
        EncoderBackend::Nvenc,
        EncoderBackend::Amf,
        EncoderBackend::QuickSync,
        EncoderBackend::Vaapi,
        EncoderBackend::MediaFoundation,
    ];
    if let Some(backend) = ORDER.into_iter().find(|b| supports(*b)) {
        return Ok(backend);
    }
    if allow_software_fallback && supports(EncoderBackend::Software) {
        return Ok(EncoderBackend::Software);
    }
    Err(crate::Error::unsupported(format!(
        "no hardware {codec:?} encoder passed the runtime probe; \
         set capture.allow_software_fallback = true to use the CPU"
    )))
}

/// Shown when AV1 is chosen and nothing here encodes it. The user interface knows this text.
pub const NO_AV1: &str = "no AV1 encoder works here, recording in H.264";

/// The encoder and the codec to record with. AV1 needs a new graphics card, and the settings may
/// come from another computer: without an encoder for it the recording goes on in H.264.
pub fn select_recording(
    choice: crate::config::EncoderChoice,
    codec: Codec,
    allow_software_fallback: bool,
    capabilities: &[EncoderCapability],
) -> Result<(EncoderBackend, Codec)> {
    let select = |codec| {
        select_encoder(choice, codec, allow_software_fallback, capabilities).map(|b| (b, codec))
    };
    match select(codec) {
        Err(_) if codec == Codec::Av1 => select(Codec::H264),
        other => other,
    }
}

#[derive(Clone, Debug)]
pub struct EncoderConfig {
    pub backend: EncoderBackend,
    pub codec: Codec,
    pub bitrate: u32,
    pub keyframe_interval: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureTarget {
    /// Backend must resolve it to a permitted native source; not a universal window handle.
    Process(ProcessIdentity),
    /// A source that the user picks in a window of the desktop (Wayland).
    PortalSelection {
        /// One window instead of a monitor.
        window: bool,
        /// Only this part of the picture.
        part: Option<Region>,
    },
    /// Monitor index as understood by the backend ("0", "1", ...).
    Display(String),
    /// Backend-specific window selector (Windows: executable name, X11: window id).
    Window(String),
    /// A monitor found by its identity, or a part of it.
    Monitor {
        /// Native handle; 0 where the system has none.
        handle: u64,
        /// Place of the whole monitor on the virtual screen.
        area: Area,
        /// In the pixels of the monitor.
        part: Option<Region>,
    },
    /// Synthetic moving pattern; for diagnostics and headless tests, no capture permission.
    TestPattern,
    /// Another pattern in place of the second picture.
    SecondPattern,
    /// A camera by `Camera::id`, or a pattern in its place for `Camera::PATTERN`.
    Camera(String),
}

/// A connected camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Camera {
    /// The same after a restart and in another order of the cameras.
    pub id: String,
    pub name: String,
}

impl Camera {
    /// Nobody is seen in it: for tests and trials.
    pub const PATTERN: &str = "pattern";
}

/// Cameras for the settings. A camera is open only as long as somebody looks at it.
pub trait Cameras: Send + Sync {
    /// Only looks at what is connected.
    fn list(&self) -> Result<Vec<Camera>>;
    /// Hands small pictures to `show` until it returns false, `stop` is cancelled or the camera
    /// is gone. Blocks all the time.
    fn watch(
        &self,
        id: &str,
        stop: &CancellationToken,
        show: &mut dyn FnMut(Picture) -> bool,
    ) -> Result<()>;
}

/// A connected monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// The same after a restart and in another order of the monitors.
    pub id: String,
    pub handle: u64,
    pub area: Area,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramWindow {
    pub handle: u64,
    /// Only a window that shows pictures has a size.
    pub size: Option<(u16, u16)>,
}

/// Finds what the second picture is taken from. The answers change while the program runs:
/// monitors are unplugged and windows are closed.
pub trait Screens: Send + Sync {
    fn monitors(&self) -> Vec<Monitor>;
    /// The biggest visible window of a program, by its file name.
    fn window_of(&self, program: &str) -> Option<ProgramWindow>;
    /// Identity of the monitor that the window covers from edge to edge.
    fn filled_by(&self, window: u64) -> Option<String>;
    /// Why the second picture cannot be recorded on this system.
    fn unsupported(&self) -> Option<&'static str> {
        None
    }
}

/// A part of the virtual screen in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Where Desktop Duplication of Windows finds a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// Number of the graphics card and of the monitor on it, as DXGI counts them.
    pub adapter: u32,
    pub index: u32,
    /// How far the monitor is turned, clockwise in degrees. The pictures come unturned.
    pub rotation: u32,
    /// As it is seen, so after turning.
    pub width: u32,
    pub height: u32,
}

/// Fit `source` inside the `bound` box keeping aspect ratio; never upscale; even sizes.
pub fn fit_within(source: (u32, u32), bound: (u32, u32)) -> (u32, u32) {
    let (sw, sh) = (f64::from(source.0.max(2)), f64::from(source.1.max(2)));
    if bound.0 == 0 || bound.1 == 0 {
        return (source.0 & !1, source.1 & !1);
    }
    let scale = (f64::from(bound.0) / sw)
        .min(f64::from(bound.1) / sh)
        .min(1.0);
    let even = |v: f64| ((v / 2.0).floor() as u32 * 2).max(2);
    (even(sw * scale), even(sh * scale))
}

/// The widest picture that every encoder of H.264 takes.
const WIDEST: u32 = 4096;

/// The size of a recorded picture. 1080p and the like tell its height, so a source wider than
/// 16:9 gets a wider picture instead of a lower one. Never upscales; even sizes.
pub fn picture_size(source: (u32, u32), chosen: (u32, u32)) -> (u32, u32) {
    let ((sw, sh), (w, h)) = (source, chosen);
    // Any other shape was written into the settings by hand and stays a limit of both.
    let usual = w != 0 && u64::from(w) * 9 == u64::from(h) * 16;
    let wide = (u64::from(h) * u64::from(sw)).div_ceil(u64::from(sh.max(1)));
    let wide = wide.min(u64::from(WIDEST)) as u32;
    fit_within(source, if usual { (w.max(wide), h) } else { chosen })
}

#[derive(Clone, Debug)]
pub struct VideoConfig {
    pub target: CaptureTarget,
    /// See `picture_size`; 0 keeps the native size. Aspect ratio is preserved.
    pub width: u32,
    pub height: u32,
    /// The size that a window has to keep, whatever its shape is now: a file has only one.
    pub canvas: Option<(u32, u32)>,
    pub fps: u32,
    pub encoder: EncoderConfig,
    pub draw_cursor: bool,
    /// Every picture is made of all those that were seen since the previous one.
    pub blend: Blend,
    /// Colours of a monitor in HDR stay; without it they are made fit for others.
    pub hdr: bool,
    /// Two pictures are recorded together: their times come from one clock when they are
    /// taken, and their keyframes come at the same moments.
    pub paired: bool,
    /// The source gives a picture only when something changes, so the encoder must not wait
    /// for the next ones.
    pub sparse: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayConfig {
    pub duration: Duration,
    /// In the memory.
    pub max_bytes: usize,
    /// More may go to files; 0 = nothing does.
    pub max_disk: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplayStats {
    /// Span between the oldest retained keyframe and the newest packet.
    pub buffered: Duration,
    /// In the memory.
    pub bytes: usize,
    /// In files, also those that only a clip being saved still needs.
    pub disk: u64,
    pub packets: usize,
    pub gops: usize,
    /// Packets rejected because they could not start or extend a decodable GOP.
    pub dropped_packets: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CaptureHealth {
    pub running: bool,
    pub frames: u64,
    pub last_error: Option<String>,
    /// Concrete encoder/source description for UI (e.g. "ddagrab → h264_nvenc").
    pub pipeline: String,
    /// Size of the picture of a window, where it is known.
    pub canvas: Option<(u32, u32)>,
    /// Pictures the encoder repeated and left out to keep an even stream.
    pub repeated: u64,
    pub skipped: u64,
}

/// Native frame lifetime, device, fences and thread affinity stay inside the adapter.
/// This contract emits encoded packets, never copies raw GPU frames through Tokio.
#[async_trait]
pub trait VideoCapturer: Send {
    /// Start capture and return once the pipeline is running. Packets flow on
    /// `packets` until `cancel`, `stop` or a backend failure closes the channel.
    async fn start(
        &mut self,
        config: VideoConfig,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn stop(&mut self) -> Result<()>;
    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer;
    fn hardware_encoder(&self) -> &dyn HardwareEncoder;
    fn health(&self) -> CaptureHealth {
        CaptureHealth::default()
    }
}

pub trait HardwareEncoder: Send + Sync {
    /// Probe runtime drivers, device and codec support. No silent software fallback.
    fn capabilities(&self) -> Result<Vec<EncoderCapability>>;
    /// Probe again next time: a driver may be updated or start again meanwhile.
    fn forget(&self) {}
}

#[async_trait]
pub trait FrameGrabber: Send + Sync {
    /// Save one picture of the target in its full size as PNG. Works next to a running
    /// capture and without one. After an error there is no file.
    async fn grab(&self, target: CaptureTarget, cursor: bool, to: &Path) -> Result<()>;
    /// The same as PNG in the memory, to draw on it. It never gets to the disk.
    async fn look(&self, _target: CaptureTarget) -> Result<Vec<u8>> {
        Err(crate::Error::unsupported("a picture of the screen"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Bgrx,
    Rgbx,
    /// BT.709 in the limited range, as recordings have it.
    Nv12,
    /// HDR10: BT.2020 with the PQ curve, 10 bits.
    P010,
}

/// A picture in the main memory without padding.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Grows with every picture of a source; the first one is 1.
    pub number: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Arc<Vec<u8>>,
}

/// Pictures of what the user agreed to share.
pub trait Pictures: Send + Sync {
    /// Wait for a picture newer than number `after`. `None`: nothing changed for that long.
    /// An error: the source is gone.
    fn next(&self, after: u64, patience: Duration) -> Result<Option<Picture>>;
}

/// What the light of a monitor in HDR reaches, in nits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub peak: f32,
    /// Of a whole white picture.
    pub full: f32,
    pub darkest: f32,
    /// Red, green, blue and white: x and y.
    pub colours: [[f32; 2]; 4],
}

/// How the graphics card prepares the pictures before they are recorded.
#[derive(Clone, Debug)]
pub struct Treatment {
    pub target: CaptureTarget,
    /// Bounding box; 0 keeps the native size.
    pub bound: (u32, u32),
    pub fps: u32,
    pub cursor: bool,
    pub blend: Blend,
    /// `P010` only for a monitor in HDR.
    pub format: PixelFormat,
}

/// A graphics card that mixes pictures and changes the colours of HDR by itself.
pub trait Studio: Send + Sync {
    /// The monitor that shows the target is in HDR now.
    fn light(&self, target: &CaptureTarget) -> Option<Light>;
    /// The pictures come as long as somebody holds them.
    fn open(&self, treatment: &Treatment) -> Result<Arc<dyn Pictures>>;
}

/// Which of the remembered consents is meant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharing {
    /// The one of the settings.
    #[default]
    Usual,
    /// For one recording of the screen: the user picks the monitor now.
    Anew,
    /// The monitor picked the last time for such a recording.
    Again,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRequest {
    pub window: bool,
    pub sharing: Sharing,
    pub cursor: bool,
    pub fps: u32,
}

/// The screen is shared as long as somebody holds it.
pub trait ScreenPermit: Send + Sync {
    /// False once the user or the desktop took it back, or the window is gone.
    fn is_alive(&self) -> bool;
}

/// A desktop that asks the user before it shows the screen.
#[async_trait]
pub trait ScreenAccess: Send + Sync {
    /// May wait for the user as long as it takes. Dropping the future takes the question
    /// back. `Error::PermissionDenied`: the user refused.
    async fn ask(&self, request: ScreenRequest) -> Result<Arc<dyn ScreenPermit>>;
}

#[async_trait]
pub trait ReplayBuffer: Send {
    fn configure(&mut self, config: ReplayConfig) -> Result<()>;
    /// Evict whole GOPs within both limits. Audio/video share the same clock.
    fn push(&mut self, packet: EncodedPacket) -> Result<()>;
    /// Copy (cheap `Arc` clones) of a decodable GOP-aligned range ending at the newest
    /// packet. Callers mux the result off the capture path.
    fn snapshot(&self, duration: Duration) -> Result<Vec<EncodedPacket>>;
    /// The video that covers this time, from the last keyframe before it. The caller deals with
    /// the pictures from before `start`.
    fn video_between(&self, start: Duration, end: Duration) -> Vec<EncodedPacket>;
    fn sound_from(&self, start: Duration) -> Vec<EncodedPacket>;
    /// Snapshot a decodable GOP-aligned range; mux off the capture thread.
    async fn save_last(&mut self, duration: Duration, destination: PathBuf) -> Result<Clip>;
    fn clear(&mut self);
    fn stats(&self) -> ReplayStats;
    /// Options applied by `save_last`.
    fn set_mux_options(&mut self, _options: MuxOptions) {}
}
