//! The sound of a finished clip alone, in one MP3.
use super::{MediaInfo, audio_filters, os, seconds};
use medalcraft_core::{Error, Result, edit::ClipEdit};
use std::{ffi::OsString, path::Path};

pub(super) fn arguments(
    source: &Path,
    mut edit: ClipEdit,
    info: &MediaInfo,
    destination: &Path,
) -> Result<Vec<OsString>> {
    edit.separate_tracks = false;
    let sound = audio_filters(&edit, &info.sounds);
    let Some((label, _)) = sound.outputs.first() else {
        return Err(Error::unsupported("the clip has no sound"));
    };
    let mut args = os(["-loglevel", "error", "-nostdin", "-y"]);
    args.extend(os(["-ss", &seconds(edit.start_ms)]));
    args.extend(os(["-t", &seconds(edit.span_ms()), "-i"]));
    args.push(source.into());
    args.extend(os(["-filter_complex", &sound.filters, "-map", label]));
    // No MP3 has more than 48 kHz and two channels.
    args.extend(os(["-ar", "48000", "-ac", "2"]));
    args.extend(os(["-c:a", "libmp3lame", "-b:a", "320k"]));
    args.extend(os(["-progress", "pipe:1", "-f", "mp3"]));
    args.push(destination.into());
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::super::{
        FfmpegClipEditor,
        tests::{pcm, tone},
    };
    use super::*;
    use crate::ffmpeg::Ffmpeg;
    use medalcraft_core::edit::{ClipEditor, Cut};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    /// The game has another tone in each two seconds, and the microphone its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_sound_is_that_of_the_finished_clip() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source ż.mp4");
        let game = "aevalsrc='0.2*sin(2*PI*t*(400+400*floor(t/2)))':s=48000:d=6";
        let mut args = os(["-loglevel", "error", "-y", "-f", "lavfi", "-i"]);
        args.push("testsrc=s=320x240:r=30:d=6".into());
        args.extend(os(["-f", "lavfi", "-i", game]));
        args.extend(os(["-f", "lavfi", "-i", "sine=3000:r=48000:d=6"]));
        args.extend(os(["-map", "0", "-map", "1", "-map", "2"]));
        args.extend(os(["-c:v", "mpeg4", "-c:a", "aac", "-b:a", "192k"]));
        args.push((&source).into());
        ffmpeg.run(args).unwrap();

        let editor = FfmpegClipEditor::new(ffmpeg.clone());
        let save = async |edit: &ClipEdit, name: &str| {
            let (to, cancel) = (dir.path().join(name), CancellationToken::new());
            let (from, quiet) = (source.clone(), Arc::new(|_| {}));
            let made = editor.sound(from, edit.clone(), to.clone(), quiet, cancel);
            made.await.map(|()| to)
        };
        let whole = save(&ClipEdit::whole(6_000), "whole.mp3").await.unwrap();
        let bytes = std::fs::metadata(&whole).unwrap().len();
        assert!((230_000..250_000).contains(&bytes), "320 kb/s: {bytes}");
        let heard = pcm(&ffmpeg, &whole, 0);
        assert!(heard.len().abs_diff(6 * 48_000) < 4_800, "{}", heard.len());
        assert!(tone(&heard[106_000..180_000], 800.0) > 0.15);
        assert!(tone(&heard[106_000..180_000], 3000.0) > 0.08, "one mix");

        // The two seconds in the middle are gone, and so is the microphone.
        let mut edit = ClipEdit {
            cuts: vec![Cut {
                start_ms: 2_000,
                end_ms: 4_000,
            }],
            mic_muted: true,
            game_volume: 50,
            ..ClipEdit::whole(6_000)
        };
        let heard = pcm(&ffmpeg, &save(&edit, "cut.mp3").await.unwrap(), 0);
        assert!(heard.len().abs_diff(4 * 48_000) < 4_800, "{}", heard.len());
        assert!(tone(&heard, 800.0) < 0.003, "{}", tone(&heard, 800.0));
        assert!(tone(&heard, 3000.0) < 0.003, "{}", tone(&heard, 3000.0));
        for (part, hz) in [(10_000..80_000, 400.0), (106_000..180_000, 1200.0)] {
            let level = tone(&heard[part], hz);
            assert!((level - 0.1).abs() < 0.02, "{hz} Hz: {level}");
        }

        edit.game_volume = 0;
        let none = save(&edit, "none.mp3").await.unwrap_err();
        assert!(none.to_string().ends_with("the clip has no sound"));
        let files = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(files, 3, "nothing half-made is left");
    }
}
