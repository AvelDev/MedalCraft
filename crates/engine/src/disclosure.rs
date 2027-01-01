//! Which settings may leave the computer in a report. A new field stays out of it until
//! somebody adds it here.
use crate::{CameraStatus, EngineStatus, SecondStatus};
use medalcraft_core::{
    config::{
        EventSettings, HotkeyEntry, LANGUAGES, ProgramAudio, ScreenPart, SecondSettings, Settings,
        VoiceSettings,
    },
    events::EventGame,
    hotkey::Hotkey,
    layers::Place,
    library::ClipKind,
};
use std::{collections::BTreeMap, fmt::Debug, path::Path};

type Shown = (&'static str, String);

const CAPTURE_PART: [&str; 5] = [
    "capture.part.monitor",
    "capture.part.region.x",
    "capture.part.region.y",
    "capture.part.region.width",
    "capture.part.region.height",
];
const LAST_PART: [&str; 5] = [
    "ui.last_part.monitor",
    "ui.last_part.region.x",
    "ui.last_part.region.y",
    "ui.last_part.region.width",
    "ui.last_part.region.height",
];
const CAMERA_PLACE: [&str; 9] = [
    "layers.camera.place.x",
    "layers.camera.place.y",
    "layers.camera.place.size",
    "layers.camera.place.aspect",
    "layers.camera.place.round",
    "layers.camera.place.mirror",
    "layers.camera.place.zoom",
    "layers.camera.place.pan_x",
    "layers.camera.place.pan_y",
];
const PICTURE_PLACE: [&str; 9] = [
    "layers.picture.place.x",
    "layers.picture.place.y",
    "layers.picture.place.size",
    "layers.picture.place.aspect",
    "layers.picture.place.round",
    "layers.picture.place.mirror",
    "layers.picture.place.zoom",
    "layers.picture.place.pan_x",
    "layers.picture.place.pan_y",
];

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
    let second = &s.second;
    let mut all = vec![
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
        ("hotkeys.mark", s.hotkeys.mark.clone()),
        ("hotkeys.hold", v(&s.hotkeys.hold)),
        ("hotkeys.hold_ms", v(s.hotkeys.hold_ms)),
        ("storage.limit_gb", v(s.storage.limit_gb)),
        ("storage.auto_delete", v(s.storage.auto_delete)),
        ("storage.trash_days", v(s.storage.trash_days)),
        ("sizes.last_mb", v(s.sizes.last_mb)),
        ("sizes.shrink_mb", v(s.sizes.shrink_mb)),
        ("sizes.shrink_during_games", v(s.sizes.shrink_during_games)),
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
        ("ui.editor_save", v(u.editor_save)),
        ("ui.confirm_overwrite", v(u.confirm_overwrite)),
        // Never the text from the file: anything could be written there.
        ("ui.language", v(LANGUAGES[u.language_index()])),
    ];
    // Like in the file: what was never used is not there.
    let quiet = Settings::default();
    let news = [
        ("capture.blend", c.blend != quiet.capture.blend, v(c.blend)),
        ("capture.hdr", c.hdr, v(c.hdr)),
        (
            "audio.microphone_mono",
            a.microphone_mono,
            v(a.microphone_mono),
        ),
        ("audio.limiter", a.limiter, v(a.limiter)),
        (
            "ui.tray_icon",
            u.tray_icon != quiet.ui.tray_icon,
            v(u.tray_icon),
        ),
        (
            "ui.above_protected",
            u.above_protected,
            v(u.above_protected),
        ),
    ];
    let used = news.into_iter().filter(|(_, used, _)| *used);
    all.extend(used.map(|(key, _, value)| (key, value)));
    for (key, hotkey) in [
        ("hotkeys.game_only", &s.hotkeys.game_only),
        ("hotkeys.second_only", &s.hotkeys.second_only),
        ("hotkeys.overlay", &s.hotkeys.overlay),
        ("hotkeys.live", &s.hotkeys.live),
    ] {
        if !hotkey.is_empty() {
            all.push((key, hotkey.clone()));
        }
    }
    // The phrases are words of the user.
    if s.voice != VoiceSettings::default() {
        all.push(("voice.enabled", v(s.voice.enabled)));
        all.push(("voice.phrases", count(s.voice.phrases.len())));
    }
    // Which services, but not the addresses. The keys are not in the settings at all.
    if !s.live.is_default() {
        let live = &s.live;
        all.extend([
            ("live.width", v(live.width)),
            ("live.height", v(live.height)),
            ("live.fps", v(live.fps)),
            ("live.bitrate", v(live.bitrate)),
            ("live.confirmed", v(live.confirmed)),
            ("live.sounds.game", v(live.sounds.game)),
            ("live.sounds.voice", v(live.sounds.voice)),
            ("live.sounds.microphone", v(live.sounds.microphone)),
            ("live.sounds.music", v(live.sounds.music)),
            ("live.sounds.browsers", v(live.sounds.browsers)),
            ("live.sounds.others", v(live.sounds.others)),
            ("live.twitch.enabled", v(live.twitch.enabled)),
            ("live.youtube.enabled", v(live.youtube.enabled)),
            ("live.kick.enabled", v(live.kick.enabled)),
            ("live.server.enabled", v(live.server.enabled)),
        ]);
        let servers = [
            ("live.twitch.server", &live.twitch),
            ("live.youtube.server", &live.youtube),
            ("live.kick.server", &live.kick),
            ("live.server.server", &live.server),
        ];
        let own = servers.into_iter().filter(|(_, d)| !d.server.is_empty());
        all.extend(own.map(|(key, _)| (key, chosen(true))));
    }
    if s.events != EventSettings::default() {
        all.push(("events.daily_limit", v(s.events.daily_limit)));
        for (game, enabled, clips) in [
            (EventGame::Cs2, "events.cs2.enabled", "events.cs2.clips"),
            (
                EventGame::Dota2,
                "events.dota2.enabled",
                "events.dota2.clips",
            ),
            (
                EventGame::League,
                "events.league.enabled",
                "events.league.clips",
            ),
            (EventGame::Osu, "events.osu.enabled", "events.osu.clips"),
            (
                EventGame::RocketLeague,
                "events.rocket_league.enabled",
                "events.rocket_league.clips",
            ),
        ] {
            let choice = s.events.of(game);
            all.push((enabled, v(choice.enabled)));
            all.push((clips, v(&choice.clips)));
        }
    }
    if !s.hotkeys.more.is_empty() {
        let one = |h: &HotkeyEntry| {
            // Never the text from the file, like with the language.
            let keys = Hotkey::parse(&h.keys).map_or_else(|_| "none".into(), |k| k.to_string());
            let hold = if h.hold { " held" } else { "" };
            let seconds = h.seconds.map(|s| format!(" {s} s")).unwrap_or_default();
            format!("{:?} {keys}{hold}{seconds}", h.action)
        };
        let more: Vec<_> = s.hotkeys.more.iter().map(one).collect();
        all.push(("hotkeys.more", more.join(", ")));
    }
    if let Some(mb) = s.sizes.copy_mb {
        all.push(("sizes.copy_mb", v(mb)));
    }
    let programs = &a.programs;
    if *programs != ProgramAudio::default() {
        all.extend([
            ("audio.programs.separate", v(programs.separate)),
            ("audio.programs.music", v(programs.music)),
            ("audio.programs.browsers", v(programs.browsers)),
            ("audio.programs.others", v(programs.others)),
            ("audio.programs.own", count(programs.own.len())),
        ]);
    }
    for (keys, part) in [(CAPTURE_PART, &c.part), (LAST_PART, &u.last_part)] {
        if *part != ScreenPart::default() {
            let r = part.region;
            let values = [
                chosen(!part.monitor.is_empty()),
                v(r.x),
                v(r.y),
                v(r.width),
                v(r.height),
            ];
            all.extend(keys.into_iter().zip(values));
        }
    }
    // Never a name of a skin or of a font.
    all.extend(s.look.disclosed());
    if *second != SecondSettings::default() {
        let choice = &second.choice;
        all.extend([
            ("second.save", v(second.save)),
            ("second.fps", v(second.fps)),
            ("second.width", v(second.width)),
            ("second.height", v(second.height)),
            ("second.bitrate", v(second.bitrate)),
            ("second.max_bytes", v(second.max_bytes)),
            ("second.games", count(second.games.len())),
            ("second.choice.source", v(choice.source)),
            ("second.choice.monitor", chosen(!choice.monitor.is_empty())),
            ("second.choice.program", chosen(!choice.program.is_empty())),
            ("second.choice.region.x", v(choice.region.x)),
            ("second.choice.region.y", v(choice.region.y)),
            ("second.choice.region.width", v(choice.region.width)),
            ("second.choice.region.height", v(choice.region.height)),
        ]);
    }
    if !second.film.is_default() {
        let film = &second.film;
        all.extend([
            ("second.film.layout", v(film.layout)),
            ("second.film.inset.corner", v(film.inset.corner)),
            ("second.film.inset.size", v(film.inset.size)),
        ]);
    }
    // Never the name of a camera, a file or the text.
    let layers = &s.layers;
    if !layers.is_default() {
        let (camera, picture, text) = (&layers.camera, &layers.picture, &layers.text);
        all.extend([
            ("layers.camera.enabled", v(camera.enabled)),
            ("layers.camera.device", chosen(!camera.device.is_empty())),
            ("layers.camera.fps", v(camera.fps)),
            ("layers.camera.width", v(camera.width)),
            ("layers.camera.height", v(camera.height)),
            ("layers.camera.bitrate", v(camera.bitrate)),
            ("layers.picture.enabled", v(picture.enabled)),
            ("layers.picture.file", path(&picture.file)),
            ("layers.text.enabled", v(text.enabled)),
            ("layers.text.text.text", chosen(!text.text.text.is_empty())),
            ("layers.text.text.x", v(text.text.x)),
            ("layers.text.text.y", v(text.text.y)),
            ("layers.text.text.size", v(text.text.size)),
            ("layers.text.text.color", v(text.text.color)),
            ("layers.text.text.style", v(text.text.style)),
        ]);
        let place = |p: &Place| {
            let shape = [v(p.x), v(p.y), v(p.size), v(p.aspect), v(p.round)];
            let cut = [v(p.mirror), v(p.zoom), v(p.pan_x), v(p.pan_y)];
            shape.into_iter().chain(cut)
        };
        all.extend(CAMERA_PLACE.into_iter().zip(place(&camera.place)));
        all.extend(PICTURE_PLACE.into_iter().zip(place(&picture.place)));
    }
    all
}

/// What the application is doing and how much it holds. No game, clip, album or message.
pub fn status(s: &EngineStatus) -> Vec<Shown> {
    let clips = |kind| s.clips.iter().filter(|c| c.kind == kind).count();
    let second = match &s.second {
        SecondStatus::Off => "off".into(),
        SecondStatus::Starting => "starting".into(),
        SecondStatus::Recording => "recorded".into(),
        SecondStatus::Missing(why) => crate::journal::no_second(why),
    };
    let camera = match &s.camera {
        CameraStatus::Off => "off".into(),
        CameraStatus::Starting => "starting".into(),
        CameraStatus::Recording => "recorded".into(),
        CameraStatus::Missing(why) => format!("missing: {why:?}"),
    };
    let mib = |bytes: u64| format!("{} MiB", bytes >> 20);
    let yes = |yes: bool| if yes { "yes" } else { "no" }.to_owned();
    vec![
        ("state", format!("{:?}", s.state())),
        ("game", yes(s.game.is_some())),
        ("evidence", format!("{:?}", s.game_why)),
        ("encoder", format!("{:?}", s.encoder)),
        ("second picture", second),
        ("camera", camera),
        (
            "pairs",
            s.clips
                .iter()
                .filter(|c| c.second.is_some())
                .count()
                .to_string(),
        ),
        (
            "clips to make smaller",
            s.clips
                .iter()
                .flat_map(|c| c.files())
                .filter(|c| c.shrink)
                .count()
                .to_string(),
        ),
        ("audio tracks", s.audio_tracks.to_string()),
        ("audio problem", yes(s.audio_problem.is_some())),
        ("buffered", format!("{} s", s.buffered.as_secs())),
        ("buffer", mib(s.buffer_bytes as u64)),
        ("dropped packets", s.dropped_packets.to_string()),
        ("being saved", s.saving.to_string()),
        ("long recording", yes(s.recording.is_some())),
        ("live", yes(s.live.is_some())),
        ("hotkeys that work", s.keys.len().to_string()),
        ("hotkeys that do not", s.hotkey_problems.len().to_string()),
        ("hotkeys by", format!("{:?}", s.hotkeys_by)),
        ("library ready", yes(s.library_ready)),
        ("clips", clips(ClipKind::Clip).to_string()),
        ("recordings", clips(ClipKind::Recording).to_string()),
        ("screenshots", clips(ClipKind::Screenshot).to_string()),
        ("in the trash", s.trash.len().to_string()),
        ("albums", s.albums.len().to_string()),
        ("size of the clips", mib(s.usage.clips)),
        ("size of the trash", mib(s.usage.trash)),
        ("size of the work files", mib(s.usage.work)),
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
    use medalcraft_core::{
        config::SecondChoice,
        look::{Density, Events, Hemisphere, IconSet, Mode, Own, Palette, Skin},
        season::Event,
    };

    /// Fields that never go into a report.
    const PRIVATE: [&str; 10] = [
        "cloud.client_id",
        "cloud.folder_name",
        "cloud.max_parallel_uploads",
        "cloud.provider",
        "community.project",
        "community.server",
        "layers.camera.name",
        "layers.text.text.end_ms",
        "layers.text.text.start_ms",
        "ui.tray_explained",
    ];

    fn marked() -> Settings {
        let mut s = Settings::default();
        let secret = || "Secret".to_owned();
        s.clips.directory = "C:/Secret".into();
        s.ffmpeg.path = "C:/Secret/ffmpeg.exe".into();
        s.audio.microphone = secret();
        s.audio.voice_programs = vec![secret()];
        s.detection.extra_games = vec![secret()];
        s.detection.ignored = vec![secret()];
        s.detection.unsure = vec![secret()];
        s.cloud.client_id = secret();
        s.cloud.folder_name = secret();
        s.ui.language = secret();
        s.hotkeys.game_only = "Alt+F8".into();
        s.hotkeys.second_only = "Alt+F9".into();
        s.hotkeys.overlay = "Alt+F10".into();
        s.hotkeys.live = "Alt+F11".into();
        for service in medalcraft_core::live::LiveService::ALL {
            s.live.destination_mut(service).server = "rtmp://Secret/live".into();
        }
        s.sizes.copy_mb = Some(20);
        s.capture.blend = medalcraft_core::config::Blend::Light;
        (s.capture.hdr, s.audio.microphone_mono, s.audio.limiter) = (true, true, true);
        s.ui.above_protected = true;
        s.ui.tray_icon = medalcraft_core::config::TrayIcon::Mono;
        s.voice.enabled = true;
        s.events.cs2.enabled = true;
        s.voice.phrases = vec![medalcraft_core::voice::Phrase::new("Secret")];
        s.second.choice.monitor = secret();
        s.second.choice.program = secret();
        s.second.film.inset.size = 40;
        s.layers.camera.device = secret();
        s.layers.camera.name = secret();
        s.layers.picture.file = "C:/Secret/me.png".into();
        s.layers.text.text.text = secret();
        s.capture.part.monitor = secret();
        s.ui.last_part.monitor = secret();
        s.second.set_game("Secret", Some(SecondChoice::default()));
        // With every key of the look in the file
        let color = Some(medalcraft_core::color::Rgb(0x123456));
        let own = Own {
            background: color,
            panel: color,
            text: color,
        };
        let skin = Skin {
            mode: Mode::System,
            palette: Palette::Ocean,
            accent: color,
            dark: own,
            light: own,
            font: "system:Secret".into(),
            text_size: 120,
            side_bar: 80,
            playback_bar: 6,
            timeline: 120,
            rounding: 50,
            density: Density::Roomy,
            icons: IconSet::Thin,
        };
        s.hotkeys.hold = vec![medalcraft_core::hotkey::HotkeyAction::SaveClip];
        s.hotkeys.hold_ms = 700;
        s.hotkeys.more = vec![HotkeyEntry {
            action: medalcraft_core::hotkey::HotkeyAction::SaveClip,
            keys: secret(),
            hold: true,
            seconds: Some(120),
        }];
        s.look.keep("Secret", skin.clone());
        s.look.skin = skin;
        s.look.events = Events {
            theme: Some(Event::Winter),
            for_season: true,
            auto: true,
            offer: false,
            motion: false,
            hemisphere: Hemisphere::South,
            asked: vec![secret()],
        };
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
        assert!(
            shown.iter().all(|(_, v)| !v.contains("Secret")),
            "{shown:?}"
        );
        let changes = changes(&Settings::default(), &marked());
        assert!(changes.iter().all(|c| !c.contains("Secret")), "{changes:?}");
        for wanted in [
            "audio.microphone=chosen",
            "clips.directory=chosen",
            "cloud.client_id",
            "detection.ignored=1 on the list",
            "hotkeys.more=SaveClip none held 120 s",
        ] {
            assert!(changes.iter().any(|c| c == wanted), "{wanted} {changes:?}");
        }
        assert!(super::changes(&marked(), &marked()).is_empty());
    }
}
