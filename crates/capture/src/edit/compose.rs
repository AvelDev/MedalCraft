//! One film of the two pictures of a clip.
use super::{
    FfmpegClipEditor, MediaInfo, audio_filters, crop_rect, crop_size, even, filters_of, fit,
    fit::{Picture, Plan, TOO_LONG, Work},
    held_filter, held_input, inspect,
    layers::LABEL,
    os, output_fps, output_size, seconds, time_filter,
};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, Composition, Inset, Layout, RenderProgress},
};
use std::{ffi::OsString, path::Path};
use tokio_util::sync::CancellationToken;

/// Every encoder and player takes films of this size.
const LARGEST: (u32, u32) = (3840, 2160);

#[derive(Debug, PartialEq, Eq)]
struct Places {
    game: (u32, u32),
    second: (u32, u32),
    canvas: (u32, u32),
}

/// 9:16, as phones show films.
const TALL: (u32, u32) = (1080, 1920);

/// Sizes of both pictures in the film.
fn places(layout: Layout, inset: Inset, game: (u32, u32), second: (u32, u32)) -> Places {
    let scaled = |v: u32, by: u32, of: u32| u64::from(v) * u64::from(by) / u64::from(of.max(1));
    match layout {
        Layout::Corner => {
            let game = fit(game, LARGEST);
            // A tall one takes no more of the height than a wide one of the width, and a third more.
            let size = u32::from(inset.size);
            let most = (game.0 * size / 100, game.1 * (size * 4 / 3).min(90) / 100);
            let second = scale(second, most);
            Places {
                game,
                second,
                canvas: game,
            }
        }
        Layout::SideBySide => {
            // As high as the game, then both smaller when they do not fit.
            let width = u64::from(game.0) + scaled(second.0, game.1, second.1);
            let whole = fit((width as u32, game.1), LARGEST);
            let left = even((u64::from(whole.0) * u64::from(game.0) / width) as u32);
            Places {
                game: (left, whole.1),
                second: (whole.0 - left, whole.1),
                canvas: whole,
            }
        }
        Layout::Tall => {
            // The second one is as wide as the film, and the game never gets less than a half.
            let low = scale(second, (TALL.0, TALL.1 / 2));
            Places {
                game: (TALL.0, TALL.1 - low.1),
                second: low,
                canvas: TALL,
            }
        }
        Layout::Stacked => {
            let height = u64::from(game.1) + scaled(second.1, game.0, second.0);
            let whole = fit((game.0, height as u32), LARGEST);
            let top = even((u64::from(whole.1) * u64::from(game.1) / height) as u32);
            Places {
                game: (whole.0, top),
                second: (whole.0, whole.1 - top),
                canvas: whole,
            }
        }
    }
}

/// The film in small, for the choice of a layout: both pictures are 16:9.
pub struct Sketch {
    /// Width against the height.
    pub shape: f32,
    /// Left, top, width and height as parts of the film.
    pub game: [f32; 4],
    pub second: [f32; 4],
}

pub fn sketch(layout: Layout, inset: Inset) -> Sketch {
    let wide = (1920, 1080);
    let p = places(layout, inset, wide, wide);
    let (w, h) = (p.canvas.0 as f32, p.canvas.1 as f32);
    let place = |x: u32, y: u32, size: (u32, u32)| {
        let (x, y) = (x as f32 / w, y as f32 / h);
        [x, y, size.0 as f32 / w, size.1 as f32 / h]
    };
    let far = |all: u32, part: u32, far: bool| match far {
        true => all - part - margin(p.canvas),
        false => margin(p.canvas),
    };
    let (x, y) = match layout {
        Layout::Corner => (
            far(p.canvas.0, p.second.0, inset.corner.is_right()),
            far(p.canvas.1, p.second.1, inset.corner.is_bottom()),
        ),
        Layout::SideBySide => (p.game.0, 0),
        Layout::Stacked | Layout::Tall => ((p.canvas.0 - p.second.0) / 2, p.game.1),
    };
    Sketch {
        shape: w / h,
        game: place(0, 0, p.game),
        second: place(x, y, p.second),
    }
}

/// Between a small picture and the edge.
fn margin(canvas: (u32, u32)) -> u32 {
    canvas.0 / 60
}

/// The largest size with this shape in the box, also larger than the source.
fn scale((w, h): (u32, u32), (max_w, max_h): (u32, u32)) -> (u32, u32) {
    let k = (f64::from(max_w) / f64::from(w)).min(f64::from(max_h) / f64::from(h));
    let side = |v: u32, most: u32| even((f64::from(v) * k).round() as u32).min(even(most));
    (side(w, max_w), side(h, max_h))
}

/// The part of a picture that fills a place of another shape.
fn cut_to((w, h): (u32, u32), info: &MediaInfo, pan: u8) -> (u32, u32, u32, u32) {
    let (cw, ch) = scale((w, h), (info.width, info.height));
    let spare = |all: u32, part: u32| all.saturating_sub(part);
    let x = spare(info.width, cw) * u32::from(pan) / 100;
    (cw, ch, x, spare(info.height, ch) / 2)
}

struct Input<'a> {
    path: &'a Path,
    edit: ClipEdit,
    info: MediaInfo,
}

/// How the finished film is coded.
enum Coding<'a> {
    /// As sharp as it needs to be.
    Free(&'a str),
    Limited(&'a Plan, Picture<'a>),
}

/// Bits in a second that are enough for a sharp picture of a game.
fn enough((width, height): (u32, u32), fps: f32) -> u64 {
    let pixels = f64::from(width) * f64::from(height);
    (pixels * f64::from(fps) * 0.12).clamp(4e6, 60e6) as u64
}

fn arguments(
    game: &Input,
    second: &Input,
    offset_ms: u64,
    (layout, inset, sizes): (Layout, Inset, &Places),
    coding: &Coding,
    to: &Path,
) -> Vec<OsString> {
    let start = game.edit.start_ms;
    let length = game.edit.span_ms();
    let fps = output_fps(&game.edit, &game.info);
    // The time in the second file where the film begins, or how much later than the film it
    // begins itself. Until then its first picture is shown, and at the end the last one.
    let begins = start.saturating_sub(offset_ms);
    let late = offset_ms.saturating_sub(start);
    let picture = |input: &Input, size, from, second: bool| {
        // The times of its texts are in its own file.
        let crop = match layout {
            Layout::Tall if !second => cut_to(size, &input.info, input.edit.pan),
            _ => crop_rect(&input.edit, &input.info),
        };
        let mut filters = held_filter(&input.info, length)
            + &filters_of(&input.edit, &input.info, crop, size, from);
        if second {
            filters = filters.replace(LABEL, &format!("{LABEL}s"));
        }
        format!("{filters},fps={fps:.3}")
    };
    // The cuts and the speed of the game count for both.
    let time = time_filter(&game.edit, &game.info, start);
    let join = match layout {
        Layout::Corner => {
            let margin = margin(sizes.canvas);
            let place = |far: bool, side: &str| match far {
                true => format!("{}-{}-{margin}", side.to_uppercase(), side),
                false => margin.to_string(),
            };
            let x = place(inset.corner.is_right(), "w");
            let y = place(inset.corner.is_bottom(), "h");
            format!("overlay=x={x}:y={y}:shortest=1,format=yuv420p")
        }
        Layout::SideBySide => "hstack=inputs=2:shortest=1,format=yuv420p".into(),
        Layout::Stacked | Layout::Tall => "vstack=inputs=2:shortest=1,format=yuv420p".into(),
    };
    let join = match coding {
        Coding::Free(_) => join,
        Coding::Limited(plan, _) => {
            let fps = plan.fps.map_or(String::new(), |f| format!(",fps={f}"));
            format!("{join},scale={}:{}{fps}", plan.size.0, plan.size.1)
        }
    };
    let measured = matches!(coding, Coding::Limited(_, p) if p.is_measured());
    let sound = audio_filters(&game.edit, &game.info.sounds);
    let mut graph = vec![
        format!(
            "[0:v:0]{}{time}[g]",
            picture(game, sizes.game, start, false)
        ),
        format!(
            "[1:v:0]{}{},tpad=start_duration={late}ms:start_mode=clone{time},\
             tpad=stop=-1:stop_mode=clone[s]",
            picture(second, sizes.second, begins, true),
            match layout {
                // A narrow one stands in the middle.
                Layout::Tall => format!(",pad={}:{}:(ow-iw)/2:0", sizes.canvas.0, sizes.second.1),
                _ => String::new(),
            }
        ),
        format!("[g][s]{join}[v]"),
    ];
    graph.extend(Some(sound.filters).filter(|f| !f.is_empty() && !measured));
    let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
    for (input, from) in [(game, start), (second, begins)] {
        if let Some(held) = held_input(&input.info, input.path, from) {
            args.extend(held);
        } else {
            args.extend(os(["-ss", &seconds(from), "-t", &seconds(length), "-i"]));
            args.push(input.path.into());
        }
    }
    args.extend(os(["-filter_complex", &graph.join(";"), "-map", "[v]"]));
    let rate = match coding {
        Coding::Free(encoder) => {
            let rate = enough(sizes.canvas, fps);
            args.extend(os(["-c:v", encoder, "-b:v", &rate.to_string()]));
            args.extend(os(["-maxrate", &(rate * 3 / 2).to_string()]));
            args.extend(os(["-bufsize", &(rate * 2).to_string()]));
            192_000
        }
        Coding::Limited(plan, picture) => {
            args.extend(picture.coder(plan));
            plan.sound
        }
    };
    if measured {
        args.extend(os(["-progress", "pipe:1", "-an", "-f", "null", "-"]));
        return args;
    }
    for (label, _) in &sound.outputs {
        args.extend(os(["-map", label]));
    }
    args.extend(os(["-c:a", "aac", "-b:a", &rate.to_string()]));
    args.extend(os(["-movflags", "+faststart", "-progress", "pipe:1"]));
    args.extend(os(["-f", "mp4"]));
    args.push(to.into());
    args
}

/// Returns the length of the film.
pub fn render(
    ffmpeg: &Ffmpeg,
    encoder: impl FnOnce() -> Result<&'static str>,
    parts: &Composition,
    to: &Path,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<u64> {
    let open = |(path, edit): &(std::path::PathBuf, ClipEdit)| -> Result<(ClipEdit, MediaInfo)> {
        let info = inspect(ffmpeg, path)?;
        // Players and Discord play only the first track.
        let edit = ClipEdit {
            separate_tracks: false,
            ..edit.clone()
        };
        Ok((edit.clamped(info.duration_ms).tight(), info))
    };
    let (game, second) = (open(&parts.game)?, open(&parts.second)?);
    let input = |path, (edit, info)| Input { path, edit, info };
    let game = input(parts.game.0.as_path(), game);
    let second = input(parts.second.0.as_path(), second);
    let sizes = places(
        parts.layout,
        parts.inset,
        output_size(&game.edit, &game.info),
        crop_size(&second.edit, &second.info),
    );
    let look = (parts.layout, parts.inset, &sizes);
    let arguments = |coding: Coding| arguments(&game, &second, parts.offset_ms, look, &coding, to);
    let length = game.edit.output_ms();
    if parts.max_megabytes == 0 {
        let args = arguments(Coding::Free(encoder()?));
        FfmpegClipEditor::run(ffmpeg, args, length, progress, cancel)?;
        return Ok(length);
    }
    let (canvas, fps) = (sizes.canvas, output_fps(&game.edit, &game.info));
    let tracks = audio_filters(&game.edit, &game.info.sounds).outputs.len();
    let mut plan = fit::plan_of(parts.max_megabytes, length, canvas, fps, tracks)
        .ok_or_else(|| Error::unsupported(TOO_LONG))?;
    plan.video = plan.video.min(enough(canvas, fps));
    let work = Work {
        limit: fit::limit_bytes(parts.max_megabytes),
        length_ms: length,
        destination: to,
        progress,
        cancel,
    };
    fit::make(ffmpeg, encoder, plan, &work, |plan, picture| {
        arguments(Coding::Limited(plan, picture))
    })?;
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{ClipEditor, frame};
    use medalcraft_core::layers::Corner;
    use std::sync::Arc;

    #[test]
    fn both_pictures_fit_into_the_film() {
        let (game, second) = ((1920, 804), (1920, 1080));
        assert_eq!(
            places(Layout::Corner, Inset::default(), game, second),
            Places {
                game: (1920, 804),
                second: (570, 320),
                canvas: (1920, 804)
            }
        );
        for layout in Layout::ALL {
            for (g, s) in [
                (game, second),
                ((3440, 1440), (2560, 1440)),
                ((1080, 1920), (640, 200)),
                ((640, 360), (3840, 2160)),
            ] {
                let p = places(layout, Inset::default(), g, s);
                let sides = [p.game, p.second, p.canvas].map(|(w, h)| [w, h]).concat();
                assert!(sides.iter().all(|v| v % 2 == 0 && *v >= 2), "{p:?}");
                assert!(p.canvas.0 <= 3840 && p.canvas.1 <= 2160, "{p:?}");
                assert!(
                    p.second.0 <= p.canvas.0 && p.second.1 <= p.canvas.1,
                    "{p:?}"
                );
                match layout {
                    Layout::Corner => assert_eq!(p.canvas, p.game),
                    Layout::SideBySide => assert_eq!(p.game.0 + p.second.0, p.canvas.0),
                    Layout::Stacked => assert_eq!(p.game.1 + p.second.1, p.canvas.1),
                    Layout::Tall => {
                        assert_eq!(p.canvas, (1080, 1920));
                        assert_eq!(p.game, (1080, 1920 - p.second.1));
                        assert!(p.game.1 >= 960, "{p:?}");
                    }
                }
                // Nobody looks stretched.
                let shape = |(w, h): (u32, u32)| f64::from(w) / f64::from(h);
                assert!((shape(p.second) / shape(s) - 1.0).abs() < 0.03, "{p:?}");
            }
        }
    }

    #[test]
    fn a_sketch_shows_the_film() {
        for layout in Layout::ALL {
            for corner in Corner::ALL {
                let s = sketch(layout, Inset { corner, size: 40 });
                let [x, y, w, h] = s.second;
                assert!(x >= 0.0 && y >= 0.0 && x + w < 1.001 && y + h < 1.001);
                if layout == Layout::Corner {
                    assert_eq!((x > 0.5, y > 0.5), (corner.is_right(), corner.is_bottom()));
                } else {
                    assert!(x + 0.001 > s.game[2] || y + 0.001 > s.game[3]);
                }
            }
        }
        assert!(sketch(Layout::Tall, Inset::default()).shape < 0.57);
    }

    #[test]
    fn the_friends_go_to_the_chosen_corner_in_the_chosen_size() {
        let at = |corner, size| {
            let inset = Inset { corner, size };
            let (game, second) = ((1920, 1080), (1280, 720));
            (places(Layout::Corner, inset, game, second).second, inset)
        };
        assert_eq!(at(Corner::TopLeft, 20).0, (384, 216));
        assert_eq!(at(Corner::TopLeft, 50).0, (960, 540));
        // Also larger than it was recorded, when somebody wants that.
        assert_eq!(scale((320, 180), (960, 700)), (960, 540));
    }

    /// Two pictures of noise are the hardest film there is.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_film_stays_below_its_limit() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, size: &str| {
            let to = dir.path().join(name);
            let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
            args.push(format!("testsrc2=s={size}:r=30:d=9,noise=alls=50:allf=t").into());
            args.extend(os(["-f", "lavfi", "-i", "sine=440:r=48000:d=9"]));
            args.extend(os(["-pix_fmt", "yuv420p", "-c:v", "mpeg4", "-q:v", "6"]));
            args.extend(os(["-c:a", "aac"]));
            args.push((&to).into());
            ffmpeg.run(args).unwrap();
            to
        };
        let (game, second) = (make("game.mp4", "1280x720"), make("second.mp4", "960x720"));
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let film = async |layout, end_ms, max_megabytes| {
            let to = dir.path().join(format!("{layout:?} {end_ms}.mp4"));
            let edit = ClipEdit {
                end_ms,
                ..ClipEdit::default()
            };
            let parts = Composition {
                game: (game.clone(), edit),
                second: (second.clone(), ClipEdit::default()),
                offset_ms: 300,
                layout,
                inset: Inset::default(),
                max_megabytes,
            };
            let progress: RenderProgress = Arc::new(|_| {});
            let cancel = CancellationToken::new();
            let made = editor.compose(parts, to.clone(), progress, cancel).await;
            made.map(|_| (std::fs::metadata(&to).unwrap().len(), to))
        };
        for layout in Layout::ALL {
            let (bytes, to) = film(layout, 8_000, 1).await.unwrap();
            let info = inspect(&ffmpeg, &to).unwrap();
            println!("{layout:?}: {bytes} B, {}x{}", info.width, info.height);
            assert!((300_000..=1_000_000).contains(&bytes), "{layout:?} {bytes}");
            assert!(info.duration_ms.abs_diff(8_000) < 120, "{info:?}");
            assert_eq!(info.audio_tracks, 1);
        }
        // Too long: an error, not a film made of blocks.
        assert_eq!(fit::plan_of(1, 60_000, (1280, 720), 30.0, 1), None);
    }

    /// Red for the game and blue for the second picture, which begins half a second later.
    #[tokio::test(flavor = "multi_thread")]
    async fn composes_films_of_two_files() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, color: &str, size: &str, length: &str| {
            let to = dir.path().join(name);
            let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
            args.push(format!("color={color}:s={size}:r=30").into());
            args.extend(os(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]));
            args.extend(os(["-t", length, "-c:v", "libx264", "-c:a", "aac"]));
            args.push((&to).into());
            ffmpeg.run(args).unwrap();
            to
        };
        let game = make("game.mp4", "red", "640x360", "2");
        let second = make("second.mp4", "blue", "320x240", "1.5");
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        for layout in Layout::ALL {
            let to = dir.path().join(format!("{layout:?}.mp4"));
            let parts = Composition {
                game: (
                    game.clone(),
                    ClipEdit {
                        start_ms: 200,
                        end_ms: 1800,
                        ..ClipEdit::default()
                    },
                ),
                second: (second.clone(), ClipEdit::default()),
                offset_ms: 500,
                layout,
                inset: Inset::default(),
                max_megabytes: 0,
            };
            let progress: RenderProgress = Arc::new(|_| {});
            let clip = editor
                .compose(parts, to.clone(), progress, CancellationToken::new())
                .await
                .unwrap();
            let info = inspect(&ffmpeg, &clip.path).unwrap();
            assert!(info.duration_ms.abs_diff(1600) < 60, "{info:?}");
            assert_eq!(info.audio_tracks, 1);
            let size = (info.width, info.height);
            let whole = ClipEdit::whole(info.duration_ms);
            // Also before the second picture begins and in its last moment.
            for at in [0, 800, 1500] {
                let data = frame(&ffmpeg, &to, &whole, &info, at, size).unwrap();
                let color = |x: u32, y: u32| {
                    let i = ((y * size.0 + x) * 3) as usize;
                    if data[i] > data[i + 2] { "red" } else { "blue" }
                };
                let last = (size.0 - 20, size.1 - 20);
                assert_eq!(color(4, 4), "red", "{layout:?}");
                assert_eq!(color(last.0, last.1), "blue", "{layout:?}");
                if layout == Layout::Corner {
                    assert_eq!(color(size.0 - 3, size.1 - 3), "red", "the margin");
                    assert_eq!(color(size.0 / 2, size.1 / 2), "red");
                }
            }
        }
    }
}
