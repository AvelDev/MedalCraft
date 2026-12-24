//! Which settings may leave the computer in a report. A new field stays out of it until
//! somebody adds it here.
use medalcraft_core::config::Settings;
use std::{collections::BTreeMap, fmt::Debug, path::Path};

type Shown = (&'static str, String);

/// Settings that say nothing about the user, with their values.
pub fn settings(s: &Settings) -> Vec<Shown> {
    fn v(value: impl Debug) -> String {
        format!("{value:?}")
    }
    let chosen = |chosen: bool| if chosen { "chosen" } else { "default" }.to_owned();
    let path = |p: &Path| chosen(!p.as_os_str().is_empty());
    let (c, a, d, u) = (&s.capture, &s.audio, &s.detection, &s.ui);
    let microphone = match a.microphone.trim() {
        "" | "off" => "off".into(),
        m => chosen(m != "default"),
    };
    vec![
        ("capture.target", v(c.target)),
        ("capture.display", v(c.display)),
        ("capture.fps", v(c.fps)),
        ("capture.width", v(c.width)),
        ("capture.height", v(c.height)),
        ("capture.codec", v(c.codec)),
        ("capture.encoder", v(c.encoder)),
        (
            "capture.allow_software_fallback",
            v(c.allow_software_fallback),
        ),
        ("capture.bitrate", v(c.bitrate)),
        (
            "capture.keyframe_interval_seconds",
            v(c.keyframe_interval_seconds),
        ),
        ("capture.draw_cursor", v(c.draw_cursor)),
        ("replay.duration_seconds", v(s.replay.duration_seconds)),
        ("replay.max_bytes", v(s.replay.max_bytes)),
        ("clips.directory", path(&s.clips.directory)),
        ("clips.clip_seconds", v(s.clips.clip_seconds)),
        ("clips.hotkey", s.clips.hotkey.clone()),
        ("clips.mix_audio_on_export", v(s.clips.mix_audio_on_export)),
        ("hotkeys.recording", s.hotkeys.recording.clone()),
        ("hotkeys.screenshot", s.hotkeys.screenshot.clone()),
        ("storage.limit_gb", v(s.storage.limit_gb)),
        ("storage.auto_delete", v(s.storage.auto_delete)),
        ("storage.trash_days", v(s.storage.trash_days)),
        ("audio.separate_tracks", v(a.separate_tracks)),
        (
            "audio.include_process_children",
            v(a.include_process_children),
        ),
        ("audio.game_audio", v(a.game_audio)),
        ("audio.voice_audio", v(a.voice_audio)),
        ("audio.voice_programs", count(a.voice_programs.len())),
        ("audio.microphone", microphone),
        ("audio.noise_reduction", v(a.noise_reduction)),
        ("audio.bitrate", v(a.bitrate)),
        ("detection.trigger", v(d.trigger)),
        ("detection.poll_interval_ms", v(d.poll_interval_ms)),
        ("detection.extra_games", count(d.extra_games.len())),
        ("detection.ignored", count(d.ignored.len())),
        ("detection.unsure", count(d.unsure.len())),
        ("cloud.enabled", v(s.cloud.enabled)),
        ("cloud.chunk_bytes", v(s.cloud.chunk_bytes)),
        ("community.status", v(s.community.status)),
        ("ffmpeg.path", path(&s.ffmpeg.path)),
        ("ui.community_preview", v(u.community_preview)),
        ("ui.on_close", v(u.on_close)),
        ("ui.save_sound", v(u.save_sound)),
        ("ui.save_sound_volume", v(u.save_sound_volume)),
        ("ui.overlay", v(u.overlay)),
        ("ui.overlay_place", v(u.overlay_place)),
    ]
}

fn count(n: usize) -> String {
    format!("{n} on the list")
}

/// Every field as text, by its place in the file. For comparing only.
fn fields(s: &Settings) -> BTreeMap<String, String> {
    fn walk(at: String, value: &toml::Value, out: &mut BTreeMap<String, String>) {
        if let toml::Value::Table(table) = value {
            for (key, value) in table {
                let dot = if at.is_empty() { "" } else { "." };
                walk(format!("{at}{dot}{key}"), value, out);
            }
        } else {
            out.insert(at, value.to_string());
        }
    }
    let mut out = BTreeMap::new();
    if let Ok(all) = toml::Value::try_from(s) {
        walk(String::new(), &all, &mut out);
    }
    out
}

/// What changed. A field that is not disclosed gives only its name.
pub fn changes(old: &Settings, new: &Settings) -> Vec<String> {
    let (before, after) = (fields(old), fields(new));
    let shown: BTreeMap<_, _> = settings(new).into_iter().collect();
    let changed = |key: &&String| before.get(*key) != after.get(*key);
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).filter(changed).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .map(|key| match shown.get(key.as_str()) {
            Some(value) => format!("{key}={value}"),
            None => key.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fields that never go into a report.
    const PRIVATE: [&str; 7] = [
        "cloud.client_id",
        "cloud.folder_name",
        "cloud.max_parallel_uploads",
        "cloud.provider",
        "community.project",
        "community.server",
        "ui.tray_explained",
    ];

    fn marked() -> Settings {
        let mut s = Settings::default();
        let tajne = || "Tajne".to_owned();
        s.clips.directory = "C:/Tajne".into();
        s.ffmpeg.path = "C:/Tajne/ffmpeg.exe".into();
        s.audio.microphone = tajne();
        s.audio.voice_programs = vec![tajne()];
        s.detection.extra_games = vec![tajne()];
        s.detection.ignored = vec![tajne()];
        s.detection.unsure = vec![tajne()];
        s.cloud.client_id = tajne();
        s.cloud.folder_name = tajne();
        s
    }

    #[test]
    fn somebody_decided_about_every_field() {
        let shown = settings(&marked());
        for key in fields(&marked()).keys() {
            let is_shown = shown.iter().any(|(k, _)| k == key);
            let is_private = PRIVATE.contains(&key.as_str());
            assert!(is_shown != is_private, "{key}: decide if it may be shown");
        }
        assert_eq!(fields(&marked()).len(), shown.len() + PRIVATE.len());
    }

    #[test]
    fn names_do_not_get_out() {
        let shown = settings(&marked());
        assert!(shown.iter().all(|(_, v)| !v.contains("Tajne")), "{shown:?}");
        let changes = changes(&Settings::default(), &marked());
        assert!(changes.iter().all(|c| !c.contains("Tajne")), "{changes:?}");
        for wanted in [
            "audio.microphone=chosen",
            "clips.directory=chosen",
            "cloud.client_id",
            "detection.ignored=1 on the list",
        ] {
            assert!(changes.iter().any(|c| c == wanted), "{wanted} {changes:?}");
        }
        assert!(super::changes(&marked(), &marked()).is_empty());
    }
}
