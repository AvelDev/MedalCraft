//! Finished files that have to stay below a size, for chats that refuse larger ones.
//!
//! The length decides about the bit rate, the bit rate about the picture: a smaller one looks
//! better than a large one made of blocks. Below the smallest picture nothing is made.
use super::{
    FfmpegClipEditor, MediaInfo, audio_filters, crop_size, fit, held_filter, held_input, os,
    output_fps, output_size, seconds, time_filter, video_filters,
};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, RenderProgress},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};
use tokio_util::sync::CancellationToken;

/// The user can shorten the clip or choose a larger limit.
pub const TOO_LONG: &str = "the clip is too long for this file size";

/// Pictures to choose from: the largest area and the highest number of pictures in a second.
const STEPS: [(u32, f32); 6] = [
    (1920 * 1080, 60.0),
    (1600 * 900, 60.0),
    (1280 * 720, 60.0),
    (960 * 540, 60.0),
    (854 * 480, 30.0),
    (640 * 360, 30.0),
];
/// Bits that one pixel needs at 30 pictures in a second.
const BITS_PER_PIXEL: f64 = 0.055;
const SOUND: u64 = 128_000;
const LITTLE_SOUND: u64 = 96_000;
/// All tracks together get as much as this many. With a track for every program the picture
/// would have nothing left, and most of them are quiet most of the time.
const FULL_TRACKS: u64 = 3;
const LEAST_SOUND: u64 = 48_000;
/// From this rate of the whole file on there is enough for the better sound.
const ENOUGH: u64 = 1_200_000;
const ATTEMPTS: u32 = 4;

/// The shape of a file below the limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub size: (u32, u32),
    /// Set when the file has fewer pictures in a second than the clip.
    pub fps: Option<f32>,
    /// Bits in a second.
    pub video: u64,
    pub sound: u64,
}

/// Services count a megabyte in one of two ways; this is the smaller one.
pub fn limit_bytes(megabytes: u32) -> u64 {
    u64::from(megabytes) * 1_000_000
}

fn needed(area: u32, fps: f32) -> f64 {
    // Twice as many pictures do not need twice as much: they differ less.
    f64::from(area) * 30.0 * f64::from(fps / 30.0).sqrt() * BITS_PER_PIXEL
}

/// What is left for the picture and the sound in every second, without the index of the file.
fn total_rate(megabytes: u32, length_ms: u64) -> u64 {
    let bytes = limit_bytes(megabytes).saturating_sub(20_000) * 96 / 100;
    bytes * 8_000 / length_ms.max(1)
}

fn each_track(rate: u64, tracks: usize) -> u64 {
    rate.min((rate * FULL_TRACKS / tracks.max(1) as u64).max(LEAST_SOUND))
}

/// The longest clip that still looks well in a file of this size.
pub fn longest_ms(megabytes: u32, tracks: usize) -> u64 {
    let (area, fps) = STEPS[STEPS.len() - 1];
    let least = needed(area, fps) as u64 + each_track(LITTLE_SOUND, tracks) * tracks as u64;
    total_rate(megabytes, 1_000) * 1_000 / least
}

/// `None` when the clip is too long. `tracks` is the number of tracks of sound in the file.
pub fn plan(edit: &ClipEdit, info: &MediaInfo, tracks: usize) -> Option<Plan> {
    let source = output_size(edit, info);
    plan_of(
        edit.max_megabytes,
        edit.output_ms(),
        source,
        output_fps(edit, info),
        tracks,
    )
}

/// The same for any picture of this size.
pub(super) fn plan_of(
    megabytes: u32,
    length_ms: u64,
    source: (u32, u32),
    fps: f32,
    tracks: usize,
) -> Option<Plan> {
    let total = total_rate(megabytes, length_ms);
    let sound = if total >= ENOUGH { SOUND } else { LITTLE_SOUND };
    let sound = each_track(sound, tracks);
    let video = total.checked_sub(sound * tracks as u64)?;
    let area = source.0 * source.1;
    let fps = fps.max(1.0);
    STEPS.iter().find_map(|&(most, rate)| {
        let size = if area <= most {
            source
        } else {
            // The same shape inside an area.
            let k = (f64::from(most) / f64::from(area)).sqrt();
            let side = |v: u32| (f64::from(v) * k).ceil() as u32;
            fit(source, (side(source.0), side(source.1)))
        };
        let fewer = fps > rate * 1.05;
        let wanted = needed(area.min(most), if fewer { rate } else { fps });
        (video as f64 >= wanted).then_some(Plan {
            size,
            fps: fewer.then_some(rate),
            video,
            sound,
        })
    })
}

/// What to do with the picture.
#[derive(Clone, Copy)]
pub(super) enum Picture<'a> {
    Keep,
    /// The first of two passes only measures.
    Measure(&'a Path),
    Make {
        encoder: &'a str,
        pass: Option<&'a Path>,
    },
}

impl Picture<'_> {
    pub(super) fn is_measured(self) -> bool {
        matches!(self, Self::Measure(_))
    }

    /// How the picture is coded with this plan.
    pub(super) fn coder(self, plan: &Plan) -> Vec<OsString> {
        let coder = |name: &str, pass: Option<(&str, &Path)>| {
            let mut args = os(["-c:v", name, "-pix_fmt", "yuv420p"]);
            args.extend(os(["-b:v", &plan.video.to_string()]));
            if let Some((number, log)) = pass {
                args.extend(os(["-preset", "medium", "-pass", number, "-passlogfile"]));
                args.push(log.into());
            } else {
                args.extend(os(["-maxrate", &plan.video.to_string()]));
                args.extend(os(["-bufsize", &(plan.video * 2).to_string()]));
            }
            args
        };
        match self {
            Self::Keep => Vec::new(),
            Self::Measure(log) => coder("libx264", Some(("1", log))),
            Self::Make { encoder, pass } => coder(encoder, pass.map(|log| ("2", log))),
        }
    }
}

fn arguments(
    source: &Path,
    edit: &ClipEdit,
    info: &MediaInfo,
    plan: &Plan,
    picture: Picture,
    destination: &Path,
) -> Vec<OsString> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
    let mut graph = Vec::new();
    let mut held = None;
    if !matches!(picture, Picture::Keep) {
        held = held_input(info, source, edit.start_ms);
        args.extend(os(["-ss", &seconds(edit.start_ms)]));
        args.extend(os(["-t", &seconds(edit.span_ms())]));
        let filters = video_filters(edit, info, plan.size, edit.start_ms);
        let fps = plan.fps.map_or(String::new(), |f| format!(",fps={f}"));
        let speed = time_filter(edit, info, edit.start_ms);
        let first = held_filter(info, edit.span_ms());
        let input = u8::from(held.is_some());
        graph.push(format!("[{input}:v:0]{first}{filters}{speed}{fps}[v]"));
    }
    args.push("-i".into());
    args.push(source.into());
    args.extend(held.into_iter().flatten());
    let sound = audio_filters(edit, &info.sounds);
    let quiet = picture.is_measured();
    if !quiet && !sound.filters.is_empty() {
        graph.push(sound.filters);
    }
    if !graph.is_empty() {
        args.extend(os(["-filter_complex", &graph.join(";")]));
    }
    if matches!(picture, Picture::Keep) {
        args.extend(os(["-map", "0:v:0", "-c:v", "copy"]));
    } else {
        args.extend(os(["-map", "[v]"]));
    }
    args.extend(picture.coder(plan));
    args.extend(os(["-progress", "pipe:1"]));
    if quiet {
        args.extend(os(["-an", "-f", "null", "-"]));
        return args;
    }
    for (label, _) in &sound.outputs {
        args.extend(os(["-map", label]));
    }
    args.extend(info.titles(edit, &sound.outputs));
    args.extend(os(["-c:a", "aac", "-b:a", &plan.sound.to_string()]));
    args.extend(os(["-movflags", "+faststart", "-f", "mp4"]));
    args.push(destination.into());
    args
}

/// Notes of the first pass for the second one.
struct Notes(PathBuf);

impl Notes {
    fn new() -> Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("medalcraft-pass-{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
    fn file(&self) -> PathBuf {
        self.0.join("pass")
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The part of the progress between two fractions.
fn between(progress: &RenderProgress, from: f32, to: f32) -> RenderProgress {
    let progress = Arc::clone(progress);
    Arc::new(move |f| progress(from + (to - from) * f))
}

/// Makes `destination` with at most `edit.max_megabytes`. A file that is still too large is
/// made again with fewer bits, and one that cannot be small enough is an error.
pub(super) fn render(
    ffmpeg: &Ffmpeg,
    encoder: impl FnOnce() -> Result<&'static str>,
    (source, destination): (&Path, &Path),
    edit: &ClipEdit,
    info: &MediaInfo,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    let limit = limit_bytes(edit.max_megabytes);
    let tracks = audio_filters(edit, &info.sounds).outputs.len();
    let run = |args, part: RenderProgress| {
        FfmpegClipEditor::run(ffmpeg, args, edit.output_ms(), &part, cancel)
    };
    let small = || Ok::<_, Error>(std::fs::metadata(destination)?.len() <= limit);
    let source_bytes = std::fs::metadata(source)?.len();
    if edit.keeps_picture(info.duration_ms) && source_bytes <= limit {
        let plan = Plan {
            size: (info.width, info.height),
            fps: None,
            video: 0,
            sound: SOUND,
        };
        let args = arguments(source, edit, info, &plan, Picture::Keep, destination);
        run(args, Arc::clone(progress))?;
        if small()? {
            return Ok(());
        }
    }
    let mut plan = plan(edit, info, tracks).ok_or_else(|| Error::unsupported(TOO_LONG))?;
    // More bits than the clip itself has would only make the file larger.
    let area = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
    let own = source_bytes * 8_000 / info.duration_ms.max(1) * area(crop_size(edit, info))
        / area((info.width, info.height)).max(1);
    plan.video = plan.video.min((own * 3 / 2).max(2_000_000));
    let work = Work {
        limit,
        length_ms: edit.output_ms(),
        destination,
        progress,
        cancel,
    };
    make(ffmpeg, encoder, plan, &work, |plan, picture| {
        arguments(source, edit, info, plan, picture, destination)
    })
}

pub(super) struct Work<'a> {
    /// In bytes.
    pub limit: u64,
    pub length_ms: u64,
    pub destination: &'a Path,
    pub progress: &'a RenderProgress,
    pub cancel: &'a CancellationToken,
}

/// Runs FFmpeg with these arguments until the file is small enough.
pub(super) fn make(
    ffmpeg: &Ffmpeg,
    encoder: impl FnOnce() -> Result<&'static str>,
    mut plan: Plan,
    work: &Work,
    arguments: impl Fn(&Plan, Picture) -> Vec<OsString>,
) -> Result<()> {
    let limit = work.limit;
    let run = |args, part: RenderProgress| {
        FfmpegClipEditor::run(ffmpeg, args, work.length_ms, &part, work.cancel)
    };
    let listing = ffmpeg.run(["-encoders"])?;
    let exact =
        crate::encoder::parse_encoder_list(&String::from_utf8_lossy(&listing)).contains("libx264");
    let notes = exact.then(Notes::new).transpose()?;
    let log = notes.as_ref().map(Notes::file);
    let (encoder, first) = match &log {
        Some(log) => {
            let args = arguments(&plan, Picture::Measure(log));
            run(args, between(work.progress, 0.0, 0.4))?;
            ("libx264", 0.4)
        }
        None => (encoder()?, 0.0),
    };
    let pass = log.as_deref();
    for attempt in 1..=ATTEMPTS {
        let picture = Picture::Make { encoder, pass };
        run(
            arguments(&plan, picture),
            between(work.progress, first, 1.0),
        )?;
        let bytes = std::fs::metadata(work.destination)?.len();
        tracing::debug!(
            attempt,
            limit,
            bytes,
            width = plan.size.0,
            height = plan.size.1,
            fps = plan.fps,
            rate = plan.video,
            "file with a limit"
        );
        if bytes <= limit {
            return Ok(());
        }
        plan.video = (plan.video as f64 * limit as f64 / bytes as f64 * 0.93) as u64;
    }
    Err(Error::unsupported(
        "the file is still larger than the limit",
    ))
}

#[cfg(test)]
mod tests {
    use super::super::inspect;
    use super::*;
    use medalcraft_core::{
        edit::{ClipEditor, Ratio},
        media::Sound,
    };

    fn info(width: u32, height: u32, fps: f32, duration_ms: u64) -> MediaInfo {
        MediaInfo {
            layers: None,
            duration_ms,
            width,
            height,
            fps,
            audio_tracks: 1,
            sounds: vec![Sound::Game],
            programs: Vec::new(),
            named: false,
            held: false,
            codec: "h264".into(),
        }
    }

    fn limited(length_ms: u64, max_megabytes: u32) -> ClipEdit {
        ClipEdit {
            max_megabytes,
            ..ClipEdit::whole(length_ms)
        }
    }

    #[test]
    fn a_longer_clip_gets_a_smaller_picture() {
        let hd = info(1920, 1080, 60.0, 600_000);
        let size = |seconds: u64, mb| {
            plan(&limited(seconds * 1000, mb), &hd, 1).map(|p| (p.size.1, p.fps))
        };
        assert_eq!(size(10, 10), Some((1080, None)));
        assert_eq!(size(30, 10), Some((720, None)));
        assert_eq!(size(90, 10), Some((480, Some(30.0))));
        assert_eq!(size(300, 10), None);
        assert_eq!(size(300, 25), Some((360, Some(30.0))));
        assert_eq!(size(30, 50), Some((1080, None)));
        for mb in [10, 25, 50] {
            let longest = longest_ms(mb, 1);
            assert!(plan(&limited(longest - 500, mb), &hd, 1).is_some(), "{mb}");
            assert!(plan(&limited(longest + 500, mb), &hd, 1).is_none(), "{mb}");
        }
    }

    #[test]
    fn keeps_the_shape_and_never_enlarges() {
        let mut edit = limited(60_000, 10);
        edit.ratio = Ratio::Vertical;
        let tall = plan(&edit, &info(2560, 1440, 60.0, 60_000), 1)
            .unwrap()
            .size;
        let shape = f64::from(tall.0) / f64::from(tall.1);
        assert!(
            (shape - 9.0 / 16.0).abs() < 0.01 && tall.1 < 1440,
            "{tall:?}"
        );
        let little = plan(&limited(5_000, 50), &info(640, 360, 30.0, 5_000), 1).unwrap();
        assert_eq!((little.size, little.fps), ((640, 360), None));
    }

    async fn make(
        ffmpeg: &Ffmpeg,
        source: &Path,
        edit: &ClipEdit,
        to: &Path,
    ) -> Result<medalcraft_core::media::Clip> {
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let (from, to, edit) = (source.into(), to.into(), edit.clone());
        let progress: RenderProgress = Arc::new(|_| {});
        let cancel = CancellationToken::new();
        editor.render(from, edit, to, progress, cancel).await
    }

    /// Noise is the hardest picture there is; the file still has to be small enough.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_file_is_never_larger_than_the_limit() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source ż.mp4");
        let command = "-loglevel error -y -f lavfi \
            -i testsrc2=s=1280x720:r=60:d=30,noise=alls=60:allf=t \
            -f lavfi -i sine=440:r=48000:d=30 -f lavfi -i sine=880:r=48000:d=30 \
            -map 0 -map 1 -map 2 -pix_fmt yuv420p -c:v mpeg4 -q:v 6 -c:a aac";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let before = std::fs::metadata(&source).unwrap().len();

        let mut edit = limited(12_000, 1);
        edit.start_ms = 2_000;
        let out = dir.path().join("out.mp4");
        let clip = make(&ffmpeg, &source, &edit, &out).await.unwrap();
        let bytes = std::fs::metadata(&out).unwrap().len();
        assert!((500_000..=1_000_000).contains(&bytes), "{bytes}");
        let made = inspect(&ffmpeg, &out).unwrap();
        assert!(made.duration_ms.abs_diff(10_000) < 120, "{made:?}");
        assert_eq!((clip.duration.as_secs(), made.audio_tracks), (10, 1));
        assert!(made.width < 1280 && made.codec == "h264", "{made:?}");
        assert_eq!(std::fs::metadata(&source).unwrap().len(), before);

        // Too long: nothing is left behind.
        let never = dir.path().join("never.mp4");
        let error = make(&ffmpeg, &source, &limited(30_000, 1), &never).await;
        assert!(error.unwrap_err().to_string().contains(TOO_LONG));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);

        // A small clip keeps its picture; only its tracks become one.
        let small = dir.path().join("small.mp4");
        let command = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=3 \
            -f lavfi -i sine=440:r=48000:d=3 -f lavfi -i sine=880:r=48000:d=3 \
            -map 0 -map 1 -map 2 -pix_fmt yuv420p -c:v mpeg4 -c:a aac";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(small.clone().into());
        ffmpeg.run(args).unwrap();
        let length = inspect(&ffmpeg, &small).unwrap().duration_ms;
        let out = dir.path().join("small-out.mp4");
        make(&ffmpeg, &small, &limited(length, 10), &out)
            .await
            .unwrap();
        let made = inspect(&ffmpeg, &out).unwrap();
        assert_eq!((made.codec.as_str(), made.audio_tracks), ("mpeg4", 1));
    }
}
