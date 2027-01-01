//! Video capture through an FFmpeg child process.
//!
//! FFmpeg owns the native source (Desktop Duplication / Windows Graphics Capture /
//! X11) and the encoder, so GPU surfaces go straight from capture to NVENC/AMF without
//! a CPU copy. The child writes MPEG-TS to a pipe; a dedicated reader thread demuxes it,
//! maps timestamps onto the session clock and forwards packets on a bounded channel.
use crate::{
    camera,
    encoder::{FfmpegEncoderProbe, VAAPI_DEVICE, encoder_name, software_av1},
    ffmpeg::{Ffmpeg, StderrTail, escape_filter_value, exact_regex},
    host::HostOs,
    replay::GopReplayBuffer,
    ts::{self, TimestampUnwrapper, demux::TsDemuxer},
};
use async_trait::async_trait;
pub use medalcraft_core::video::{fit_within, picture_size};
use medalcraft_core::{
    Error, Result,
    clock::{OffsetEstimator, SessionClock},
    config::{Blend, Region, USUAL_FPS},
    media::{Codec, EncodedPacket, TrackId},
    video::{
        Area, CaptureHealth, CaptureTarget, EncoderBackend, HardwareEncoder, Light, Output,
        Picture, Pictures, PixelFormat, ReplayBuffer, Studio, Treatment, VideoCapturer,
        VideoConfig,
    },
};
use std::{
    io::{Read, Write},
    process::{Child, ChildStdin, Stdio},
    sync::{Arc, Mutex, atomic::Ordering},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// Finds a display index on the virtual screen.
pub type DisplayResolver = Arc<dyn Fn(&str) -> Option<Area> + Send + Sync>;

/// The monitor to take with Desktop Duplication, where Windows Graphics Capture would draw a
/// yellow border around it. `None` leaves the choice of the source as it is.
pub type OutputResolver = Arc<dyn Fn(&CaptureTarget) -> Option<Output> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Frames {
    /// D3D11 textures (ddagrab / gfxcapture).
    D3d11,
    Cpu,
}

pub(crate) fn graph_input(graph: String) -> Vec<String> {
    vec!["-f".into(), "lavfi".into(), "-i".into(), graph]
}

/// Scales pictures that did not come from the graphics card. A window may change its size
/// on the way, so it gets a canvas that stays the same, like from Windows Graphics Capture.
fn fit_filter((w, h): (u32, u32), window: bool) -> String {
    match (w, window) {
        // Encoders take even sizes only.
        (0, _) => "crop=trunc(iw/2)*2:trunc(ih/2)*2".into(),
        (_, true) => format!(
            "scale=w={w}:h={h}:force_original_aspect_ratio=decrease:force_divisible_by=2,\
             pad={w}:{h}:-1:-1"
        ),
        (_, false) => format!(
            "scale=w='min({w},iw)':h='min({h},ih)':force_original_aspect_ratio=decrease:\
             force_divisible_by=2"
        ),
    }
}

/// The size of the picture of a window in its own shape, where the size of the window is known.
fn canvas(
    target: &CaptureTarget,
    chosen: (u32, u32),
    first: Option<&Picture>,
) -> Option<(u32, u32)> {
    let size = match target {
        CaptureTarget::PortalSelection { window: true, .. } => (first?.width, first?.height),
        CaptureTarget::Window(_) if first.is_some() => (first?.width, first?.height),
        CaptureTarget::Window(id) => {
            let (w, h) = id.strip_prefix("id:")?.split_once(':')?.1.split_once('x')?;
            (w.parse().ok()?, h.parse().ok()?)
        }
        _ => return None,
    };
    Some(picture_size(size, chosen))
}

/// Pictures of a window that did not come from the graphics card. `own` is its shape, `kept`
/// the size that has to stay although the window has another one now.
fn window_filter(chosen: (u32, u32), own: Option<(u32, u32)>, kept: Option<(u32, u32)>) -> String {
    match (kept, own) {
        (Some(kept), own) if own != Some(kept) => fit_filter(kept, true),
        // Exactly this size: fitting it in once more may leave a black line at the edge.
        (_, Some((w, h))) if chosen.0 != 0 => format!("scale=w={w}:h={h},setsar=1"),
        _ => fit_filter(chosen, true),
    }
}

/// Cuts a part out of pictures of this size.
pub(crate) fn cut(part: Region, size: (u32, u32)) -> Result<String> {
    let r = part
        .within(size)
        .ok_or_else(|| Error::unsupported("the part is outside the screen"))?;
    // Without `exact` the place would be rounded to the grid of a picture with fewer colours.
    Ok(format!(
        "crop={}:{}:{}:{}:exact=1",
        r.width, r.height, r.x, r.y
    ))
}

/// Pictures of this size on the standard input.
pub(crate) fn raw_input(picture: &Picture, live: bool) -> Vec<String> {
    let format = match picture.format {
        PixelFormat::Bgrx => "bgr0",
        PixelFormat::Rgbx => "rgb0",
        PixelFormat::Nv12 => "nv12",
        PixelFormat::P010 => "p010le",
    };
    let size = format!("{}x{}", picture.width, picture.height);
    let mut args = ["-f", "rawvideo", "-pixel_format", format, "-video_size"]
        .map(String::from)
        .to_vec();
    args.push(size);
    if live {
        // Without the probe: it would hold back the first pictures.
        args.extend(
            [
                "-framerate",
                "1000",
                "-use_wallclock_as_timestamps",
                "1",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
            ]
            .map(String::from),
        );
    }
    args.extend(["-i", "pipe:0"].map(String::from));
    args
}

struct Source {
    args: Vec<String>,
    frames: Frames,
    label: String,
    /// CPU-side scaling filter, if the source cannot scale itself.
    scale_filter: Option<String>,
}

/// A monitor through Desktop Duplication, which draws no border. With `cpu` the pictures pass
/// through the main memory: they can be scaled and turned there and fit every encoder. `None`
/// when only that way is left.
fn duplication(
    target: &CaptureTarget,
    out: &Output,
    bound: (u32, u32),
    fps: u32,
    draw_cursor: bool,
    cpu: bool,
) -> Option<Source> {
    let whole = Region {
        x: 0,
        y: 0,
        width: out.width & !1,
        height: out.height & !1,
    };
    let part = match target {
        CaptureTarget::Monitor { part, .. } => part.unwrap_or(whole),
        _ => whole,
    };
    let size = (part.width, part.height);
    let fitted = picture_size(size, bound);
    let turned = out.rotation != 0;
    if !cpu && (out.adapter != 0 || turned || fitted != size) {
        return None;
    }
    let (index, cursor) = (out.index, u8::from(draw_cursor));
    let mut graph = format!("ddagrab=output_idx={index}:framerate={fps}:draw_mouse={cursor}");
    if !turned && size != (out.width, out.height) {
        let (w, h) = size;
        graph.push_str(&format!(
            ":video_size={w}x{h}:offset_x={}:offset_y={}",
            part.x, part.y
        ));
    }
    if !cpu {
        return Some(Source {
            args: graph_input(graph),
            frames: Frames::D3d11,
            label: "ddagrab".into(),
            scale_filter: None,
        });
    }
    graph.push_str(",hwdownload,format=bgra");
    if turned {
        graph.push_str(match out.rotation {
            90 => ",transpose=clock",
            180 => ",hflip,vflip",
            _ => ",transpose=cclock",
        });
        if size != (out.width, out.height) {
            let (w, h) = size;
            graph.push_str(&format!(",crop={w}:{h}:{}:{}:exact=1", part.x, part.y));
        }
    }
    if fitted != size {
        let (w, h) = fitted;
        graph.push_str(&format!(",scale={w}:{h}:flags=bilinear"));
    }
    let args = match out.adapter {
        0 => graph_input(graph),
        // Only a graph of FFmpeg itself takes another graphics card than the first one.
        n => {
            let card = format!("d3d11va=card:{n}");
            let device = ["-init_hw_device", &card, "-filter_hw_device", "card"];
            let graph = ["-filter_complex", &graph];
            device.into_iter().chain(graph).map(String::from).collect()
        }
    };
    Some(Source {
        args,
        frames: Frames::Cpu,
        label: "ddagrab(copied)".into(),
        scale_filter: None,
    })
}

/// Puts the arguments of the source before the rest. A picture that comes out of a graph
/// takes no filters of its own, so they go to the end of that graph.
fn after_source(args: &mut Vec<String>, source: Vec<String>, mut rest: Vec<String>) {
    let complex = source.iter().any(|a| a == "-filter_complex");
    args.extend(source);
    if complex
        && let Some(at) = rest.iter().position(|a| a == "-vf")
        && let Some(graph) = args.last_mut()
    {
        let filters = rest.drain(at..at + 2).nth(1).unwrap_or_default();
        graph.push(',');
        graph.push_str(&filters);
    }
    args.extend(rest);
}

/// The time of the computer in the corner of the test pictures, in milliseconds: 16 squares
/// in a row, the lowest bit first. Shows how far apart two recordings are. In the Gray code a
/// picture taken between two values shows one of them.
pub(crate) fn drawn_clock() -> String {
    let mut filters = vec!["drawbox=x=0:y=0:w=iw/2:h=iw/32:color=black:t=fill".to_owned()];
    filters.extend((0..CLOCK_BITS).map(|k| {
        let (shift, period) = (1u64 << k, 1u64 << (k + 1));
        // Whole numbers of this size need care: the milliseconds since 1970 have 41 bits.
        format!(
            "drawbox=x=iw/32*{k}:y=0:w=iw/32:h=iw/32:color=white:t=fill:\
             enable='mod(floor((floor(time(0)*1000)+{shift})/{period}),2)'"
        )
    }));
    filters.join(",")
}

/// Bits of the clock in the test pictures: it starts again after about 65 seconds.
pub const CLOCK_BITS: u32 = 16;

/// Threads for a million pixels in every second, see `cost` in the studio.
const COPY_COST: f64 = 0.0016;
const MIX_COST: f64 = 0.0024;
/// Pictures in a second that a screen can still be copied to the main memory.
const MOST_COPIES: u32 = 240;

/// How many threads of the processor mixing takes, measured on a computer from 2021: the
/// graphics card mixes on Windows, and only the finished pictures are copied.
pub fn blend_load((width, height): (u32, u32), fps: u32) -> f64 {
    let pixels = f64::from(width) * f64::from(height) * 1e-6;
    let fps = f64::from(fps);
    if cfg!(windows) {
        return pixels * fps * COPY_COST;
    }
    let copies = fps * f64::from(samples(Blend::Strong, fps as u32).0);
    pixels * copies * MIX_COST
}

/// Whether FFmpeg has to mix the pictures of this source; see `Studio` for Windows.
fn mixes(target: &CaptureTarget, os: HostOs) -> bool {
    match target {
        CaptureTarget::TestPattern => true,
        CaptureTarget::Display(_) | CaptureTarget::Window(_) => os == HostOs::Linux,
        _ => false,
    }
}

/// How many times faster the source is taken, and how many of these pictures make one.
fn samples(blend: Blend, fps: u32) -> (u32, u32) {
    let faster = (MOST_COPIES / fps.max(1)).min(4);
    if !blend.is_on() || faster < 2 {
        return (1, 1);
    }
    let mixed = (f64::from(faster) * blend.shutter()).round() as u32;
    (faster, mixed.max(2))
}

fn mixed((faster, mixed): (u32, u32), fps: u32) -> Option<String> {
    (faster > 1).then(|| format!("format=yuv420p,tmix=frames={mixed},fps={fps}"))
}

/// Pictures of the studio come at even times, but reach FFmpeg a little sooner or later. They
/// go to the nearest place of the clip after the previous one, unless they are really late.
/// `fps` fills the places without a picture: there the screen stood still.
fn even(fps: u32) -> String {
    format!(
        "settb=1/90000,setpts='if(N,if(lt(abs(T*{fps}-ld(0)-1),0.9),st(0,ld(0)+1),\
         st(0,max(ld(0)+1,round(T*{fps})))),st(0,round(T*{fps})))/{fps}/TB',fps={fps}"
    )
}

/// Colours of the pictures of the studio, which the encoder writes into the stream.
fn colours(hdr: bool) -> &'static str {
    if hdr {
        "setparams=range=tv:color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc"
    } else {
        "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
    }
}

/// Whether this encoder writes HDR10.
pub fn keeps_hdr(backend: EncoderBackend, codec: Codec) -> bool {
    backend == EncoderBackend::Nvenc && codec != Codec::H264
}

#[allow(clippy::too_many_arguments)]
fn build_source(
    target: &CaptureTarget,
    bound: (u32, u32),
    fps: u32,
    draw_cursor: bool,
    blend: Blend,
    paired: bool,
    os: HostOs,
    display: Option<Area>,
    first: Option<&Picture>,
    kept: Option<(u32, u32)>,
) -> Result<Source> {
    let own = canvas(target, bound, first);
    let cursor = u8::from(draw_cursor);
    // FFmpeg mixes pictures only on the processor.
    let samples = if mixes(target, os) {
        samples(blend, fps)
    } else {
        (1, 1)
    };
    let (clip_fps, fps) = (fps, fps * samples.0);
    match (target, os) {
        (CaptureTarget::TestPattern | CaptureTarget::SecondPattern, _) => {
            let (w, h) = if bound.0 == 0 { (1280, 720) } else { bound };
            let name = match target {
                CaptureTarget::SecondPattern => "testsrc",
                _ => "testsrc2",
            };
            let mut graph = format!("{name}=size={w}x{h}:rate={fps}");
            let mut args = Vec::new();
            if paired {
                // `-re` hands out half a second at once in the beginning, and the time when a
                // picture is taken matters here.
                graph.push_str(&format!(",realtime,{}", drawn_clock()));
            } else {
                // `-re` paces the synthetic source like a live capture device.
                args.push("-re".to_string());
            }
            args.extend(graph_input(graph));
            Ok(Source {
                args,
                frames: Frames::Cpu,
                label: name.into(),
                scale_filter: mixed(samples, clip_fps),
            })
        }
        (CaptureTarget::Monitor { handle, area, part }, HostOs::Windows) => {
            let whole = Region {
                x: 0,
                y: 0,
                width: area.width,
                height: area.height,
            };
            let part = part.unwrap_or(whole);
            let (w, h) = picture_size((part.width, part.height), bound);
            let right = area.width.saturating_sub(part.x + part.width);
            let bottom = area.height.saturating_sub(part.y + part.height);
            Ok(Source {
                args: graph_input(format!(
                    "gfxcapture=hmonitor={handle}:max_framerate={fps}:capture_cursor={cursor}\
                     :crop_left={}:crop_top={}:crop_right={right}:crop_bottom={bottom}\
                     :width={w}:height={h}:resize_mode=scale_aspect",
                    part.x, part.y
                )),
                frames: Frames::D3d11,
                label: "gfxcapture(monitor)".into(),
                scale_filter: None,
            })
        }
        (CaptureTarget::Display(index), HostOs::Windows) => {
            let index: u32 = index
                .parse()
                .map_err(|_| Error::config(format!("display index \"{index}\"")))?;
            let scaled = match display.map(|d| (d.width, d.height)) {
                Some(size) if bound.0 != 0 => {
                    let fitted = picture_size(size, bound);
                    (fitted != (size.0 & !1, size.1 & !1)).then_some(fitted)
                }
                None if bound.0 != 0 => Some(bound),
                _ => None,
            };
            Ok(match scaled {
                None => Source {
                    args: graph_input(format!(
                        "ddagrab=output_idx={index}:framerate={fps}:draw_mouse={cursor}"
                    )),
                    frames: Frames::D3d11,
                    label: "ddagrab".into(),
                    scale_filter: None,
                },
                Some((w, h)) => Source {
                    args: graph_input(format!(
                        "gfxcapture=monitor_idx={index}:max_framerate={fps}:capture_cursor={cursor}\
                         :width={w}:height={h}:resize_mode=scale_aspect"
                    )),
                    frames: Frames::D3d11,
                    label: "gfxcapture(monitor)".into(),
                    scale_filter: None,
                },
            })
        }
        (CaptureTarget::Window(selector), HostOs::Windows) => {
            let mut bound = bound;
            let matcher = if let Some(id) = selector.strip_prefix("id:") {
                let (hwnd, size) = id.split_once(':').unwrap_or((id, ""));
                // The picture of another shape would lie in the corner of a black one.
                let size = size.split_once('x');
                let size = size.and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                if let Some(size) = size.filter(|_| bound.0 != 0) {
                    bound = picture_size(size, bound);
                }
                let hwnd = parse_handle(hwnd)?;
                format!("hwnd={hwnd}")
            } else {
                format!("window_exe={}", escape_filter_value(&exact_regex(selector)))
            };
            let mut graph =
                format!("gfxcapture={matcher}:max_framerate={fps}:capture_cursor={cursor}");
            if bound.0 != 0 {
                graph.push_str(&format!(
                    ":width={}:height={}:resize_mode=scale_aspect",
                    bound.0, bound.1
                ));
            }
            Ok(Source {
                args: graph_input(graph),
                frames: Frames::D3d11,
                label: "gfxcapture(window)".into(),
                scale_filter: None,
            })
        }
        (
            CaptureTarget::Display(_) | CaptureTarget::Window(_) | CaptureTarget::Monitor { .. },
            HostOs::Linux,
        ) => {
            let placed = match target {
                CaptureTarget::Monitor { area, part, .. } => Some(part.map_or(*area, |p| Area {
                    x: area.x + p.x as i32,
                    y: area.y + p.y as i32,
                    width: p.width,
                    height: p.height,
                })),
                _ => None,
            };
            let mut args: Vec<String> = vec![
                "-f".into(),
                "x11grab".into(),
                "-framerate".into(),
                fps.to_string(),
                "-draw_mouse".into(),
                cursor.to_string(),
            ];
            if let CaptureTarget::Window(id) = target {
                let id = id.strip_prefix("id:").unwrap_or(id);
                let id = id.split_once(':').map_or(id, |(id, _size)| id);
                args.extend(["-window_id".into(), parse_handle(id)?.to_string()]);
            } else if let Some(d) = placed.or(display) {
                // Without it all the monitors make one picture.
                args.extend(["-video_size".into(), format!("{}x{}", d.width, d.height)]);
                args.extend(["-grab_x".into(), d.x.to_string()]);
                args.extend(["-grab_y".into(), d.y.to_string()]);
            }
            // An empty name means the display of the session.
            args.extend(["-i".into(), String::new()]);
            let window = matches!(target, CaptureTarget::Window(_));
            let fitted = Some(match placed.or(display) {
                _ if window => window_filter(bound, own, kept),
                Some(d) if bound.0 != 0 => {
                    fit_filter(picture_size((d.width, d.height), bound), false)
                }
                _ => fit_filter(bound, false),
            });
            let mixed = fitted.iter().cloned().chain(mixed(samples, clip_fps));
            let scale_filter = Some(mixed.collect::<Vec<_>>().join(","));
            Ok(Source {
                args,
                frames: Frames::Cpu,
                label: "x11grab".into(),
                scale_filter,
            })
        }
        (
            CaptureTarget::Display(_) | CaptureTarget::Window(_) | CaptureTarget::Monitor { .. },
            HostOs::Wayland,
        ) => {
            let first =
                first.ok_or_else(|| Error::unsupported("recording the screen under Wayland"))?;
            let mut filter = format!("fps={fps},");
            let mut seen = (first.width, first.height);
            if let CaptureTarget::Monitor {
                part: Some(part), ..
            } = target
            {
                let r = part
                    .within((first.width, first.height))
                    .ok_or_else(|| Error::unsupported("the part is outside the monitor"))?;
                filter.push_str(&format!("crop={}:{}:{}:{},", r.width, r.height, r.x, r.y));
                seen = (r.width, r.height);
            }
            let window = matches!(target, CaptureTarget::Window(_));
            let fitted = match window {
                true => window_filter(bound, own, kept),
                false if bound.0 != 0 => fit_filter(picture_size(seen, bound), false),
                false => fit_filter(bound, false),
            };
            Ok(Source {
                args: raw_input(first, true),
                frames: Frames::Cpu,
                label: "portal".into(),
                scale_filter: Some(filter + &fitted),
            })
        }
        (CaptureTarget::Camera(id), _) => {
            let mut ways = camera::inputs(id, bound, fps, os)?;
            Ok(camera_source(ways.remove(0), bound))
        }
        (CaptureTarget::Process(_), _) => Err(Error::unsupported(
            "resolve the process to a window selector before starting capture",
        )),
        (CaptureTarget::PortalSelection { window, part }, _) => {
            let first = first.ok_or(Error::InvalidState("no picture from the portal"))?;
            let seen = part.map_or((first.width, first.height), |p| (p.width, p.height));
            let fitted = match window {
                true => window_filter(bound, own, kept),
                false if bound.0 != 0 => fit_filter(picture_size(seen, bound), false),
                false => fit_filter(bound, false),
            };
            let cut = match part {
                Some(part) => cut(*part, (first.width, first.height))? + ",",
                None => String::new(),
            };
            // The timestamps are the time of arrival in milliseconds; `fps` makes an even
            // stream of them and repeats the last picture when nothing changes.
            Ok(Source {
                args: raw_input(first, true),
                frames: Frames::Cpu,
                label: "portal".into(),
                scale_filter: Some(format!("fps={fps},{cut}{fitted}")),
            })
        }
        (_, HostOs::Other) => Err(Error::unsupported("screen capture on this OS")),
    }
}

fn camera_source(args: Vec<String>, bound: (u32, u32)) -> Source {
    Source {
        args,
        frames: Frames::Cpu,
        label: "camera".into(),
        scale_filter: Some(fit_filter(bound, false)),
    }
}

fn parse_handle(text: &str) -> Result<u64> {
    let t = text.trim();
    let parsed = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => t.parse(),
    };
    parsed.map_err(|_| Error::config(format!("invalid window handle \"{text}\"")))
}

/// Gives every picture its time on the session clock while it is being taken. Otherwise the
/// time comes from the arrival of the packets, which adds the delay of the encoder, and that is
/// not the same for two of them. The smallest distance of the first pictures is the right one:
/// the others waited for something.
fn session_time() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let zero = now.saturating_sub(SessionClock::now()).as_micros();
    let away = format!("(RTCTIME-{zero})/1000000/TB-PTS");
    format!("setpts='if(lt(N,30),st(0,if(N,min(ld(0),{away}),{away})));PTS+ld(0)'")
}

pub(crate) fn encoder_args(
    config: &VideoConfig,
    frames: Frames,
    scale: Option<String>,
) -> Result<Vec<String>> {
    let enc = &config.encoder;
    let name = encoder_name(enc.backend, enc.codec).ok_or_else(|| {
        Error::unsupported(format!("{:?} cannot encode {:?}", enc.backend, enc.codec))
    })?;
    let bitrate = enc.bitrate;
    let keyint_s = enc.keyframe_interval.as_secs().max(1);
    // The encoder must not add its own keyframes between those of the common clock.
    let spare = if config.paired { 2 } else { 1 };
    let gop = (u64::from(config.fps) * keyint_s * spare).to_string();
    let mut filters: Vec<String> = Vec::new();
    if config.paired {
        filters.push(session_time());
    }
    match (enc.backend, frames) {
        (EncoderBackend::Nvenc | EncoderBackend::Amf, Frames::D3d11) => {}
        (EncoderBackend::QuickSync, Frames::D3d11) => {
            filters.push("hwmap=derive_device=qsv".into());
            filters.push("format=qsv".into());
        }
        (_, Frames::D3d11) => {
            filters.push("hwdownload".into());
            filters.push("format=bgra".into());
        }
        (_, Frames::Cpu) => {}
    }
    if let Some(scale) = scale {
        filters.push(scale);
    }
    match (enc.backend, frames) {
        (EncoderBackend::Vaapi, _) => {
            filters.push("format=nv12".into());
            filters.push("hwupload".into());
        }
        (EncoderBackend::Software | EncoderBackend::MediaFoundation, _)
        | (EncoderBackend::Nvenc | EncoderBackend::Amf | EncoderBackend::QuickSync, Frames::Cpu) => {
            filters.push(if enc.backend == EncoderBackend::Software {
                "format=yuv420p".into()
            } else if config.hdr {
                "format=p010le".into()
            } else {
                "format=nv12".into()
            });
        }
        _ => {}
    }
    let mut args: Vec<String> = Vec::new();
    if !filters.is_empty() {
        args.extend(["-vf".into(), filters.join(",")]);
    }
    args.extend(["-c:v".into(), name.into()]);
    let s = |v: &str| v.to_string();
    // The usual quality is too slow for them.
    let fast = config.fps > USUAL_FPS;
    let rate = [
        s("-b:v"),
        bitrate.to_string(),
        s("-maxrate"),
        (u64::from(bitrate) * 3 / 2).to_string(),
        s("-bufsize"),
        (u64::from(bitrate) * 2).to_string(),
    ];
    match enc.backend {
        EncoderBackend::Nvenc => {
            args.extend([
                s("-preset"),
                s(if fast { "p1" } else { "p4" }),
                s("-tune"),
                s("hq"),
                s("-rc"),
                s("vbr"),
            ]);
            args.extend(rate);
            args.extend([s("-forced-idr"), s("1")]);
            if config.sparse {
                args.extend([s("-delay"), s("0")]);
            }
        }
        EncoderBackend::Amf => {
            args.extend([
                s("-usage"),
                s("transcoding"),
                s("-quality"),
                s(if fast { "speed" } else { "balanced" }),
                s("-rc"),
                s("vbr_peak"),
            ]);
            args.extend(rate);
            if enc.codec != Codec::Hevc {
                args.extend([s("-forced_idr"), s("1")]);
            }
            if enc.codec == Codec::Av1 {
                // Otherwise only the first key frame may say what the stream is.
                args.extend([s("-header_insertion_mode"), s("gop")]);
            }
            if config.sparse {
                args.extend([s("-async_depth"), s("1")]);
            }
        }
        EncoderBackend::QuickSync => {
            args.extend([s("-preset"), s(if fast { "veryfast" } else { "medium" })]);
            if enc.codec != Codec::Av1 {
                args.extend([s("-look_ahead"), s("0")]);
            }
            if config.sparse {
                args.extend([s("-async_depth"), s("1")]);
            }
            args.extend(rate);
            args.extend([s("-forced_idr"), s("1")]);
        }
        EncoderBackend::Vaapi => {
            args.extend(rate);
        }
        EncoderBackend::MediaFoundation => {
            args.extend([s("-hw_encoding"), s("1")]);
            args.extend(rate);
        }
        EncoderBackend::Software if enc.codec == Codec::Av1 => {
            args.extend(software_av1(name, bitrate, &rate));
        }
        EncoderBackend::Software => {
            args.extend([s("-preset"), s(if fast { "ultrafast" } else { "veryfast" })]);
            // Pictures held back by the encoder would be placed that much later than the sound.
            args.extend([s("-tune"), s("zerolatency")]);
            args.extend(rate);
            args.extend([s("-forced-idr"), s("1")]);
            if enc.codec == Codec::H264 {
                args.extend([s("-x264-params"), s("scenecut=0")]);
            } else {
                args.extend([s("-x265-params"), s("scenecut=0:log-level=error")]);
            }
        }
    }
    args.extend([
        s("-g"),
        gop,
        s("-bf"),
        s("0"),
        s("-force_key_frames"),
        // Counted from the previous one: a pause in the picture (minimized game) must not be
        // followed by a burst of keyframes that catches up.
        if config.paired {
            // The times are those of the session, so both pictures get theirs together.
            format!(
                "expr:if(isnan(prev_forced_t),1,\
                 gt(floor(t/{keyint_s}),floor(prev_forced_t/{keyint_s})))"
            )
        } else {
            format!("expr:isnan(prev_forced_t)+gte(t,prev_forced_t+{keyint_s})")
        },
    ]);
    Ok(args)
}

/// Full FFmpeg argument list for a capture session.
pub fn build_args(
    config: &VideoConfig,
    os: HostOs,
    display: Option<Area>,
    first: Option<&Picture>,
) -> Result<Plan> {
    let source = build_source(
        &config.target,
        (config.width, config.height),
        config.fps,
        config.draw_cursor,
        config.blend,
        config.paired,
        os,
        display,
        first,
        config.canvas,
    )?;
    plan(config, source)
}

/// Arguments of FFmpeg and what it is going to do, in short.
pub type Plan = (Vec<String>, String);

/// Every way to capture, the best one first; the next one is for when it does not start.
fn plans(
    config: &VideoConfig,
    os: HostOs,
    display: Option<Area>,
    first: Option<&Picture>,
    output: Option<&Output>,
) -> Result<Vec<Plan>> {
    let bound = (config.width, config.height);
    if let CaptureTarget::Camera(id) = &config.target {
        let ways = camera::inputs(id, bound, config.fps, os)?.into_iter();
        return ways
            .map(|args| plan(config, camera_source(args, bound)))
            .collect();
    }
    let mut all = Vec::new();
    for cpu in [false, true] {
        let source = output.and_then(|out| {
            let (fps, cursor) = (config.fps, config.draw_cursor);
            duplication(&config.target, out, bound, fps, cursor, cpu)
        });
        if let Some(source) = source {
            all.push(plan(config, source)?);
        }
    }
    // A border is better than no recording.
    all.push(build_args(config, os, display, first)?);
    Ok(all)
}

fn plan(config: &VideoConfig, source: Source) -> Result<Plan> {
    let mut args: Vec<String> = ["-loglevel", "warning", "-nostats"]
        .into_iter()
        // Counts repeated and lost pictures. Not with a longer `-stats_period`: FFmpeg reads
        // the "q" that ends it equally rarely.
        .chain(["-progress", "pipe:2"])
        .map(String::from)
        .collect();
    if config.encoder.backend == EncoderBackend::Vaapi {
        args.extend(["-vaapi_device".into(), VAAPI_DEVICE.into()]);
    }
    let encoder = encoder_args(config, source.frames, source.scale_filter)?;
    let name = encoder_name(config.encoder.backend, config.encoder.codec).unwrap_or("?");
    after_source(&mut args, source.args, encoder);
    args.extend(
        [
            "-an",
            "-sn",
            "-dn",
            // A window source may be slightly faster than the encoder's clock. Passed through,
            // two of its pictures would then get the same time.
            "-fps_mode",
            "vfr",
            "-f",
            "mpegts",
            "-muxdelay",
            "0",
            "-muxpreload",
            "0",
            "-flush_packets",
            "1",
            "pipe:1",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    Ok((args, format!("{} → {name}", source.label)))
}

/// Arguments for a single picture in full size, as PNG on the standard output: the best way
/// first, like in `plans`.
pub(crate) fn picture_args(
    target: &CaptureTarget,
    draw_cursor: bool,
    os: HostOs,
    display: Option<Area>,
    output: Option<&Output>,
) -> Result<Vec<Vec<String>>> {
    let copied = output.and_then(|o| duplication(target, o, (0, 0), 60, draw_cursor, true));
    let usual = build_source(
        target,
        (0, 0),
        60,
        draw_cursor,
        Blend::Off,
        false,
        os,
        display,
        None,
        None,
    )?;
    Ok(copied.into_iter().chain([usual]).map(one_picture).collect())
}

fn one_picture(source: Source) -> Vec<String> {
    let filter = match source.frames {
        Frames::D3d11 => "hwdownload,format=bgra,format=rgb24",
        Frames::Cpu => "format=rgb24",
    };
    let mut args: Vec<String> = vec!["-loglevel".into(), "error".into()];
    let picture = ["-an", "-frames:v", "1", "-vf", filter, "-c:v", "png"].map(String::from);
    after_source(&mut args, source.args, picture.to_vec());
    args.extend(["-f", "image2pipe", "pipe:1"].map(String::from));
    args
}

fn studio_source(config: &VideoConfig, first: &Picture) -> Source {
    let what = match (config.blend.is_on(), config.hdr) {
        (_, true) => "HDR",
        (true, _) => "blended",
        _ => "SDR of HDR",
    };
    Source {
        args: raw_input(first, true),
        frames: Frames::Cpu,
        label: format!("studio({what})"),
        scale_filter: Some(format!("{},{}", even(config.fps), colours(config.hdr))),
    }
}

/// The arguments without the name of the game.
fn without_program(args: &[String]) -> String {
    let args = camera::without_device(args).join(" ");
    let Some((before, after)) = args.split_once("window_exe=") else {
        return args;
    };
    // A colon in the name has a backslash before it.
    let mut last = ' ';
    let end = after.find(|c| std::mem::replace(&mut last, c) != '\\' && c == ':');
    let rest = end.map_or("", |end| &after[end..]);
    format!("{before}window_exe=<game>{rest}")
}

/// Converts demuxed PES packets into session-clock `EncodedPacket`s.
struct PacketMapper {
    /// The times are those of the session already, see `session_time`.
    paired: bool,
    /// Written into every keyframe of HDR10.
    light: Option<Light>,
    pts: TimestampUnwrapper,
    dts: TimestampUnwrapper,
    estimator: OffsetEstimator,
    pending: Vec<(Duration, Duration, bool, Vec<u8>, Codec)>,
    frame: Duration,
}

/// The moment closest to `now` with these last 33 bits: the counter starts again after a day.
fn near(raw: u64, now: Duration) -> Duration {
    let ticks = ts::duration_to_ticks(now);
    let half = ts::TIMESTAMP_MODULO / 2;
    let ahead = (raw + ts::TIMESTAMP_MODULO - ticks % ts::TIMESTAMP_MODULO) % ts::TIMESTAMP_MODULO;
    ts::ticks_to_duration(if ahead < half {
        ticks + ahead
    } else {
        (ticks + ahead).saturating_sub(ts::TIMESTAMP_MODULO)
    })
}

impl PacketMapper {
    fn new(fps: u32, paired: bool, light: Option<Light>) -> Self {
        Self {
            paired,
            light,
            pts: TimestampUnwrapper::default(),
            dts: TimestampUnwrapper::default(),
            estimator: OffsetEstimator::new(30),
            pending: Vec::new(),
            frame: Duration::from_secs_f64(1.0 / f64::from(fps.max(1))),
        }
    }

    fn map(&mut self, mut pes: ts::demux::PesPacket, arrival: Duration) -> Vec<EncodedPacket> {
        let Some(codec) = ts::codec_for_stream_type(pes.stream_type).filter(|c| c.is_video())
        else {
            return Vec::new();
        };
        let (Some(raw_pts), Some(raw_dts)) = (pes.pts, pes.dts) else {
            return Vec::new();
        };
        // An encoder may call an AV1 picture without a sequence of its own a key too.
        let marked = pes.random_access && codec != Codec::Av1;
        let keyframe = marked || crate::bitstream::is_keyframe(codec, &pes.data);
        if let Some(light) = self.light.as_ref().filter(|_| keyframe) {
            pes.data = crate::bitstream::with_light(codec, &pes.data, light);
        }
        if self.paired {
            return vec![EncodedPacket {
                track: TrackId::VIDEO,
                codec,
                pts: near(raw_pts, arrival),
                dts: near(raw_dts, arrival),
                duration: self.frame,
                keyframe,
                data: pes.data.into(),
            }];
        }
        let pts = ts::ticks_to_duration(self.pts.unwrap(raw_pts));
        let dts = ts::ticks_to_duration(self.dts.unwrap(raw_dts));
        self.estimator.observe(dts, arrival);
        self.pending.push((pts, dts, keyframe, pes.data, codec));
        if !self.estimator.is_frozen() {
            return Vec::new();
        }
        let frame = self.frame;
        let estimator = &self.estimator;
        self.pending
            .drain(..)
            .map(|(pts, dts, keyframe, data, codec)| EncodedPacket {
                track: TrackId::VIDEO,
                codec,
                pts: estimator.map(pts).unwrap_or_default(),
                dts: estimator.map(dts).unwrap_or_default(),
                duration: frame,
                keyframe,
                data: data.into(),
            })
            .collect()
    }
}

/// Drop policy for a full channel: never drop single references; skip to next keyframe.
struct Forwarder {
    tx: mpsc::Sender<EncodedPacket>,
    waiting_for_keyframe: bool,
    dropped: u64,
}

impl Forwarder {
    /// Returns false when the receiver is gone.
    fn send(&mut self, packet: EncodedPacket) -> bool {
        if self.waiting_for_keyframe && !packet.keyframe {
            self.dropped += 1;
            return true;
        }
        match self.tx.try_send(packet) {
            Ok(()) => {
                self.waiting_for_keyframe = false;
                true
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.dropped += 1;
                self.waiting_for_keyframe = true;
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        }
    }
}

struct Running {
    stop: CancellationToken,
    reader: Option<JoinHandle<()>>,
    child: Arc<Mutex<Option<Child>>>,
}

/// A picture is repeated this often when nothing changes, so that the stream goes on.
const REPEAT: Duration = Duration::from_millis(100);
/// Dragging the edge of a window gives many sizes; the source restarts with the last one.
const SETTLED: Duration = Duration::from_millis(300);

/// Hands the pictures of the desktop to FFmpeg until they end or change their size. The end
/// of the input ends FFmpeg too.
fn feed(
    pictures: &dyn Pictures,
    mut to: impl Write,
    first: Picture,
    fps: u32,
    stop: &CancellationToken,
) {
    // A source may be slightly faster than asked for; a much faster one is thinned out.
    let gap = Duration::from_secs_f64(0.6 / f64::from(fps.max(1)));
    let mut last = first;
    let mut resized: Option<((u32, u32), Instant)> = None;
    while !stop.is_cancelled() {
        let begun = Instant::now();
        if resized.is_none() && to.write_all(&last.data).is_err() {
            return;
        }
        std::thread::sleep(gap.saturating_sub(begun.elapsed()));
        let next = match pictures.next(last.number, REPEAT) {
            Ok(next) => next,
            Err(_) => return,
        };
        let size = next.as_ref().map(|p| (p.width, p.height, p.format));
        match (next, size) {
            (Some(p), Some(size)) if size != (last.width, last.height, last.format) => {
                last.number = p.number;
                if resized.is_none_or(|(known, _)| known != (p.width, p.height)) {
                    resized = Some(((p.width, p.height), Instant::now()));
                }
            }
            // The old size came back.
            (Some(p), _) => (last, resized) = (p, None),
            (None, _) => {}
        }
        if resized.is_some_and(|(_, since)| since.elapsed() > SETTLED) {
            return;
        }
    }
}

pub struct FfmpegVideoCapturer {
    ffmpeg: Ffmpeg,
    os: HostOs,
    encoder: FfmpegEncoderProbe,
    replay: GopReplayBuffer,
    display: Option<DisplayResolver>,
    output: Option<OutputResolver>,
    pictures: Option<Arc<dyn Pictures>>,
    /// Of the next capture, when it keeps HDR.
    light: Option<Light>,
    studio: Option<Arc<dyn Studio>>,
    health: Arc<Mutex<CaptureHealth>>,
    progress: StderrTail,
    running: Option<Running>,
}

impl FfmpegVideoCapturer {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self {
            encoder: FfmpegEncoderProbe::new(ffmpeg.clone()),
            ffmpeg,
            os: HostOs::current(),
            replay: GopReplayBuffer::default(),
            display: None,
            output: None,
            pictures: None,
            light: None,
            studio: None,
            health: Arc::new(Mutex::new(CaptureHealth::default())),
            progress: StderrTail::default(),
            running: None,
        }
    }

    /// Where a long replay buffer keeps its older part.
    pub fn with_buffer_folder(mut self, folder: std::path::PathBuf) -> Self {
        self.replay = std::mem::take(&mut self.replay).with_folder(folder);
        self
    }

    pub fn with_display_resolver(mut self, resolver: DisplayResolver) -> Self {
        self.display = Some(resolver);
        self
    }

    pub fn with_output_resolver(mut self, resolver: OutputResolver) -> Self {
        self.output = Some(resolver);
        self
    }

    /// Where the pictures of `CaptureTarget::PortalSelection` come from.
    pub fn with_pictures(mut self, pictures: Option<Arc<dyn Pictures>>) -> Self {
        self.pictures = pictures;
        self
    }

    /// Mixes pictures and takes a monitor in HDR.
    pub fn with_studio(mut self, studio: Option<Arc<dyn Studio>>) -> Self {
        self.studio = studio;
        self
    }

    /// The studio, when the pictures need it. It draws a border where `output` avoids one.
    async fn treated(
        &self,
        config: &VideoConfig,
        output: Option<&Output>,
    ) -> Result<Option<(Arc<dyn Pictures>, Picture, Option<Light>)>> {
        let Some(studio) = self.studio.clone().filter(|_| output.is_none()) else {
            return Ok(None);
        };
        let config = config.clone();
        let open = move || {
            let light = studio.light(&config.target);
            if light.is_none() && !config.blend.is_on() {
                return Ok::<_, Error>(None);
            }
            let encoder = &config.encoder;
            let keeps = config.hdr && keeps_hdr(encoder.backend, encoder.codec);
            let light = light.filter(|_| keeps);
            let pictures = studio.open(&Treatment {
                bound: (config.width, config.height),
                fps: config.fps,
                cursor: config.draw_cursor,
                blend: config.blend,
                format: match light {
                    Some(_) => PixelFormat::P010,
                    None => PixelFormat::Nv12,
                },
                target: config.target,
            })?;
            Ok(Some((pictures, light)))
        };
        let opened = tokio::task::spawn_blocking(open)
            .await
            .map_err(|e| Error::backend(format!("studio task: {e}")))??;
        let Some((pictures, light)) = opened else {
            return Ok(None);
        };
        let first = first_picture(&pictures).await?;
        Ok(Some((pictures, first, light)))
    }

    fn set_health(&self, f: impl FnOnce(&mut CaptureHealth)) {
        if let Ok(mut h) = self.health.lock() {
            f(&mut h);
        }
    }
}

fn terminate(child: &Arc<Mutex<Option<Child>>>, stdin: Option<ChildStdin>, grace: Duration) {
    if let Some(mut stdin) = stdin {
        // FFmpeg finishes the current packet and exits cleanly on 'q'.
        let _ = stdin.write_all(b"q\n");
        let _ = stdin.flush();
    }
    let deadline = Instant::now() + grace;
    loop {
        let done = match child.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(c) => !matches!(c.try_wait(), Ok(None)),
                None => true,
            },
            Err(_) => true,
        };
        if done {
            return;
        }
        if Instant::now() >= deadline {
            if let Ok(mut guard) = child.lock()
                && let Some(c) = guard.as_mut()
            {
                let _ = c.kill();
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[allow(clippy::too_many_arguments)]
fn reader_loop(
    mut stdout: impl Read,
    mut mapper: PacketMapper,
    tx: mpsc::Sender<EncodedPacket>,
    started: oneshot::Sender<()>,
    health: Arc<Mutex<CaptureHealth>>,
    stop: CancellationToken,
    child: Arc<Mutex<Option<Child>>>,
    tail: StderrTail,
) {
    let mut demux = if mapper.paired {
        TsDemuxer::without_waiting()
    } else {
        TsDemuxer::new()
    };
    let mut forwarder = Forwarder {
        tx,
        waiting_for_keyframe: false,
        dropped: 0,
    };
    let mut started = Some(started);
    let mut buf = vec![0u8; 256 * 1024];
    let mut receiver_gone = false;
    'read: loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let arrival = SessionClock::now();
        for pes in demux.push(&buf[..n]) {
            if let Some(s) = started.take() {
                let _ = s.send(());
            }
            for packet in mapper.map(pes, arrival) {
                if !forwarder.send(packet) {
                    receiver_gone = true;
                    break 'read;
                }
                if let Ok(mut h) = health.lock() {
                    h.frames += 1;
                }
            }
        }
    }
    if receiver_gone {
        stop.cancel();
    }
    // Wait for the exit status (the stopper may already have killed the child).
    let status = loop {
        let polled = match child.lock() {
            Ok(mut g) => g.as_mut().map(|c| c.try_wait()),
            Err(_) => None,
        };
        match polled {
            Some(Ok(Some(status))) => break Some(status),
            Some(Ok(None)) => std::thread::sleep(Duration::from_millis(20)),
            _ => break None,
        }
    };
    let frames = health.lock().map_or(0, |h| h.frames);
    tracing::info!(
        code = status.and_then(|s| s.code()),
        asked = stop.is_cancelled(),
        frames,
        dropped = forwarder.dropped,
        "ffmpeg of the picture ended"
    );
    if let Ok(mut h) = health.lock() {
        h.running = false;
        let failed = status.is_some_and(|s| !s.success());
        if failed && !stop.is_cancelled() {
            h.last_error = Some(
                tail.summary()
                    .unwrap_or_else(|| "ffmpeg exited unexpectedly".into()),
            );
        } else if !stop.is_cancelled() && h.last_error.is_none() {
            h.last_error = Some("capture source ended".into());
        }
    }
    if forwarder.dropped > 0 {
        tracing::warn!(
            dropped = forwarder.dropped,
            "video packets dropped on a full channel"
        );
    }
    // Dropping `forwarder` closes the channel and tells the engine capture ended.
}

/// A window that shows nothing new gives its first picture at once too.
pub(crate) async fn first_picture(pictures: &Arc<dyn Pictures>) -> Result<Picture> {
    let pictures = Arc::clone(pictures);
    tokio::task::spawn_blocking(move || pictures.next(0, Duration::from_secs(8)))
        .await
        .map_err(|e| Error::backend(format!("picture task: {e}")))??
        .ok_or_else(|| Error::backend("no picture to take"))
}

#[async_trait]
impl VideoCapturer for FfmpegVideoCapturer {
    async fn start(
        &mut self,
        config: VideoConfig,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if self.running.is_some() {
            return Err(Error::InvalidState("video capture already running"));
        }
        let output = self.output.as_ref().and_then(|find| find(&config.target));
        let display = match (&config.target, &self.display) {
            (CaptureTarget::Display(index), Some(resolve)) => resolve(index),
            _ => None,
        };
        let pictures = match (&config.target, &self.pictures) {
            (CaptureTarget::PortalSelection { .. }, Some(p)) => {
                Some((Arc::clone(p), first_picture(p).await?))
            }
            // Of the second picture, which the desktop shares as well.
            (CaptureTarget::Monitor { .. } | CaptureTarget::Window(_), Some(p))
                if self.os == HostOs::Wayland =>
            {
                Some((Arc::clone(p), first_picture(p).await?))
            }
            _ => None,
        };
        let mut config = config;
        let hdr = std::mem::take(&mut config.hdr);
        let asked = VideoConfig {
            hdr,
            ..config.clone()
        };
        match self.treated(&asked, output.as_ref()).await {
            Ok(Some((pictures, first, light))) => {
                config.hdr = light.is_some();
                let plan = plan(&config, studio_source(&config, &first))?;
                self.light = light;
                let (packets, fed) = (packets.clone(), Some((pictures, first)));
                let started = self.launch(&config, &plan, packets, &cancel, fed).await;
                self.light = None;
                match started {
                    Err(e) if !cancel.is_cancelled() => {
                        tracing::warn!(error = %e, "the graphics card does not prepare the pictures");
                    }
                    other => return other,
                }
                config.hdr = false;
            }
            Ok(None) => {}
            // Something is recorded in any case, only without the mixing.
            Err(e) => tracing::warn!(error = %e, "the graphics card does not prepare the pictures"),
        }
        let first = pictures.as_ref().map(|(_, first)| first);
        let mut plans = plans(&config, self.os, display, first, output.as_ref())?;
        let Some(last) = plans.pop() else {
            return Err(Error::InvalidState("no way to capture"));
        };
        let patience = Instant::now() + SECURE_DESKTOP;
        for plan in plans {
            loop {
                let (packets_too, begun) = (packets.clone(), Instant::now());
                let started = self.launch(&config, &plan, packets_too, &cancel, None);
                let failed = match started.await {
                    Ok(()) => return Ok(()),
                    Err(e) if cancel.is_cancelled() => return Err(e),
                    Err(e) => e,
                };
                match config.target {
                    CaptureTarget::Camera(_) => tracing::info!("the camera takes another way"),
                    _ => tracing::warn!(error = %failed, "the screen is not duplicated"),
                }
                if begun.elapsed() >= START {
                    // The other way would wait as long for nothing.
                    return self.launch(&config, &last, packets, &cancel, None).await;
                }
                if !failed.to_string().contains(DENIED) || Instant::now() > patience {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        self.launch(&config, &last, packets, &cancel, pictures)
            .await
    }

    async fn stop(&mut self) -> Result<()> {
        let Some(mut running) = self.running.take() else {
            return Ok(());
        };
        running.stop.cancel();
        if let Some(reader) = running.reader.take() {
            tokio::task::spawn_blocking(move || {
                let _ = reader.join();
            })
            .await
            .map_err(|e| Error::backend(format!("join reader: {e}")))?;
        }
        if let Ok(mut guard) = running.child.lock() {
            guard.take();
        }
        self.set_health(|h| h.running = false);
        Ok(())
    }

    fn replay_buffer(&mut self) -> &mut dyn ReplayBuffer {
        &mut self.replay
    }

    fn hardware_encoder(&self) -> &dyn HardwareEncoder {
        &self.encoder
    }

    fn health(&self) -> CaptureHealth {
        CaptureHealth {
            repeated: self.progress.repeated.load(Ordering::Relaxed),
            skipped: self.progress.skipped.load(Ordering::Relaxed),
            ..self.health.lock().map(|h| h.clone()).unwrap_or_default()
        }
    }
}

/// How long the first picture may take.
const START: Duration = Duration::from_secs(10);
/// What FFmpeg says while Windows asks for the password or for the rights of the
/// administrator. The question is waited out this long: another source would stay for good.
const DENIED: &str = "Operation not permitted";
const SECURE_DESKTOP: Duration = Duration::from_secs(4);

impl FfmpegVideoCapturer {
    /// Starts FFmpeg and waits for its first picture.
    async fn launch(
        &mut self,
        config: &VideoConfig,
        (args, pipeline): &Plan,
        packets: mpsc::Sender<EncodedPacket>,
        cancel: &CancellationToken,
        pictures: Option<(Arc<dyn Pictures>, Picture)>,
    ) -> Result<()> {
        let fed = pictures.is_some();
        let first = pictures.as_ref().map(|(_, first)| first);
        let own = canvas(&config.target, (config.width, config.height), first);
        tracing::info!(%pipeline, "starting video capture");
        tracing::debug!("ffmpeg {}", without_program(args));
        let mut child = self
            .ffmpeg
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::backend(format!("cannot start ffmpeg: {e}")))?;
        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        let mut stdin = child.stdin.take();
        // The messages of a camera have its name.
        let tail = match config.target {
            CaptureTarget::Camera(_) => StderrTail::quiet(),
            _ => StderrTail::default(),
        };
        tail.spawn_reader(stderr);
        let child = Arc::new(Mutex::new(Some(child)));
        let stop = cancel.child_token();
        self.progress = tail.clone();
        self.set_health(|h| {
            *h = CaptureHealth {
                running: true,
                pipeline: pipeline.clone(),
                canvas: own,
                ..CaptureHealth::default()
            };
        });

        if let (Some((pictures, first)), Some(to)) = (pictures, stdin.take_if(|_| fed)) {
            let (fps, stop) = (config.fps, stop.clone());
            std::thread::Builder::new()
                .name("video-feeder".into())
                .spawn(move || feed(&*pictures, to, first, fps, &stop))
                .map_err(|e| Error::backend(format!("spawn feeder: {e}")))?;
        }
        let (started_tx, started_rx) = oneshot::channel();
        let reader = {
            let (health, stop, child, tail) = (
                Arc::clone(&self.health),
                stop.clone(),
                Arc::clone(&child),
                tail.clone(),
            );
            let mapper = PacketMapper::new(config.fps, config.paired, self.light);
            std::thread::Builder::new()
                .name("video-reader".into())
                .spawn(move || {
                    reader_loop(
                        stdout, mapper, packets, started_tx, health, stop, child, tail,
                    )
                })
                .map_err(|e| Error::backend(format!("spawn reader: {e}")))?
        };
        {
            let (stop, child) = (stop.clone(), Arc::clone(&child));
            tokio::spawn(async move {
                stop.cancelled().await;
                let _ = tokio::task::spawn_blocking(move || {
                    terminate(&child, stdin, Duration::from_secs(3))
                })
                .await;
            });
        }
        self.running = Some(Running {
            stop: stop.clone(),
            reader: Some(reader),
            child,
        });

        match tokio::time::timeout(START, started_rx).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => {
                // Reader ended before producing a packet: report FFmpeg's reason.
                let _ = self.stop().await;
                let reason = tail
                    .summary()
                    .unwrap_or_else(|| "ffmpeg exited before producing video".into());
                self.set_health(|h| h.last_error = Some(reason.clone()));
                Err(Error::backend(reason))
            }
            Err(_) => {
                let _ = self.stop().await;
                Err(Error::backend(
                    "no video frames within 10 s (is the window minimized or closed?)",
                ))
            }
        }
    }
}

impl Drop for FfmpegVideoCapturer {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop.cancel();
            if let Ok(mut guard) = running.child.lock()
                && let Some(c) = guard.as_mut()
            {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

#[cfg(test)]
mod studio_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::video::EncoderConfig;

    fn config(target: CaptureTarget, backend: EncoderBackend, w: u32, h: u32) -> VideoConfig {
        VideoConfig {
            canvas: None,
            target,
            width: w,
            height: h,
            fps: 60,
            encoder: EncoderConfig {
                backend,
                codec: Codec::H264,
                bitrate: 10_000_000,
                keyframe_interval: Duration::from_secs(2),
            },
            draw_cursor: true,
            blend: Blend::Off,
            hdr: false,
            paired: false,
            sparse: false,
        }
    }

    fn joined(c: &VideoConfig, os: HostOs, size: Option<(u32, u32)>) -> String {
        let display = size.map(|(width, height)| Area {
            x: 0,
            y: 0,
            width,
            height,
        });
        build_args(c, os, display, None).unwrap().0.join(" ")
    }

    /// The pattern in place of a camera, with the times of the session like the game.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_camera_is_recorded_on_the_common_clock() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let target = CaptureTarget::Camera(medalcraft_core::video::Camera::PATTERN.into());
        let mut c = config(target, EncoderBackend::Software, 640, 480);
        (c.fps, c.paired) = (30, true);
        let mut video = FfmpegVideoCapturer::new(ffmpeg);
        let (tx, mut rx) = mpsc::channel(256);
        let begun = SessionClock::now();
        video.start(c, tx, CancellationToken::new()).await.unwrap();
        let mut packets = Vec::new();
        while packets.len() < 20 {
            packets.push(rx.recv().await.unwrap());
        }
        let now = SessionClock::now();
        video.stop().await.unwrap();
        assert!(packets[0].keyframe && packets[0].pts >= begun);
        assert!(packets.iter().all(|p| p.pts <= now), "{:?}", packets.last());
        assert!(packets.windows(2).all(|p| p[0].pts < p[1].pts));
        assert!(video.health().pipeline.starts_with("camera"));
    }

    #[test]
    fn fits_aspect_ratio_without_upscaling() {
        assert_eq!(fit_within((3440, 1440), (1920, 1080)), (1920, 802));
        let hd = (1920, 1080);
        assert_eq!(picture_size((3440, 1440), hd), (2580, 1080));
        assert_eq!(picture_size((2560, 1080), hd), (2560, 1080));
        assert_eq!(picture_size((5120, 1440), hd), (3840, 1080));
        assert_eq!(picture_size((2560, 1440), hd), (1920, 1080));
        assert_eq!(picture_size((1920, 1200), hd), (1728, 1080));
        assert_eq!(picture_size((1080, 1920), hd), (606, 1080));
        assert_eq!(picture_size((3440, 1440), (0, 0)), (3440, 1440));
        // No wider than an encoder takes, and a shape written by hand is a limit.
        assert_eq!(picture_size((7680, 2160), (3840, 2160)), (4096, 1152));
        assert_eq!(picture_size((3440, 1440), (1920, 1200)), (1920, 802));
        assert_eq!(fit_within((1920, 1080), (1920, 1080)), (1920, 1080));
        assert_eq!(fit_within((1280, 720), (1920, 1080)), (1280, 720));
        assert_eq!(fit_within((2560, 1440), (0, 0)), (2560, 1440));
    }

    #[test]
    fn the_name_of_the_game_is_not_shown() {
        for name in [
            "Secret game.exe",
            "Secret: game (x64).exe",
            "game' secret,\\.exe",
        ] {
            let target = CaptureTarget::Window(name.into());
            let c = config(target, EncoderBackend::Nvenc, 1920, 1080);
            let (args, label) = build_args(&c, HostOs::Windows, None, None).unwrap();
            let shown = without_program(&args);
            assert!(
                !shown.contains("ecret") && !label.contains("ecret"),
                "{shown}"
            );
            let rest = "gfxcapture=window_exe=<game>:max_framerate=60";
            assert!(shown.contains(rest) && shown.ends_with("pipe:1"), "{shown}");
        }
    }

    #[test]
    fn native_display_uses_desktop_duplication_with_zero_copy_nvenc() {
        let c = config(
            CaptureTarget::Display("0".into()),
            EncoderBackend::Nvenc,
            0,
            0,
        );
        let a = joined(&c, HostOs::Windows, Some((2560, 1440)));
        assert!(a.contains("-f lavfi -i ddagrab=output_idx=0:framerate=60:draw_mouse=1"));
        assert!(!a.contains("hwdownload"));
        assert!(a.contains("-c:v h264_nvenc"));
        assert!(a.contains("-forced-idr 1"));
        assert!(a.contains("-force_key_frames expr:isnan(prev_forced_t)+gte(t,prev_forced_t+2)"));
        assert!(a.ends_with("-f mpegts -muxdelay 0 -muxpreload 0 -flush_packets 1 pipe:1"));
    }

    #[test]
    fn every_encoder_of_av1_puts_its_header_into_key_frames_without_a_delay() {
        let args = |backend, os| {
            let mut c = config(CaptureTarget::TestPattern, backend, 1920, 1080);
            c.encoder.codec = Codec::Av1;
            joined(&c, os, None)
        };
        let nvenc = args(EncoderBackend::Nvenc, HostOs::Windows);
        assert!(nvenc.contains("-c:v av1_nvenc") && nvenc.contains("-forced-idr 1"));
        let amf = args(EncoderBackend::Amf, HostOs::Windows);
        assert!(amf.contains("-forced_idr 1 -header_insertion_mode gop"));
        let qsv = args(EncoderBackend::QuickSync, HostOs::Windows);
        assert!(qsv.contains("-c:v av1_qsv") && !qsv.contains("look_ahead"));
        let vaapi = args(EncoderBackend::Vaapi, HostOs::Linux);
        assert!(vaapi.contains("format=nv12,hwupload -c:v av1_vaapi"));
        let software = args(EncoderBackend::Software, HostOs::current());
        assert!(!software.contains("x264") && !software.contains("zerolatency"));
        assert!(software.contains("-lag-in-frames 0") || software.contains("pred-struct=1"));
        for all in [nvenc, amf, qsv, vaapi, software] {
            assert!(all.contains("-g 120 -bf 0") && all.contains("-f mpegts"));
        }
    }

    #[test]
    fn scaled_display_uses_graphics_capture_with_exact_size() {
        let c = config(
            CaptureTarget::Display("1".into()),
            EncoderBackend::Nvenc,
            1920,
            1080,
        );
        let a = joined(&c, HostOs::Windows, Some((3440, 1440)));
        assert!(a.contains(
            "gfxcapture=monitor_idx=1:max_framerate=60:capture_cursor=1:width=2580:height=1080"
        ));
        // Display already within the box -> native Desktop Duplication.
        let a = joined(&c, HostOs::Windows, Some((1920, 1080)));
        assert!(a.contains("ddagrab=output_idx=1"));
    }

    fn screen(adapter: u32, rotation: u32, (width, height): (u32, u32)) -> Output {
        Output {
            adapter,
            index: 1,
            rotation,
            width,
            height,
        }
    }

    fn all_ways(c: &VideoConfig, output: Option<Output>) -> Vec<String> {
        let all = plans(c, HostOs::Windows, None, None, output.as_ref()).unwrap();
        all.into_iter().map(|(args, _)| args.join(" ")).collect()
    }

    fn monitor(output: &Output, part: Option<Region>) -> CaptureTarget {
        CaptureTarget::Monitor {
            handle: 77,
            area: Area {
                x: -1920,
                y: 0,
                width: output.width,
                height: output.height,
            },
            part,
        }
    }

    #[test]
    fn a_monitor_is_duplicated_only_where_the_other_source_draws_a_border() {
        let out = screen(0, 0, (1920, 1080));
        let c = config(monitor(&out, None), EncoderBackend::Nvenc, 1920, 1080);
        let usual = all_ways(&c, None);
        assert_eq!(usual.len(), 1);
        assert!(usual[0].contains("gfxcapture=hmonitor=77:"));

        let ways = all_ways(&c, Some(out));
        assert_eq!(ways.len(), 3);
        assert!(ways[0].contains("-i ddagrab=output_idx=1:framerate=60:draw_mouse=1 -c:v"));
        let copied = "draw_mouse=1,hwdownload,format=bgra -vf format=nv12 -c:v h264_nvenc";
        assert!(ways[1].contains(copied), "{}", ways[1]);
        assert_eq!(ways[2], usual[0]);
        // The number that the settings know is not the one of DXGI.
        let index = CaptureTarget::Display("0".into());
        let c = config(index, EncoderBackend::Nvenc, 0, 0);
        assert!(all_ways(&c, Some(out))[0].contains("ddagrab=output_idx=1:"));
    }

    #[test]
    fn a_duplicated_part_is_cut_and_scaled() {
        let part = Region {
            x: 101,
            y: 7,
            width: 1280,
            height: 800,
        };
        let out = screen(0, 0, (3440, 1440));
        let cut = monitor(&out, Some(part));
        let c = config(cut.clone(), EncoderBackend::Nvenc, 1920, 1080);
        let place = "draw_mouse=1:video_size=1280x800:offset_x=101:offset_y=7";
        assert!(all_ways(&c, Some(out))[0].contains(&format!("{place} -c:v h264_nvenc")));
        let small = config(cut, EncoderBackend::Software, 640, 640);
        let ways = all_ways(&small, Some(out));
        assert_eq!(ways.len(), 2);
        let scaled = format!("{place},hwdownload,format=bgra,scale=640:400:flags=bilinear -vf");
        assert!(ways[0].contains(&scaled), "{}", ways[0]);
        let whole = config(monitor(&out, None), EncoderBackend::Nvenc, 1920, 1080);
        assert!(all_ways(&whole, Some(out))[0].contains("bgra,scale=2580:1080:"));
        // Encoders take even sizes only.
        let odd = screen(0, 0, (1367, 769));
        let c = config(monitor(&odd, None), EncoderBackend::Amf, 0, 0);
        let ways = all_ways(&c, Some(odd));
        assert!(ways[0].contains(":video_size=1366x768:offset_x=0:offset_y=0 -c:v"));
    }

    #[test]
    fn a_turned_monitor_is_turned_back_before_the_cut() {
        let part = Region {
            x: 10,
            y: 20,
            width: 600,
            height: 800,
        };
        for (rotation, turn) in [
            (90, "transpose=clock"),
            (180, "hflip,vflip"),
            (270, "transpose=cclock"),
        ] {
            let out = screen(0, rotation, (1080, 1920));
            let c = config(monitor(&out, Some(part)), EncoderBackend::Nvenc, 0, 0);
            let ways = all_ways(&c, Some(out));
            assert_eq!(ways.len(), 2);
            let filters = format!("format=bgra,{turn},crop=600:800:10:20:exact=1 -vf");
            assert!(ways[0].contains(&filters), "{}", ways[0]);
        }
    }

    #[test]
    fn a_monitor_of_another_card_is_taken_from_that_card() {
        let out = screen(2, 0, (1920, 1080));
        let c = config(monitor(&out, None), EncoderBackend::Nvenc, 1920, 1080);
        let ways = all_ways(&c, Some(out));
        assert_eq!(ways.len(), 2);
        assert!(ways[0].contains(
            "-init_hw_device d3d11va=card:2 -filter_hw_device card -filter_complex \
             ddagrab=output_idx=1:framerate=60:draw_mouse=1,hwdownload,format=bgra,format=nv12 -c:v"
        ));
        assert!(!ways[0].contains("-vf"));
        let target = monitor(&out, None);
        let one = picture_args(&target, false, HostOs::Windows, None, Some(&out)).unwrap();
        let first = one[0].join(" ");
        assert!(first.contains("hwdownload,format=bgra,format=rgb24 -an -frames:v 1 -c:v png"));
        assert!(one[1].join(" ").contains("gfxcapture=hmonitor=77"));
    }

    #[test]
    fn window_capture_escapes_executable_regex() {
        let c = config(
            CaptureTarget::Window("My Game.exe".into()),
            EncoderBackend::Software,
            0,
            0,
        );
        let a = joined(&c, HostOs::Windows, None);
        assert!(a.contains("gfxcapture=window_exe=^My Game\\\\\\\\.exe$:max_framerate=60"));
        assert!(a.contains("-vf hwdownload,format=bgra,format=yuv420p -c:v libx264"));
        let c = config(
            CaptureTarget::Window("id:0x1A".into()),
            EncoderBackend::Amf,
            0,
            0,
        );
        assert!(joined(&c, HostOs::Windows, None).contains("gfxcapture=hwnd=26:"));
        let size = |id: &str, bound: (u32, u32)| {
            let target = CaptureTarget::Window(id.into());
            let c = config(target, EncoderBackend::Nvenc, bound.0, bound.1);
            let a = joined(&c, HostOs::Windows, None);
            assert!(a.contains("gfxcapture=hwnd=26:"), "{a}");
            a.split_once(":width=")
                .map(|(_, a)| a.split(":resize").next().unwrap().to_owned())
        };
        let full_hd = (1920, 1080);
        let wide = size("id:26:3440x1440", full_hd);
        assert_eq!(wide.as_deref(), Some("2580:height=1080"));
        let small = size("id:26:641x480", full_hd);
        assert_eq!(small.as_deref(), Some("640:height=480"));
        assert_eq!(size("id:26", full_hd).as_deref(), Some("1920:height=1080"));
        assert_eq!(size("id:26:3440x1440", (0, 0)), None);
    }

    #[test]
    fn qsv_maps_d3d11_frames() {
        let c = config(
            CaptureTarget::Display("0".into()),
            EncoderBackend::QuickSync,
            0,
            0,
        );
        let a = joined(&c, HostOs::Windows, None);
        assert!(a.contains("-vf hwmap=derive_device=qsv,format=qsv -c:v h264_qsv"));
    }

    #[test]
    fn a_picture_has_the_full_size_of_its_source() {
        let args = |t| {
            picture_args(&t, true, HostOs::Windows, None, None)
                .unwrap()
                .concat()
                .join(" ")
        };
        let display = args(CaptureTarget::Display("1".into()));
        assert!(display.contains("ddagrab=output_idx=1:framerate=60:draw_mouse=1 "));
        assert!(display.contains("-frames:v 1 -vf hwdownload,format=bgra,format=rgb24"));
        let window = args(CaptureTarget::Window("id:16".into()));
        assert!(window.contains("gfxcapture=hwnd=16:") && !window.contains("resize_mode"));
    }

    struct Script(Mutex<Vec<Option<Picture>>>);

    impl Pictures for Script {
        fn next(&self, _: u64, _: Duration) -> Result<Option<Picture>> {
            match self.0.lock().unwrap().pop() {
                Some(p) => Ok(p),
                None => Err(Error::backend("over")),
            }
        }
    }

    fn picture(number: u64, width: u32) -> Picture {
        Picture {
            number,
            width,
            height: 1,
            format: PixelFormat::Bgrx,
            data: Arc::new(vec![number as u8; width as usize * 4]),
        }
    }

    #[test]
    fn the_portal_feeds_an_even_stream() {
        let mut c = config(
            CaptureTarget::PortalSelection {
                window: true,
                part: None,
            },
            EncoderBackend::Nvenc,
            1920,
            1080,
        );
        let first = picture(1, 640);
        let args = |c: &VideoConfig| build_args(c, HostOs::Wayland, None, Some(&first));
        let a = args(&c).unwrap().0.join(" ");
        assert!(a.contains("-f rawvideo -pixel_format bgr0 -video_size 640x1 "));
        assert!(a.contains("-i pipe:0 -vf fps=60,scale=w=640"), "{a}");
        c.target = CaptureTarget::PortalSelection {
            window: false,
            part: None,
        };
        assert!(!args(&c).unwrap().0.join(" ").contains("pad="));
        assert!(build_args(&c, HostOs::Wayland, None, None).is_err());
    }

    #[test]
    fn a_window_keeps_its_shape_without_black_bars() {
        let target = CaptureTarget::PortalSelection {
            window: true,
            part: None,
        };
        let filter = |(width, height), chosen: (u32, u32), kept| {
            let mut c = config(target.clone(), EncoderBackend::Software, chosen.0, chosen.1);
            c.canvas = kept;
            let first = Picture {
                height,
                ..picture(1, width)
            };
            let a = build_args(&c, HostOs::Wayland, None, Some(&first)).unwrap();
            let at = a.0.iter().position(|a| a == "-vf").unwrap();
            a.0[at + 1].clone()
        };
        let full_hd = (1920, 1080);
        let exact = |size, w, h| {
            let f = filter(size, full_hd, None);
            assert!(f.contains(&format!("scale=w={w}:h={h},setsar=1")), "{f}");
            assert!(!f.contains("pad="), "{f}");
        };
        exact((3440, 1440), 2580, 1080);
        exact((2560, 1440), 1920, 1080);
        exact((1280, 720), 1280, 720);
        assert!(filter((3440, 1440), (0, 0), None).contains("crop=trunc"));
        // A file has one size, although the window is another one now.
        let kept = Some((2580, 1080));
        assert!(filter((1280, 720), full_hd, kept).contains("pad=2580:1080"));
        assert!(!filter((3440, 1440), full_hd, kept).contains("pad="));
    }

    #[test]
    fn the_second_picture_comes_from_the_portal_too() {
        let area = Area {
            x: 1920,
            y: 0,
            width: 1280,
            height: 720,
        };
        let target = |x| CaptureTarget::Monitor {
            handle: 0,
            area,
            part: Some(Region {
                x,
                y: 30,
                width: 640,
                height: 360,
            }),
        };
        let shared = Picture {
            height: 720,
            ..picture(1, 1280)
        };
        let args = |x| {
            let mut c = config(target(x), EncoderBackend::Software, 1920, 1080);
            c.paired = true;
            build_args(&c, HostOs::Wayland, None, Some(&shared)).map(|a| a.0.join(" "))
        };
        let a = args(200).unwrap();
        assert!(a.contains("-video_size 1280x720 "), "{a}");
        assert!(a.contains("fps=60,crop=640:360:200:30,scale="), "{a}");
        assert!(a.contains("RTCTIME"));
        // Another monitor has a smaller picture.
        assert!(args(1270).is_err());
    }

    #[test]
    fn a_new_size_ends_the_feed_but_a_short_change_does_not() {
        let stop = CancellationToken::new();
        let run = |mut script: Vec<Option<Picture>>| {
            script.reverse();
            let (source, mut out) = (Script(Mutex::new(script)), Vec::new());
            feed(&source, &mut out, picture(1, 1), 1000, &stop);
            let left = source.0.lock().unwrap().len();
            (out.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), left)
        };
        // Nothing new repeats the last picture; a passing size is left out.
        let script = vec![None, Some(picture(2, 1)), Some(picture(3, 2)), None];
        let script = [script, vec![Some(picture(4, 1))]].concat();
        assert_eq!(run(script), (vec![1, 1, 2, 4], 0));
        let steady: Vec<_> = (2..5000).map(|n| Some(picture(n, 2))).collect();
        let (out, left) = run(steady);
        assert_eq!(out, [1]);
        assert!(left > 0, "ended by itself");
        stop.cancel();
        assert_eq!(run(vec![None]), (vec![], 1));
    }

    #[test]
    fn x11_takes_one_monitor_or_one_window() {
        let mut c = config(
            CaptureTarget::Display("1".into()),
            EncoderBackend::Nvenc,
            1920,
            1080,
        );
        let second = Area {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let args =
            |c: &VideoConfig, os| build_args(c, os, Some(second), None).map(|a| a.0.join(" "));
        let a = args(&c, HostOs::Linux).unwrap();
        assert!(a.contains("-video_size 2560x1440 -grab_x 1920 -grab_y 0 -i "));
        assert!(a.contains("min(1920,iw)") && !a.contains("pad="));
        let picture = picture_args(&c.target, true, HostOs::Linux, Some(second), None).unwrap();
        assert!(picture[0].contains(&"2560x1440".to_owned()));
        // XWayland would show nothing but black there.
        assert!(matches!(
            args(&c, HostOs::Wayland),
            Err(Error::Unsupported(_))
        ));
        c.target = CaptureTarget::Window("id:77:1280x720".into());
        let a = args(&c, HostOs::Linux).unwrap();
        assert!(a.contains("-window_id 77 -i ") && !a.contains("-video_size"));
        assert!(a.contains("scale=w=1280:h=720") && !a.contains("pad="));
        (c.width, c.height) = (0, 0);
        assert!(args(&c, HostOs::Linux).unwrap().contains("-vf crop="));
    }

    #[test]
    fn test_pattern_with_software_encoder() {
        let c = config(
            CaptureTarget::TestPattern,
            EncoderBackend::Software,
            640,
            360,
        );
        let a = joined(&c, HostOs::Linux, None);
        assert!(a.contains("testsrc2=size=640x360:rate=60"));
        assert!(a.contains("-vf format=yuv420p -c:v libx264"));
    }

    #[test]
    fn process_target_must_be_resolved() {
        let c = config(
            CaptureTarget::Process(medalcraft_core::media::ProcessIdentity {
                pid: 1,
                started_at_unix_ms: 0,
            }),
            EncoderBackend::Nvenc,
            0,
            0,
        );
        assert!(matches!(
            build_args(&c, HostOs::Windows, None, None),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn a_part_of_a_shared_screen_keeps_its_pixels() {
        let region = |x, y, width, height| Region {
            x,
            y,
            width,
            height,
        };
        let picture = Picture {
            number: 1,
            width: 400,
            height: 300,
            format: PixelFormat::Rgbx,
            data: Arc::new(
                (0..400 * 300)
                    .flat_map(|i| [(i % 400 % 251) as u8, (i / 400 % 251) as u8, 7, 0])
                    .collect(),
            ),
        };
        let part = region(33, 21, 200, 170);
        let mut c = config(
            CaptureTarget::PortalSelection {
                window: false,
                part: Some(part),
            },
            EncoderBackend::Software,
            1920,
            1080,
        );
        let (args, _) = build_args(&c, HostOs::Wayland, None, Some(&picture)).unwrap();
        let args = args.join(" ");
        let cut = cut(part, (400, 300)).unwrap();
        assert!(args.contains(&format!("-vf fps=60,{cut},scale=")), "{args}");
        // The shared screen is another one now.
        c.target = CaptureTarget::PortalSelection {
            window: false,
            part: Some(region(300, 0, 200, 200)),
        };
        assert!(build_args(&c, HostOs::Wayland, None, Some(&picture)).is_err());

        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("ffmpeg not available, skipped");
            return;
        };
        let mut args: Vec<String> = ["-loglevel", "error"].map(String::from).to_vec();
        args.extend(raw_input(&picture, false));
        args.extend(
            ["-vf", &cut, "-f", "rawvideo", "-pix_fmt", "rgb0", "pipe:1"].map(String::from),
        );
        let mut child = ffmpeg
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let data = Arc::clone(&picture.data);
        let writer = std::thread::spawn(move || stdin.write_all(&data));
        let out = child.wait_with_output().unwrap().stdout;
        writer.join().unwrap().unwrap();
        assert_eq!(out.len(), 200 * 170 * 4);
        let pixel = |x: usize, y: usize| [out[(y * 200 + x) * 4], out[(y * 200 + x) * 4 + 1]];
        assert_eq!(pixel(0, 0), [33, 21]);
        assert_eq!(pixel(199, 169), [232, 190]);
    }

    fn second(target: CaptureTarget) -> String {
        let c = VideoConfig {
            paired: true,
            sparse: true,
            fps: 30,
            ..config(target, EncoderBackend::Nvenc, 1920, 1080)
        };
        joined(&c, HostOs::Windows, None)
    }

    #[test]
    fn a_part_of_a_monitor_is_cut_out_by_its_edges() {
        // To the left of the main monitor.
        let monitor = |part| CaptureTarget::Monitor {
            handle: 65_541,
            area: Area {
                x: -2560,
                y: 351,
                width: 2560,
                height: 1440,
            },
            part,
        };
        let whole = second(monitor(None));
        let expected = "gfxcapture=hmonitor=65541:max_framerate=30:capture_cursor=1\
                        :crop_left=0:crop_top=0:crop_right=0:crop_bottom=0\
                        :width=1920:height=1080:resize_mode=scale_aspect";
        assert!(whole.contains(expected), "{whole}");
        let part = second(monitor(Some(Region {
            x: 60,
            y: 40,
            width: 800,
            height: 600,
        })));
        let expected = ":crop_left=60:crop_top=40:crop_right=1700:crop_bottom=800\
                        :width=800:height=600";
        assert!(part.contains(expected), "{part}");
        // A standing picture must not wait in the encoder.
        assert!(whole.contains("-delay 0"));
    }

    #[test]
    fn only_a_pair_changes_the_command() {
        let game = CaptureTarget::Display("0".into());
        let alone = config(game.clone(), EncoderBackend::Nvenc, 0, 0);
        let size = Some((2560, 1440));
        let plain = joined(&alone, HostOs::Windows, size);
        assert!(!plain.contains("setpts") && !plain.contains("-delay"));
        assert!(plain.contains("-g 120"));
        let paired = VideoConfig {
            paired: true,
            ..alone
        };
        let paired = joined(&paired, HostOs::Windows, size);
        assert!(paired.contains("RTCTIME") && paired.contains("-g 240"));
        let test = second(CaptureTarget::SecondPattern);
        assert!(test.contains("testsrc=size") && test.contains("realtime"));
    }

    #[test]
    fn times_of_the_session_survive_the_end_of_the_counter() {
        let day = 24 * 3600;
        for now in [100, day, 2 * day, 3 * day + 5].map(Duration::from_secs) {
            for taken in [now, now - Duration::from_millis(40)] {
                let raw = ts::duration_to_ticks(taken) % ts::TIMESTAMP_MODULO;
                assert!(near(raw, now).abs_diff(taken) < Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn a_pair_keeps_its_times_from_the_first_picture() {
        let mut m = PacketMapper::new(30, true, None);
        let pes = ts::demux::PesPacket {
            pid: 256,
            stream_type: ts::STREAM_TYPE_H264,
            pts: Some(9_000_000),
            dts: Some(9_000_000),
            random_access: true,
            data: vec![0, 0, 1, 0x65, 0],
        };
        let out = m.map(pes, Duration::from_millis(100_060));
        assert_eq!((out.len(), out[0].pts), (1, Duration::from_secs(100)));
    }

    #[test]
    fn mapper_buffers_until_offset_is_frozen() {
        let mut m = PacketMapper::new(60, false, None);
        let mut out = Vec::new();
        for i in 0..40u64 {
            let ticks = 126_000 + i * 1500; // 1.4 s start, 60 fps
            let pes = ts::demux::PesPacket {
                pid: 256,
                stream_type: ts::STREAM_TYPE_H264,
                pts: Some(ticks),
                dts: Some(ticks),
                random_access: i == 0,
                data: vec![0, 0, 1, 0x41, 0],
            };
            let arrival = Duration::from_secs(100) + Duration::from_micros(i * 16_667 + 5_000);
            let mapped = m.map(pes, arrival);
            if i < 29 {
                assert!(mapped.is_empty());
            }
            out.extend(mapped);
        }
        assert_eq!(out.len(), 40);
        assert!(out[0].keyframe);
        assert!(out.windows(2).all(|w| w[1].pts > w[0].pts));
        // First frame maps close to its arrival minus the minimal latency.
        let first = out[0].pts.as_secs_f64();
        assert!((first - 100.0).abs() < 0.01, "{first}");
    }
}
