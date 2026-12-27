//! Cameras through FFmpeg: DirectShow on Windows, Video4Linux on Linux. One is recorded like
//! the second picture, with its own FFmpeg, so the game does not wait for it.
use crate::{
    ffmpeg::{Ffmpeg, StderrTail},
    host::HostOs,
    video::{drawn_clock, graph_input},
};
use medalcraft_core::{
    Error, Result,
    video::{Camera, Cameras, Picture, PixelFormat},
};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::Stdio,
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

/// Pictures that wait for FFmpeg; the usual 3 MB are too few for large ones.
const QUEUE: &str = "128M";

/// Ways to open a camera, the best one first: many cameras have only some sizes and speeds,
/// and FFmpeg refuses the others instead of taking the nearest ones.
pub(crate) fn inputs(
    id: &str,
    (w, h): (u32, u32),
    fps: u32,
    os: HostOs,
) -> Result<Vec<Vec<String>>> {
    let text = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    if id == Camera::PATTERN {
        let graph = format!(
            "smptebars=size={w}x{h}:rate={fps},realtime,{}",
            drawn_clock()
        );
        return Ok(vec![graph_input(graph)]);
    }
    let (size, rate) = (format!("{w}x{h}"), fps.to_string());
    let size = ["-video_size", size.as_str()];
    let rate = ["-framerate", rate.as_str()];
    let device = match os {
        HostOs::Windows => format!("video={id}"),
        HostOs::Linux | HostOs::Wayland => id.to_owned(),
        HostOs::Other => return Err(Error::unsupported("cameras on this system")),
    };
    let ways: Vec<Vec<&str>> = match os {
        HostOs::Windows => vec![[size, rate].concat(), size.to_vec(), Vec::new()],
        // Cameras send large pictures at full speed only when they are compressed.
        _ => vec![
            [["-input_format", "mjpeg"], size, rate].concat(),
            [size, rate].concat(),
            Vec::new(),
        ],
    };
    let begin = match os {
        HostOs::Windows => text(&["-f", "dshow", "-rtbufsize", QUEUE]),
        _ => text(&["-f", "v4l2"]),
    };
    let input = |way: Vec<&str>| [begin.clone(), text(&way), text(&["-i", &device])].concat();
    Ok(ways.into_iter().map(input).collect())
}

/// The arguments without the name of the camera, for the logs.
pub(crate) fn without_device(args: &[String]) -> Vec<String> {
    let mut out = args.to_vec();
    let live = |f: &String| f == "dshow" || f == "v4l2";
    if let (true, Some(i)) = (out.iter().any(live), out.iter().position(|a| a == "-i"))
        && let Some(device) = out.get_mut(i + 1)
    {
        *device = "<camera>".into();
    }
    out
}

/// What `-list_devices` of DirectShow writes: a line with the name and what it gives, and
/// below it one with a name that no other device has.
fn parse_devices(text: &str) -> Vec<Camera> {
    let quoted = |line: &str| {
        let (from, to) = (line.find('"')?, line.rfind('"')?);
        (from < to).then(|| line[from + 1..to].to_owned())
    };
    let mut cameras: Vec<Camera> = Vec::new();
    let mut is_camera = false;
    for line in text.lines() {
        if line.contains("Alternative name") {
            if let (true, Some(id), Some(last)) = (is_camera, quoted(line), cameras.last_mut()) {
                last.id = id;
            }
            is_camera = false;
            continue;
        }
        let Some(name) = quoted(line) else { continue };
        let kinds = line.rsplit_once('"').map_or("", |(_, k)| k);
        is_camera = kinds.contains("video");
        if is_camera {
            cameras.push(Camera {
                id: name.clone(),
                name,
            });
        }
    }
    cameras
}

fn read_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Cameras of Video4Linux from the files of the system; nothing is opened. `system` and
/// `devices` are `/sys/class/video4linux` and `/dev`.
fn video4linux(system: &Path, devices: &Path) -> Vec<Camera> {
    let nodes = std::fs::read_dir(system).into_iter().flatten().flatten();
    let mut found: Vec<(u32, Camera)> = nodes
        .filter_map(|e| {
            let node = e.file_name().into_string().ok()?;
            let number = node.strip_prefix("video")?.parse().ok()?;
            // The other nodes of a camera only describe its pictures.
            let first = read_line(&e.path().join("index")).is_none_or(|i| i == "0");
            let name = read_line(&e.path().join("name")).unwrap_or_else(|| node.clone());
            let path = devices.join(&node);
            first.then(|| {
                let id = stable_name(devices, &path).unwrap_or(path);
                let id = id.to_string_lossy().into_owned();
                (number, Camera { id, name })
            })
        })
        .collect();
    found.sort_by_key(|(number, _)| *number);
    found.into_iter().map(|(_, camera)| camera).collect()
}

/// The numbers change with the order in which cameras are plugged in; these links do not.
fn stable_name(devices: &Path, node: &Path) -> Option<std::path::PathBuf> {
    let node = std::fs::canonicalize(node).ok()?;
    let links = std::fs::read_dir(devices.join("v4l").join("by-id")).ok()?;
    links
        .flatten()
        .map(|e| e.path())
        .find(|link| std::fs::canonicalize(link).is_ok_and(|to| to == node))
}

pub struct FfmpegCameras {
    ffmpeg: Ffmpeg,
    os: HostOs,
}

impl FfmpegCameras {
    /// The longer side of the pictures for the settings.
    const SIDE: u32 = 480;
    const FPS: u32 = 15;

    pub fn new(ffmpeg: Ffmpeg) -> Self {
        let os = HostOs::current();
        Self { ffmpeg, os }
    }

    /// An error when there was no picture at all.
    fn watch_way(
        &self,
        input: Vec<String>,
        stop: &CancellationToken,
        show: &mut dyn FnMut(Picture) -> bool,
    ) -> Result<()> {
        let (fps, side) = (Self::FPS, Self::SIDE);
        let filter = format!(
            "fps={fps},scale={side}:{side}:force_original_aspect_ratio=decrease:\
             force_divisible_by=2,format=rgb24"
        );
        let mut child = self
            .ffmpeg
            .command()
            .args(["-loglevel", "error", "-nostdin"])
            .args(input)
            .args(["-an", "-vf", &filter, "-c:v", "ppm"])
            .args(["-f", "image2pipe", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Its messages have the name of the camera.
        let tail = StderrTail::quiet();
        let errors = child.stderr.take().map(|e| tail.spawn_reader(e));
        let out = child.stdout.take();
        let child = Arc::new(std::sync::Mutex::new(child));
        let done = CancellationToken::new();
        // A camera in use by another program may be silent for ever.
        let killer = {
            let (child, stop, done) = (Arc::clone(&child), stop.clone(), done.clone());
            std::thread::spawn(move || {
                while !stop.is_cancelled() && !done.is_cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
                let _ = child.kill();
                let _ = child.wait();
            })
        };
        let mut number = 0;
        if let Some(out) = out {
            let mut out = BufReader::new(out);
            while !stop.is_cancelled()
                && let Some(picture) = read_picture(&mut out, number + 1)
            {
                number += 1;
                if !show(picture) {
                    break;
                }
            }
        }
        let asked = stop.is_cancelled();
        done.cancel();
        let _ = killer.join();
        if let Some(errors) = errors {
            let _ = errors.join();
        }
        if number == 0 && !asked {
            let why = tail.summary().unwrap_or_else(|| "no picture".into());
            return Err(Error::backend(why));
        }
        Ok(())
    }
}

/// A picture in the PPM format: the size is in front of it, so nobody has to know it before.
fn read_picture(from: &mut impl BufRead, number: u64) -> Option<Picture> {
    let mut words = Vec::new();
    while words.len() < 4 {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        words.extend(line.split_whitespace().map(str::to_owned));
    }
    let side = |i: usize| {
        words[i]
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=4096).contains(v))
    };
    let (width, height) = (side(1)?, side(2)?);
    let mut rgb = vec![0; (width * height * 3) as usize];
    from.read_exact(&mut rgb).ok()?;
    let data = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255]);
    Some(Picture {
        number,
        width,
        height,
        format: PixelFormat::Rgbx,
        data: Arc::new(data.collect()),
    })
}

impl Cameras for FfmpegCameras {
    fn list(&self) -> Result<Vec<Camera>> {
        match self.os {
            HostOs::Windows => {
                // It always ends with an error, because there is no device with this name.
                let out = self
                    .ffmpeg
                    .command()
                    .args([
                        "-nostdin",
                        "-list_devices",
                        "true",
                        "-f",
                        "dshow",
                        "-i",
                        "none",
                    ])
                    .stdin(Stdio::null())
                    .output()?;
                Ok(parse_devices(&String::from_utf8_lossy(&out.stderr)))
            }
            HostOs::Linux | HostOs::Wayland => Ok(video4linux(
                Path::new("/sys/class/video4linux"),
                Path::new("/dev"),
            )),
            HostOs::Other => Err(Error::unsupported("cameras on this system")),
        }
    }

    fn watch(
        &self,
        id: &str,
        stop: &CancellationToken,
        show: &mut dyn FnMut(Picture) -> bool,
    ) -> Result<()> {
        let mut last = Ok(());
        for input in inputs(id, (1280, 720), 30, self.os)? {
            match self.watch_way(input, stop, show) {
                Ok(()) => return Ok(()),
                Err(e) => last = Err(e),
            }
            if stop.is_cancelled() {
                return Ok(());
            }
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As FFmpeg 9 writes it, with invented devices.
    const DEVICES: &str = r#"
[in#0 @ 000001] "HD Cam (1234:5678)" (video)
[in#0 @ 000001]   Alternative name "@device_pnp_\\?\usb#vid_1234&pid_5678#1"
[in#0 @ 000001] "HD Cam (1234:5678)" (video)
[in#0 @ 000001]   Alternative name "@device_pnp_\\?\usb#vid_1234&pid_5678#2"
[in#0 @ 000001] "Virtual "studio" camera" (none)
[in#0 @ 000001]   Alternative name "@device_sw_{860BB310}\{A3FCE0F5}"
[in#0 @ 000001] "Card" (audio, video)
[in#0 @ 000001] "Microphone" (audio)
[in#0 @ 000001]   Alternative name "@device_cm_{33D9A762}\wave_{1}"
Error opening input file none.
"#;

    #[test]
    fn two_cameras_of_one_model_are_told_apart() {
        let cameras = parse_devices(DEVICES);
        let names: Vec<_> = cameras.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["HD Cam (1234:5678)", "HD Cam (1234:5678)", "Card"]);
        assert!(cameras[0].id.ends_with("#1") && cameras[1].id.ends_with("#2"));
        assert_eq!(cameras[2].id, "Card", "without another name");
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn a_camera_is_opened_in_a_few_ways_and_never_named_in_the_logs() {
        for (os, format) in [(HostOs::Windows, "dshow"), (HostOs::Linux, "v4l2")] {
            let ways = inputs("Secret cam", (1280, 720), 30, os).unwrap();
            assert_eq!(ways.len(), 3);
            assert!(ways[0].contains(&"1280x720".to_owned()) && ways[0].contains(&"30".to_owned()));
            assert!(!ways[2].contains(&"-video_size".to_owned()), "as it likes");
            for way in ways {
                assert!(way.contains(&format.to_owned()));
                assert!(way.last().unwrap().ends_with("Secret cam"));
                assert!(!without_device(&way).join(" ").contains("Secret"));
            }
        }
        assert!(inputs("x", (1280, 720), 30, HostOs::Other).is_err());
        // Other sources stay as they are.
        let other = ["-f", "lavfi", "-i", "testsrc2"].map(String::from);
        assert_eq!(without_device(&other), other);
    }

    #[test]
    fn finds_the_cameras_of_linux_without_opening_them() {
        let dir = tempfile::tempdir().unwrap();
        let (system, devices) = (dir.path().join("sys"), dir.path().join("dev"));
        for (node, name, index) in [
            ("video10", "Other", "0"),
            ("video0", "HD Cam", "0"),
            ("video1", "HD Cam", "1"),
            ("radio0", "Radio", "0"),
        ] {
            let folder = system.join(node);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("name"), format!("{name}\n")).unwrap();
            std::fs::write(folder.join("index"), format!("{index}\n")).unwrap();
        }
        let cameras = video4linux(&system, &devices);
        let names: Vec<_> = cameras.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["HD Cam", "Other"]);
        assert!(cameras[0].id.ends_with("video0"));
        assert!(video4linux(&dir.path().join("none"), &devices).is_empty());
    }

    #[test]
    fn the_preview_ends_when_nobody_looks_any_more() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let cameras = FfmpegCameras::new(ffmpeg);
        let stop = CancellationToken::new();
        let mut seen = Vec::new();
        let mut look = |p: Picture| {
            seen.push((p.width, p.height));
            assert_eq!(p.data.len(), (p.width * p.height * 4) as usize);
            seen.len() < 3
        };
        cameras.watch(Camera::PATTERN, &stop, &mut look).unwrap();
        assert_eq!(seen.len(), 3);
        assert!(
            seen.iter().all(|(w, h)| *w == 480 && h.abs_diff(270) <= 4),
            "{seen:?}"
        );
        // Cancelled from outside, with no picture on the way.
        stop.cancel();
        let mut none = |_: Picture| panic!("not wanted");
        cameras.watch(Camera::PATTERN, &stop, &mut none).unwrap();
    }
}
