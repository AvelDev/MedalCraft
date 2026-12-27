//! A smaller file that takes the place of a clip. The clip is gone afterwards, so the new file
//! is read to its end and compared before anybody may use it.
use super::{FfmpegClipEditor, MediaInfo, fit, fit::limit_bytes, inspect, os};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::{
    Error, Result,
    edit::{ClipEdit, RenderProgress},
};
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

/// The lengths of the tracks of one file differ by this much too.
const TOLERANCE_MS: u64 = 250;

pub(super) fn render(
    ffmpeg: &Ffmpeg,
    encoder: impl FnOnce() -> Result<&'static str>,
    (source, destination): (&Path, &Path),
    megabytes: u32,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    let info = inspect(ffmpeg, source)?;
    let edit = ClipEdit {
        separate_tracks: info.audio_tracks > 1,
        max_megabytes: megabytes,
        ..ClipEdit::whole(info.duration_ms)
    };
    if info.sounds.len() != info.audio_tracks as usize {
        return Err(Error::unsupported("the clip has tracks of unknown sound"));
    }
    let part = |from: f32, to: f32| -> RenderProgress {
        let progress = Arc::clone(progress);
        Arc::new(move |f| progress(from + (to - from) * f))
    };
    let files = (source, destination);
    fit::render(
        ffmpeg,
        encoder,
        files,
        &edit,
        &info,
        &part(0.0, 0.95),
        cancel,
    )?;
    read_back(ffmpeg, destination, &part(0.95, 1.0), cancel)?;
    let bytes = (
        std::fs::metadata(source)?.len(),
        std::fs::metadata(destination)?.len(),
    );
    compare(&info, &inspect(ffmpeg, destination)?, bytes, megabytes)
}

/// Decodes everything; the first error ends it.
pub(super) fn read_back(
    ffmpeg: &Ffmpeg,
    file: &Path,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<()> {
    let length = inspect(ffmpeg, file)?.duration_ms;
    let mut args = os(["-loglevel", "error", "-nostdin", "-xerror"]);
    args.extend(os(["-err_detect", "explode", "-i"]));
    args.push(file.into());
    args.extend(os(["-map", "0", "-progress", "pipe:1", "-f", "null", "-"]));
    FfmpegClipEditor::run(ffmpeg, args, length, progress, cancel)
}

/// The new file may take the place of the old one.
fn compare(
    was: &MediaInfo,
    made: &MediaInfo,
    (before, after): (u64, u64),
    megabytes: u32,
) -> Result<()> {
    if after == 0 || after >= before || after > limit_bytes(megabytes) {
        return Err(Error::unsupported(
            "the file is still larger than the limit",
        ));
    }
    let same = made.duration_ms.abs_diff(was.duration_ms) <= TOLERANCE_MS
        && made.audio_tracks == was.audio_tracks
        && (!was.named || (&made.sounds, &made.programs) == (&was.sounds, &was.programs));
    if same {
        Ok(())
    } else {
        tracing::warn!(
            length_ms = was.duration_ms,
            made_ms = made.duration_ms,
            tracks = was.audio_tracks,
            made_tracks = made.audio_tracks,
            "the smaller file is not the same clip"
        );
        Err(Error::format("the new file is not the same clip"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::ClipEditor;
    use medalcraft_core::media::Sound;

    fn info(duration_ms: u64, sounds: &[Sound]) -> MediaInfo {
        MediaInfo {
            duration_ms,
            audio_tracks: sounds.len() as u32,
            sounds: sounds.to_vec(),
            named: true,
            ..MediaInfo::default()
        }
    }

    #[test]
    fn another_clip_never_takes_the_place() {
        let both = [Sound::Game, Sound::Microphone];
        let was = info(30_000, &both);
        let ok = |made: &MediaInfo, bytes| compare(&was, made, bytes, 20).is_ok();
        let sizes = (60_000_000, 19_000_000);
        assert!(ok(&info(30_100, &both), sizes));
        assert!(!ok(&info(29_000, &both), sizes), "a part is missing");
        assert!(!ok(&info(30_000, &both[..1]), sizes), "a track is missing");
        let swapped = [Sound::Microphone, Sound::Game];
        assert!(!ok(&info(30_000, &swapped), sizes));
        for bytes in [
            (60_000_000, 0),
            (60_000_000, 20_000_001),
            (19_000_000, 19_000_000),
        ] {
            assert!(!ok(&was, bytes), "{bytes:?}");
        }
    }

    async fn shrink(ffmpeg: &Ffmpeg, source: &Path, megabytes: u32, to: &Path) -> Result<()> {
        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let progress: RenderProgress = Arc::new(|_| {});
        let cancel = CancellationToken::new();
        editor
            .shrink(source.into(), megabytes, to.into(), progress, cancel)
            .await
    }

    /// Noise with three tracks, as a clip of this program has them.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_smaller_clip_keeps_its_length_and_its_tracks() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("klip ż.mp4");
        let command = "-loglevel error -y -f lavfi \
            -i testsrc2=s=1280x720:r=60:d=14,noise=alls=40:allf=t \
            -f lavfi -i sine=440:r=48000:d=14 -f lavfi -i sine=880:r=48000:d=14 \
            -f lavfi -i sine=220:r=48000:d=14 -map 0 -map 1 -map 2 -map 3 \
            -pix_fmt yuv420p -c:v mpeg4 -q:v 20 -c:a aac";
        let mut args: Vec<std::ffi::OsString> =
            command.split_whitespace().map(Into::into).collect();
        for (i, sound) in Sound::ALL.iter().enumerate() {
            args.push(format!("-metadata:s:a:{i}").into());
            args.push(format!("handler_name={}", sound.title()).into());
        }
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let bytes = |p: &Path| std::fs::metadata(p).unwrap().len();
        let (was, before) = (inspect(&ffmpeg, &source).unwrap(), bytes(&source));
        assert!(was.named && was.audio_tracks == 3, "{was:?}");

        let to = dir.path().join("smaller.mp4");
        shrink(&ffmpeg, &source, 3, &to).await.unwrap();
        let made = inspect(&ffmpeg, &to).unwrap();
        println!(
            "{before} B, {} ms -> {} B, {} ms",
            was.duration_ms,
            bytes(&to),
            made.duration_ms
        );
        assert!(bytes(&to) <= 3_000_000 && bytes(&to) < before);
        assert!(made.duration_ms.abs_diff(was.duration_ms) <= 100);
        assert_eq!(made.sounds, was.sounds);

        // Too long for the limit, and a file that is not a video: nothing is left behind.
        for (from, why) in [(source.clone(), fit::TOO_LONG), (dir.path().into(), "")] {
            let never = dir.path().join("nothing.mp4");
            let error = shrink(&ffmpeg, &from, 1, &never).await.unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(bytes(&source), before);

        // A file cut in the middle does not pass, whatever its header says.
        let mut cut = std::fs::read(&to).unwrap();
        let from = cut.len() / 2;
        cut[from..from + 100_000].fill(0);
        std::fs::write(&to, cut).unwrap();
        let none: RenderProgress = Arc::new(|_| {});
        assert!(read_back(&ffmpeg, &to, &none, &CancellationToken::new()).is_err());
    }
}
