//! What the engine writes to the logs: commands without the names in them, and now and then
//! a summary of the capture instead of an entry for every picture.
use crate::{Command, Engine, NoSecond};
use medalcraft_core::{
    audio::{AudioSource, TrackRoute},
    clock::SessionClock,
    label,
    library::ClipPatch,
    media::EncodedPacket,
    video::CaptureTarget,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

pub(crate) fn command(c: &Command) -> String {
    let clip = |what: &str, id: &str| format!("{what} {}", label::clip(id));
    let clips = |ids: &[String]| match ids {
        [id] => label::clip(id).to_string(),
        many => format!("{} clips", many.len()),
    };
    let limit = |megabytes: u32| match megabytes {
        0 => String::new(),
        mb => format!(" up to {mb} MB"),
    };
    match c {
        Command::StartCapture => "start capture".into(),
        Command::StopCapture => "stop capture".into(),
        Command::SaveClip { seconds: None } => "save clip".into(),
        Command::SaveClip { seconds: Some(s) } => format!("save clip of {s} s"),
        Command::RetryClip => "save the failed clip again".into(),
        Command::StartRecording => "start recording".into(),
        Command::StopRecording => "stop recording".into(),
        Command::StartLive => "go live".into(),
        Command::StopLive => "end the live stream".into(),
        Command::RecordScreen { region, .. } => {
            format!("record the screen part={}", region.is_some())
        }
        Command::LookAtScreen { anew } => format!("look at the screen anew={anew}"),
        Command::TakeScreenshot => "take screenshot".into(),
        Command::Press(action) => format!("press {action:?}"),
        Command::TestVoice(on) => format!("test the voice on={on}"),
        Command::ConfigureHotkeys => "configure hotkeys".into(),
        Command::ReloadSettings(_) => "reload settings".into(),
        Command::TrashClips(ids) => format!("trash {}", clips(ids)),
        Command::RestoreClips(ids) => format!("restore {}", clips(ids)),
        Command::PurgeClip(id) => clip("purge", id),
        Command::EmptyTrash => "empty trash".into(),
        Command::PatchClips { ids, patch } => {
            let what = match patch {
                ClipPatch::Favorite(on) => format!("favorite={on}"),
                ClipPatch::Album { member, .. } => format!("album member={member}"),
                ClipPatch::Edit(e) => format!("edit={}", e.is_some()),
                ClipPatch::Draft(e) => format!("draft={}", e.is_some()),
                ClipPatch::Link(l) => format!("link={}", l.is_some()),
                ClipPatch::Shrink(on) => format!("shrink={on}"),
                ClipPatch::Mark { at_ms, on } => format!("mark={on} at {at_ms} ms"),
            };
            format!("change {}: {what}", clips(ids))
        }
        Command::CreateAlbum(_) => "create album".into(),
        Command::DeleteAlbum(_) => "delete album".into(),
        Command::ImportClips(files) => format!("import {} files", files.len()),
        Command::ExportClips { ids, .. } => format!("export {}", clips(ids)),
        Command::SaveSound { id, .. } => clip("save the sound of", id),
        Command::SaveCopy { id, .. } => clip("save copy of", id),
        Command::Overwrite(files) => {
            let ids: Vec<String> = files.iter().map(|(id, _)| id.clone()).collect();
            format!("overwrite {}", clips(&ids))
        }
        Command::PrepareFile(id) => clip("prepare file of", id),
        Command::PrepareDrag(ids) => format!("prepare to drag {}", clips(ids)),
        Command::PrepareBoth { id, megabytes } => {
            format!("{}{}", clip("prepare both files of", id), limit(*megabytes))
        }
        Command::PrepareFilm {
            id,
            layout,
            megabytes,
        } => format!(
            "{} as {layout:?}{}",
            clip("prepare one film of", id),
            limit(*megabytes)
        ),
        Command::HoldClip(None) => "no clip is open".into(),
        Command::HoldClip(Some(id)) => clip("open", id),
        Command::KeepSize(id) => clip("keep the size of", id),
        Command::PrepareLimited { id, megabytes } => {
            format!("{} up to {megabytes} MB", clip("prepare file of", id))
        }
        Command::PrepareGif {
            id,
            start_ms,
            end_ms,
            megabytes,
        } => format!(
            "{} at {start_ms}-{end_ms} ms up to {megabytes} MB",
            clip("prepare gif of", id)
        ),
        Command::SaveFrame { id, at_ms, .. } => {
            format!("{} at {at_ms} ms", clip("save picture of", id))
        }
        Command::ShareClip(id) => clip("share", id),
        Command::CancelTransfer(id) => clip("cancel transfer of", id),
        Command::RenameClip { id, .. } => clip("rename", id),
        Command::RefreshLibrary => "refresh library".into(),
        Command::ClearRenders => "clear prepared files".into(),
        Command::UploadClip(id) => clip("upload", id),
        Command::CloudSignIn => "cloud sign-in".into(),
        Command::CloudSignOut => "cloud sign-out".into(),
        Command::Shutdown => "shutdown".into(),
    }
}

pub(crate) fn target(target: &CaptureTarget) -> String {
    match target {
        CaptureTarget::Process(_) => "program".into(),
        CaptureTarget::PortalSelection { window, part } => {
            format!("portal window={window} part={}", part.is_some())
        }
        CaptureTarget::Display(index) => format!("display {index}"),
        CaptureTarget::Window(_) => "window".into(),
        CaptureTarget::Monitor { part, .. } => format!("monitor part={}", part.is_some()),
        CaptureTarget::TestPattern => "test pattern".into(),
        CaptureTarget::SecondPattern => "second test pattern".into(),
        CaptureTarget::Camera(_) => "camera".into(),
    }
}

pub(crate) fn no_second(why: &NoSecond) -> String {
    match why {
        NoSecond::Monitor => "the monitor is not connected".into(),
        NoSecond::Window => "the program has no window".into(),
        NoSecond::Minimized => "the window is minimized".into(),
        NoSecond::Region => "the region is not on the monitor".into(),
        NoSecond::SameAsGame => "the game is there".into(),
        NoSecond::Encoder => "the encoder has no free session".into(),
        NoSecond::Unsupported(why) => format!("not supported: {why}"),
        NoSecond::Failed(e) => label::without_names(e).to_string(),
    }
}

pub(crate) fn routes(routes: &[TrackRoute]) -> String {
    let one = |r: &TrackRoute| {
        let source = match &r.source {
            AudioSource::Application { .. } => "game",
            AudioSource::SystemOutput => "system",
            AudioSource::SystemWithout(_) => "system without programs",
            AudioSource::Programs(_) => "programs",
            AudioSource::EveryProgram(_) => "every program",
            AudioSource::Microphone(m) if m == "default" => "default microphone",
            AudioSource::Microphone(_) => "chosen microphone",
            AudioSource::TestTone { .. } => "test tone",
        };
        format!("{}={source}", r.track.0)
    };
    routes.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// Counted since the last summary.
pub(crate) struct Counters {
    since: Instant,
    pictures: u64,
    bytes: u64,
    delay: Duration,
    longest_delay: Duration,
    sound: BTreeMap<u32, u64>,
    repeated: u64,
    skipped: u64,
}

impl Default for Counters {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            pictures: 0,
            bytes: 0,
            delay: Duration::ZERO,
            longest_delay: Duration::ZERO,
            sound: BTreeMap::new(),
            repeated: 0,
            skipped: 0,
        }
    }
}

impl Counters {
    pub fn packet(&mut self, packet: &EncodedPacket) {
        self.bytes += packet.data.len() as u64;
        if !packet.codec.is_video() {
            *self.sound.entry(packet.track.0).or_default() += 1;
            return;
        }
        // From the moment the picture was taken until its packet came here.
        let delay = SessionClock::now().saturating_sub(packet.pts);
        self.pictures += 1;
        self.delay += delay;
        self.longest_delay = self.longest_delay.max(delay);
    }
}

impl Engine {
    pub(crate) fn summary(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        let seconds = self.counters.since.elapsed().as_secs_f64();
        if seconds < EVERY.as_secs_f64() {
            return;
        }
        let health = self.video.health();
        let stats = self.video.replay_buffer().stats();
        let counted = std::mem::take(&mut self.counters);
        // Both start again with every process of FFmpeg.
        let since = |now: u64, before: u64| now.checked_sub(before).unwrap_or(now);
        let sound: Vec<String> = counted
            .sound
            .iter()
            .map(|(track, n)| format!("{track}:{:.0}/s", *n as f64 / seconds))
            .collect();
        tracing::info!(
            fps = %format_args!("{:.1}", counted.pictures as f64 / seconds),
            repeated = since(health.repeated, counted.repeated),
            skipped = since(health.skipped, counted.skipped),
            delay_ms = counted.delay.as_millis() as u64 / counted.pictures.max(1),
            longest_delay_ms = counted.longest_delay.as_millis() as u64,
            waiting_packets = session.packets.len(),
            mbps = %format_args!("{:.1}", counted.bytes as f64 * 8e-6 / seconds),
            buffer_s = stats.buffered.as_secs(),
            buffer_mb = stats.bytes / 1_000_000,
            buffer_disk_mb = stats.disk / 1_000_000,
            dropped_packets = stats.dropped_packets,
            sound = sound.join(" "),
            second = ?self.second.as_ref().map(|s| {
                let stats = s.buffer.stats();
                (s.is_running(), stats.packets, stats.bytes / 1_000_000)
            }),
            sound_problem = self.status.audio_problem.is_some(),
            recording = self.recording.is_some(),
            "capture"
        );
        self.counters.repeated = health.repeated;
        self.counters.skipped = health.skipped;
    }
}
