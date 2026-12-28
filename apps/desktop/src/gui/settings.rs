//! Settings screen: form values, hotkey capture, device probe and the Google account.
use super::{
    App, Form, GameEntry, Gui, Lib, MainWindow, ONLINE, Place, ProgramChoice, Question, Share,
    SpaceRow,
    clipboard::What,
    lang::{self, tr},
    layers, length, model, post, screen, second,
    shelf::{self, Sort},
    sound::{self, Sound},
    text, welcome, with,
};
use crate::form::{self, FormValues};
use chrono::Local;
use medalcraft_core::{
    config::{
        EncoderChoice, LANGUAGES, MAX_FPS, Settings, SizeSettings, StorageSettings, UiSettings,
    },
    detection::Unsure,
    hotkey::{Hotkey, HotkeyAction, HotkeyOwner},
    length::{OFFERED, at as length_at},
    library::{ClipKind, ClipRecord},
    video::EncoderBackend,
};
use medalcraft_engine::{
    Command, EngineStatus, config as settings_io,
    storage::{self, Cleanup},
};
use medalcraft_platform::{autostart::Autostart, instance, overlay};
use medalcraft_runtime::ProbeReport;
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Rows in the lists of what takes the space.
const TOP: usize = 5;
const MIC_TEST: Duration = Duration::from_secs(5);
/// Loudest sample of a microphone that hears nothing.
const SILENT: f32 = 0.003;

/// Chord text such as `Ctrl+Shift+F8`; empty for keys that cannot be a global hotkey.
fn chord(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> String {
    const NAMED: [(Key, &str); 21] = [
        (Key::F1, "F1"),
        (Key::F2, "F2"),
        (Key::F3, "F3"),
        (Key::F4, "F4"),
        (Key::F5, "F5"),
        (Key::F6, "F6"),
        (Key::F7, "F7"),
        (Key::F8, "F8"),
        (Key::F9, "F9"),
        (Key::F10, "F10"),
        (Key::F11, "F11"),
        (Key::F12, "F12"),
        (Key::Insert, "Insert"),
        (Key::Delete, "Delete"),
        (Key::Home, "Home"),
        (Key::End, "End"),
        (Key::PageUp, "PageUp"),
        (Key::PageDown, "PageDown"),
        (Key::Pause, "Pause"),
        (Key::ScrollLock, "ScrollLock"),
        (Key::Space, "Space"),
    ];
    let name = NAMED
        .iter()
        .find(|(k, _)| SharedString::from(*k) == key)
        .map_or_else(|| key.to_uppercase(), |(_, n)| (*n).to_owned());
    let mut parts: Vec<&str> = [
        (ctrl, "Ctrl"),
        (alt, "Alt"),
        (shift, "Shift"),
        (meta, "Win"),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, n)| *n)
    .collect();
    parts.push(&name);
    Hotkey::parse(&parts.join("+")).map_or_else(|_| String::new(), |h| h.to_string())
}

/// Name of the session for the texts and choices that depend on it.
fn system() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if medalcraft_core::session::is_wayland() {
        "wayland"
    } else {
        "x11"
    }
}

/// The desktop may answer late, so not on the UI thread.
#[cfg(not(windows))]
pub fn find_tray(ui: &MainWindow) {
    ui.global::<Form>().set_tray_ready(false);
    std::thread::spawn(|| {
        let ready = medalcraft_platform::tray::icon_present();
        post(move |g| g.ui.global::<Form>().set_tray_ready(ready));
    });
}

/// The command that does what a hotkey does, for the keys of the desktop.
fn command(program: &Path, config: Option<&Path>, argument: &str) -> String {
    let quoted = |p: &Path| {
        let text = p.display().to_string();
        let plain = |c: char| c.is_alphanumeric() || "/._-+".contains(c);
        if text.chars().all(plain) {
            text
        } else {
            let escaped = text.replace('\\', r"\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        }
    };
    let mut text = quoted(program);
    if let Some(config) = config {
        text += &format!(" --config {}", quoted(config));
    }
    format!("{text} {argument}")
}

/// An AppImage runs from a folder that is gone after it ends.
fn program() -> PathBuf {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| "medalcraft".into())
}

impl Gui {
    /// Shown even in the middle of other changes in the form: nothing here is edited.
    pub(super) fn follow_keys(&self, s: &EngineStatus) {
        let f = self.ui.global::<Form>();
        let (by, configurable) = match s.hotkeys_by {
            HotkeyOwner::Application => ("application", false),
            HotkeyOwner::Asked => ("asked", false),
            HotkeyOwner::Desktop { configurable } => ("desktop", configurable),
            // Without the commands the fields are still better than nothing.
            HotkeyOwner::Nobody if instance::PRESSES => ("nobody", false),
            HotkeyOwner::Nobody => ("application", false),
        };
        f.set_keys_by(by.into());
        f.set_keys_configurable(configurable);
        f.set_keys_problem(text::hotkey_problems(s).join(" ").into());
        self.follow_assigned(s);
    }

    /// For keys of the desktop.
    pub(super) fn command_of(&self, action: HotkeyAction) -> String {
        let own = settings_io::profile(&self.config_path).is_some();
        let config = own.then_some(self.config_path.as_path());
        let name = crate::COMMANDS.iter().find(|(a, _)| *a == action);
        let name = name.map_or("", |(_, name)| name);
        match std::env::var_os("FLATPAK_ID") {
            // The desktop does not see the file of the program.
            Some(id) => format!("flatpak run {}", command(Path::new(&id), config, name)),
            None => command(&program(), config, name),
        }
    }

    fn copy_command(&mut self, text: &str) {
        if self.copy_from_window(What::Text(text)) || self.clipboard(text, |c| c.set_text(text)) {
            self.toast("ok", tr!("Command copied."), None);
        }
    }

    pub(super) fn load_form(&self) {
        let v = form::from_settings(&self.settings, &self.microphones, self.displays);
        let f = self.ui.global::<Form>();
        f.set_system(system().into());
        self.show_choices();
        f.set_trigger(v.trigger);
        f.set_target(v.target);
        f.set_display(v.display);
        f.set_fps(v.fps);
        f.set_resolution(v.resolution);
        f.set_bitrate(v.bitrate_mbps);
        f.set_encoder(v.encoder);
        f.set_codec(v.codec);
        f.set_software(v.allow_software);
        f.set_cursor(v.draw_cursor);
        f.set_blend(v.blend);
        f.set_hdr(v.hdr);
        self.show_rates();
        f.set_kept(v.kept);
        f.set_clip_minutes(v.clip_minutes.into());
        f.set_clip_seconds(v.clip_seconds.into());
        self.show_hotkeys(&v.hotkeys);
        f.set_second_save(v.second_save);
        f.set_second_fps(v.second_fps);
        f.set_second_resolution(v.second_resolution);
        f.set_second_bitrate(v.second_bitrate_mbps);
        self.show_sizes();
        f.set_limit(v.limit);
        f.set_auto_delete(v.auto_delete);
        f.set_trash_days(v.trash_days);
        f.set_game_audio(v.game_audio);
        f.set_voice(v.voice);
        f.set_programs_apart(v.programs_apart);
        f.set_music(v.music);
        f.set_browsers(v.browsers);
        f.set_other_programs(v.other_programs);
        f.set_microphone(v.microphone);
        f.set_noise_reduction(v.noise_reduction);
        f.set_mono(v.mono);
        f.set_limiter(v.limiter);
        f.set_mix(v.mix_audio);
        f.set_directory(v.directory.into());
        f.set_ffmpeg(v.ffmpeg.into());
        f.set_cloud(v.cloud_enabled);
        f.set_client_id(v.client_id.into());
        f.set_server(v.server.into());
        f.set_project(v.project.into());
        f.set_community(v.community_preview);
        f.set_on_close(v.on_close);
        f.set_confirm_overwrite(v.confirm_overwrite);
        f.set_save_sound(v.save_sound);
        f.set_save_sound_volume(v.save_sound_volume);
        f.set_overlay_ready(overlay::SUPPORTED);
        f.set_overlay(v.overlay);
        f.set_overlay_place(v.overlay_place);
        f.set_quiet(v.quiet);
        self.screen.part.replace(self.settings.capture.part.clone());
        self.show_part();
        self.load_second();
        self.load_layers();
        self.show_games();
        f.set_autostart_ready(self.autostart.is_some());
        f.set_autostart(self.autostart_on);
        f.set_clip_dir(
            settings_io::clip_directory(&self.settings)
                .display()
                .to_string()
                .into(),
        );
        f.set_config_path(self.config_path.display().to_string().into());
        f.set_error(SharedString::default());
        f.set_dirty(false);
        self.load_look();
        self.show_voice();
        self.show_live();
        self.show_events();
        self.follow_lengths();
        self.refresh_storage();
    }

    /// The quick settings above the game have saved a change. What the user is changing in the
    /// form stays, apart from the same settings.
    pub(super) fn follow_quick(&self, old: &Settings) {
        let f = self.ui.global::<Form>();
        if !f.get_dirty() {
            return self.load_form();
        }
        let of = |s: &Settings| form::from_settings(s, &self.microphones, self.displays);
        let (old, new) = (of(old), of(&self.settings));
        macro_rules! follow {
            ($($name:ident: $set:ident),+ $(,)?) => { $(
                if old.$name != new.$name {
                    f.$set(new.$name.into());
                }
            )+ };
        }
        follow!(
            resolution: set_resolution,
            fps: set_fps,
            bitrate_mbps: set_bitrate,
            game_audio: set_game_audio,
            voice: set_voice,
            microphone: set_microphone,
            save_sound: set_save_sound,
        );
        self.show_rates();
        if (&old.clip_minutes, &old.clip_seconds) != (&new.clip_minutes, &new.clip_seconds) {
            f.set_clip_minutes(new.clip_minutes.into());
            f.set_clip_seconds(new.clip_seconds.into());
        }
        if (old.second_choice, old.second_games) != (new.second_choice, new.second_games) {
            self.load_second();
        }
        self.form_changed();
    }

    /// The choices of the pictures in a second, and what mixing them takes.
    pub(super) fn show_rates(&self) {
        let f = self.ui.global::<Form>();
        let now = u32::try_from(f.get_fps()).unwrap_or(0);
        let probe = self.probe.as_deref();
        let fastest = probe.and_then(|p| p.fastest);
        let rates = form::rates(now, fastest);
        let place = rates.iter().position(|r| *r == now).unwrap_or(0);
        let names: Vec<SharedString> = rates.iter().map(|r| r.to_string().into()).collect();
        // A new list closes the open one.
        if !f.get_rates().iter().eq(names.iter().cloned()) {
            f.set_rates(model(names));
        }
        f.set_rate(place as i32);
        let slow = fastest.filter(|most| *most < now.max(MAX_FPS));
        let note = slow.map(|most| {
            tr!(
                "This encoder makes up to {most} pictures in a second at this size.",
                most = most
            )
        });
        f.set_rate_note(note.unwrap_or_default().into());
        f.set_blend_ready(cfg!(windows) || !medalcraft_core::session::is_wayland());
        let displays = probe.map(|p| &p.displays[..]).unwrap_or_default();
        f.set_hz(displays.iter().map(|d| d.hz as i32).max().unwrap_or(0));
        let writes = |name: &String| name == "hevc_nvenc" || name == "av1_nvenc";
        let writes = probe.is_some_and(|p| p.encoders.iter().any(|e| e.1.iter().any(writes)));
        f.set_hdr_ready(cfg!(windows) && writes && displays.iter().any(|d| d.hdr));
        f.set_blend_load(self.blend_load().into());
    }

    /// How much of the processor mixing takes, for the size and the number in the form.
    fn blend_load(&self) -> String {
        let s = self.read_form();
        let c = &s.capture;
        let size = match (c.width, c.height) {
            (0, _) | (_, 0) => (2560, 1440),
            size => size,
        };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let part = medalcraft_capture::video::blend_load(size, c.fps) / threads as f64;
        tr!(
            "It takes about {percent}% of the processor.",
            percent = (part * 100.0).ceil().max(1.0)
        )
    }

    fn show_sizes(&self) {
        let v = form::from_settings(&self.settings, &self.microphones, self.displays);
        let f = self.ui.global::<Form>();
        f.set_copy_size(v.copy_size);
        f.set_copy_own(v.copy_own.into());
        f.set_shrink_size(v.shrink_size);
        f.set_shrink_own(v.shrink_own.into());
        f.set_shrink_in_games(v.shrink_in_games);
    }

    /// The dialog of copying remembers at once; other changes in the form keep waiting.
    pub(super) fn save_sizes(&mut self, change: impl FnOnce(&mut SizeSettings)) {
        let old = self.settings.sizes.copy_mb;
        self.save_at_once(|s| change(&mut s.sizes));
        if self.settings.sizes.copy_mb != old {
            self.show_sizes();
        }
    }

    /// The same for the choices of the editor.
    pub(super) fn save_ui(&mut self, change: impl FnOnce(&mut UiSettings)) {
        let old = self.settings.ui.confirm_overwrite;
        self.save_at_once(|s| change(&mut s.ui));
        let now = self.settings.ui.confirm_overwrite;
        if now != old {
            self.ui.global::<Form>().set_confirm_overwrite(now);
        }
    }

    pub(super) fn save_at_once(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut updated = self.settings.clone();
        change(&mut updated);
        if updated == self.settings {
            return;
        }
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            let text = tr!("Not saved: {why}", why = text::translate(&e.to_string()));
            self.problem(&text);
            return;
        }
        self.settings = updated.clone();
        self.send(Command::ReloadSettings(Box::new(updated)));
    }

    /// Names of what can be chosen, without touching the choices.
    pub(super) fn show_choices(&self) {
        let f = self.ui.global::<Form>();
        f.set_languages(model(lang::NAMES.map(Into::into).to_vec()));
        f.set_language(self.settings.ui.language_index() as i32);
        self.show_lengths();
        let encoders = form::ENCODERS.iter().map(|(choice, name)| match choice {
            EncoderChoice::AutoHardware => tr!("Automatic").into(),
            EncoderChoice::Software => tr!("Processor (x264/x265)").into(),
            _ => (*name).into(),
        });
        f.set_encoders(model(encoders.collect()));
        let s = &self.settings.storage;
        let limits = form::LIMITS.iter().map(|gb| text::limit(*gb));
        let own = (!form::LIMITS.contains(&s.limit_gb)).then(|| text::limit(s.limit_gb));
        f.set_limits(model(limits.chain(own).map(Into::into).collect()));
        let days = form::TRASH_DAYS.iter().map(|d| text::days(*d));
        let own = (!form::TRASH_DAYS.contains(&s.trash_days)).then(|| text::days(s.trash_days));
        f.set_trash_days_model(model(days.chain(own).map(Into::into).collect()));
    }

    /// Saved and applied at once; other changes in the form keep waiting.
    fn choose_language(&mut self, index: i32) {
        let known = usize::try_from(index).ok().and_then(|i| LANGUAGES.get(i));
        let Some(code) = known.filter(|_| index != self.settings.ui.language_index() as i32) else {
            return;
        };
        let mut updated = self.settings.clone();
        updated.ui.language = (*code).into();
        // The first steps write the file themselves: a file would end them after a restart.
        if !self.first_run || self.config_path.exists() {
            if let Err(e) = settings_io::save(&self.config_path, &updated) {
                self.problem(&tr!(
                    "Not saved: {why}",
                    why = text::translate(&e.to_string())
                ));
                self.show_choices();
                return;
            }
            self.send(Command::ReloadSettings(Box::new(updated.clone())));
        }
        let (no_game, screen) = (shelf::no_game(), shelf::screen());
        self.settings = updated;
        lang::choose(&self.settings.ui);
        lang::show();
        // The filter holds the name, which has just changed.
        if self.query.game.as_deref() == Some(no_game) {
            self.query.game = Some(shelf::no_game().into());
        } else if self.query.game.as_deref() == Some(screen) {
            self.query.game = Some(shelf::screen().into());
        }
        self.show_screens(true);
        self.relabel();
        tracing::info!(language = code, "language changed");
    }

    pub(super) fn read_form(&self) -> Settings {
        let f = self.ui.global::<Form>();
        let second = self.second.draft.borrow();
        let values = FormValues {
            trigger: f.get_trigger(),
            target: f.get_target(),
            display: f.get_display(),
            part: self.screen.part.borrow().clone(),
            fps: f.get_fps(),
            resolution: f.get_resolution(),
            bitrate_mbps: f.get_bitrate(),
            encoder: f.get_encoder(),
            codec: f.get_codec(),
            allow_software: f.get_software(),
            draw_cursor: f.get_cursor(),
            blend: f.get_blend(),
            hdr: f.get_hdr(),
            kept: f.get_kept(),
            clip_minutes: f.get_clip_minutes().to_string(),
            clip_seconds: f.get_clip_seconds().to_string(),
            hotkeys: self.read_hotkeys(),
            second_save: f.get_second_save(),
            second_fps: f.get_second_fps(),
            second_resolution: f.get_second_resolution(),
            second_bitrate_mbps: f.get_second_bitrate(),
            second_choice: second.choice.clone(),
            second_games: second.games.clone(),
            copy_size: f.get_copy_size(),
            copy_own: f.get_copy_own().to_string(),
            shrink_size: f.get_shrink_size(),
            shrink_own: f.get_shrink_own().to_string(),
            shrink_in_games: f.get_shrink_in_games(),
            limit: f.get_limit(),
            auto_delete: f.get_auto_delete(),
            trash_days: f.get_trash_days(),
            game_audio: f.get_game_audio(),
            voice: f.get_voice(),
            programs_apart: f.get_programs_apart(),
            music: f.get_music(),
            browsers: f.get_browsers(),
            other_programs: f.get_other_programs(),
            microphone: f.get_microphone(),
            noise_reduction: f.get_noise_reduction(),
            mono: f.get_mono(),
            limiter: f.get_limiter(),
            mix_audio: f.get_mix(),
            directory: f.get_directory().to_string(),
            ffmpeg: f.get_ffmpeg().to_string(),
            cloud_enabled: f.get_cloud(),
            client_id: f.get_client_id().to_string(),
            server: f.get_server().to_string(),
            project: f.get_project().to_string(),
            community_preview: f.get_community(),
            on_close: f.get_on_close(),
            confirm_overwrite: f.get_confirm_overwrite(),
            save_sound: f.get_save_sound(),
            save_sound_volume: f.get_save_sound_volume(),
            overlay: f.get_overlay(),
            overlay_place: f.get_overlay_place(),
            quiet: f.get_quiet(),
        };
        let mut settings = form::to_settings(&self.settings, &values, &self.microphones);
        settings.look = self.current_look().clone();
        self.with_layers(&mut settings);
        settings
    }

    pub(super) fn form_changed(&self) {
        let f = self.ui.global::<Form>();
        // Compare with what an untouched form gives, not with the file: rounding and
        // missing devices are not changes made by the user.
        let untouched = form::to_settings(
            &self.settings,
            &form::from_settings(&self.settings, &self.microphones, self.displays),
            &self.microphones,
        );
        f.set_dirty(self.read_form() != untouched || f.get_autostart() != self.autostart_on);
        f.set_error(SharedString::default());
        self.follow_lengths();
        self.follow_conflicts();
        self.refresh_storage();
    }

    /// What the engine would clean up with these settings.
    fn cleanup(&self, settings: &StorageSettings) -> Cleanup {
        let s = &self.status;
        let now = Local::now().timestamp_millis().max(0) as u64;
        storage::plan(&s.clips, &s.trash, settings, now, |id| {
            let clip = s.clips.iter().find(|c| c.id == id);
            let same = |file: &str| file == id || clip.is_some_and(|c| c.file(file).is_some());
            let mut uploads = s.cloud.uploads.iter().filter(|u| u.is_active());
            let mut works = s.renders.iter().chain(&s.shrinking);
            works.any(|r| same(&r.clip_id)) || uploads.any(|u| same(&u.clip_id))
        })
    }

    fn describe_cleanup(&self, plan: &Cleanup) -> String {
        let find = |ids: &[String], from: &[ClipRecord]| -> Vec<ClipRecord> {
            ids.iter()
                .filter_map(|id| from.iter().find(|c| c.id == *id).cloned())
                .collect()
        };
        text::cleanup(
            &find(&plan.to_trash, &self.status.clips),
            &find(&plan.to_purge, &self.status.trash),
        )
    }

    pub(super) fn refresh_storage(&self) {
        let s = &self.status;
        let u = &s.usage;
        let f = self.ui.global::<Form>();
        let share = |name: &str, bytes: u64| Share {
            name: name.into(),
            size: text::human_size(bytes).into(),
            part: if u.total > 0 {
                (bytes as f64 / u.total as f64) as f32
            } else {
                0.0
            },
        };
        let of = |kind| {
            let same = s.clips.iter().filter(|c| c.kind == kind);
            same.map(ClipRecord::bytes).sum()
        };
        f.set_shares(model(vec![
            share(tr!("Clips"), of(ClipKind::Clip)),
            share(tr!("Long recordings"), of(ClipKind::Recording)),
            share(tr!("Screenshots"), of(ClipKind::Screenshot)),
            share(tr!("Trash"), u.trash),
            share(tr!("Work files"), u.work),
        ]));
        let all = text::human_size(u.clips + u.trash + u.work);
        let (free, left) = (text::disk(u), text::time_left(u, &self.settings));
        f.set_disk_text(
            format!(
                "{} {free} {left}",
                tr!("The clip folder takes {size}.", size = all)
            )
            .into(),
        );
        f.set_disk_low(u.is_low());
        f.set_renders(if u.renders > 0 {
            text::human_size(u.renders).into()
        } else {
            SharedString::default()
        });
        f.set_logs(text::human_size(self.logs).into());
        f.set_largest(model(
            shelf::largest(&s.clips, TOP)
                .into_iter()
                .map(|c| SpaceRow {
                    id: c.id.as_str().into(),
                    name: c.title.as_str().into(),
                    detail: shelf::game(c).into(),
                    game: shelf::game(c).into(),
                    size: text::human_size(c.bytes()).into(),
                })
                .collect(),
        ));
        f.set_by_game(model(
            shelf::by_game(&s.clips, TOP)
                .into_iter()
                .map(|(game, bytes)| SpaceRow {
                    id: game.into(),
                    game: game.into(),
                    name: game.into(),
                    detail: text::items_label(s.clips.iter().filter(|c| shelf::game(c) == game))
                        .into(),
                    size: text::human_size(bytes).into(),
                })
                .collect(),
        ));
        let wanted = self.read_form().storage;
        let mut cleanup = String::new();
        if wanted.auto_delete {
            cleanup = self.describe_cleanup(&self.cleanup(&wanted));
        }
        f.set_cleanup(cleanup.into());
    }

    /// The entry can be changed in the Task Manager while the switch is on the screen.
    pub(super) fn follow_autostart(&mut self) {
        if self.place().view != "settings" || self.autostart_read.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        self.autostart_read = Instant::now();
        let now = self.autostart.as_ref().is_some_and(Autostart::enabled);
        if now != self.autostart_on {
            let f = self.ui.global::<Form>();
            if f.get_autostart() == self.autostart_on {
                f.set_autostart(now);
            }
            self.autostart_on = now;
            self.form_changed();
        }
    }

    /// `confirmed`: the user has seen what the automatic clean-up deletes.
    pub(super) fn save_form(&mut self, confirmed: bool) {
        let mut updated = self.read_form();
        let moved = !self.settings.community.same_server(&updated.community);
        if moved {
            // Switched on for another account.
            updated.community.status = false;
        }
        if let Some(hotkey) = updated.repeated_hotkey() {
            let text = tr!(
                "The shortcut {hotkey} is set for two actions.",
                hotkey = hotkey
            );
            self.ui.global::<Form>().set_error(text.into());
            return;
        }
        let of_copies = SizeSettings {
            shrink_mb: 0,
            ..updated.sizes.clone()
        };
        if updated.sizes.validate().is_err() {
            let what = if of_copies.validate().is_err() {
                tr!("Size of copied files")
            } else {
                tr!("Make new clips smaller")
            };
            let text = format!("{what}: {}", text::wrong_size());
            self.ui.global::<Form>().set_error(text.into());
            return;
        }
        if let Some(text) = length::refused(&updated, &self.settings, self.room()) {
            let text = format!("{}: {text}", tr!("Clip length"));
            self.ui.global::<Form>().set_error(text.into());
            return;
        }
        let missing = screen::missing(&updated.capture);
        let missing = missing.or_else(|| second::missing(&updated.second));
        if let Some(text) = missing.or_else(|| layers::missing(&updated.layers)) {
            self.ui.global::<Form>().set_error(text.into());
            return;
        }
        let plan = self.cleanup(&updated.storage);
        if !confirmed && updated.storage != self.settings.storage && !plan.is_empty() {
            let text = self.describe_cleanup(&plan);
            self.dialog("cleanup", Vec::new(), "", &text);
            return;
        }
        let autostart = self.ui.global::<Form>().get_autostart();
        if autostart != self.autostart_on
            && let Some(entry) = &self.autostart
        {
            if let Err(e) = entry.set(autostart) {
                let text = tr!("Start with the system was not changed: {why}", why = e);
                self.ui.global::<Form>().set_error(text.into());
                return;
            }
            self.autostart_on = entry.enabled();
        }
        updated.look.faults.clear();
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            let text = tr!("Not saved: {why}", why = text::translate(&e.to_string()));
            self.ui.global::<Form>().set_error(text.into());
            return;
        }
        self.settings = updated.clone();
        if moved {
            self.change_server();
        }
        self.follow_overlay();
        // The recording may need it at once.
        self.close_camera();
        self.send(Command::ReloadSettings(Box::new(updated)));
        if self.engine.is_none() {
            self.start_engine();
        }
        self.load_form();
        let community = ONLINE && self.settings.ui.community_preview;
        self.ui.global::<App>().set_community(community);
        if !community {
            // Views that no longer exist must not come back through the history.
            let here = self.place();
            let friends = self.settings.community.is_set();
            self.history.retain(|p| match p.view.as_str() {
                "friends" => friends,
                view => !["profile", "post"].contains(&view),
            });
            self.at = self.history.iter().rposition(|p| *p == here).unwrap_or(0);
            if self.history.is_empty() {
                self.history.push(Place::new("home", ""));
            }
        }
        self.refresh_library();
        self.refresh_cloud();
        self.toast("ok", tr!("Settings saved."), None);
    }

    pub(super) fn show_games(&self) {
        let f = self.ui.global::<Form>();
        let names = |list: &[String]| model(list.iter().map(SharedString::from).collect());
        let games = |list: &[String]| {
            let entry = |file: &String| GameEntry {
                file: file.into(),
                name: self.name_of(file).into(),
            };
            model(list.iter().map(entry).collect())
        };
        f.set_added_games(games(&self.settings.detection.extra_games));
        f.set_ignored_games(games(&self.settings.detection.ignored));
        f.set_unsure_games(games(&self.settings.detection.unsure));
        f.set_voice_programs(names(&self.settings.audio.voice_programs));
        let own = self.settings.audio.programs.own.iter();
        let own = own.map(|(file, rule)| ProgramChoice {
            file: file.into(),
            rule: form::RULES.iter().position(|r| r == rule).unwrap_or(0) as i32,
        });
        f.set_own_rules(model(own.collect()));
    }

    /// Saved and applied at once. `rule` is a place in `RULES`, the number after them adds the
    /// program to the list, and -1 is as its kind.
    fn change_rule(&mut self, file: &str, rule: i32) {
        let mut updated = self.settings.clone();
        let mut own = updated.audio.programs.own.keys();
        let rule = match usize::try_from(rule) {
            Ok(i) if i < form::RULES.len() => Some(form::RULES[i]),
            Ok(_) if own.any(|f| f.eq_ignore_ascii_case(file)) => return,
            Ok(_) => Some(form::RULES[0]),
            Err(_) => None,
        };
        updated.audio.programs.set_own(file, rule);
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            let text = tr!("Not saved: {why}", why = text::translate(&e.to_string()));
            self.problem(&text);
            return;
        }
        self.settings = updated.clone();
        self.send(Command::ReloadSettings(Box::new(updated)));
        self.show_games();
        self.toast("ok", tr!("Settings saved."), None);
    }

    /// Saved and applied at once; other changes in the form keep waiting.
    pub(super) fn change_game(&mut self, action: &str, file: &str) {
        let mut updated = self.settings.clone();
        match action {
            "add" => updated.detection.add_game(file),
            "ignore" => updated.detection.ignore(file),
            "voice" => updated.audio.add_voice_program(file),
            "no-voice" => updated.audio.forget_voice_program(file),
            _ => updated.detection.forget(file),
        }
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            let text = tr!("Not saved: {why}", why = text::translate(&e.to_string()));
            self.problem(&text);
            return;
        }
        self.settings = updated.clone();
        self.send(Command::ReloadSettings(Box::new(updated)));
        self.show_games();
        self.show_questions();
        let f = self.ui.global::<Form>();
        let left = f.get_programs().iter().filter(|p| p != file).collect();
        f.set_programs(model(left));
        self.ui.invoke_take_focus();
        let name = self.name_of(file);
        let text = match action {
            "add" => tr!("{program} is a game now.", program = name),
            "ignore" => tr!("{program} no longer starts recording.", program = name),
            "voice" => tr!("The sound of {program} is voice chat now.", program = file),
            "no-voice" => tr!(
                "The sound of {program} is no longer separated.",
                program = file
            ),
            _ => tr!("{program}: MedalCraft decides.", program = name),
        };
        self.toast("ok", &text, None);
    }

    pub(super) fn not_a_game(&mut self) {
        if let Some(file) = self.status.game_file.clone() {
            self.change_game("ignore", &file);
        }
    }

    /// Remembered at once, so nobody is asked about the same program again.
    pub(super) fn ask_about(&mut self, program: &Unsure) {
        let mut updated = self.settings.clone();
        updated.detection.ask(&program.file);
        if let Err(e) = settings_io::save(&self.config_path, &updated) {
            tracing::warn!(error = %e, "the question is not saved");
        }
        self.settings = updated.clone();
        self.send(Command::ReloadSettings(Box::new(updated)));
        self.show_games();
        let question = tr!("Is “{program}” a game?", program = program.name);
        self.notice(
            "info",
            &format!("{question} {}", tr!("Answer in Settings → Games.")),
            "",
        );
        if self.hidden && !self.told {
            self.notify(
                "ask",
                &format!("{question} {}", tr!("Click to answer.")),
                None,
            );
        }
    }

    pub(super) fn answer_question(&mut self, answer: &str, file: &str) {
        match answer {
            "yes" => self.change_game("add", file),
            "no" => self.change_game("ignore", file),
            _ => {
                self.later.insert(file.to_lowercase());
            }
        }
        self.show_questions();
    }

    /// Only about programs that run now; the settings have the rest.
    pub(super) fn show_questions(&self) {
        let waits = |file: &String| {
            let lists = &self.settings.detection.unsure;
            lists.iter().any(|f| f.eq_ignore_ascii_case(file))
                && !self.later.contains(&file.to_lowercase())
        };
        let asked = self.status.unsure.iter().filter(|u| waits(&u.file));
        let questions = asked.map(|u| Question {
            file: u.file.as_str().into(),
            name: u.name.as_str().into(),
        });
        let app = self.ui.global::<App>();
        app.set_questions(model(questions.take(2).collect()));
    }

    fn find_programs(&self) {
        self.ui
            .global::<Form>()
            .set_programs_state("loading".into());
        std::thread::spawn(|| {
            let found = medalcraft_platform::detection::running_programs();
            post(move |g| {
                let known = [
                    &g.settings.detection.extra_games,
                    &g.settings.audio.voice_programs,
                ];
                let current = g.status.game_file.as_ref();
                let new = found
                    .iter()
                    .filter(|f| Some(*f) != current)
                    .filter(|f| {
                        !known
                            .into_iter()
                            .flatten()
                            .any(|k| k.eq_ignore_ascii_case(f))
                    })
                    .map(SharedString::from);
                let f = g.ui.global::<Form>();
                f.set_programs(model(new.collect()));
                let current = current.filter(|c| !found.contains(c));
                f.set_running(model(
                    current.into_iter().chain(&found).map(Into::into).collect(),
                ));
                f.set_programs_state("ready".into());
            });
        });
    }

    /// Record a sample of the chosen microphone and prepare both versions.
    fn test_microphone(&mut self) {
        self.stop_microphone();
        let f = self.ui.global::<Form>();
        f.set_mic_test("listening".into());
        f.set_mic_text(tr!("Speak normally for 5 seconds.").into());
        let settings = self.read_form();
        std::thread::spawn(move || {
            let result = medalcraft_runtime::test_microphone(&settings, MIC_TEST);
            post(move |g| {
                let heard = result.map(|test| {
                    let loud = test.before.iter().any(|s| s.abs() > SILENT);
                    g.mic_test = Some([test.before.into(), test.after.into()]);
                    loud
                });
                if g.place().view != "settings" {
                    g.forget_microphone();
                    return;
                }
                let f = g.ui.global::<Form>();
                f.set_mic_test(if heard.is_ok() { "ready" } else { "idle" }.into());
                f.set_mic_text(text::microphone_test(heard).into());
            });
        });
    }

    pub(super) fn stop_microphone(&mut self) {
        if let Some(stop) = self.mic_playing.take() {
            stop.store(true, Ordering::Release);
        }
        self.ui
            .global::<Form>()
            .set_mic_playing(SharedString::default());
    }

    fn play_microphone(&mut self, which: &str) {
        let same = self.ui.global::<Form>().get_mic_playing() == which;
        self.stop_microphone();
        let Some([before, after]) = self.mic_test.as_ref().filter(|_| !same) else {
            return;
        };
        let samples = Arc::clone(if which == "after" { after } else { before });
        let stop = Arc::new(AtomicBool::new(false));
        self.mic_playing = Some(Arc::clone(&stop));
        self.ui.global::<Form>().set_mic_playing(which.into());
        sound::play_samples(samples, Arc::clone(&stop), move || {
            post(move |g| {
                // Another one may be playing already.
                if g.mic_playing
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(s, &stop))
                {
                    g.stop_microphone();
                }
            });
        });
    }

    /// The sample is only for this visit to the settings.
    pub(super) fn forget_microphone(&mut self) {
        self.stop_microphone();
        self.mic_test = None;
        let f = self.ui.global::<Form>();
        f.set_mic_test("idle".into());
        f.set_mic_text(text::microphone_hint().into());
    }

    pub(super) fn refresh_cloud(&self) {
        let cloud = &self.status.cloud;
        let f = self.ui.global::<Form>();
        let active = cloud.uploads.iter().filter(|u| u.is_active()).count();
        let text = if !self.settings.cloud.enabled {
            tr!("Turn on the upload and save the changes to sign in.").to_owned()
        } else if !cloud.available {
            if cfg!(feature = "cloud") {
                tr!("Enter the OAuth client ID and save the changes.").to_owned()
            } else {
                tr!("This version of the app has no Google Drive support.").to_owned()
            }
        } else if cloud.signing_in {
            tr!("Finish signing in in your browser.").to_owned()
        } else if !cloud.signed_in {
            tr!("Not signed in.").to_owned()
        } else if active > 0 {
            tr!(
                "Signed in. In the queue: {clips}.",
                clips = text::clips_label(active)
            )
        } else {
            tr!("Signed in.").to_owned()
        };
        f.set_cloud_text(text.into());
        f.set_cloud_ready(self.settings.cloud.enabled && cloud.available && !cloud.signing_in);
        f.set_signed_in(cloud.signed_in);
    }
}

fn pick_ffmpeg() {
    welcome::choose_ffmpeg(|g, chosen| {
        let f = g.ui.global::<Form>();
        match chosen {
            Ok(path) => {
                f.set_ffmpeg(path.display().to_string().into());
                g.form_changed();
            }
            Err(e) => f.set_error(e.into()),
        }
    });
}

fn pick_folder() {
    let task = async {
        let folder = rfd::AsyncFileDialog::new()
            .set_title(tr!("Clip folder"))
            .pick_folder()
            .await;
        if let Some(folder) = folder {
            with(|g| {
                let path = folder.path().display().to_string();
                g.ui.global::<Form>().set_directory(path.into());
                g.form_changed();
            });
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no folder dialog");
    }
}

pub fn connect(ui: &MainWindow) {
    let f = ui.global::<Form>();
    f.on_changed(|| with(|g| g.form_changed()));
    f.on_save(|| with(|g| g.save_form(false)));
    f.on_pick_length(|i| {
        let offered = usize::try_from(i).ok().and_then(|i| OFFERED.get(i));
        if let Some(seconds) = offered {
            with(|g| g.choose_length(*seconds));
        }
    });
    f.on_slide_length(|stop| with(|g| g.choose_length(length_at(stop.max(0.0) as u32))));
    f.on_choose_length(|seconds| with(|g| g.choose_length(seconds.max(1) as u32)));
    f.on_add_hotkey(|action| with(|g| g.add_hotkey(&action)));
    f.on_remove_hotkey(|at| with(|g| g.remove_hotkey(at)));
    f.on_step_length(|longer| with(|g| g.step_length(longer)));
    f.on_reset(|| with(|g| g.load_form()));
    f.on_pick_folder(pick_folder);
    f.on_pick_ffmpeg(pick_ffmpeg);
    f.on_clear_renders(|| with(|g| g.send(Command::ClearRenders)));
    f.on_show_game(|game| {
        with(|g| {
            g.query.clear();
            g.query.section = "all".into();
            (g.query.game, g.query.sort) = (Some(game.into()), Sort::Largest);
            g.ui.global::<Lib>().set_query(SharedString::default());
            g.selected.clear();
            g.refresh_library();
            g.go(Place::new("library", ""));
        });
    });
    f.on_test_microphone(|| with(Gui::test_microphone));
    f.on_configure_keys(|| with(|g| g.send(Command::ConfigureHotkeys)));
    f.on_copy_text(|text| with(|g| g.copy_command(&text)));
    f.on_play_microphone(|which| with(|g| g.play_microphone(&which)));
    f.on_find_programs(|| with(|g| g.find_programs()));
    f.on_close_programs(|| {
        with(|g| {
            g.ui.global::<Form>().set_programs_state("idle".into());
        });
    });
    f.on_change_game(|action, file| with(|g| g.change_game(&action, &file)));
    f.on_change_rule(|file, rule| with(|g| g.change_rule(&file, rule)));
    f.on_pick_language(|index| with(|g| g.choose_language(index)));
    f.on_try_sound(|| {
        with(|g| {
            let volume = g.ui.global::<Form>().get_save_sound_volume();
            sound::play(Sound::Saved, volume.clamp(0, 100) as u8);
        });
    });
    f.on_sign_in(|| with(|g| g.send(Command::CloudSignIn)));
    f.on_sign_out(|| with(|g| g.send(Command::CloudSignOut)));
    f.on_chord(|key, ctrl, alt, shift, meta| chord(&key, ctrl, alt, shift, meta).into());
}

pub fn measure_logs(folder: std::path::PathBuf) {
    std::thread::spawn(move || {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let bytes = files.filter_map(|f| Some(f.metadata().ok()?.len())).sum();
        post(move |g| {
            g.logs = bytes;
            g.refresh_storage();
        });
    });
}

/// FFmpeg, encoders, displays and microphones; takes seconds, so it runs in its own thread.
pub fn probe(settings: Settings) {
    std::thread::spawn(move || {
        let report = medalcraft_runtime::probe(&settings);
        post(move |g| {
            let displays = report.displays.len();
            g.probe = Some(Arc::new(report.clone()));
            g.ui.global::<Form>()
                .set_voice_separable(report.voice_apart);
            g.ui.global::<Form>()
                .set_programs_separable(report.programs_apart);
            g.displays = displays.max(1);
            g.microphones = report.microphones;
            g.show_probe();
            g.show_encoder();
            // Keep edits made while the probe was running.
            let v = form::from_settings(&g.settings, &g.microphones, g.displays);
            let f = g.ui.global::<Form>();
            if !f.get_dirty() {
                g.load_form();
            } else {
                f.set_microphone(v.microphone);
                f.set_display(v.display);
            }
        });
    });
}

/// What the check of the encoders says about AV1; empty when the graphics card encodes it.
pub(super) fn av1_note(encoders: &[(EncoderBackend, Vec<String>, bool)]) -> &'static str {
    match av1_encoders(encoders) {
        (true, _) => "",
        (_, true) => tr!(
            "The graphics card in this computer cannot encode AV1. The processor can, but that puts a load on it while you play."
        ),
        _ => tr!(
            "The graphics card in this computer cannot encode AV1, so clips would be recorded in H.264."
        ),
    }
}

/// Whether the graphics card and the processor encode AV1.
fn av1_encoders(encoders: &[(EncoderBackend, Vec<String>, bool)]) -> (bool, bool) {
    let knows = |hardware: bool| {
        encoders.iter().any(|(backend, names, _)| {
            backend.is_hardware() == hardware && names.iter().any(|n| n.contains("av1"))
        })
    };
    (knows(true), knows(false))
}

/// What the diagnostics say about the hardware.
fn describe_probe(report: &ProbeReport) -> String {
    let mut lines = vec![match &report.ffmpeg {
        Ok(v) => format!("FFmpeg: {v}"),
        Err(e) => tr!("FFmpeg is unavailable: {why}", why = e),
    }];
    for (backend, names, zero_copy) in &report.encoders {
        let mut line = tr!(
            "Encoder {name}: {codecs}",
            name = format!("{backend:?}"),
            codecs = names.join(", ")
        );
        if *zero_copy {
            line = tr!(
                "{encoder}, the picture does not pass through the processor",
                encoder = line
            );
        }
        lines.push(line);
    }
    if report.encoders.is_empty() {
        lines.push(tr!("No working encoder was found.").into());
    }
    lines.push(
        if report.per_application_audio {
            tr!("Sound of the game alone: available")
        } else {
            tr!("Sound of the game alone: unavailable in this system")
        }
        .into(),
    );
    lines.join("\n")
}

impl Gui {
    /// Everything that comes from the check of the hardware, once it is done.
    pub(super) fn show_probe(&self) {
        let Some(report) = &self.probe else { return };
        let f = self.ui.global::<Form>();
        f.set_probe(describe_probe(report).into());
        if report.ffmpeg.is_ok() {
            // The processor steps in only when it is allowed to.
            f.set_av1_missing(!av1_encoders(&report.encoders).0);
            f.set_av1_note(av1_note(&report.encoders).into());
        }
        let needs = if report.per_application_audio {
            ""
        } else if cfg!(windows) {
            tr!("Install the updates of Windows to get it.")
        } else {
            tr!("Needs PipeWire playing the sound. This system does not have it.")
        };
        f.set_game_audio_needs(needs.into());
        let displays = report.displays.iter().map(|d| {
            let name = format!("{}: {}×{}", d.index + 1, d.width, d.height);
            let name = if d.primary {
                tr!("{display}, main", display = name)
            } else {
                name
            };
            name.into()
        });
        // The list resets the choice, so the choice goes back.
        let (display, microphone) = (f.get_display(), f.get_microphone());
        if !report.displays.is_empty() {
            f.set_displays(model(displays.collect()));
        }
        let names = [tr!("Off"), tr!("Default")].map(SharedString::from);
        let found = report.microphones.iter().map(|m| m.1.as_str().into());
        f.set_microphones(model(names.into_iter().chain(found).collect()));
        f.set_display(display);
        f.set_microphone(microphone);
        self.show_rates();
        self.show_part();
        self.show_second();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_encodes_av1() {
        let coder = |backend, name: &str| (backend, vec!["h264".to_owned(), name.into()], false);
        let card = coder(EncoderBackend::Nvenc, "av1_nvenc");
        let old = coder(EncoderBackend::Nvenc, "hevc_nvenc");
        let processor = coder(EncoderBackend::Software, "libaom-av1");
        assert_eq!(av1_note(&[card, processor.clone()]), "");
        assert!(av1_note(&[old.clone(), processor]).contains("The processor can"));
        assert!(av1_note(&[old]).contains("recorded in H.264"));
    }

    #[test]
    fn writes_commands_for_the_desktop() {
        let program = Path::new("/opt/MedalCraft-0.1.0.AppImage");
        assert_eq!(
            command(program, None, "--save-clip"),
            "/opt/MedalCraft-0.1.0.AppImage --save-clip"
        );
        let config = Path::new("/home/me/my files/c.toml");
        assert_eq!(
            command(program, Some(config), "--screenshot"),
            "/opt/MedalCraft-0.1.0.AppImage --config \"/home/me/my files/c.toml\" --screenshot"
        );
    }

    #[test]
    fn builds_chords() {
        let f8 = SharedString::from(Key::F8);
        assert_eq!(chord(&f8, false, false, false, false), "F8");
        assert_eq!(chord(&f8, true, false, true, false), "Ctrl+Shift+F8");
        assert_eq!(chord("s", false, true, false, false), "Alt+S");
        // Would block typing, or is only a modifier so far.
        assert_eq!(chord("s", false, false, false, false), "");
        let ctrl = SharedString::from(Key::Control);
        assert_eq!(chord(&ctrl, true, false, false, false), "");
    }
}
