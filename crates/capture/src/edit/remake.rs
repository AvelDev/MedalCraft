//! An edited version that takes the place of its original. It is read to its end before anybody
//! may use it.
use super::{inspect, shrink::read_back};
use crate::ffmpeg::Ffmpeg;
use medalcraft_core::{Error, Result, edit::RenderProgress, media::Clip};
use std::{path::Path, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// The sound of a file may end a moment before or after its picture.
const TOLERANCE_MS: u64 = 500;

/// The progress of a part of the work.
pub(super) fn part(progress: &RenderProgress, from: f32, to: f32) -> RenderProgress {
    let progress = Arc::clone(progress);
    Arc::new(move |f| progress(from + (to - from) * f))
}

/// `made` as it was to be; returns it with the length that the file really has.
pub(super) fn check(
    ffmpeg: &Ffmpeg,
    made: Clip,
    progress: &RenderProgress,
    cancel: &CancellationToken,
) -> Result<Clip> {
    read_back(ffmpeg, &made.path, progress, cancel)?;
    let info = inspect(ffmpeg, &made.path)?;
    let wanted = made.duration.as_millis() as u64;
    let bytes = size(&made.path)?;
    let tracks = made.tracks.len().saturating_sub(1);
    if bytes == 0
        || info.duration_ms.abs_diff(wanted) > TOLERANCE_MS
        || info.audio_tracks as usize != tracks
    {
        tracing::warn!(
            bytes,
            wanted_ms = wanted,
            made_ms = info.duration_ms,
            tracks,
            made_tracks = info.audio_tracks,
            "the new version is not what it should be"
        );
        return Err(Error::format("the new file is not the same clip"));
    }
    Ok(Clip {
        duration: Duration::from_millis(info.duration_ms),
        ..made
    })
}

fn size(file: &Path) -> Result<u64> {
    Ok(std::fs::metadata(file)?.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{ClipEditor, FfmpegClipEditor};
    use medalcraft_core::{
        edit::ClipEdit,
        media::{Sound, TrackId},
    };

    #[tokio::test(flavor = "multi_thread")]
    async fn the_new_version_keeps_its_tracks_and_is_checked() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("klip ż.mp4");
        let command = "-loglevel error -y -f lavfi -i testsrc2=s=320x180:r=30:d=4 \
            -f lavfi -i sine=440:r=48000:d=4 -f lavfi -i sine=880:r=48000:d=4 \
            -map 0 -map 1 -map 2 -metadata:s:a:0 handler_name=Gra \
            -metadata:s:a:1 handler_name=Mikrofon -pix_fmt yuv420p -c:v mpeg4 -c:a aac";
        let mut args: Vec<std::ffi::OsString> =
            command.split_whitespace().map(Into::into).collect();
        args.push(source.clone().into());
        ffmpeg.run(args).unwrap();
        let before = std::fs::read(&source).unwrap();

        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let none: RenderProgress = Arc::new(|_| {});
        let edit = ClipEdit {
            start_ms: 1_000,
            end_ms: 3_000,
            speed: 200,
            separate_tracks: true,
            ..ClipEdit::default()
        };
        let to = dir.path().join("nowy.mp4");
        let remake = |cancel: CancellationToken| {
            let (from, edit, to) = (source.clone(), edit.clone(), to.clone());
            editor.remake(from, edit, to, Arc::clone(&none), cancel)
        };
        let made = remake(CancellationToken::new()).await.unwrap();
        let length = made.duration.as_millis() as u64;
        assert!(length.abs_diff(1_000) < 150, "{length}");
        let sounds = [Sound::Game, Sound::Microphone].map(Sound::track);
        assert_eq!(made.tracks, [&[TrackId::VIDEO][..], &sounds].concat());

        let checked = |clip: &Clip| {
            let never = CancellationToken::new();
            check(&ffmpeg, clip.clone(), &none, &never).is_ok()
        };
        assert!(checked(&made));
        let longer = Clip {
            duration: made.duration + Duration::from_secs(1),
            ..made.clone()
        };
        assert!(!checked(&longer), "a part is missing");
        let more = Clip {
            tracks: [&made.tracks[..], &[TrackId::VOICE]].concat(),
            ..made.clone()
        };
        assert!(!checked(&more), "a track is missing");
        let mut cut = std::fs::read(&to).unwrap();
        let half = cut.len() / 2;
        cut[half..half + 5_000].fill(0);
        std::fs::write(&to, &cut).unwrap();
        assert!(!checked(&made), "damaged");
        std::fs::remove_file(&to).unwrap();

        // Interrupted: nothing is left, and the source is as it was.
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(remake(cancel).await, Err(Error::Cancelled)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read(&source).unwrap(), before);
    }
}
