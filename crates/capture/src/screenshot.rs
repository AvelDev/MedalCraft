//! One picture of the screen as PNG. It has its own short FFmpeg process, so it needs no
//! running capture and does not touch one.
use crate::{
    ffmpeg::{Ffmpeg, StderrTail},
    host::HostOs,
    mux::{put_in_place, temp_path},
    video::{DisplayResolver, OutputResolver, cut, first_picture, picture_args, raw_input},
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    config::Blend,
    video::{
        CaptureTarget, FrameGrabber, Output, Picture, Pictures, PixelFormat, Studio, Treatment,
    },
};
use std::{
    io::{Read, Write},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

/// A minimized window gives no pictures at all.
const PATIENCE: Duration = Duration::from_secs(8);
pub(crate) const PNG_END: &[u8] = b"IEND\xae\x42\x60\x82";
const PNG: [&str; 9] = [
    "-frames:v",
    "1",
    "-vf",
    "format=rgb24",
    "-c:v",
    "png",
    "-f",
    "image2pipe",
    "pipe:1",
];

pub struct FfmpegFrameGrabber {
    ffmpeg: Ffmpeg,
    display: Option<DisplayResolver>,
    output: Option<OutputResolver>,
    pictures: Option<Arc<dyn Pictures>>,
    studio: Option<Arc<dyn Studio>>,
}

impl FfmpegFrameGrabber {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self {
            ffmpeg,
            display: None,
            output: None,
            pictures: None,
            studio: None,
        }
    }

    pub fn with_display_resolver(mut self, resolver: DisplayResolver) -> Self {
        self.display = Some(resolver);
        self
    }

    pub fn with_output_resolver(mut self, resolver: OutputResolver) -> Self {
        self.output = Some(resolver);
        self
    }

    /// Takes a monitor in HDR, which would be too bright otherwise.
    pub fn with_studio(mut self, studio: Option<Arc<dyn Studio>>) -> Self {
        self.studio = studio;
        self
    }

    /// `None`: it is not in HDR, or the usual way has to do.
    async fn treated(&self, target: &CaptureTarget, cursor: bool) -> Option<Picture> {
        let (studio, target) = (self.studio.clone()?, target.clone());
        let open = move || {
            studio.light(&target)?;
            let opened = studio.open(&Treatment {
                target,
                bound: (0, 0),
                fps: 60,
                cursor,
                blend: Blend::Off,
                format: PixelFormat::Bgrx,
            });
            opened
                .inspect_err(|e| tracing::warn!(error = %e, "a picture in HDR"))
                .ok()
        };
        let pictures = tokio::task::spawn_blocking(open).await.ok()??;
        first_picture(&pictures).await.ok()
    }

    pub fn with_pictures(mut self, pictures: Option<Arc<dyn Pictures>>) -> Self {
        self.pictures = pictures;
        self
    }
}

fn grab(
    ffmpeg: &Ffmpeg,
    args: Vec<String>,
    input: Option<Picture>,
    patience: Duration,
) -> Result<Vec<u8>> {
    let mut child = ffmpeg
        .command()
        .args(args)
        .stdin(match input {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let tail = StderrTail::default();
    let errors = child.stderr.take().map(|s| tail.spawn_reader(s));
    let mut stdout = child.stdout.take().expect("stdout piped");
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        stdout.read_to_end(&mut data).map(|_| data)
    });
    if let (Some(picture), Some(mut to)) = (input, child.stdin.take()) {
        // FFmpeg reports by itself what it did not get.
        std::thread::spawn(move || to.write_all(&picture.data));
    }
    let end = Instant::now() + patience;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let data = reader
        .join()
        .map_err(|_| Error::backend("screenshot reader panicked"))??;
    if let Some(e) = errors {
        let _ = e.join();
    }
    match status {
        // A half of a picture must not be saved.
        Some(s) if s.success() && data.ends_with(PNG_END) => Ok(data),
        None => Err(Error::backend("no picture to take")),
        _ => Err(Error::backend(
            tail.summary().unwrap_or_else(|| "no picture".into()),
        )),
    }
}

/// One picture of a source for the settings, as PNG in the memory: it never gets to the disk.
/// `within` is a bounding box; 0 keeps the full size. `output`: see `OutputResolver`.
pub fn preview(
    ffmpeg: &Ffmpeg,
    target: &CaptureTarget,
    output: Option<Output>,
    within: (u32, u32),
) -> Result<Vec<u8>> {
    let mut ways = picture_args(target, false, HostOs::current(), None, output.as_ref())?;
    if within.0 != 0 {
        let (w, h) = within;
        let scale = format!(",scale={w}:{h}:force_original_aspect_ratio=decrease");
        for args in &mut ways {
            let filters = args
                .iter()
                .position(|a| a == "-vf" || a == "-filter_complex");
            if let Some(at) = filters {
                args[at + 1].push_str(&scale);
            }
        }
    }
    grab_first(ffmpeg, ways)
}

/// The first of these ways that gives a picture.
fn grab_first(ffmpeg: &Ffmpeg, mut ways: Vec<Vec<String>>) -> Result<Vec<u8>> {
    let last = ways.pop().unwrap_or_default();
    for args in ways {
        match grab(ffmpeg, args, None, PATIENCE) {
            Ok(data) => return Ok(data),
            Err(e) => tracing::warn!(error = %e, "the screen is not duplicated"),
        }
    }
    grab(ffmpeg, last, None, PATIENCE)
}

/// The file appears complete or not at all.
pub(crate) fn write(data: &[u8], to: &Path) -> Result<()> {
    let part = temp_path(to);
    let result = std::fs::write(&part, data)
        .map_err(Error::from)
        .and_then(|()| put_in_place(&part, to));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

impl FfmpegFrameGrabber {
    async fn png(&self, target: CaptureTarget, cursor: bool) -> Result<Vec<u8>> {
        let display = match (&target, &self.display) {
            (CaptureTarget::Display(index), Some(resolve)) => resolve(index),
            _ => None,
        };
        let output = self.output.as_ref().and_then(|find| find(&target));
        let input = match (&target, &self.pictures) {
            (CaptureTarget::PortalSelection { .. }, Some(p)) => Some(first_picture(p).await?),
            _ if output.is_none() => self.treated(&target, cursor).await,
            _ => None,
        };
        let ffmpeg = self.ffmpeg.clone();
        let work: Box<dyn FnOnce() -> Result<Vec<u8>> + Send> = match input {
            Some(picture) => {
                let mut args = vec!["-loglevel".into(), "error".into()];
                args.extend(raw_input(&picture, false));
                args.extend(PNG.map(String::from));
                if let CaptureTarget::PortalSelection {
                    part: Some(part), ..
                } = &target
                    && let Some(filter) = args.iter_mut().find(|a| *a == "format=rgb24")
                {
                    let size = (picture.width, picture.height);
                    *filter = format!("{},format=rgb24", cut(*part, size)?);
                }
                Box::new(move || grab(&ffmpeg, args, Some(picture), PATIENCE))
            }
            None => {
                let os = HostOs::current();
                let ways = picture_args(&target, cursor, os, display, output.as_ref())?;
                Box::new(move || grab_first(&ffmpeg, ways))
            }
        };
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|e| Error::backend(format!("screenshot task: {e}")))?
    }
}

#[async_trait]
impl FrameGrabber for FfmpegFrameGrabber {
    async fn grab(&self, target: CaptureTarget, cursor: bool, to: &Path) -> Result<()> {
        let (png, to) = (self.png(target, cursor).await?, to.to_path_buf());
        tokio::task::spawn_blocking(move || write(&png, &to))
            .await
            .map_err(|e| Error::backend(format!("screenshot task: {e}")))?
    }

    async fn look(&self, target: CaptureTarget) -> Result<Vec<u8>> {
        self.png(target, false).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::config::Region;

    #[tokio::test]
    async fn takes_one_complete_picture() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("ffmpeg not available, skipped");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        // A pattern of the image writer must not be made of the name.
        let to = dir.path().join("100% %d.png");
        FfmpegFrameGrabber::new(ffmpeg.clone())
            .grab(CaptureTarget::TestPattern, false, &to)
            .await
            .unwrap();
        let data = std::fs::read(&to).unwrap();
        assert!(data.starts_with(b"\x89PNG") && data.ends_with(PNG_END));
        let size = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
        assert_eq!((size(16), size(20)), (1280, 720));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let size = |data: &[u8]| {
            let number = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
            (number(16), number(20))
        };
        let small = preview(&ffmpeg, &CaptureTarget::SecondPattern, None, (320, 320)).unwrap();
        assert_eq!(size(&small).0, 320);
        let full = preview(&ffmpeg, &CaptureTarget::TestPattern, None, (0, 0)).unwrap();
        assert_eq!(size(&full), (1280, 720));

        struct Red;
        impl Pictures for Red {
            fn next(&self, _: u64, _: Duration) -> Result<Option<Picture>> {
                Ok(Some(Picture {
                    number: 1,
                    width: 321,
                    height: 200,
                    format: medalcraft_core::video::PixelFormat::Bgrx,
                    data: Arc::new([0, 0, 255, 0].repeat(321 * 200)),
                }))
            }
        }
        let whole = CaptureTarget::PortalSelection {
            window: true,
            part: None,
        };
        FfmpegFrameGrabber::new(ffmpeg.clone())
            .with_pictures(Some(Arc::new(Red)))
            .grab(whole, false, &to)
            .await
            .unwrap();
        assert_eq!(size(&std::fs::read(&to).unwrap()), (321, 200));
        let part = Some(Region {
            x: 101,
            y: 7,
            width: 180,
            height: 170,
        });
        let part = CaptureTarget::PortalSelection {
            window: false,
            part,
        };
        let shared = FfmpegFrameGrabber::new(ffmpeg.clone()).with_pictures(Some(Arc::new(Red)));
        assert_eq!(size(&shared.look(part).await.unwrap()), (180, 170));

        let slow: Vec<String> = "-re -f lavfi -i testsrc2=d=60 -f null -"
            .split(' ')
            .map(Into::into)
            .collect();
        let e = grab(&ffmpeg, slow, None, Duration::from_millis(300)).unwrap_err();
        assert!(e.to_string().contains("no picture to take"), "{e}");
        let missing = dir.path().join("missing/x.png");
        assert!(write(b"x", &missing).is_err());
    }
}
