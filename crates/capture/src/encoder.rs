//! Runtime encoder probe. An encoder counts only after a real test encode succeeds:
//! the name being compiled into FFmpeg does not prove a driver or device exists.
use crate::{
    ffmpeg::{Ffmpeg, StderrTail},
    host::HostOs,
    ts::demux::TsDemuxer,
    video::{Frames, encoder_args},
};
use medalcraft_core::{
    Error, Result,
    config::{Blend, MAX_FPS},
    media::Codec,
    video::{
        CaptureTarget, EncoderBackend, EncoderCapability, EncoderConfig, HardwareEncoder,
        VideoConfig,
    },
};
use std::{
    collections::HashSet,
    io::Read,
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};

pub fn encoder_name(backend: EncoderBackend, codec: Codec) -> Option<&'static str> {
    use Codec::*;
    use EncoderBackend::*;
    Some(match (backend, codec) {
        (Nvenc, H264) => "h264_nvenc",
        (Nvenc, Hevc) => "hevc_nvenc",
        (Amf, H264) => "h264_amf",
        (Amf, Hevc) => "hevc_amf",
        (QuickSync, H264) => "h264_qsv",
        (QuickSync, Hevc) => "hevc_qsv",
        (Vaapi, H264) => "h264_vaapi",
        (Vaapi, Hevc) => "hevc_vaapi",
        (MediaFoundation, H264) => "h264_mf",
        (MediaFoundation, Hevc) => "hevc_mf",
        (Software, H264) => "libx264",
        (Software, Hevc) => "libx265",
        (Nvenc, Av1) => "av1_nvenc",
        (Amf, Av1) => "av1_amf",
        (QuickSync, Av1) => "av1_qsv",
        (Vaapi, Av1) => "av1_vaapi",
        // The FFmpeg that comes with the application for Windows is built without SVT-AV1.
        (Software, Av1) if cfg!(windows) => "libaom-av1",
        (Software, Av1) => "libsvtav1",
        _ => return None,
    })
}

pub fn candidate_backends(os: HostOs) -> &'static [EncoderBackend] {
    use EncoderBackend::*;
    match os {
        HostOs::Windows => &[Nvenc, Amf, QuickSync, MediaFoundation, Software],
        HostOs::Linux | HostOs::Wayland => &[Nvenc, Vaapi, QuickSync, Software],
        HostOs::Other => &[Software],
    }
}

/// Whether the capture graph hands GPU surfaces to this encoder without a CPU copy.
pub fn gpu_import(os: HostOs, backend: EncoderBackend) -> bool {
    os == HostOs::Windows && matches!(backend, EncoderBackend::Nvenc | EncoderBackend::Amf)
}

/// Speed of the AV1 encoders of the processor. Both must keep up with a live picture and give
/// every picture at once: those held back would be placed that much later than the sound.
/// `rate` is what the other encoders get, with the highest bitrate and the buffer.
pub(crate) fn software_av1(name: &str, bitrate: u32, rate: &[String]) -> Vec<String> {
    if name == "libsvtav1" {
        // SVT-AV1 has no variable bitrate without a delay, and before 3.0 it refuses to start
        // with a highest bitrate next to a constant one.
        let args = "-preset 10 -svtav1-params pred-struct=1:rc=2:scd=0 -b:v";
        let args = args.split(' ').map(String::from);
        return args.chain([bitrate.to_string()]).collect();
    }
    let args = "-usage realtime -cpu-used 8 -row-mt 1 -lag-in-frames 0";
    let args = args.split(' ').map(String::from);
    args.chain(rate.iter().cloned()).collect()
}

/// What the test of an encoder adds after its input. AV1 is tried with the options of a real
/// recording, because an encoder may work and still refuse one of them.
fn test_args(backend: EncoderBackend, codec: Codec, name: &str) -> Result<Vec<String>> {
    if codec == Codec::Av1 {
        return encoder_args(
            &VideoConfig {
                canvas: None,
                target: CaptureTarget::TestPattern,
                width: 1280,
                height: 720,
                fps: 30,
                encoder: EncoderConfig {
                    backend,
                    codec,
                    bitrate: 2_000_000,
                    keyframe_interval: Duration::from_secs(2),
                },
                draw_cursor: false,
                blend: Blend::Off,
                hdr: false,
                paired: false,
                sparse: false,
            },
            Frames::Cpu,
            None,
        );
    }
    let format = match backend {
        EncoderBackend::Vaapi => ["-vf", "format=nv12,hwupload"],
        _ => ["-pix_fmt", "yuv420p"],
    };
    Ok(format
        .into_iter()
        .chain(["-c:v", name])
        .map(String::from)
        .collect())
}

pub const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// Parse `ffmpeg -encoders` output into encoder names.
pub fn parse_encoder_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let flags = parts.next()?;
            let name = parts.next()?;
            (flags.len() == 6 && flags.starts_with(['V', 'A', 'S']) && name != "=")
                .then(|| name.to_owned())
        })
        .collect()
}

const NO_ANSWER: &str = "no answer";

/// Try everything at once. What did not answer gets one more try, because a busy computer can
/// be slow, and a hardware encoder should not be given up for that.
fn try_all<T: Clone + Send + 'static>(
    jobs: Vec<T>,
    test: impl Fn(&T) -> Result<()> + Clone + Send + 'static,
) -> Vec<(T, Result<()>)> {
    let run = |jobs: Vec<T>| -> Vec<(T, Result<()>)> {
        let threads: Vec<_> = jobs
            .into_iter()
            .map(|job| {
                let (test, given) = (test.clone(), job.clone());
                (job, std::thread::spawn(move || test(&given)))
            })
            .collect();
        let ended = |(job, thread): (T, std::thread::JoinHandle<Result<()>>)| {
            let result = thread.join();
            (
                job,
                result.unwrap_or_else(|_| Err(Error::backend("probe panicked"))),
            )
        };
        threads.into_iter().map(ended).collect()
    };
    let silent = |r: &Result<()>| matches!(r, Err(Error::Backend(e)) if e == NO_ANSWER);
    let mut all = run(jobs);
    let again: Vec<usize> = (0..all.len()).filter(|i| silent(&all[*i].1)).collect();
    let jobs = again.iter().map(|i| all[*i].0.clone()).collect();
    for (i, second) in again.into_iter().zip(run(jobs)) {
        all[i] = second;
    }
    all
}

pub struct FfmpegEncoderProbe {
    ffmpeg: Ffmpeg,
    os: HostOs,
    cache: Mutex<Option<Vec<EncoderCapability>>>,
}

impl FfmpegEncoderProbe {
    pub fn new(ffmpeg: Ffmpeg) -> Self {
        Self {
            ffmpeg,
            os: HostOs::current(),
            cache: Mutex::new(None),
        }
    }

    fn test_encode(
        ffmpeg: &Ffmpeg,
        backend: EncoderBackend,
        codec: Codec,
        name: &str,
    ) -> Result<()> {
        let mut cmd = ffmpeg.command();
        cmd.args(["-loglevel", "error", "-nostdin"]);
        if backend == EncoderBackend::Vaapi {
            cmd.args(["-vaapi_device", VAAPI_DEVICE]);
        }
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=1280x720:r=30",
            "-frames:v",
            "3",
        ]);
        cmd.args(test_args(backend, codec, name)?);
        cmd.args(["-f", "null", "-"]);
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let tail = StderrTail::quiet();
        let errors = child.stderr.take().map(|e| tail.spawn_reader(e));
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::backend(NO_ANSWER));
                }
            }
        }
        if let Some(errors) = errors {
            let _ = errors.join();
        }
        Err(Error::backend(tail.summary().unwrap_or_default()))
    }

    fn probe(&self) -> Result<Vec<EncoderCapability>> {
        let listing = self.ffmpeg.run(["-encoders"])?;
        let available = parse_encoder_list(&String::from_utf8_lossy(&listing));
        let mut jobs = Vec::new();
        // Tests on a computer in use must not take the graphics card from a game.
        let software_only =
            std::env::var_os("MEDALCRAFT_TEST_ENCODERS").is_some_and(|v| v == "software");
        for &backend in candidate_backends(self.os) {
            if software_only && backend != EncoderBackend::Software {
                continue;
            }
            for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
                let Some(name) = encoder_name(backend, codec) else {
                    continue;
                };
                if !available.contains(name) {
                    tracing::debug!(name, "encoder is not in this ffmpeg");
                    continue;
                }
                jobs.push((backend, codec, name));
            }
        }
        let mut caps: Vec<EncoderCapability> = Vec::new();
        let ffmpeg = self.ffmpeg.clone();
        let tried = try_all(jobs, move |(backend, codec, name)| {
            Self::test_encode(&ffmpeg, *backend, *codec, name)
        });
        for ((backend, codec, _), works) in tried {
            if let Err(e) = works {
                tracing::info!(?backend, ?codec, error = %e, "encoder does not work here");
                continue;
            }
            match caps.iter_mut().find(|c| c.backend == backend) {
                Some(c) => c.codecs.push(codec),
                None => caps.push(EncoderCapability {
                    backend,
                    codecs: vec![codec],
                    gpu_import: gpu_import(self.os, backend),
                }),
            }
        }
        Ok(caps)
    }
}

/// Pictures in a second that this encoder makes with the options of a very fast recording.
/// `None`: it does not work with them. Takes a second or two.
pub fn speed(
    ffmpeg: &Ffmpeg,
    backend: EncoderBackend,
    codec: Codec,
    size: (u32, u32),
    bitrate: u32,
) -> Result<Option<u32>> {
    const LONGEST: Duration = Duration::from_secs(3);
    let (width, height) = size;
    let config = VideoConfig {
        canvas: None,
        target: CaptureTarget::TestPattern,
        width,
        height,
        fps: MAX_FPS,
        encoder: EncoderConfig {
            backend,
            codec,
            bitrate,
            keyframe_interval: Duration::from_secs(2),
        },
        draw_cursor: false,
        blend: Blend::Off,
        hdr: false,
        paired: false,
        sparse: false,
    };
    let mut cmd = ffmpeg.command();
    cmd.args(["-loglevel", "error", "-nostdin"]);
    if backend == EncoderBackend::Vaapi {
        cmd.args(["-vaapi_device", VAAPI_DEVICE]);
    }
    // A few pictures again and again: making them must not be the slow part.
    let pattern = format!(
        "testsrc2=size={width}x{height}:rate={MAX_FPS},format=nv12,loop=-1:12:0,\
         setpts=N/{MAX_FPS}/TB"
    );
    cmd.args(["-f", "lavfi", "-i", &pattern, "-frames:v", "600"]);
    cmd.args(encoder_args(&config, Frames::Cpu, None)?);
    cmd.args(["-f", "mpegts", "-flush_packets", "1", "pipe:1"]);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut out = child.stdout.take().expect("stdout piped");
    let mut demux = TsDemuxer::without_waiting();
    let (mut first, mut last, mut pictures) = (None, Instant::now(), 0u32);
    let mut buf = vec![0; 256 * 1024];
    while let Ok(n @ 1..) = out.read(&mut buf) {
        pictures += demux.push(&buf[..n]).len() as u32;
        if pictures > 0 {
            last = Instant::now();
            // Its start is not a part of the speed, so those before are not counted.
            let (since, _) = *first.get_or_insert((last, pictures));
            if last - since > LONGEST {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(first.and_then(|(since, early)| {
        let seconds = (last - since).as_secs_f64();
        let made = f64::from(pictures - early);
        (made > 30.0 && seconds > 0.0).then(|| (made / seconds) as u32)
    }))
}

impl HardwareEncoder for FfmpegEncoderProbe {
    fn capabilities(&self) -> Result<Vec<EncoderCapability>> {
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| Error::InvalidState("encoder probe cache poisoned"))?;
        if let Some(caps) = cache.as_ref() {
            return Ok(caps.clone());
        }
        let caps = self.probe()?;
        *cache = Some(caps.clone());
        Ok(caps)
    }

    fn forget(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            *cache = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_encoder_that_did_not_answer_is_tried_once_more() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let tries = std::sync::Arc::new([const { AtomicU32::new(0) }; 3]);
        let count = tries.clone();
        let made = try_all(vec![0usize, 1, 2], move |i| {
            match (*i, count[*i].fetch_add(1, Ordering::SeqCst)) {
                (0, _) | (1, 1) => Ok(()),
                (1, _) => Err(Error::backend(NO_ANSWER)),
                _ => Err(Error::backend("no such device")),
            }
        });
        let works: Vec<_> = made.iter().map(|(i, r)| (*i, r.is_ok())).collect();
        assert_eq!(works, [(0, true), (1, true), (2, false)]);
        let tries: Vec<_> = tries.iter().map(|t| t.load(Ordering::SeqCst)).collect();
        assert_eq!(tries, [1, 2, 1]);
    }

    #[test]
    fn av1_is_tried_with_the_options_of_a_recording() {
        let rate = ["-b:v", "9", "-maxrate", "13", "-bufsize", "18"].map(String::from);
        let svt = software_av1("libsvtav1", 9, &rate).join(" ");
        assert!(svt.ends_with("scd=0 -b:v 9"), "{svt}");
        let aom = software_av1("libaom-av1", 9, &rate).join(" ");
        assert!(aom.ends_with("-lag-in-frames 0 -b:v 9 -maxrate 13 -bufsize 18"));

        for backend in [EncoderBackend::Nvenc, EncoderBackend::Software] {
            let name = encoder_name(backend, Codec::Av1).unwrap();
            let tried = test_args(backend, Codec::Av1, name).unwrap().join(" ");
            assert!(tried.contains(&format!("-c:v {name} ")), "{tried}");
            assert!(tried.contains("-b:v 2000000") && tried.contains("-force_key_frames"));
        }
        let old = test_args(EncoderBackend::Vaapi, Codec::H264, "h264_vaapi").unwrap();
        assert_eq!(old.join(" "), "-vf format=nv12,hwupload -c:v h264_vaapi");

        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let name = encoder_name(EncoderBackend::Software, Codec::Av1).unwrap();
        let list = ffmpeg.run(["-encoders"]).unwrap();
        if parse_encoder_list(&String::from_utf8_lossy(&list)).contains(name) {
            FfmpegEncoderProbe::test_encode(&ffmpeg, EncoderBackend::Software, Codec::Av1, name)
                .unwrap();
        }
    }

    #[test]
    fn parses_encoder_listing() {
        let text = "Encoders:\n V..... = Video\n ------\n V....D h264_nvenc           NVIDIA NVENC\n A....D aac                  AAC\n V..... h264_qsv             QSV\n";
        let set = parse_encoder_list(text);
        assert!(set.contains("h264_nvenc"));
        assert!(set.contains("aac"));
        assert!(set.contains("h264_qsv"));
        assert!(!set.contains("="));
        assert!(!set.contains("------"));
    }

    #[test]
    fn the_speed_of_an_encoder_is_measured() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipped: no ffmpeg");
            return;
        };
        let software = |size| {
            speed(
                &ffmpeg,
                EncoderBackend::Software,
                Codec::H264,
                size,
                4_000_000,
            )
        };
        let (small, big) = (software((320, 180)), software((2560, 1440)));
        let (small, big) = (small.unwrap().unwrap(), big.unwrap().unwrap_or(0));
        assert!(small > big, "{small} {big}");
        assert_eq!(software((0, 0)).unwrap(), None);
    }

    #[test]
    fn names_and_candidates() {
        assert_eq!(
            encoder_name(EncoderBackend::Amf, Codec::Hevc),
            Some("hevc_amf")
        );
        assert_eq!(encoder_name(EncoderBackend::Nvenc, Codec::Aac), None);
        assert_eq!(
            encoder_name(EncoderBackend::QuickSync, Codec::Av1),
            Some("av1_qsv")
        );
        assert!(!candidate_backends(HostOs::Linux).contains(&EncoderBackend::Amf));
        assert!(gpu_import(HostOs::Windows, EncoderBackend::Nvenc));
        assert!(!gpu_import(HostOs::Linux, EncoderBackend::Nvenc));
    }
}
