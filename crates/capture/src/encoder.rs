//! Runtime encoder probe. An encoder counts only after a real test encode succeeds:
//! the name being compiled into FFmpeg does not prove a driver or device exists.
use crate::{
    ffmpeg::{Ffmpeg, StderrTail},
    host::HostOs,
};
use medalcraft_core::{
    Error, Result,
    media::Codec,
    video::{EncoderBackend, EncoderCapability, HardwareEncoder},
};
use std::{
    collections::HashSet,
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
pub(crate) fn software_av1() -> &'static [&'static str] {
    if cfg!(windows) {
        &[
            "-usage",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-lag-in-frames",
            "0",
        ]
    } else {
        // SVT-AV1 has no variable bitrate without a delay.
        &[
            "-preset",
            "10",
            "-svtav1-params",
            "pred-struct=1:rc=2:scd=0",
        ]
    }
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
        if backend == EncoderBackend::Vaapi {
            cmd.args(["-vf", "format=nv12,hwupload"]);
        } else {
            cmd.args(["-pix_fmt", "yuv420p"]);
        }
        cmd.args(["-c:v", name]);
        if (backend, codec) == (EncoderBackend::Software, Codec::Av1) {
            cmd.args(software_av1()).args(["-b:v", "2000000"]);
        }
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
