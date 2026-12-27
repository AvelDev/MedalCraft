//! A short part of a clip as an animated GIF, for places that do not play videos.
//!
//! How large a GIF gets depends on what moves in it, so its size is measured and the
//! picture gets smaller until the file is below the limit.
use super::{
    FfmpegClipEditor, MediaInfo, crop_size, fit, held_filter, held_input, os, seconds, time_filter,
    video_filters,
};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, MAX_GIF_MS, RenderProgress},
};
use std::{ffi::OsString, path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

/// A GIF counts time in 1/100 s, so these are exact.
const SMOOTH: f32 = 20.0;
const FEW: f32 = 12.5;
/// Smaller than 192×108 nobody sees what happens.
const LEAST: f64 = 192.0 * 108.0;
const ATTEMPTS: u32 = 7;

/// Pixels to begin with.
fn first_area(megabytes: u32) -> f64 {
    match megabytes {
        ..=10 => 640.0 * 360.0,
        11..=25 => 800.0 * 450.0,
        _ => 960.0 * 540.0,
    }
}

fn arguments(
    source: &Path,
    edit: &ClipEdit,
    info: &MediaInfo,
    size: (u32, u32),
    fps: f32,
    destination: &Path,
) -> Vec<OsString> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
    if let Some(held) = held_input(info, source, edit.start_ms) {
        args.extend(held);
    } else {
        args.extend(os(["-ss", &seconds(edit.start_ms)]));
        args.extend(os(["-t", &seconds(edit.span_ms()), "-i"]));
        args.push(source.into());
    }
    // Colours chosen for this clip. An ordered pattern stands still where the picture does,
    // and only what has changed is written.
    let graph = format!(
        "[0:v:0]{}{}{},fps={fps},split[a][b];[a]palettegen=stats_mode=diff[p];\
         [b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[v]",
        held_filter(info, edit.span_ms()),
        video_filters(edit, info, size, edit.start_ms),
        time_filter(edit, info, edit.start_ms),
    );
    args.extend(os(["-filter_complex", &graph, "-map", "[v]"]));
    args.extend(os(["-loop", "0", "-progress", "pipe:1", "-f", "gif"]));
    args.push(destination.into());
    args
}

/// What to try after a file that was `over` times too large.
fn smaller(area: f64, fps: f32, over: f64) -> (f64, f32) {
    let mut keep = 0.9 / over;
    let mut slower = fps;
    if fps > FEW && keep < 0.7 {
        keep *= f64::from(fps / FEW);
        slower = FEW;
    }
    (area * keep.min(1.0), slower)
}

pub(super) fn render(
    ffmpeg: &Ffmpeg,
    (source, destination): (&Path, &Path),
    edit: &ClipEdit,
    info: &MediaInfo,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    if edit.output_ms() > MAX_GIF_MS + 100 {
        return Err(Error::unsupported("the part is too long for a GIF"));
    }
    let limit = fit::limit_bytes(edit.max_megabytes);
    let (w, h) = crop_size(edit, info);
    let whole = f64::from(w) * f64::from(h);
    let mut area = first_area(edit.max_megabytes).min(whole);
    let mut fps = info.fps.clamp(1.0, SMOOTH);
    for attempt in 1..=ATTEMPTS {
        let k = (area / whole).sqrt();
        let side = |v: u32| (f64::from(v) * k).ceil() as u32;
        let size = super::fit((w, h), (side(w), side(h)));
        let args = arguments(source, edit, info, size, fps, destination);
        FfmpegClipEditor::run(
            ffmpeg,
            args,
            edit.output_ms(),
            &Arc::clone(progress),
            cancel,
        )?;
        let bytes = std::fs::metadata(destination)?.len();
        tracing::debug!(
            attempt,
            limit,
            bytes,
            width = size.0,
            height = size.1,
            fps,
            "gif"
        );
        if bytes <= limit {
            return Ok(());
        }
        (area, fps) = smaller(area, fps, bytes as f64 / limit as f64);
        if area < LEAST.min(whole) {
            break;
        }
    }
    Err(Error::unsupported("the GIF is still larger than the limit"))
}

#[cfg(test)]
mod tests {
    use super::super::inspect;
    use super::*;
    use medalcraft_core::edit::{ClipEditor, Ratio};

    #[test]
    fn first_fewer_pictures_then_smaller_ones() {
        let (area, fps) = smaller(200_000.0, 20.0, 1.1);
        assert!(area < 170_000.0 && fps > 19.0, "{area} {fps}");
        let (area, fps) = smaller(200_000.0, 20.0, 1.8);
        assert!((area - 160_000.0).abs() < 1.0 && fps < 13.0, "{area} {fps}");
        assert!(smaller(200_000.0, 12.5, 2.0).0 < 100_000.0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_gif_moves_and_stays_below_the_limit() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source ż.mp4");
        // Noise in a part of the picture, which no GIF can store well.
        let command = "-loglevel error -y -f lavfi \
            -i testsrc2=s=1280x720:r=60:d=16,noise=alls=12:allf=t \
            -f lavfi -i sine=440:r=48000:d=16 -pix_fmt yuv420p -c:v mpeg4 -q:v 5 -c:a aac";
        let mut args: Vec<OsString> = command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let make = |edit: ClipEdit, name: &str| {
            let to = dir.path().join(name);
            let (progress, cancel): (RenderProgress, _) =
                (Arc::new(|_| {}), CancellationToken::new());
            let made = editor.gif(source.clone(), edit, to.clone(), progress, cancel);
            async move { made.await.map(|()| to) }
        };
        let edit = ClipEdit {
            start_ms: 2_000,
            end_ms: 5_000,
            ratio: Ratio::Square,
            max_megabytes: 3,
            ..ClipEdit::default()
        };
        let made = make(edit.clone(), "a.gif").await.unwrap();
        let bytes = std::fs::metadata(&made).unwrap().len();
        assert!((300_000..=3_000_000).contains(&bytes), "{bytes}");
        let data = std::fs::read(&made).unwrap();
        assert!(data.starts_with(b"GIF89a"));
        // Repeats for ever.
        assert!(
            data.windows(16)
                .any(|w| w == b"NETSCAPE2.0\x03\x01\x00\x00\x00")
        );
        let info = inspect(&ffmpeg, &made).unwrap();
        assert!(info.duration_ms.abs_diff(3_000) <= 100, "{info:?}");
        assert!(info.width == info.height && info.width >= 108, "{info:?}");

        let half = ClipEdit {
            speed: 50,
            max_megabytes: 50,
            ..edit.clone()
        };
        let made = make(half, "b.gif").await.unwrap();
        let info = inspect(&ffmpeg, &made).unwrap();
        assert!(info.duration_ms.abs_diff(6_000) <= 100, "{info:?}");

        let long = ClipEdit {
            end_ms: 14_000,
            ..edit
        };
        assert!(make(long, "c.gif").await.is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
    }
}
