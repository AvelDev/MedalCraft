//! The camera and an own picture over the picture of a clip. Their files are read inside the
//! graph of the filters, so the player, the pictures and every export show the same.
use super::{MediaInfo, seconds};
use crate::ffmpeg::escape_filter_value;
use medalcraft_core::{
    edit::ClipEdit,
    layers::{Place, Shown, is_plain_name},
};
use std::path::Path;

/// The last picture of the camera stays this long: it is a little behind the game, and the end
/// of a clip must not come without it.
const STAYS: &str = "0.5";

/// The labels begin with it, so that two graphs in one command can get different ones.
pub(super) const LABEL: &str = "[ly";

/// Cuts the source to the shape of the place, as large as it fits.
fn cut(place: &Place, (w, h): (u32, u32)) -> String {
    if place.aspect == 0 && place.zoom == 100 {
        return String::new();
    }
    let zoom = f64::from(place.zoom.max(100)) / 100.0;
    let shape = match place.aspect {
        0 => "a".to_owned(),
        _ => format!("{:.5}", f64::from(w) / f64::from(h)),
    };
    format!(
        "crop=w='min(iw,ih*{shape})/{zoom:.2}':h='min(ih,iw/{shape})/{zoom:.2}':\
         x='(iw-ow)*{:.2}':y='(ih-oh)*{:.2}',",
        f32::from(place.pan_x) / 100.0,
        f32::from(place.pan_y) / 100.0
    )
}

/// White where a picture with round corners is seen; one picture for the whole film.
fn mask((w, h): (u32, u32), round: u8) -> String {
    let radius = f64::from(w.min(h)) / 2.0 * f64::from(round) / 100.0;
    let side = |axis: char, size: u32| {
        let half = f64::from(size) / 2.0;
        format!("max(abs({axis}+0.5-{half})-{:.2},0)", half - radius)
    };
    format!(
        "color=black:s={w}x{h}:r=1,format=gray,\
         geq=lum='255*clip({radius:.2}+0.5-hypot({},{}),0,1)',trim=end_frame=1",
        side('X', w),
        side('Y', h)
    )
}

struct Source<'a> {
    file: &'a Path,
    place: &'a Place,
    /// When the film begins in the time of the filters; `None` for a still picture.
    begins_ms: Option<i64>,
}

/// One more layer at the end of a graph.
fn add(graph: &mut String, n: usize, size: (u32, u32), source: &Source) {
    let place = source.place;
    let path = source.file.to_string_lossy().replace('\\', "/");
    let path = escape_filter_value(&path);
    let (cx, cy) = place.middle_in(size);
    // The height comes from the picture itself when it keeps its shape.
    let (w, h) = place.size_in(size, 1.0);
    let scale = match place.aspect {
        0 => format!("scale={w}:-2"),
        _ => format!("scale={w}:{h}"),
    };
    let base = format!("{LABEL}{n}]");
    let own = format!("{LABEL}{n}o]");
    graph.push_str(&format!("{base};movie=filename={path}"));
    let (cut, flip) = (cut(place, (w, h)), if place.mirror { ",hflip" } else { "" });
    let Some(begins) = source.begins_ms else {
        graph.push_str(&format!(
            ",format=rgba,{cut}{scale},setsar=1{flip}{own};\
             {base}{own}overlay=x={cx}-w/2:y={cy}-h/2:eof_action=repeat"
        ));
        return;
    };
    // Reading begins at the keyframe before; older pictures are thrown away by their times.
    if begins < -1000 {
        graph.push_str(&format!(":seek_point={}", seconds((-begins) as u64)));
    }
    graph.push_str(&format!(
        ",setpts=PTS+({:.3})/TB,tpad=stop_mode=clone:stop_duration={STAYS},\
         {cut}{scale},setsar=1{flip}",
        begins as f64 / 1000.0
    ));
    if place.round > 0 && place.aspect != 0 {
        let (plain, round) = (format!("{LABEL}{n}p]"), format!("{LABEL}{n}m]"));
        graph.push_str(&format!(
            ",format=yuva420p{plain};{}{round};{plain}{round}alphamerge",
            mask((w, h), place.round)
        ));
    }
    graph.push_str(&format!(
        "{own};{base}{own}overlay=x={cx}-w/2:y={cy}-h/2:eof_action=pass"
    ));
}

/// Follows filters with one picture; empty when nothing is shown. A file that is gone is left
/// out: the clip without it is better than none.
pub(super) fn filters(
    edit: &ClipEdit,
    info: &MediaInfo,
    size: (u32, u32),
    offset_ms: u64,
) -> String {
    let mut graph = String::new();
    let Some(folder) = &info.layers else {
        return graph;
    };
    let mut n = 0;
    // The camera is under an own picture, whatever their order in the file.
    let mut layers: Vec<_> = edit.shown_layers().collect();
    layers.sort_by_key(|l| !l.is_camera());
    for layer in layers {
        let films: Vec<(&str, Option<i64>)> = match &layer.what {
            Shown::Camera(films) => films
                .iter()
                .filter(|f| f.offset_ms < edit.end_ms.max(offset_ms + 1) as i64)
                .map(|f| (f.file.as_str(), Some(f.offset_ms - offset_ms as i64)))
                .collect(),
            Shown::Picture(file) => vec![(file, None)],
        };
        for (file, begins_ms) in films.into_iter().filter(|(f, _)| is_plain_name(f)) {
            let file = folder.join(file);
            if !file.is_file() {
                tracing::warn!("a file of a layer is missing");
                continue;
            }
            let source = Source {
                file: &file,
                place: &layer.place,
                begins_ms,
            };
            add(&mut graph, n, size, &source);
            n += 1;
        }
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        edit::{FfmpegClipEditor, frame, inspect, os},
        ffmpeg::Ffmpeg,
    };
    use medalcraft_core::{
        edit::{ClipEditor, Composition, Inset, Layout, RenderProgress},
        layers::{Film, Layer, folder},
    };
    use std::{path::PathBuf, sync::Arc};
    use tokio_util::sync::CancellationToken;

    pub(crate) struct Library {
        pub dir: tempfile::TempDir,
        pub ffmpeg: Ffmpeg,
        pub clip: PathBuf,
    }

    impl Library {
        /// A blue clip of four seconds with a red film of the camera of two, whose left half is
        /// green, and a yellow picture.
        pub fn new() -> Option<Self> {
            let ffmpeg = Ffmpeg::locate(None).ok()?;
            let parent = tempfile::tempdir().unwrap();
            // Every character that means something in a filter.
            let root = parent.path().join("it's, a [dir]; 100%=x");
            std::fs::create_dir_all(folder(&root)).unwrap();
            std::fs::create_dir_all(root.join("Game")).unwrap();
            let make = |graph: &str, to: &Path| {
                let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i", graph]);
                if to.extension().is_some_and(|e| e == "mp4") {
                    args.extend(os(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "30"]));
                } else {
                    args.extend(os(["-frames:v", "1", "-update", "1"]));
                }
                args.push(to.into());
                ffmpeg.run(args).unwrap();
            };
            let clip = root.join("Game").join("clip.mp4");
            make("color=blue:s=640x360:r=30:d=4", &clip);
            make(
                "color=red:s=320x240:r=30:d=2,drawbox=w=160:h=240:color=lime:t=fill",
                &folder(&root).join("camera.mp4"),
            );
            make("color=yellow:s=100x50", &folder(&root).join("logo.png"));
            Some(Self {
                dir: parent,
                ffmpeg,
                clip,
            })
        }
    }

    pub(crate) fn camera(offset_ms: i64, place: Place) -> Layer {
        Layer {
            what: Shown::Camera(vec![Film {
                file: "camera.mp4".into(),
                offset_ms,
            }]),
            place,
            hidden: false,
        }
    }

    fn logo() -> Layer {
        Layer {
            what: Shown::Picture("logo.png".into()),
            place: Place {
                x: 120,
                y: 150,
                size: 200,
                ..Place::default()
            },
            hidden: false,
        }
    }

    /// Right of the middle, without round corners: 480x270 in thousandths of 640x360.
    fn place() -> Place {
        Place {
            x: 750,
            y: 500,
            size: 400,
            aspect: 1000,
            ..Place::default()
        }
    }

    fn name(rgb: &[u8]) -> &'static str {
        let high = |v: u8| v > 128;
        match (high(rgb[0]), high(rgb[1]), high(rgb[2])) {
            (true, false, false) => "red",
            (false, true, false) => "green",
            (false, false, true) => "blue",
            (true, true, false) => "yellow",
            _ => "?",
        }
    }

    /// Colours at these places of one picture.
    fn seen(
        l: &Library,
        file: &Path,
        edit: &ClipEdit,
        at: u64,
        spots: &[(u32, u32)],
    ) -> Vec<&'static str> {
        let info = inspect(&l.ffmpeg, file).unwrap();
        let size = (info.width, info.height);
        let data = frame(&l.ffmpeg, file, edit, &info, at, size).unwrap();
        let color = |(x, y): &(u32, u32)| name(&data[((y * size.0 + x) * 3) as usize..][..3]);
        spots.iter().map(color).collect()
    }

    async fn export(l: &Library, edit: ClipEdit, name: &str) -> PathBuf {
        let to = l.dir.path().join(name);
        let progress: RenderProgress = Arc::new(|_| {});
        FfmpegClipEditor::new(l.ffmpeg.clone())
            .render(
                l.clip.clone(),
                edit,
                to.clone(),
                progress,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        to
    }

    const LEFT: (u32, u32) = (440, 180);
    const RIGHT: (u32, u32) = (520, 180);
    const LOGO: (u32, u32) = (76, 54);
    const GAME: (u32, u32) = (200, 300);

    #[tokio::test(flavor = "multi_thread")]
    async fn the_preview_and_the_copy_show_the_same_layers() {
        let Some(l) = Library::new() else { return };
        let edit = ClipEdit {
            layers: vec![logo(), camera(1_000, place())],
            ..ClipEdit::whole(4_000)
        };
        let copy = export(&l, edit.clone(), "copy.mp4").await;
        let plain = ClipEdit::whole(4_000);
        let spots = [LEFT, RIGHT, LOGO, GAME];
        for (at, camera) in [(500, false), (1_500, true), (2_800, true), (3_700, false)] {
            let wanted = match camera {
                true => ["green", "red", "yellow", "blue"],
                false => ["blue", "blue", "yellow", "blue"],
            };
            assert_eq!(seen(&l, &l.clip, &edit, at, &spots), wanted, "preview {at}");
            assert_eq!(seen(&l, &copy, &plain, at, &spots), wanted, "copy {at}");
        }
        // Turned off in this clip: the picture is not touched at all.
        let mut hidden = edit.clone();
        hidden.layers.iter_mut().for_each(|l| l.hidden = true);
        assert!(hidden.keeps_picture(4_000) && !edit.keeps_picture(4_000));
        assert_eq!(seen(&l, &l.clip, &hidden, 1_500, &spots), ["blue"; 4]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_cut_clip_keeps_the_camera_at_its_moments() {
        let Some(l) = Library::new() else { return };
        // The film began before the clip, and the cut begins behind its middle.
        let edit = ClipEdit {
            start_ms: 200,
            end_ms: 3_000,
            layers: vec![camera(-1_300, place())],
            ..ClipEdit::whole(4_000)
        };
        let copy = export(&l, edit.clone(), "cut.mp4").await;
        let plain = ClipEdit::whole(2_800);
        assert_eq!(
            seen(&l, &copy, &plain, 100, &[LEFT, RIGHT]),
            ["green", "red"]
        );
        assert_eq!(seen(&l, &copy, &plain, 1_500, &[LEFT, RIGHT]), ["blue"; 2]);
        assert_eq!(seen(&l, &l.clip, &edit, 300, &[LEFT]), ["green"]);
        // Twice as fast: so is the camera.
        let fast = ClipEdit {
            speed: 200,
            layers: vec![camera(1_000, place())],
            ..ClipEdit::whole(4_000)
        };
        let copy = export(&l, fast, "fast.mp4").await;
        let plain = ClipEdit::whole(2_000);
        assert_eq!(seen(&l, &copy, &plain, 300, &[LEFT]), ["blue"]);
        assert_eq!(seen(&l, &copy, &plain, 1_000, &[LEFT]), ["green"]);
        assert_eq!(seen(&l, &copy, &plain, 1_900, &[LEFT]), ["blue"]);
    }

    /// Without the middle of the clip, alone and in one film with a second picture.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_camera_follows_the_cuts() {
        let Some(l) = Library::new() else { return };
        let edit = ClipEdit {
            cuts: vec![medalcraft_core::edit::Cut {
                start_ms: 1_000,
                end_ms: 3_000,
            }],
            layers: vec![camera(-500, place())],
            ..ClipEdit::whole(4_000)
        };
        let copy = export(&l, edit.clone(), "middle.mp4").await;
        let to = l.dir.path().join("film.mp4");
        let parts = Composition {
            game: (l.clip.clone(), edit),
            second: (
                l.clip.clone(),
                ClipEdit {
                    layers: vec![camera(3_000, place())],
                    ..ClipEdit::whole(4_000)
                },
            ),
            offset_ms: 0,
            layout: Layout::Stacked,
            inset: Inset::default(),
            max_megabytes: 0,
        };
        let progress: RenderProgress = Arc::new(|_| {});
        FfmpegClipEditor::new(l.ffmpeg.clone())
            .compose(parts, to.clone(), progress, CancellationToken::new())
            .await
            .unwrap();
        let plain = ClipEdit::whole(2_000);
        for file in [&copy, &to] {
            let length = inspect(&l.ffmpeg, file).unwrap().duration_ms;
            assert!((1_950..2_080).contains(&length), "{length}");
            assert_eq!(seen(&l, file, &plain, 700, &[LEFT]), ["green"]);
            assert_eq!(seen(&l, file, &plain, 1_300, &[LEFT]), ["blue"]);
        }
        // The camera of the second picture is there only behind the cut.
        let below = [(LEFT.0, LEFT.1 + 360)];
        assert_eq!(seen(&l, &to, &plain, 700, &below), ["blue"]);
        assert_eq!(seen(&l, &to, &plain, 1_400, &below), ["green"]);
    }

    #[test]
    fn the_camera_is_cut_mirrored_and_rounded() {
        let Some(l) = Library::new() else { return };
        let of = |change: fn(&mut Place)| {
            let mut place = place();
            change(&mut place);
            ClipEdit {
                layers: vec![camera(0, place)],
                ..ClipEdit::whole(4_000)
            }
        };
        let look = |edit: &ClipEdit, spots: &[(u32, u32)]| seen(&l, &l.clip, edit, 500, spots);
        assert_eq!(
            look(&of(|p| p.mirror = true), &[LEFT, RIGHT]),
            ["red", "green"]
        );
        // Enlarged to its right part, only red is left.
        let zoomed = of(|p| (p.zoom, p.pan_x) = (250, 100));
        assert_eq!(look(&zoomed, &[LEFT, RIGHT]), ["red", "red"]);
        // 192 points wide around (480, 180): the corner is there only without the rounding.
        let corner = (390, 90);
        assert_eq!(look(&of(|_| {}), &[corner]), ["green"]);
        let round = of(|p| p.round = 100);
        assert_eq!(
            look(&round, &[corner, LEFT, RIGHT]),
            ["blue", "green", "red"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_film_does_not_stop_the_clip() {
        let Some(l) = Library::new() else { return };
        let mut lost = camera(0, place());
        lost.what = Shown::Camera(vec![Film {
            file: "gone.mp4".into(),
            offset_ms: 0,
        }]);
        let edit = ClipEdit {
            layers: vec![lost, logo()],
            ..ClipEdit::whole(4_000)
        };
        let copy = export(&l, edit, "without.mp4").await;
        let plain = ClipEdit::whole(4_000);
        assert_eq!(
            seen(&l, &copy, &plain, 1_000, &[LEFT, LOGO]),
            ["blue", "yellow"]
        );
    }

    /// The camera is a part of the game, next to a second picture with layers of its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_film_of_two_pictures_has_the_camera_too() {
        let Some(l) = Library::new() else { return };
        let edit = |layer| ClipEdit {
            layers: vec![layer],
            ..ClipEdit::whole(4_000)
        };
        let to = l.dir.path().join("film.mp4");
        let parts = Composition {
            game: (l.clip.clone(), edit(camera(0, place()))),
            second: (l.clip.clone(), edit(logo())),
            offset_ms: 0,
            layout: Layout::Stacked,
            inset: Inset::default(),
            max_megabytes: 0,
        };
        let progress: RenderProgress = Arc::new(|_| {});
        FfmpegClipEditor::new(l.ffmpeg.clone())
            .compose(parts, to.clone(), progress, CancellationToken::new())
            .await
            .unwrap();
        let plain = ClipEdit::whole(4_000);
        let below = (LOGO.0, LOGO.1 + 360);
        assert_eq!(
            seen(&l, &to, &plain, 1_000, &[LEFT, RIGHT, LOGO, below]),
            ["green", "red", "blue", "yellow"]
        );
    }

    /// A screenshot is a clip of one picture; the camera shows its newest one there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_screenshot_gets_the_layers_for_good() {
        let Some(l) = Library::new() else { return };
        let shot = l.clip.with_file_name("shot.png");
        let mut args = os([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=640x360",
        ]);
        args.extend(os(["-frames:v", "1", "-update", "1"]));
        args.push((&shot).into());
        l.ffmpeg.run(args).unwrap();
        let edit = ClipEdit {
            layers: vec![camera(-1_950, place()), logo()],
            ..ClipEdit::default()
        };
        let editor = FfmpegClipEditor::new(l.ffmpeg.clone());
        editor
            .frame(shot.clone(), edit, 0, shot.clone())
            .await
            .unwrap();
        let plain = ClipEdit::default();
        assert_eq!(
            seen(&l, &shot, &plain, 0, &[LEFT, RIGHT, LOGO, GAME]),
            ["green", "red", "yellow", "blue"]
        );
    }
}
