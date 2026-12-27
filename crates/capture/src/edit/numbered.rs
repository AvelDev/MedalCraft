//! A clip whose every picture carries its number and whose every second has a tone of its own,
//! for tests that have to know which moments a finished file shows.
use super::{FfmpegClipEditor, inspect, os};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::edit::{ClipEdit, ClipEditor, Composition, Cut, Layout, Ratio};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

pub const FPS: u64 = 30;
const NUMBERS: u64 = 100;

/// `coding`: options for the picture. The tone of the second `n` has 300 + 100n Hz.
pub fn clip(ffmpeg: &Ffmpeg, to: &Path, seconds: u32, coding: &str) {
    let picture = format!(
        "testsrc2=s=320x240:r={FPS}:d={seconds},format=yuv420p,\
         geq=lum='if(lt(Y,32),30+20*if(lt(X,W/2),floor(mod(N,{NUMBERS})/10),mod(N,10)),lum(X,Y))':\
         cb='if(lt(Y,16),128,cb(X,Y))':cr='if(lt(Y,16),128,cr(X,Y))'"
    );
    let sound = format!("aevalsrc=0.3*sin(2*PI*(300+100*floor(t))*t):s=48000:d={seconds}");
    let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i", &picture]);
    args.extend(os(["-f", "lavfi", "-i", &sound]));
    args.extend(coding.split_whitespace().map(Into::into));
    args.extend(os(["-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"]));
    args.push(to.into());
    ffmpeg.run(args).unwrap();
}

/// Numbers of the pictures, `crop` = the place of the bar with the number.
pub fn numbers_in(ffmpeg: &Ffmpeg, file: &Path, crop: &str) -> Vec<u64> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
    args.push(file.into());
    let filter = format!("crop={crop},extractplanes=y,scale=32:2:flags=area");
    args.extend(os(["-an", "-fps_mode", "passthrough", "-vf", &filter]));
    args.extend(os(["-f", "rawvideo", "-"]));
    let data = ffmpeg.run(args).unwrap();
    // Tens on the left and ones on the right, far enough apart for every encoder.
    let digit = |shades: &[u8]| {
        let sum: u64 = shades.iter().map(|s| u64::from(*s)).sum();
        (sum / shades.len() as u64).saturating_sub(20) / 20
    };
    let number = |p: &[u8; 64]| digit(&p[4..12]) * 10 + digit(&p[20..28]);
    data.as_chunks::<64>().0.iter().map(number).collect()
}

pub fn numbers(ffmpeg: &Ffmpeg, file: &Path) -> Vec<u64> {
    numbers_in(ffmpeg, file, "320:24:0:4")
}

/// What `edit` leaves of such a clip, at the usual speed.
pub fn left(edit: &ClipEdit) -> Vec<u64> {
    let shown = |n: &u64| {
        let ms = n * 1000 / FPS;
        ms + 1 >= edit.start_ms && ms < edit.end_ms && !edit.is_cut(ms + 1)
    };
    let all = (0..edit.end_ms * FPS / 1000 + 1).filter(shown);
    all.map(|n| n % NUMBERS).collect()
}

/// The second of the clip that is heard at each tenth of a second in the middle of tones.
pub fn heard(ffmpeg: &Ffmpeg, file: &Path) -> Vec<Option<u32>> {
    let mut args = os(["-loglevel", "error", "-nostdin", "-i"]);
    args.push(file.into());
    args.extend(os([
        "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-",
    ]));
    let data = ffmpeg.run(args).unwrap();
    let samples = data.as_chunks::<4>().0.iter();
    let samples: Vec<f32> = samples.map(|b| f32::from_le_bytes(*b)).collect();
    let level = |piece: &[f32], hz: f32| {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in piece.iter().enumerate() {
            let a = std::f32::consts::TAU * hz * i as f32 / 48_000.0;
            re += s * a.cos();
            im += s * a.sin();
        }
        2.0 * re.hypot(im) / piece.len() as f32
    };
    let second = |piece: &[f32]| (0..20).find(|n| level(piece, 300.0 + 100.0 * *n as f32) > 0.22);
    samples
        .as_chunks::<4800>()
        .0
        .iter()
        .map(|p| second(p))
        .collect()
}

fn cut(start_ms: u64, end_ms: u64) -> Cut {
    Cut { start_ms, end_ms }
}

async fn render(editor: &FfmpegClipEditor, from: &Path, edit: &ClipEdit, to: &Path) {
    let (from, to, edit) = (from.into(), to.into(), edit.clone());
    let made = editor.render(from, edit, to, Arc::new(|_| {}), CancellationToken::new());
    made.await.unwrap();
}

fn start() -> Option<(Ffmpeg, FfmpegClipEditor, tempfile::TempDir, PathBuf)> {
    let ffmpeg = Ffmpeg::locate(None).ok()?;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mp4");
    clip(&ffmpeg, &source, 8, "-c:v mpeg4 -q:v 2 -bf 0");
    Some((ffmpeg.clone(), FfmpegClipEditor::new(ffmpeg), dir, source))
}

#[tokio::test(flavor = "multi_thread")]
async fn cut_parts_are_gone_from_every_kind_of_file() {
    let Some((ffmpeg, editor, dir, source)) = start() else {
        return;
    };
    let edit = ClipEdit {
        start_ms: 500,
        cuts: vec![cut(2_000, 3_500), cut(5_000, 6_000)],
        // Something new in the picture, so nothing is copied.
        brightness: 101,
        ..ClipEdit::whole(7_500)
    };
    let to = dir.path().join("a.mp4");
    for max_megabytes in [0, 10] {
        let edit = ClipEdit {
            max_megabytes,
            brightness: 100 + u16::from(max_megabytes == 0),
            ..edit.clone()
        };
        render(&editor, &source, &edit, &to).await;
        assert_eq!(numbers(&ffmpeg, &to), left(&edit), "{max_megabytes}");
        let info = inspect(&ffmpeg, &to).unwrap();
        assert!(info.duration_ms.abs_diff(4_500) < 60, "{info:?}");
        assert!((info.fps - 30.0).abs() < 0.1, "{info:?}");
        // 0.5–2 s, then 3.5–5 s, then 6–7.5 s.
        let heard = heard(&ffmpeg, &to);
        for (tenth, second) in [(2, 0), (10, 1), (17, 3), (25, 4), (35, 6), (43, 7)] {
            assert_eq!(heard[tenth], Some(second), "{tenth}: {heard:?}");
        }
    }

    // Twice as fast: every second picture, and the joins are where they should be.
    let fast = ClipEdit {
        speed: 200,
        ..edit.clone()
    };
    render(&editor, &source, &fast, &to).await;
    let (made, all) = (numbers(&ffmpeg, &to), left(&fast));
    assert!(made.len().abs_diff(all.len() / 2) <= 1, "{}", made.len());
    for (i, n) in made.iter().enumerate() {
        let near = &all[(2 * i).saturating_sub(1)..(2 * i + 2).min(all.len())];
        assert!(near.contains(n), "{i}: {n}, {near:?}");
    }

    let gif = dir.path().join("a.gif");
    let part = ClipEdit {
        start_ms: 1_000,
        end_ms: 4_500,
        max_megabytes: 20,
        ..edit
    };
    let made = editor.gif(
        source,
        part,
        gif.clone(),
        Arc::new(|_| {}),
        CancellationToken::new(),
    );
    made.await.unwrap();
    let info = inspect(&ffmpeg, &gif).unwrap();
    assert!(info.duration_ms.abs_diff(2_000) <= 60, "{info:?}");
}

/// The second picture began half a second later: both lose the same moments.
#[tokio::test(flavor = "multi_thread")]
async fn a_film_of_two_pictures_has_the_cuts_of_the_game() {
    let Some((ffmpeg, editor, dir, source)) = start() else {
        return;
    };
    let edit = ClipEdit {
        cuts: vec![cut(2_000, 4_000)],
        ..ClipEdit::whole(6_000)
    };
    let to = dir.path().join("film.mp4");
    let parts = Composition {
        inset: Default::default(),
        game: (source.clone(), edit.clone()),
        second: (source, ClipEdit::whole(8_000)),
        offset_ms: 500,
        layout: Layout::Stacked,
        max_megabytes: 0,
    };
    let made = editor.compose(
        parts,
        to.clone(),
        Arc::new(|_| {}),
        CancellationToken::new(),
    );
    assert_eq!(made.await.unwrap().duration.as_millis(), 4_000);
    let (game, second) = (
        numbers_in(&ffmpeg, &to, "320:24:0:4"),
        numbers_in(&ffmpeg, &to, "320:24:0:244"),
    );
    let wanted = left(&edit);
    assert!(game.len().abs_diff(wanted.len()) <= 1, "{}", game.len());
    for (i, n) in wanted.iter().enumerate().take(game.len()) {
        assert!(game[i].abs_diff(*n) <= 1, "{i}: {} {n}", game[i]);
        // Before the second one begins its first picture is shown.
        let there = n.saturating_sub(15);
        assert!(second[i].abs_diff(there) <= 1, "{i}: {} {there}", second[i]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_smaller_picture_and_other_shapes() {
    let Some((ffmpeg, editor, dir, source)) = start() else {
        return;
    };
    let whole = ClipEdit::whole(3_000);
    let to = dir.path().join("a.mp4");
    let cases = [
        (120, 15, Ratio::Original, (160, 120), 15.0),
        (0, 10, Ratio::Original, (320, 240), 10.0),
        // More than there is changes nothing.
        (720, 60, Ratio::Wide, (320, 180), 30.0),
        (90, 0, Ratio::Wide, (160, 90), 30.0),
        (0, 0, Ratio::Free, (160, 60), 30.0),
    ];
    for (max_lines, max_fps, ratio, size, fps) in cases {
        let edit = ClipEdit {
            max_lines,
            max_fps,
            ratio,
            // The bottom right corner
            pan: 100,
            pan_y: 100,
            crop_width: 50,
            crop_height: 25,
            ..whole.clone()
        };
        render(&editor, &source, &edit, &to).await;
        let info = inspect(&ffmpeg, &to).unwrap();
        assert_eq!((info.width, info.height), size, "{edit:?}");
        assert!((info.fps - fps).abs() < 0.1, "{edit:?}: {info:?}");
        assert!(info.duration_ms.abs_diff(3_000) < 80, "{info:?}");
    }
    // The bar with the numbers is at the top, so only a crop there shows it.
    for (pan_y, seen) in [(0, true), (100, false)] {
        let edit = ClipEdit {
            ratio: Ratio::Wide,
            pan_y,
            ..whole.clone()
        };
        render(&editor, &source, &edit, &to).await;
        assert_eq!(numbers(&ffmpeg, &to) == left(&edit), seen, "{pan_y}");
    }
}
