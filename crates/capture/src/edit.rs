//! Media inspection, previews for the editor and rendering of edited clips.
//!
//! Preview and export share `video_filters`, so the picture in the editor is the picture
//! in the finished file.
use crate::{
    encoder::{FfmpegEncoderProbe, encoder_name},
    ffmpeg::{Ffmpeg, StderrTail, escape_filter_value, hangs, wait_unless},
    mux::{put_in_place, temp_path},
    screenshot,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    config::EncoderChoice,
    edit::{
        ClipEdit, ClipEditor, Composition, Cut, FADE_MS, JOIN_MS, Ratio, RenderProgress, TextStyle,
    },
    label,
    media::{Clip, Codec, Sound, TrackId},
    programs::Program,
    video::{EncoderBackend, HardwareEncoder, select_encoder},
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub mod compose;
pub mod fit;
mod gif;
mod layers;
#[cfg(test)]
mod numbered;
mod quick;
mod remake;
mod shrink;
mod sound;

/// Writes everything to the process.
type Feed<'a> = dyn Fn(&mut dyn Write) -> Result<()> + Sync + 'a;

/// Without a sign of life for this long a render has stopped. Moving the index to the start of
/// a file of many gigabytes is silent work.
const PATIENCE: Duration = Duration::from_secs(600);
const FONT: &[u8] = include_bytes!("../../../assets/fonts/Inter-Bold.ttf");

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub audio_tracks: u32,
    /// What the tracks of sound hold, in the order of the file. Tracks that nobody can tell
    /// apart are left out at the end.
    pub sounds: Vec<Sound>,
    /// `Sound::Program(n)` is the n-th of them.
    pub programs: Vec<Program>,
    /// A picture stays until the next one, which may be long after: the source gives one only
    /// when something changes. See `held_input`.
    pub held: bool,
    /// `sounds` comes from the names in the file.
    pub named: bool,
    pub codec: String,
    /// Where the files of the layers of its edits are, see `medalcraft_core::layers`.
    pub layers: Option<PathBuf>,
}

impl MediaInfo {
    pub fn tracks(&self) -> Vec<TrackId> {
        let sound = if self.named {
            self.sounds.iter().map(|s| s.track()).collect()
        } else {
            vec![TrackId::MIXED; self.audio_tracks as usize]
        };
        [vec![TrackId::VIDEO], sound].concat()
    }

    fn program(&self, sound: Sound) -> Option<&Program> {
        match sound {
            Sound::Program(n) => self.programs.get(usize::from(n)),
            _ => None,
        }
    }

    /// Options that name the tracks of a new file as those of this one.
    fn titles(&self, edit: &ClipEdit, outputs: &[(String, Option<Sound>)]) -> Vec<OsString> {
        let mut args = Vec::new();
        for (i, (_, holds)) in outputs.iter().enumerate() {
            let Some(sound) = holds.filter(|_| self.named || edit.separate_tracks) else {
                continue;
            };
            let program = self.program(sound).map(Program::title);
            let title = program.unwrap_or_else(|| sound.title().to_owned());
            for key in ["title", "handler_name"] {
                args.push(format!("-metadata:s:a:{i}").into());
                args.push(format!("{key}={title}").into());
            }
        }
        args
    }
}

/// Read stream data from `ffmpeg -i` (needs no ffprobe).
pub fn inspect(ffmpeg: &Ffmpeg, path: &Path) -> Result<MediaInfo> {
    // FFmpeg would only say that there is no video in a file that it cannot open.
    std::fs::File::open(path)?;
    let out = ffmpeg
        .command()
        .args(["-nostdin", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .output()?;
    let mut info = parse_info(&String::from_utf8_lossy(&out.stderr))
        .ok_or_else(|| Error::format("no video"))?;
    if info.duration_ms == 0 {
        info.duration_ms = measure_duration(ffmpeg, path)?;
    }
    if info.duration_ms == 0 {
        return Err(Error::format("no video"));
    }
    info.layers = medalcraft_core::layers::folder_of(path);
    Ok(info)
}

/// Files recorded by a browser do not state their length: read them to the end.
fn measure_duration(ffmpeg: &Ffmpeg, path: &Path) -> Result<u64> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
    args.push(path.into());
    args.extend(os(["-map", "0:v:0", "-c", "copy", "-progress", "pipe:1"]));
    args.extend(os(["-f", "null", "-"]));
    let progress = String::from_utf8_lossy(&ffmpeg.run(args)?).into_owned();
    Ok(progress
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("out_time_us=")?.trim().parse::<u64>().ok())
        .map_or(0, |us| us / 1000))
}

fn parse_info(text: &str) -> Option<MediaInfo> {
    let mut info = MediaInfo::default();
    let mut in_video = false;
    let mut in_audio = false;
    let mut titles: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Duration: ") {
            let mut parts = rest.split([',', ' ']).next()?.split(':');
            let mut next = || parts.next()?.parse::<f64>().ok();
            if let (Some(h), Some(m), Some(s)) = (next(), next(), next()) {
                info.duration_ms = ((h * 3600.0 + m * 60.0 + s) * 1000.0).round() as u64;
            }
        } else if let Some(rotation) = line.strip_prefix("Display Matrix: rotation of ") {
            // FFmpeg turns the picture before any filter: phones record this way.
            let degrees: f32 = rotation.split(' ').next()?.parse().unwrap_or(0.0);
            if in_video && (degrees.abs() - 90.0).abs() < 1.0 {
                (info.width, info.height) = (info.height, info.width);
            }
        } else if let Some((_, name)) = line
            .split_once(':')
            .filter(|(key, _)| in_audio && ["title", "handler_name"].contains(&key.trim()))
        {
            // The first one that tells something; other programs keep only one of them.
            if let Some(t) = titles.last_mut().filter(|t| t.is_empty()) {
                *t = name.trim().to_owned();
            }
        } else if let Some((_, fps)) = line.split_once(crate::mux::HELD).filter(|_| in_video) {
            info.held = true;
            info.fps = fps.trim().parse().unwrap_or(30.0);
        } else if line.starts_with("Stream #") {
            in_video = false;
            in_audio = line.contains(" Audio: ");
            if in_audio {
                info.audio_tracks += 1;
                titles.push(String::new());
            } else if let Some((_, video)) = line.split_once(" Video: ")
                && info.width == 0
                && !line.contains("(attached pic)")
            {
                in_video = true;
                info.codec = video.split([' ', ',']).next()?.to_owned();
                for part in video.split(", ") {
                    let size = part.split(' ').next().unwrap_or("");
                    if let Some((w, h)) = size.split_once('x')
                        && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                        && info.width == 0
                    {
                        (info.width, info.height) = (w, h);
                    } else if let Some(fps) = part.strip_suffix(" fps") {
                        info.fps = fps.parse().unwrap_or(0.0);
                    }
                }
            }
        }
    }
    if info.fps <= 0.0 {
        info.fps = 30.0; // Variable rate without an average.
    }
    let found = Sound::from_titles(&titles);
    (info.sounds, info.programs, info.named) = (found.sounds, found.programs, found.named);
    (info.width > 0 && info.height > 0).then_some(info)
}

/// The input with the picture of a file whose pictures may stay for long. A place in it can be
/// between two of them, so reading begins with the last keyframe before.
pub fn held_input(info: &MediaInfo, source: &Path, start_ms: u64) -> Option<Vec<OsString>> {
    info.held.then(|| {
        let mut args = os(["-noaccurate_seek", "-ss", &seconds(start_ms), "-i"]);
        args.push(source.into());
        args
    })
}

/// Has to come before all other filters of such an input: the usual number of pictures from
/// the place on, for this time.
pub fn held_filter(info: &MediaInfo, length_ms: u64) -> String {
    if !info.held {
        return String::new();
    }
    format!(
        "tpad=stop=-1:stop_mode=clone,fps={:.3}:start_time=0,trim=end={},",
        info.fps,
        seconds(length_ms)
    )
}

fn even(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Crop rectangle (w, h, x, y) in source pixels.
pub fn crop_rect(edit: &ClipEdit, info: &MediaInfo) -> (u32, u32, u32, u32) {
    let (w, h) = (info.width, info.height);
    let (cw, ch) = match edit.ratio.parts() {
        Some((rw, rh)) if w * rh > h * rw => (h * rw / rh, h),
        Some((rw, rh)) => (w, w * rh / rw),
        None if edit.ratio == Ratio::Free => {
            let part = |side: u32, percent: u8| side * u32::from(percent) / 100;
            (part(w, edit.crop_width), part(h, edit.crop_height))
        }
        None => return (even(w), even(h), 0, 0),
    };
    let (cw, ch) = (even(cw), even(ch));
    let place =
        |side: u32, taken: u32, percent: u8| side.saturating_sub(taken) * u32::from(percent) / 100;
    (cw, ch, place(w, cw, edit.pan), place(h, ch, edit.pan_y))
}

fn crop_size(edit: &ClipEdit, info: &MediaInfo) -> (u32, u32) {
    let (w, h, _, _) = crop_rect(edit, info);
    (w, h)
}

/// Size of the finished picture: the crop, or less when the edit limits its lines.
pub fn output_size(edit: &ClipEdit, info: &MediaInfo) -> (u32, u32) {
    let (w, h) = crop_size(edit, info);
    if edit.max_lines == 0 || w.min(h) <= edit.max_lines {
        return (w, h);
    }
    let scaled = |v: u32| (v * edit.max_lines).div_ceil(w.min(h));
    fit((w, h), (scaled(w), scaled(h)))
}

/// Pictures in a second of the finished file.
pub fn output_fps(edit: &ClipEdit, info: &MediaInfo) -> f32 {
    match edit.max_fps {
        0 => info.fps,
        most => info.fps.min(most as f32),
    }
}

/// Largest even size with this aspect ratio inside the box; never larger than the source.
pub fn fit((w, h): (u32, u32), (max_w, max_h): (u32, u32)) -> (u32, u32) {
    let k = (f64::from(max_w) / f64::from(w))
        .min(f64::from(max_h) / f64::from(h))
        .min(1.0);
    (
        even((f64::from(w) * k).round() as u32),
        even((f64::from(h) * k).round() as u32),
    )
}

/// Font for `drawtext`, unpacked once per process.
fn font_file() -> Option<&'static Path> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| {
        let dir = std::env::temp_dir().join("medalcraft");
        let path = dir.join("Inter-Bold.ttf");
        let current = std::fs::metadata(&path).is_ok_and(|m| m.len() == FONT.len() as u64);
        if !current {
            std::fs::create_dir_all(&dir).ok()?;
            let tmp = dir.join(format!("font-{}.tmp", std::process::id()));
            std::fs::write(&tmp, FONT).ok()?;
            std::fs::rename(&tmp, &path).ok()?;
        }
        Some(path)
    })
    .as_deref()
}

/// Filter chain of the finished picture. `size` is the output size and `offset_ms` the
/// source time of the first decoded frame.
pub fn video_filters(
    edit: &ClipEdit,
    info: &MediaInfo,
    size: (u32, u32),
    offset_ms: u64,
) -> String {
    filters_of(edit, info, crop_rect(edit, info), size, offset_ms)
}

/// The same for playing, where every picture has to be ready in time: the usual scaling costs
/// much more and the difference cannot be seen in motion.
pub fn playing_filters(
    edit: &ClipEdit,
    info: &MediaInfo,
    size: (u32, u32),
    offset_ms: u64,
) -> String {
    let scale = format!("scale={}:{},", size.0, size.1);
    let quick = format!("scale={}:{}:flags=bilinear,", size.0, size.1);
    // Only the first one: the others belong to the layers.
    video_filters(edit, info, size, offset_ms).replacen(&scale, &quick, 1)
}

/// The same with another crop than that of the edit.
fn filters_of(
    edit: &ClipEdit,
    info: &MediaInfo,
    (cw, ch, x, y): (u32, u32, u32, u32),
    size: (u32, u32),
    offset_ms: u64,
) -> String {
    let mut chain = vec![
        format!("crop={cw}:{ch}:{x}:{y}"),
        format!("scale={}:{}", size.0, size.1),
        "setsar=1".into(),
    ];
    if (edit.brightness, edit.contrast, edit.saturation) != (100, 100, 100) {
        chain.push(format!(
            "eq=brightness={:.3}:contrast={:.2}:saturation={:.2}",
            (f32::from(edit.brightness) - 100.0) / 200.0,
            f32::from(edit.contrast) / 100.0,
            f32::from(edit.saturation) / 100.0,
        ));
    }
    let layers = layers::filters(edit, info, size, offset_ms);
    if !layers.is_empty() {
        chain = vec![chain.join(",") + &layers];
    }
    for t in edit.texts.iter().filter(|t| !t.text.trim().is_empty()) {
        let Some(font) = font_file() else { break };
        let font = font.to_string_lossy().replace('\\', "/");
        let px = (size.1 * u32::from(t.size) / 100).max(8);
        let style = match t.style {
            TextStyle::Shadow => {
                let d = (px / 18).max(1);
                format!("shadowcolor=black@0.75:shadowx={d}:shadowy={d}")
            }
            TextStyle::Box => format!("box=1:boxcolor=black@0.7:boxborderw={}", px / 4),
            TextStyle::Outline => format!("borderw={}:bordercolor=black", (px / 12).max(1)),
        };
        let at = |ms: u64| (ms as f64 - offset_ms as f64) / 1000.0;
        chain.push(format!(
            "drawtext=fontfile={}:expansion=none:text={}:fontsize={px}:fontcolor=0x{:06x}:{style}:\
             x={}-text_w/2:y={}-text_h/2:enable=between(t\\,{:.3}\\,{:.3})",
            escape_filter_value(&font),
            escape_filter_value(&t.text),
            t.color,
            size.0 * u32::from(t.x) / 100,
            size.1 * u32::from(t.y) / 100,
            at(t.start_ms),
            at(t.end_ms),
        ));
    }
    chain.join(",")
}

/// An expression for each cut that is true inside it.
fn cut_times(edit: &ClipEdit, start_ms: u64) -> Vec<String> {
    // Half a millisecond earlier: times are rounded.
    let at = |ms: u64| (ms as f64 - start_ms as f64 - 0.5) / 1000.0;
    let inside = |c: &Cut| {
        let (from, to) = (at(c.start_ms), at(c.end_ms));
        format!("gte(t,{from:.4})*lt(t,{to:.4})")
    };
    edit.cuts.iter().map(inside).collect()
}

/// Takes the cut parts out and closes the gaps. `start_ms` is the source time of the first
/// decoded frame. Empty without cuts.
fn cut_filter(edit: &ClipEdit, start_ms: u64) -> String {
    if edit.cuts.is_empty() {
        return String::new();
    }
    let gone = edit.cuts.iter().map(|c| {
        let to = (c.end_ms as f64 - start_ms as f64 - 0.5) / 1000.0;
        format!("gte(T,{to:.4})*{}", seconds(c.end_ms - c.start_ms))
    });
    format!(
        ",select='not({})',setpts='PTS-({})/TB'",
        cut_times(edit, start_ms).join("+"),
        gone.collect::<Vec<_>>().join("+")
    )
}

/// Follows the filters of the picture, whose times are those of the source: cuts and speed.
/// Empty when neither changes and the number of pictures in a second stays.
pub fn time_filter(edit: &ClipEdit, info: &MediaInfo, start_ms: u64) -> String {
    let fps = output_fps(edit, info);
    if edit.speed == 100 && edit.cuts.is_empty() && fps == info.fps {
        return String::new();
    }
    let speed = match edit.speed {
        100 => String::new(),
        _ => format!(",setpts=PTS/{}", edit.speed_factor()),
    };
    format!("{}{speed},fps={fps:.3}", cut_filter(edit, start_ms))
}

/// The same for the sound; its pitch stays.
pub fn tempo_filter(edit: &ClipEdit) -> &'static str {
    // One `atempo` goes down to a half.
    match edit.speed {
        25 => ",atempo=0.5,atempo=0.5",
        50 => ",atempo=0.5",
        150 => ",atempo=1.5",
        200 => ",atempo=2",
        _ => "",
    }
}

/// A track may begin later than the picture. Without this a mix would play it too early.
/// The preview does the same.
pub(crate) const ALIGNED: &str = "aresample=async=1:first_pts=0";

/// The preview does the same: `Limiter` in the player of the application.
pub(crate) const LIMITER: &str = "alimiter=limit=0.97:level=0:latency=1";

/// `cut_filter` for the sound, which has to have 48 kHz. Empty without cuts.
pub fn cut_sound(edit: &ClipEdit, start_ms: u64) -> String {
    if edit.cuts.is_empty() {
        return String::new();
    }
    // Whole blocks are taken out, each a millisecond long.
    format!(
        ",asetnsamples=n=48:p=0,aselect='not({})',asetpts=N/SR/TB,asetnsamples=n=1024:p=0",
        cut_times(edit, start_ms).join("+")
    )
}

/// Volumes of the parts of a track and the fades at the cuts, the same as `part_gain` and
/// `join_gain` in `medalcraft_core::edit`. Then the cut parts are taken out.
/// `start_ms` is the time in the clip at which the file is read.
fn part_filter(edit: &ClipEdit, sound: Sound, start_ms: u64) -> String {
    let at = |ms: u64| (ms as f64 - start_ms as f64) / 1000.0;
    let fade = FADE_MS as f64 / 1000.0;
    let mut gain = String::from("st(0,1);");
    for p in edit.parts_of(sound) {
        let (from, to) = (at(p.start_ms), at(p.end_ms));
        gain.push_str(&format!(
            "st(0,ld(0)+({:.2}-ld(0))*clip(1+min(t-({from:.3}),({to:.3})-t)/{fade},0,1));",
            f64::from(p.volume) / 100.0
        ));
    }
    if edit.parts_of(sound).next().is_none() && edit.cuts.is_empty() {
        return String::new();
    }
    for c in &edit.cuts {
        let (from, to) = (at(c.start_ms), at(c.end_ms));
        let fade = JOIN_MS as f64 / 1000.0;
        gain.push_str(&format!(
            "st(0,ld(0)*clip(max(({from:.3})-t,t-({to:.3}))/{fade},0,1));"
        ));
    }
    // The volume changes only between blocks. With 8 samples in one the steps are 43 dB
    // below the sound, for the 20 ms of a fade.
    let volume = format!("asetnsamples=n=8:p=0,volume='{gain}ld(0)':eval=frame:precision=float");
    if edit.cuts.is_empty() {
        return format!(",{volume},asetnsamples=n=1024:p=0");
    }
    format!(",aresample=48000,{volume}{}", cut_sound(edit, start_ms))
}

/// The sound of a finished file.
struct SoundGraph {
    filters: String,
    /// Label in the graph and what the track holds; `None` for a mix.
    outputs: Vec<(String, Option<Sound>)>,
}

/// Audible tracks only: one mix, or one output for each. No outputs = no sound at all.
fn audio_filters(edit: &ClipEdit, sounds: &[Sound]) -> SoundGraph {
    let audible: Vec<(usize, Sound)> = sounds
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, s)| edit.gain(*s) > 0.0)
        .collect();
    let mut chains: Vec<String> = Vec::new();
    let apart = edit.separate_tracks || audible.len() == 1;
    let tempo = tempo_filter(edit);
    for (i, sound) in &audible {
        let end = if apart {
            format!("{tempo},{LIMITER}")
        } else {
            String::new()
        };
        chains.push(format!(
            "[0:a:{i}]{ALIGNED},volume={:.2}{}{end}[a{i}]",
            edit.gain(*sound),
            part_filter(edit, *sound, edit.start_ms)
        ));
    }
    let labels = audible.iter().map(|(i, _)| format!("[a{i}]"));
    let outputs = if apart {
        labels.zip(audible.iter().map(|(_, s)| Some(*s))).collect()
    } else if audible.is_empty() {
        Vec::new()
    } else {
        chains.push(format!(
            "{}amix=inputs={}:normalize=0:duration=longest{tempo},{LIMITER}[mix]",
            labels.collect::<String>(),
            audible.len()
        ));
        vec![("[mix]".to_owned(), None)]
    };
    SoundGraph {
        filters: chains.join(";"),
        outputs,
    }
}

fn seconds(ms: u64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

fn os<const N: usize>(args: [&str; N]) -> Vec<OsString> {
    args.map(Into::into).into()
}

fn raw_picture(
    ffmpeg: &Ffmpeg,
    args: Vec<OsString>,
    size: (u32, u32),
    bytes_per_pixel: usize,
) -> Result<Vec<u8>> {
    let mut data = ffmpeg.run(args)?;
    let expected = size.0 as usize * size.1 as usize * bytes_per_pixel;
    if data.len() < expected {
        return Err(Error::format("no picture at this position"));
    }
    data.truncate(expected);
    Ok(data)
}

/// The last frame starts one frame interval before the end.
fn last_picture(info: &MediaInfo) -> u64 {
    let interval = (1000.0 / info.fps.max(1.0)).ceil() as u64;
    info.duration_ms.saturating_sub(2 * interval)
}

fn one_picture_input(info: &MediaInfo, source: &Path, at_ms: u64) -> Vec<OsString> {
    held_input(info, source, at_ms).unwrap_or_else(|| {
        let mut args = os(["-ss", &seconds(at_ms), "-i"]);
        args.push(source.into());
        args
    })
}

/// The same picture as `frame`, but in the full size and as a file.
fn save_frame(ffmpeg: &Ffmpeg, source: &Path, edit: ClipEdit, at_ms: u64, to: &Path) -> Result<()> {
    let info = inspect(ffmpeg, source)?;
    let edit = edit.clamped(info.duration_ms);
    let at = last_picture(&info).min(at_ms);
    let mut args = os(["-loglevel", "error", "-nostdin"]);
    args.extend(one_picture_input(&info, source, at));
    let filters =
        held_filter(&info, 1000) + &video_filters(&edit, &info, crop_size(&edit, &info), at);
    args.extend(os(["-an", "-frames:v", "1", "-vf"]));
    args.push(format!("{filters},format=rgb24").into());
    args.extend(os(["-c:v", "png", "-f", "image2pipe", "-"]));
    let picture = ffmpeg.run(args)?;
    if !picture.ends_with(screenshot::PNG_END) {
        return Err(Error::format("no picture at this position"));
    }
    screenshot::write(&picture, to)
}

/// One finished frame as RGB24.
pub fn frame(
    ffmpeg: &Ffmpeg,
    path: &Path,
    edit: &ClipEdit,
    info: &MediaInfo,
    at_ms: u64,
    size: (u32, u32),
) -> Result<Vec<u8>> {
    let at = last_picture(info).min(at_ms);
    let mut args = os(["-loglevel", "error", "-nostdin"]);
    args.extend(one_picture_input(info, path, at));
    args.extend(os(["-an", "-frames:v", "1", "-vf"]));
    args.push((held_filter(info, 1000) + &video_filters(edit, info, size, at)).into());
    args.extend(os(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]));
    raw_picture(ffmpeg, args, size, 3)
}

/// From this length on, reading the whole file for a few pictures takes too long. Keyframes are
/// 2 s apart, so in a shorter clip neighbours would often be the same picture.
const SEEK_FROM_MS: u64 = 30_000;

/// `count` thumbnails side by side as RGB24, handed to `show` with their size. A long file
/// comes in parts: the same picture with more and more thumbnails, until `show` returns false.
pub fn filmstrip(
    ffmpeg: &Ffmpeg,
    path: &Path,
    info: &MediaInfo,
    count: u32,
    height: u32,
    mut show: impl FnMut(&[u8], (u32, u32)) -> bool,
) -> Result<()> {
    if info.duration_ms < SEEK_FROM_MS {
        let (data, size) = whole_strip(ffmpeg, path, info, count, height)?;
        show(&data, size);
        return Ok(());
    }
    let width = even(height * info.width / info.height.max(1));
    let cell = (width, even(height));
    let size = (width * count, cell.1);
    let (row, line) = (cell.0 as usize * 3, size.0 as usize * 3);
    let mut strip = vec![0; line * size.1 as usize];
    let mut found = Err(Error::format("no picture"));
    for i in 0..count {
        let at = info.duration_ms * u64::from(2 * i + 1) / u64::from(2 * count);
        let mut args = os(["-loglevel", "error", "-nostdin"]);
        // One keyframe; more threads would first wait for the pictures after it.
        args.extend(os(["-threads", "1", "-noaccurate_seek", "-ss"]));
        args.push(seconds(at).into());
        args.push("-i".into());
        args.push(path.into());
        args.extend(os(["-an", "-frames:v", "1", "-vf"]));
        args.push(format!("scale={}:{}", cell.0, cell.1).into());
        args.extend(os(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]));
        // A damaged place leaves a gap, not an empty timeline.
        let picture = match raw_picture(ffmpeg, args, cell, 3) {
            Ok(p) => p,
            Err(e) => {
                if found.is_err() {
                    found = Err(e);
                }
                continue;
            }
        };
        for (y, pixels) in picture.chunks_exact(row).enumerate() {
            let start = y * line + i as usize * row;
            strip[start..start + row].copy_from_slice(pixels);
        }
        found = Ok(());
        if !show(&strip, size) {
            break;
        }
    }
    found
}

fn whole_strip(
    ffmpeg: &Ffmpeg,
    path: &Path,
    info: &MediaInfo,
    count: u32,
    height: u32,
) -> Result<(Vec<u8>, (u32, u32))> {
    let width = even(height * info.width / info.height.max(1));
    let size = (width * count, even(height));
    let rate = f64::from(count) / (info.duration_ms.max(1) as f64 / 1000.0);
    let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
    args.push(path.into());
    args.extend(os(["-an", "-frames:v", "1", "-vf"]));
    args.push(
        format!(
            "{}fps={rate:.6}:start_time=0,scale={width}:{},tile={count}x1",
            held_filter(info, info.duration_ms),
            size.1
        )
        .into(),
    );
    args.extend(os(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]));
    raw_picture(ffmpeg, args, size, 3).map(|d| (d, size))
}

/// Waveform of one audio track as RGBA with a transparent background.
pub fn waveform(
    ffmpeg: &Ffmpeg,
    path: &Path,
    track: u32,
    color: u32,
    size: (u32, u32),
) -> Result<Vec<u8>> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
    args.push(path.into());
    args.push("-filter_complex".into());
    args.push(
        format!(
            "[0:a:{track}]{ALIGNED},aformat=channel_layouts=mono,showwavespic=s={}x{}:colors=0x{color:06x}:\
             scale=sqrt,format=rgba[w]",
            size.0, size.1
        )
        .into(),
    );
    args.extend(os(["-map", "[w]", "-frames:v", "1"]));
    args.extend(os(["-f", "rawvideo", "-pix_fmt", "rgba", "-"]));
    raw_picture(ffmpeg, args, size, 4)
}

/// A waveform with nothing but the line of silence, one or two pixels high.
pub fn is_silent(wave: &[u8], (width, height): (u32, u32)) -> bool {
    let row = width as usize * 4;
    let middle = height as usize / 2;
    let rows = wave.chunks_exact(row).enumerate();
    rows.filter(|(y, _)| y.abs_diff(middle) > 1)
        .all(|(_, line)| line.as_chunks::<4>().0.iter().all(|p| p[3] == 0))
}

pub struct FfmpegClipEditor {
    ffmpeg: Ffmpeg,
    probe: Arc<FfmpegEncoderProbe>,
}

impl FfmpegClipEditor {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self {
            probe: Arc::new(FfmpegEncoderProbe::new(ffmpeg.clone())),
            ffmpeg,
        }
    }

    /// H.264 plays everywhere; rendering may use the CPU because nothing waits in real time.
    fn encoder(probe: &FfmpegEncoderProbe) -> Result<&'static str> {
        let mut caps = probe.capabilities()?;
        caps.retain(|c| c.backend != EncoderBackend::Vaapi);
        let backend = select_encoder(EncoderChoice::AutoHardware, Codec::H264, true, &caps)?;
        encoder_name(backend, Codec::H264).ok_or_else(|| Error::unsupported("H.264 encoding"))
    }

    fn arguments(
        source: &Path,
        edit: &ClipEdit,
        info: &MediaInfo,
        encoder: Option<&str>,
        destination: &Path,
    ) -> Result<Vec<OsString>> {
        let sound = audio_filters(edit, &info.sounds);
        let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
        let mut graph = Vec::new();
        let held = encoder.and_then(|_| held_input(info, source, edit.start_ms));
        if encoder.is_some() {
            args.extend(os(["-ss", &seconds(edit.start_ms)]));
            args.extend(os(["-t", &seconds(edit.span_ms())]));
            graph.push(format!(
                "[{}:v:0]{}{}{}[v]",
                u8::from(held.is_some()),
                held_filter(info, edit.span_ms()),
                video_filters(edit, info, output_size(edit, info), edit.start_ms),
                time_filter(edit, info, edit.start_ms)
            ));
        }
        args.push("-i".into());
        args.push(source.into());
        args.extend(held.into_iter().flatten());
        graph.extend(Some(sound.filters).filter(|f| !f.is_empty()));
        if !graph.is_empty() {
            args.extend(os(["-filter_complex", &graph.join(";")]));
        }
        args.extend(os([
            "-map",
            if encoder.is_some() { "[v]" } else { "0:v:0" },
        ]));
        for (label, _) in &sound.outputs {
            args.extend(os(["-map", label]));
        }
        args.extend(info.titles(edit, &sound.outputs));
        args.extend(os(["-c:a", "aac", "-b:a", "192k"]));
        if let Some(encoder) = encoder {
            args.extend(Self::picture_arguments(source, edit, info, encoder)?);
        } else {
            args.extend(os(["-c:v", "copy"]));
        }
        args.extend(os(["-movflags", "+faststart", "-progress", "pipe:1"]));
        args.extend(os(["-f", "mp4"]));
        args.push(destination.into());
        Ok(args)
    }

    /// False when the picture has to be coded again, also because of the limit of the size.
    fn join(
        ffmpeg: &Ffmpeg,
        probe: &FfmpegEncoderProbe,
        files: (&Path, &Path),
        what: (&ClipEdit, &MediaInfo),
        progress: &RenderProgress,
        cancel: &CancellationToken,
    ) -> Result<bool> {
        const SOUND: u64 = 192_000;
        let (edit, info) = what;
        let limit = match edit.max_megabytes {
            0 => u64::MAX,
            megabytes => fit::limit_bytes(megabytes),
        };
        if edit.max_megabytes > 0 {
            let tracks = audio_filters(edit, &info.sounds).outputs.len() as u64;
            let sound = SOUND / 8 * tracks * edit.output_ms() / 1000;
            let picture = quick::picture_bytes(files.0, edit).unwrap_or(limit);
            if picture + sound > limit / 100 * 97 {
                return Ok(false);
            }
        }
        let made = quick::render(ffmpeg, probe, files, what, SOUND, progress, cancel)?;
        Ok(made && std::fs::metadata(files.1)?.len() <= limit)
    }

    fn picture_arguments(
        source: &Path,
        edit: &ClipEdit,
        info: &MediaInfo,
        encoder: &str,
    ) -> Result<Vec<OsString>> {
        let (cw, ch) = output_size(edit, info);
        // Keep the source quality per pixel, with headroom for the second generation.
        let source_rate = std::fs::metadata(source)?.len() * 8000 / info.duration_ms.max(1);
        let area = u64::from(cw) * u64::from(ch) * 100
            / (u64::from(info.width) * u64::from(info.height)).max(1);
        let rate = (source_rate * area / 100 * 6 / 5).clamp(2_000_000, 100_000_000);
        let mut args = os(["-c:v", encoder, "-pix_fmt", "yuv420p"]);
        for (flag, value) in [
            ("-b:v", rate),
            ("-maxrate", rate * 3 / 2),
            ("-bufsize", rate * 2),
        ] {
            args.push(flag.into());
            args.push(value.to_string().into());
        }
        Ok(args)
    }

    fn run(
        ffmpeg: &Ffmpeg,
        args: Vec<OsString>,
        length_ms: u64,
        progress: &RenderProgress,
        cancel: &CancellationToken,
    ) -> Result<()> {
        Self::run_fed(ffmpeg, args, length_ms, progress, cancel, None)
    }

    /// `feed` writes to the standard input of FFmpeg.
    fn run_fed(
        ffmpeg: &Ffmpeg,
        args: Vec<OsString>,
        length_ms: u64,
        progress: &RenderProgress,
        cancel: &CancellationToken,
        feed: Option<&Feed<'_>>,
    ) -> Result<()> {
        let mut child = ffmpeg
            .command()
            .args(args)
            .stdin(feed.map_or_else(Stdio::null, |_| Stdio::piped()))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let tail = StderrTail::default();
        let reader = child.stderr.take().map(|e| tail.spawn_reader(e));
        // Milliseconds from the start to the last sign of life.
        let begun = Instant::now();
        let heard = Arc::new(AtomicU64::new(0));
        let lines = child.stdout.take().map(|out| {
            let (heard, progress) = (Arc::clone(&heard), Arc::clone(progress));
            std::thread::spawn(move || {
                for line in BufReader::new(out)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    heard.store(begun.elapsed().as_millis() as u64, Ordering::Relaxed);
                    if let Some(us) = line
                        .strip_prefix("out_time_us=")
                        .and_then(|v| v.trim().parse::<f64>().ok())
                    {
                        progress((us / 1000.0 / length_ms.max(1) as f64).clamp(0.0, 1.0) as f32);
                    }
                }
            })
        });
        let pipe = child.stdin.take();
        let (status, fed) = std::thread::scope(|scope| {
            // The end of the process ends a write that hangs.
            let feeder = feed
                .zip(pipe)
                .map(|(feed, mut pipe)| scope.spawn(move || feed(&mut pipe)));
            let status = wait_unless(&mut child, || {
                let last = Duration::from_millis(heard.load(Ordering::Relaxed));
                if cancel.is_cancelled() {
                    Some(Error::Cancelled)
                } else {
                    (begun.elapsed().saturating_sub(last) > PATIENCE).then(hangs)
                }
            });
            let fed = feeder.map_or(Ok(()), |f| {
                f.join()
                    .unwrap_or_else(|_| Err(Error::backend("writer panicked")))
            });
            (status, fed)
        });
        for thread in [lines, reader].into_iter().flatten() {
            let _ = thread.join();
        }
        let status = status?;
        if status.success() {
            fed
        } else {
            Err(Error::backend(
                tail.summary().unwrap_or_else(|| "render failed".into()),
            ))
        }
    }
}

#[async_trait]
impl ClipEditor for FfmpegClipEditor {
    async fn render(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip> {
        let ffmpeg = self.ffmpeg.clone();
        let probe = Arc::clone(&self.probe);
        tokio::task::spawn_blocking(move || {
            let info = inspect(&ffmpeg, &source)?;
            let edit = edit.clamped(info.duration_ms).tight();
            // Without a change of the picture only the sound is made again: fast and lossless.
            let limited = edit.max_megabytes > 0;
            let begun = Instant::now();
            let part = temp_path(&destination);
            let keeps = edit.keeps_picture(info.duration_ms);
            // Nearly the same for a clip that is only shorter.
            let joined = !keeps && edit.only_shortens(info.duration_ms) && {
                let files = (source.as_path(), part.as_path());
                let made = Self::join(&ffmpeg, &probe, files, (&edit, &info), &progress, &cancel);
                if made.is_err() {
                    let _ = std::fs::remove_file(&part);
                }
                made?
            };
            let encoder = if limited || keeps || joined {
                None
            } else {
                // The first call probes real encoders, which takes a moment.
                Some(Self::encoder(&probe)?)
            };
            let made = if joined {
                Ok(())
            } else if limited {
                let encoder = || Self::encoder(&probe);
                let files = (source.as_path(), part.as_path());
                fit::render(&ffmpeg, encoder, files, &edit, &info, &progress, &cancel)
            } else {
                Self::arguments(&source, &edit, &info, encoder, &part)
                    .and_then(|args| Self::run(&ffmpeg, args, edit.output_ms(), &progress, &cancel))
            };
            let result = made.and_then(|()| put_in_place(&part, &destination));
            tracing::info!(
                clip = %label::clip(&source),
                encoder,
                joined,
                cuts = edit.cuts.len(),
                length_ms = edit.output_ms(),
                speed = edit.speed,
                texts = edit.texts.len(),
                ms = begun.elapsed().as_millis() as u64,
                done = result.is_ok(),
                "clip rendered"
            );
            if let Err(e) = result {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            let mut tracks = vec![TrackId::VIDEO];
            let mut programs = Vec::new();
            let known = info.named || edit.separate_tracks;
            for (_, holds) in audio_filters(&edit, &info.sounds).outputs {
                let holds = holds.filter(|_| known);
                tracks.push(match holds.and_then(|s| info.program(s)) {
                    // Numbered again: some may be missing in the new file.
                    Some(program) => {
                        programs.push(program.clone());
                        TrackId::program(programs.len() as u8 - 1)
                    }
                    None => holds.map_or(TrackId::MIXED, Sound::track),
                });
            }
            Ok(Clip {
                path: destination,
                duration: Duration::from_millis(edit.output_ms()),
                tracks,
                programs,
            })
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?
    }

    async fn compose(
        &self,
        parts: Composition,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip> {
        let ffmpeg = self.ffmpeg.clone();
        let probe = Arc::clone(&self.probe);
        tokio::task::spawn_blocking(move || {
            let encoder = || Self::encoder(&probe);
            let begun = Instant::now();
            let part = temp_path(&destination);
            let made = compose::render(&ffmpeg, encoder, &parts, &part, &progress, &cancel)
                .and_then(|length| put_in_place(&part, &destination).map(|()| length));
            if made.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            tracing::info!(
                clip = %label::clip(&parts.game.0),
                layout = ?parts.layout,
                limit_mb = parts.max_megabytes,
                ms = begun.elapsed().as_millis() as u64,
                done = made.is_ok(),
                "two pictures composed"
            );
            Ok(Clip {
                duration: Duration::from_millis(made?),
                path: destination,
                tracks: vec![TrackId::VIDEO, TrackId::MIXED],
                programs: Vec::new(),
            })
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?
    }

    async fn sound(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let ffmpeg = self.ffmpeg.clone();
        tokio::task::spawn_blocking(move || {
            let info = inspect(&ffmpeg, &source)?;
            let edit = edit.clamped(info.duration_ms).tight();
            let begun = Instant::now();
            let part = temp_path(&destination);
            let result = sound::arguments(&source, edit.clone(), &info, &part)
                .and_then(|args| Self::run(&ffmpeg, args, edit.output_ms(), &progress, &cancel))
                .and_then(|()| put_in_place(&part, &destination));
            if result.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            tracing::info!(
                clip = %label::clip(&source),
                length_ms = edit.output_ms(),
                ms = begun.elapsed().as_millis() as u64,
                done = result.is_ok(),
                "sound saved"
            );
            result
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?
    }

    async fn shrink(
        &self,
        source: PathBuf,
        megabytes: u32,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let ffmpeg = self.ffmpeg.in_background();
        let probe = Arc::clone(&self.probe);
        tokio::task::spawn_blocking(move || {
            let begun = Instant::now();
            let part = temp_path(&destination);
            let files = (source.as_path(), part.as_path());
            let encoder = || Self::encoder(&probe);
            let result = shrink::render(&ffmpeg, encoder, files, megabytes, &progress, &cancel)
                .and_then(|()| put_in_place(&part, &destination));
            if result.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            tracing::info!(
                clip = %label::clip(&source),
                limit_mb = megabytes,
                ms = begun.elapsed().as_millis() as u64,
                done = result.is_ok(),
                "smaller clip made"
            );
            result
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?
    }

    async fn remake(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<Clip> {
        let part = remake::part(&progress, 0.0, 0.9);
        let made = self
            .render(source, edit, destination.clone(), part, cancel.clone())
            .await?;
        let ffmpeg = self.ffmpeg.clone();
        let checked = tokio::task::spawn_blocking(move || {
            let part = remake::part(&progress, 0.9, 1.0);
            remake::check(&ffmpeg, made, &part, &cancel)
        });
        let checked = checked.await.map_err(|e| Error::backend(e.to_string()))?;
        if checked.is_err() {
            let _ = std::fs::remove_file(&destination);
        }
        checked
    }

    async fn frame(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        at_ms: u64,
        destination: PathBuf,
    ) -> Result<()> {
        let ffmpeg = self.ffmpeg.clone();
        tokio::task::spawn_blocking(move || save_frame(&ffmpeg, &source, edit, at_ms, &destination))
            .await
            .map_err(|e| Error::backend(e.to_string()))?
    }

    async fn gif(
        &self,
        source: PathBuf,
        edit: ClipEdit,
        destination: PathBuf,
        progress: RenderProgress,
        cancel: CancellationToken,
    ) -> Result<()> {
        let ffmpeg = self.ffmpeg.clone();
        tokio::task::spawn_blocking(move || {
            let info = inspect(&ffmpeg, &source)?;
            let edit = edit.clamped(info.duration_ms).tight();
            let begun = Instant::now();
            let part = temp_path(&destination);
            let files = (source.as_path(), part.as_path());
            let result = gif::render(&ffmpeg, files, &edit, &info, &progress, &cancel)
                .and_then(|()| put_in_place(&part, &destination));
            if result.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            tracing::info!(
                clip = %label::clip(&source),
                length_ms = edit.output_ms(),
                ms = begun.elapsed().as_millis() as u64,
                done = result.is_ok(),
                "gif rendered"
            );
            result
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clip with three programs through every way of making a file of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn programs_keep_their_names_in_every_file() {
        use medalcraft_core::media::{ClipMuxer, MuxOptions};
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let (packets, names) = crate::record::tests::with_programs(&ffmpeg, 6);
        let options = crate::record::tests::options(names);
        let source = dir.path().join("a.mp4");
        let muxer = crate::mux::FfmpegClipMuxer::new(ffmpeg.clone());
        let clip = muxer
            .write(packets.clone(), source.clone(), options.clone())
            .await
            .unwrap();
        let files = |programs: &[Program]| -> Vec<String> {
            programs.iter().map(|p| p.file.clone()).collect()
        };
        assert_eq!(files(&clip.programs), ["witcher3.exe", "chrome.exe"]);
        let info = inspect(&ffmpeg, &source).unwrap();
        assert_eq!(
            (&info.tracks(), &info.programs),
            (&clip.tracks, &clip.programs)
        );

        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let render = async |name: &str, edit: ClipEdit| {
            let (to, cancel) = (dir.path().join(name), CancellationToken::new());
            let made = editor
                .render(source.clone(), edit, to.clone(), Arc::new(|_| {}), cancel)
                .await
                .unwrap();
            let read = inspect(&ffmpeg, &to).unwrap();
            assert_eq!(read.audio_tracks as usize, made.tracks.len() - 1);
            if read.named {
                assert_eq!(
                    (&read.tracks(), &read.programs),
                    (&made.tracks, &made.programs)
                );
            }
            read
        };
        let whole = ClipEdit::whole(6_000);
        // Without the game: Chrome becomes the first program of the new file.
        let mut edit = ClipEdit {
            separate_tracks: true,
            speed: 200,
            ..whole.clone()
        };
        edit.set_muted(Sound::Program(0), true);
        let read = render("b.mp4", edit.clone()).await;
        assert_eq!(files(&read.programs), ["chrome.exe"]);
        assert_eq!(read.sounds, [Sound::Program(0), Sound::Microphone]);
        // With a limit of the size, and the picture made again.
        edit.max_megabytes = 1;
        edit.set_muted(Sound::Program(0), false);
        let read = render("c.mp4", edit).await;
        assert_eq!(files(&read.programs), ["witcher3.exe", "chrome.exe"]);
        // One mix has no names.
        let read = render("d.mp4", whole.clone()).await;
        assert_eq!((read.audio_tracks, read.named), (1, false));

        // The mix is exactly the sum of what is heard: the game only from the third second.
        let mut edit = whole;
        edit.hear_only(&[Sound::Program(0)]);
        edit.set_volume(Sound::Program(0), 50);
        render("e.mp4", edit).await;
        let args = [
            "-loglevel",
            "error",
            "-i",
            "e.mp4",
            "-f",
            "f32le",
            "-ac",
            "1",
            "-",
        ];
        let args = args.map(|a| match a {
            "e.mp4" => dir.path().join(a).into_os_string(),
            a => a.into(),
        });
        let raw = ffmpeg.run(args).unwrap();
        let samples: Vec<f32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let peak = |from: usize, to: usize| {
            samples[from * 48_000..to * 48_000]
                .iter()
                .fold(0.0f32, |m, s| m.max(s.abs()))
        };
        assert!(peak(0, 2) < 0.001, "{}", peak(0, 2));
        // `sine` has an amplitude of 1/8.
        assert!((peak(4, 5) - 0.0625).abs() < 0.01, "{}", peak(4, 5));

        // One mix instead of the tracks, straight from the recording.
        let mixed = MuxOptions {
            mix_audio: true,
            ..options
        };
        let clip = muxer
            .write(packets, dir.path().join("f.mp4"), mixed)
            .await
            .unwrap();
        assert_eq!(clip.tracks, [TrackId::VIDEO, TrackId::MIXED]);
        assert!(clip.programs.is_empty());
    }

    use medalcraft_core::edit::{Ratio, TextOverlay};

    /// Red, then nothing new for a second and a half, then blue; the file ends a second after
    /// the last picture.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_that_stays_is_there_until_the_next_one() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("second.mp4");
        let picture = "color=red:s=320x240:r=30:d=4,\
                       drawbox=color=blue:t=fill:enable='gte(t,2.5)',\
                       select='lt(t,1)+between(t,2.5,3)'";
        let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i", picture]);
        args.extend(os(["-f", "lavfi", "-i", "sine=440:r=48000:d=4"]));
        args.extend(os([
            "-fps_mode",
            "passthrough",
            "-c:v",
            "libx264",
            "-g",
            "60",
        ]));
        let name = format!("handler_name={}30", crate::mux::HELD);
        args.extend(os(["-bf", "0", "-c:a", "aac", "-metadata:s:v:0", &name]));
        args.push((&source).into());
        ffmpeg.run(args).unwrap();
        let info = inspect(&ffmpeg, &source).unwrap();
        assert!(info.held && info.fps == 30.0, "{info:?}");

        let is_red = |path: &Path, info: &MediaInfo, at| {
            let whole = ClipEdit::whole(info.duration_ms);
            let data = frame(&ffmpeg, path, &whole, info, at, (32, 24)).unwrap();
            data[0] > data[2]
        };
        let red = [0, 900, 1500, 2400].map(|at| is_red(&source, &info, at));
        let blue = [2600, 3500, 4000].map(|at| !is_red(&source, &info, at));
        assert_eq!((red, blue), ([true; 4], [true; 3]));

        // The finished file has every picture, with and without a limit of the size.
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        for max_megabytes in [0, 10] {
            let edit = ClipEdit {
                start_ms: 1500,
                end_ms: 3800,
                max_megabytes,
                ..ClipEdit::default()
            };
            let to = dir.path().join(format!("{max_megabytes}.mp4"));
            let progress: RenderProgress = Arc::new(|_| {});
            let cancel = CancellationToken::new();
            let made = editor.render(source.clone(), edit, to.clone(), progress, cancel);
            made.await.unwrap();
            let info = inspect(&ffmpeg, &to).unwrap();
            assert!(
                info.duration_ms.abs_diff(2300) < 60 && !info.held,
                "{info:?}"
            );
            assert!((info.fps - 30.0).abs() < 0.5, "{info:?}");
            let red = [0, 500, 900].map(|at| is_red(&to, &info, at));
            assert_eq!(red, [true; 3]);
            assert!(!is_red(&to, &info, 1100) && !is_red(&to, &info, 2200));
        }
    }

    fn hd() -> MediaInfo {
        MediaInfo {
            layers: None,
            duration_ms: 10_000,
            width: 1920,
            height: 1080,
            fps: 60.0,
            audio_tracks: 2,
            sounds: Sound::unnamed(2),
            programs: Vec::new(),
            named: false,
            held: false,
            codec: "h264".into(),
        }
    }

    #[test]
    fn parses_ffmpeg_banner() {
        let text = "Input #0, mov,mp4, from 'x':
  Duration: 00:01:18.05, start: 0.000000, bitrate: 16 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709), 1920x1080 [SAR 1:1 DAR 16:9], 15904 kb/s, 59.94 fps, 60 tbr (default)
  Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz, stereo
  Stream #0:2[0x3](und): Audio: aac (LC), 48000 Hz, stereo
";
        let i = parse_info(text).unwrap();
        assert_eq!((i.duration_ms, i.width, i.height), (78_050, 1920, 1080));
        assert_eq!((i.audio_tracks, i.codec.as_str()), (2, "h264"));
        assert!((i.fps - 59.94).abs() < 0.01);
        assert!(parse_info("Stream #0:0: Audio: mp3").is_none());
        let phone = "Stream #0:0: Video: hevc (Main), yuv420p, 1920x1080, 29.97 fps
      Side data:
        Display Matrix: rotation of -90.00 degrees
  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo
";
        let i = parse_info(phone).unwrap();
        assert_eq!((i.width, i.height, i.audio_tracks), (1080, 1920, 1));
        let named = "Stream #0:0: Video: h264, yuv420p, 1920x1080, 60 fps
      Metadata:
        handler_name    : VideoHandler
  Stream #0:1: Audio: aac (LC), 48000 Hz, stereo
      Metadata:
        title           : Rozmowa
        handler_name    : SoundHandler
  Stream #0:2: Audio: aac (LC), 48000 Hz, stereo
      Metadata:
        handler_name    : Gra
";
        let i = parse_info(named).unwrap();
        assert_eq!(i.sounds, [Sound::Voice, Sound::Game]);
        assert_eq!(
            i.tracks(),
            [TrackId::VIDEO, TrackId::VOICE, TrackId::GAME_AUDIO]
        );
    }

    #[test]
    fn crops_and_fits() {
        let mut e = ClipEdit::whole(10_000);
        assert_eq!(crop_rect(&e, &hd()), (1920, 1080, 0, 0));
        e.ratio = Ratio::Vertical;
        e.pan = 100;
        assert_eq!(crop_rect(&e, &hd()), (606, 1080, 1314, 0));
        assert_eq!(fit((1920, 1080), (1000, 1000)), (1000, 562));
        assert_eq!(fit((640, 360), (4000, 4000)), (640, 360));
    }

    #[test]
    fn silent_mix_has_no_audio() {
        let mut e = ClipEdit::whole(1);
        let outputs = |e: &ClipEdit| -> Vec<Option<Sound>> {
            let made = audio_filters(e, &Sound::ALL).outputs.into_iter();
            made.map(|(_, holds)| holds).collect()
        };
        assert_eq!(outputs(&e), [None]);
        e.separate_tracks = true;
        assert_eq!(outputs(&e), Sound::ALL.map(Some));
        e.mic_muted = true;
        e.voice_volume = 0;
        assert_eq!(outputs(&e), [Some(Sound::Game)]);
        e.separate_tracks = false;
        assert_eq!(outputs(&e), [Some(Sound::Game)]);
        e.game_volume = 0;
        assert!(outputs(&e).is_empty());
        assert!(audio_filters(&ClipEdit::whole(1), &[]).outputs.is_empty());
    }

    async fn rendered(editor: &FfmpegClipEditor, from: &Path, edit: &ClipEdit, to: &Path) -> Clip {
        let (from, to, edit) = (from.into(), to.into(), edit.clone());
        let progress: RenderProgress = Arc::new(|_| {});
        let made = editor.render(from, edit, to, progress, CancellationToken::new());
        made.await.unwrap()
    }

    /// Left channel of a track.
    pub(super) fn pcm(ffmpeg: &Ffmpeg, path: &Path, track: usize) -> Vec<f32> {
        let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
        args.push(path.into());
        args.extend(os([
            "-map",
            &format!("0:a:{track}"),
            "-ac",
            "1",
            "-ar",
            "48000",
        ]));
        args.extend(os(["-f", "f32le", "-"]));
        let bytes = ffmpeg.run(args).unwrap();
        let samples = bytes.as_chunks::<4>().0.iter();
        samples.map(|b| f32::from_le_bytes(*b)).collect()
    }

    pub(super) fn tone(samples: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in samples.iter().enumerate() {
            let a = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
            re += s * a.cos();
            im += s * a.sin();
        }
        2.0 * re.hypot(im) / samples.len() as f32
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_of_a_clip_has_its_full_size_and_its_edit() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source ż.mp4");
        // Black for one second, then white.
        let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
        let picture = "color=black:s=640x360:r=30:d=2,drawbox=color=white:t=fill:enable=gte(t\\,1)";
        args.push(picture.into());
        args.extend(os(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-q:v", "2"]));
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let mut edit = ClipEdit::whole(2_000);
        let cases = [
            (900, Ratio::Original, (640, 360), false),
            (1_000, Ratio::Original, (640, 360), true),
            // The end of the clip is behind its last picture.
            (2_000, Ratio::Square, (360, 360), true),
        ];
        for (at, ratio, size, white) in cases {
            edit.ratio = ratio;
            let to = dir.path().join(format!("{at}.png"));
            let made = editor.frame(source.clone(), edit.clone(), at, to.clone());
            made.await.unwrap();
            let info = inspect(&ffmpeg, &to).unwrap();
            assert_eq!((info.width, info.height), size);
            assert_eq!(info.codec, "png");
            let mut args = os(["-loglevel", "error", "-i"]);
            args.push(to.into());
            args.extend(os([
                "-vf",
                "scale=1:1",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ]));
            assert_eq!(ffmpeg.run(args).unwrap()[0] > 128, white, "{at}");
        }
        let never = dir.path().join("never.png");
        let missing = editor.frame(dir.path().join("x.mp4"), edit, 0, never.clone());
        assert!(missing.await.is_err() && !never.exists());
    }

    /// The picture turns white and a tone of 440 Hz begins in the same moment.
    #[tokio::test(flavor = "multi_thread")]
    async fn another_speed_keeps_the_pitch_and_the_sound_with_the_picture() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
        let picture = "color=black:s=160x90:r=30:d=6,drawbox=color=white:t=fill:enable=gte(t\\,3)";
        args.push(picture.into());
        for hz in [440, 880] {
            args.extend(os(["-f", "lavfi", "-i"]));
            let tone = format!("0.3*sin(2*PI*{hz}*t)*gte(t\\,3)");
            args.push(format!("aevalsrc={tone}:s=48000:d=6").into());
        }
        args.extend(os(["-map", "0", "-map", "1", "-map", "2"]));
        args.extend(os(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-c:a", "aac"]));
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        for speed in medalcraft_core::edit::SPEEDS {
            for (separate_tracks, max_megabytes) in [(false, 0), (true, 0), (false, 10)] {
                if max_megabytes > 0 && speed != 50 {
                    continue;
                }
                let edit = ClipEdit {
                    start_ms: 1_000,
                    speed,
                    separate_tracks,
                    max_megabytes,
                    ..ClipEdit::whole(5_000)
                };
                let to = dir.path().join(format!("{speed}-{separate_tracks}.mp4"));
                let made = rendered(&editor, &source, &edit, &to).await;
                let length = 400_000 / u64::from(speed);
                let info = inspect(&ffmpeg, &to).unwrap();
                assert_eq!(made.duration.as_millis() as u64, length);
                assert!(info.duration_ms.abs_diff(length) < 100, "{speed}: {info:?}");
                assert!((info.fps - 30.0).abs() < 0.1, "{speed}: {info:?}");

                let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
                args.push(to.clone().into());
                args.extend(os(["-vf", "scale=1:1", "-pix_fmt", "gray"]));
                args.extend(os(["-f", "rawvideo", "-"]));
                let pictures = ffmpeg.run(args).unwrap();
                let white = pictures.iter().position(|p| *p > 128).unwrap() as f64 / 30.0;
                let sound = pcm(&ffmpeg, &to, 0);
                let heard = sound.iter().position(|s| s.abs() > 0.1).unwrap() as f64 / 48_000.0;
                let wanted = 200.0 / f64::from(speed);
                assert!((white - wanted).abs() < 0.07, "{speed}: picture at {white}");
                // Slowed sound is made of pieces that overlap, so a beginning spreads a little.
                let near = 0.06 + 2.0 / f64::from(speed);
                assert!((heard - white).abs() < near, "{speed}: {heard}, {white}");
                let middle = &sound[sound.len() * 3 / 4..][..9_600];
                let (own, octave) = (
                    tone(middle, 440.0),
                    tone(middle, 440.0 * speed as f32 / 100.0),
                );
                assert!(own > 0.2, "{speed}: {own}");
                assert!(speed == 100 || octave < own * if speed == 200 { 1.2 } else { 0.2 });
            }
        }
    }

    /// The conversation begins 2 s after the picture: it stays there in a mix, in a track of
    /// its own and on the time line.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_track_that_begins_later_stays_in_its_place() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let command = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=4 \
            -f lavfi -i sine=440:r=48000:d=4 -itsoffset 2 -f lavfi -i sine=1000:r=48000:d=2 \
            -map 0 -map 1 -map 2 -metadata:s:a:0 handler_name=Gra \
            -metadata:s:a:1 handler_name=Rozmowa -pix_fmt yuv420p -c:v mpeg4 -c:a aac";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        for (separate, track) in [(false, 0), (true, 1)] {
            let mut edit = ClipEdit::whole(4_000);
            edit.start_ms = 500;
            edit.separate_tracks = separate;
            let out = dir.path().join(format!("{separate}.mp4"));
            rendered(&editor, &source, &edit, &out).await;
            let sound = pcm(&ffmpeg, &out, track);
            let at = |ms: usize| tone(&sound[ms * 48..ms * 48 + 4_800], 1_000.0);
            assert!(at(1_300) < 0.004, "{separate}: {}", at(1_300));
            assert!(
                (at(1_600) - 0.125).abs() < 0.01,
                "{separate}: {}",
                at(1_600)
            );
        }
        let (width, height) = (200, 40);
        let wave = waveform(&ffmpeg, &source, 1, 0x8b_6c_f0, (width, height)).unwrap();
        let above = &wave[(16 * width * 4) as usize..][..(width * 4) as usize];
        let seen = |x: usize| above[x * 4 + 3] > 0;
        assert!(!seen(90) && seen(110));
    }

    /// Three named tracks: louder, quieter and silent parts, apart and in one mix.
    #[tokio::test(flavor = "multi_thread")]
    async fn renders_parts_of_tracks() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let command = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=6 \
            -f lavfi -i sine=440:r=48000:d=6 -f lavfi -i sine=1000:r=48000:d=6 \
            -f lavfi -i sine=2500:r=48000:d=6 -map 0 -map 1 -map 2 -map 3 \
            -metadata:s:a:0 handler_name=Gra -metadata:s:a:1 handler_name=Rozmowa \
            -metadata:s:a:2 handler_name=Mikrofon -pix_fmt yuv420p -c:v mpeg4 -c:a aac -b:a 192k";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let info = inspect(&ffmpeg, &source).unwrap();
        assert_eq!((&info.sounds[..], info.named), (&Sound::ALL[..], true));

        let part = |start_ms, end_ms, volume| medalcraft_core::edit::VolumePart {
            sound: Sound::Voice,
            start_ms,
            end_ms,
            volume,
        };
        let mut edit = ClipEdit::whole(info.duration_ms);
        edit.volume_parts = vec![part(2_000, 3_000, 0), part(4_000, 5_000, 150)];
        edit.separate_tracks = true;
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let apart = dir.path().join("apart.mp4");
        let clip = rendered(&editor, &source, &edit, &apart).await;
        assert_eq!(clip.tracks, info.tracks());
        let made = inspect(&ffmpeg, &apart).unwrap();
        // The picture is the same, not a new one.
        assert_eq!((&made.sounds, made.codec.as_str()), (&info.sounds, "mpeg4"));
        let voice = pcm(&ffmpeg, &apart, 1);
        let at = |ms: usize| tone(&voice[ms * 48..ms * 48 + 4_800], 1_000.0);
        for (ms, level) in [
            (1_000, 0.125),
            (2_100, 0.0),
            (2_850, 0.0),
            (3_200, 0.125),
            (4_400, 0.1875),
        ] {
            assert!((at(ms) - level).abs() < 0.004, "{ms}: {}", at(ms));
        }
        // No click at the edges: nothing but the tone, also in the 40 ms around them.
        for ms in [1_975, 2_995, 3_975, 4_995] {
            let around = &voice[ms * 48..(ms + 30) * 48];
            let steepest = around
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(
                steepest < 0.19 * std::f32::consts::TAU / 48.0 * 1.15,
                "{ms}: {steepest}"
            );
        }
        assert!((tone(&pcm(&ffmpeg, &apart, 0)[110_000..120_000], 440.0) - 0.125).abs() < 0.004);

        // The same edit as one mix, cut and with a new picture.
        edit.separate_tracks = false;
        edit.start_ms = 1_500;
        edit.mic_muted = true;
        let mix = dir.path().join("mix.mp4");
        assert_eq!(
            rendered(&editor, &source, &edit, &mix).await.tracks,
            [TrackId::VIDEO, TrackId::MIXED]
        );
        assert_eq!(inspect(&ffmpeg, &mix).unwrap().audio_tracks, 1);
        let mix = pcm(&ffmpeg, &mix, 0);
        let at = |ms: usize, hz| tone(&mix[(ms - 1_500) * 48..(ms - 1_500) * 48 + 4_800], hz);
        assert!((at(1_700, 1_000.0) - 0.125).abs() < 0.004);
        assert!(at(2_050, 1_000.0) < 0.002 && at(2_900, 1_000.0) < 0.002);
        assert!((at(3_050, 1_000.0) - 0.125).abs() < 0.004);
        assert!((at(2_500, 440.0) - 0.125).abs() < 0.004 && at(2_500, 2_500.0) < 0.002);

        // Without any change several tracks still become one, for programs that play the first.
        let all = dir.path().join("all.mp4");
        rendered(&editor, &source, &ClipEdit::whole(info.duration_ms), &all).await;
        let all = pcm(&ffmpeg, &all, 0);
        for hz in [440.0, 1_000.0, 2_500.0] {
            assert!((tone(&all[48_000..96_000], hz) - 0.125).abs() < 0.004);
        }
    }

    /// Runs only where FFmpeg is installed.
    #[tokio::test(flavor = "multi_thread")]
    async fn renders_an_edited_clip() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let command = "-loglevel error -y -f lavfi -i testsrc2=s=640x360:r=30:d=4 \
            -f lavfi -i sine=440:d=4 -f lavfi -i sine=880:d=4 \
            -map 0 -map 1 -map 2 -pix_fmt yuv420p -c:v mpeg4";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let info = inspect(&ffmpeg, &source).unwrap();
        assert_eq!((info.width, info.audio_tracks), (640, 2));

        let edit = ClipEdit {
            start_ms: 1_000,
            end_ms: 3_000,
            ratio: Ratio::Square,
            saturation: 0,
            texts: vec![TextOverlay {
                text: "50% ż: 'a', [b]; \\ x=1".into(),
                end_ms: 4_000,
                ..TextOverlay::default()
            }],
            ..ClipEdit::default()
        };
        // Past the end: the last frame. Saturation 0: every pixel is grey.
        let still = frame(&ffmpeg, &source, &edit, &info, 9_000, (180, 180)).unwrap();
        assert!(still.chunks(3).all(|p| p[0].abs_diff(p[2]) <= 4));
        let mut shown = Vec::new();
        filmstrip(&ffmpeg, &source, &info, 5, 40, |data, size| {
            shown.push((data.to_vec(), size));
            true
        })
        .unwrap();
        let (strip, size) = shown.pop().unwrap();
        assert_eq!(strip.len(), (size.0 * size.1 * 3) as usize);
        let wave = waveform(&ffmpeg, &source, 1, 0x8b_6c_f0, (200, 40)).unwrap();
        assert!(wave.chunks(4).any(|p| p[3] > 0) && wave.chunks(4).any(|p| p[3] == 0));

        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let out = dir.path().join("out.mp4");
        let clip = editor
            .render(
                source.clone(),
                edit.clone(),
                out.clone(),
                Arc::new(|_| {}),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(clip.duration, Duration::from_secs(2));
        let made = inspect(&ffmpeg, &out).unwrap();
        assert_eq!((made.width, made.height, made.audio_tracks), (360, 360, 1));
        assert!(made.duration_ms.abs_diff(2_000) < 120, "{made:?}");

        // The finished sound follows the sliders: half of the game, no microphone.
        let quiet = ClipEdit {
            game_volume: 50,
            mic_muted: true,
            ..edit.clone()
        };
        let mixed = dir.path().join("mixed.mp4");
        editor
            .render(
                source.clone(),
                quiet,
                mixed.clone(),
                Arc::new(|_| {}),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let samples = &pcm(&ffmpeg, &mixed, 0)[12_000..60_000];
        // lavfi's sine has an amplitude of 1/8.
        assert!(
            (tone(samples, 440.0) - 0.0625).abs() < 0.01,
            "{}",
            tone(samples, 440.0)
        );
        assert!(tone(samples, 880.0) < 0.002, "{}", tone(samples, 880.0));

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let other = dir.path().join("never.mp4");
        let result = editor
            .render(source, edit, other.clone(), Arc::new(|_| {}), cancelled)
            .await;
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!other.exists() && !temp_path(&other).exists());
    }
}
