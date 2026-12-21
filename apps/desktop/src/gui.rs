//! Slint front-end. Runs the Slint event loop on the main thread and the engine on a
//! Tokio runtime; data crosses over as plain snapshots via `upgrade_in_event_loop`.
use crate::form::{self, FormValues};
use medalcraft_core::{config::Settings, library::ClipRecord};
use medalcraft_engine::{
    Command, EngineEvent, EngineHandle, EngineState, EngineStatus, UploadStatus,
    config as settings_io, uploads::UploadPhase,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

slint::include_modules!();

/// UI-thread state (never crosses threads).
#[derive(Default)]
struct GuiState {
    settings: Settings,
    config_path: PathBuf,
    microphones: Vec<(String, String)>,
    displays: usize,
    clips: Vec<ClipRecord>,
    clips_signature: u64,
    thumbnails: HashMap<PathBuf, Image>,
    toast_generation: u64,
}

/// Plain-data view of `EngineStatus`, built off the UI thread.
struct Snapshot {
    state_kind: &'static str,
    state_text: String,
    game: String,
    pipeline: String,
    buffer_text: String,
    fraction: f32,
    hotkey: String,
    message: String,
    capturing: bool,
    clips: Vec<ClipRecord>,
    last_clip: Option<ClipRecord>,
    cloud_text: String,
    cloud_enabled: bool,
    signed_in: bool,
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// Polish plural: 1 klip, 2–4 klipy, 5+ klipów (12–14 use the genitive form).
pub(crate) fn clips_label(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        _ if n == 1 => "klip",
        (2..=4, r) if !(12..=14).contains(&r) => "klipy",
        _ => "klipów",
    };
    format!("{n} {word}")
}

fn duration_text(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn date_text(unix_ms: u64) -> String {
    use chrono::{Local, TimeZone};
    Local
        .timestamp_millis_opt(unix_ms as i64)
        .single()
        .map(|t| t.format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default()
}

fn snapshot(s: &EngineStatus) -> Snapshot {
    let (state_kind, state_text) = match s.state() {
        EngineState::Idle => ("idle", "Bezczynny".to_string()),
        EngineState::AwaitingPermission => ("starting", "Uruchamianie…".to_string()),
        EngineState::Capturing => ("rec", "Nagrywanie".to_string()),
        EngineState::Saving => ("saving", "Zapisywanie klipu…".to_string()),
        EngineState::Stopping => ("idle", "Zatrzymywanie…".to_string()),
        EngineState::Faulted(m) => ("error", format!("Błąd: {m}")),
    };
    let replay = f64::from(s.settings.replay.duration_seconds.max(1));
    let buffered = s.buffered.as_secs_f64();
    let cloud = &s.cloud;
    let cloud_text = if !s.settings.cloud.enabled {
        "Wyłączona w ustawieniach.".to_string()
    } else if !cloud.available {
        "Niedostępna: brak client ID lub build bez obsługi chmury.".to_string()
    } else if cloud.signing_in {
        "Logowanie w przeglądarce…".to_string()
    } else if cloud.signed_in {
        let active = cloud.uploads.iter().filter(|u| u.is_active()).count();
        let mut text = format!(
            "Zalogowano ({}). Aktywne wysyłki: {active}.",
            cloud.provider
        );
        if let Some(u) = cloud
            .uploads
            .iter()
            .find(|u| u.phase == UploadPhase::Uploading)
        {
            let percent = u.confirmed_bytes * 100 / u.total_bytes.max(1);
            text.push_str(&format!(" „{}”: {percent}%.", u.title));
        }
        if let Some(UploadStatus {
            title,
            phase: UploadPhase::Failed(e),
            ..
        }) = cloud.uploads.last()
        {
            text.push_str(&format!(" Nie wysłano „{title}”: {e}."));
        }
        text
    } else {
        "Nie zalogowano.".to_string()
    };
    Snapshot {
        state_kind,
        state_text,
        game: s.game.clone().unwrap_or_else(|| "—".into()),
        pipeline: if s.pipeline.is_empty() {
            "—".into()
        } else {
            let tracks = match s.audio_tracks {
                0 => "bez dźwięku".to_string(),
                1 => "1 ścieżka audio".to_string(),
                n => format!("{n} ścieżki audio"),
            };
            format!("{} · {tracks}", s.pipeline)
        },
        buffer_text: format!(
            "{:.0} / {:.0} s · {}",
            buffered.min(replay),
            replay,
            human_size(s.buffer_bytes as u64)
        ),
        fraction: (buffered / replay) as f32,
        hotkey: s
            .hotkey
            .clone()
            .unwrap_or_else(|| "brak skrótu".to_string()),
        message: s
            .last_error
            .clone()
            .or_else(|| {
                s.hotkey_error
                    .clone()
                    .map(|e| format!("Skrót globalny: {e}"))
            })
            .or_else(|| s.warning.clone())
            .unwrap_or_default(),
        capturing: s.is_capturing(),
        clips: s.clips.clone(),
        last_clip: s.last_clip.clone(),
        cloud_text,
        cloud_enabled: s.settings.cloud.enabled && cloud.available,
        signed_in: cloud.signed_in,
    }
}

fn clip_item(state: &mut GuiState, c: &ClipRecord) -> ClipItem {
    let thumbnail = c.thumbnail.as_ref().and_then(|p| {
        if let Some(img) = state.thumbnails.get(p) {
            return Some(img.clone());
        }
        let img = Image::load_from_path(p).ok()?;
        state.thumbnails.insert(p.clone(), img.clone());
        Some(img)
    });
    ClipItem {
        id: c.id.clone().into(),
        title: c.title.clone().into(),
        game: c.game.clone().unwrap_or_else(|| "Pulpit".into()).into(),
        date: date_text(c.created_unix_ms).into(),
        duration: duration_text(c.duration_ms).into(),
        size: human_size(c.size_bytes).into(),
        has_thumbnail: thumbnail.is_some(),
        thumbnail: thumbnail.unwrap_or_default(),
        uploaded: c.remote_id.is_some(),
    }
}

fn signature(clips: &[ClipRecord]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for c in clips {
        c.id.hash(&mut h);
        c.title.hash(&mut h);
        c.remote_id.hash(&mut h);
        c.thumbnail.hash(&mut h);
    }
    h.finish()
}

fn apply_library(ui: &MainWindow, state: &mut GuiState) {
    let mut games: Vec<String> = state
        .clips
        .iter()
        .map(|c| c.game.clone().unwrap_or_else(|| "Pulpit".into()))
        .collect();
    games.sort_by_key(|g| g.to_lowercase());
    games.dedup();
    let mut filters = vec![SharedString::from("Wszystkie gry")];
    filters.extend(games.iter().map(SharedString::from));
    let index = usize::try_from(ui.get_game_filter()).unwrap_or(0);
    let selected = games
        .get(index.wrapping_sub(1))
        .cloned()
        .filter(|_| index > 0);
    if index >= filters.len() {
        ui.set_game_filter(0);
    }
    ui.set_game_filters(ModelRc::new(VecModel::from(filters)));
    let clips: Vec<ClipRecord> = state
        .clips
        .iter()
        .filter(|c| {
            selected
                .as_ref()
                .is_none_or(|g| c.game.clone().unwrap_or_else(|| "Pulpit".into()) == *g)
        })
        .cloned()
        .collect();
    let total: u64 = clips.iter().map(|c| c.size_bytes).sum();
    ui.set_library_text(format!("{} · {}", clips_label(clips.len()), human_size(total)).into());
    let items: Vec<ClipItem> = clips.iter().map(|c| clip_item(state, c)).collect();
    ui.set_clips(ModelRc::new(VecModel::from(items)));
}

fn apply_snapshot(ui: &MainWindow, state: &mut GuiState, s: Snapshot) {
    ui.set_state_kind(s.state_kind.into());
    ui.set_state_text(s.state_text.into());
    ui.set_game_text(s.game.into());
    ui.set_pipeline_text(s.pipeline.into());
    ui.set_buffer_text(s.buffer_text.into());
    ui.set_buffer_fraction(s.fraction);
    ui.set_hotkey_text(s.hotkey.into());
    ui.set_message_text(s.message.into());
    ui.set_capturing(s.capturing);
    ui.set_cloud_text(s.cloud_text.into());
    ui.set_cloud_enabled(s.cloud_enabled);
    ui.set_cloud_signed_in(s.signed_in);
    if let Some(last) = &s.last_clip {
        let item = clip_item(state, last);
        ui.set_last_clip(item);
        ui.set_has_last_clip(true);
    }
    let sig = signature(&s.clips);
    if sig != state.clips_signature {
        state.clips_signature = sig;
        state.clips = s.clips;
        apply_library(ui, state);
    }
}

fn show_toast(ui: &MainWindow, state: &Rc<RefCell<GuiState>>, text: String, error: bool) {
    let generation = {
        let mut s = state.borrow_mut();
        s.toast_generation += 1;
        s.toast_generation
    };
    ui.set_toast_text(text.into());
    ui.set_toast_error(error);
    ui.set_toast_visible(true);
    let (weak, state) = (ui.as_weak(), Rc::clone(state));
    slint::Timer::single_shot(Duration::from_secs(4), move || {
        if state.borrow().toast_generation == generation
            && let Some(ui) = weak.upgrade()
        {
            ui.set_toast_visible(false);
        }
    });
}

fn find_clip(state: &Rc<RefCell<GuiState>>, id: &str) -> Option<ClipRecord> {
    state.borrow().clips.iter().find(|c| c.id == id).cloned()
}

fn open_path(path: &Path) {
    let result = if cfg!(windows) {
        std::process::Command::new("explorer").arg(path).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(path).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path).spawn()
    };
    if let Err(e) = result {
        tracing::warn!(error = %e, path = %path.display(), "cannot open");
    }
}

fn reveal_path(path: &Path) {
    if cfg!(windows) {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    } else if let Some(parent) = path.parent() {
        open_path(parent);
    }
}

fn load_form(ui: &MainWindow, state: &GuiState) {
    let values = form::from_settings(&state.settings, &state.microphones, state.displays);
    ui.set_s_trigger(values.trigger);
    ui.set_s_target(values.target);
    ui.set_s_display(values.display);
    ui.set_s_fps(values.fps);
    ui.set_s_resolution(values.resolution);
    ui.set_s_bitrate(values.bitrate_mbps);
    ui.set_s_encoder(values.encoder);
    ui.set_s_codec(values.codec);
    ui.set_s_software(values.allow_software);
    ui.set_s_cursor(values.draw_cursor);
    ui.set_s_replay(values.replay_seconds);
    ui.set_s_clip(values.clip_seconds);
    ui.set_s_hotkey(values.hotkey.into());
    ui.set_s_game_audio(values.game_audio);
    ui.set_s_microphone(values.microphone);
    ui.set_s_mix(values.mix_audio);
    ui.set_s_directory(values.directory.into());
    ui.set_s_cloud(values.cloud_enabled);
    ui.set_s_client_id(values.client_id.into());
}

fn read_form(ui: &MainWindow) -> FormValues {
    FormValues {
        trigger: ui.get_s_trigger(),
        target: ui.get_s_target(),
        display: ui.get_s_display(),
        fps: ui.get_s_fps(),
        resolution: ui.get_s_resolution(),
        bitrate_mbps: ui.get_s_bitrate(),
        encoder: ui.get_s_encoder(),
        codec: ui.get_s_codec(),
        allow_software: ui.get_s_software(),
        draw_cursor: ui.get_s_cursor(),
        replay_seconds: ui.get_s_replay(),
        clip_seconds: ui.get_s_clip(),
        hotkey: ui.get_s_hotkey().to_string(),
        game_audio: ui.get_s_game_audio(),
        microphone: ui.get_s_microphone(),
        mix_audio: ui.get_s_mix(),
        directory: ui.get_s_directory().to_string(),
        cloud_enabled: ui.get_s_cloud(),
        client_id: ui.get_s_client_id().to_string(),
    }
}

fn send(handle: &Option<EngineHandle>, command: Command) {
    if let Some(h) = handle
        && let Err(e) = h.try_send(command)
    {
        tracing::warn!(error = %e, "command dropped");
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config_path = settings_io::default_config_path();
    let (settings, load_error) = match settings_io::load(&config_path) {
        Ok(s) => (s, None),
        Err(e) => (
            Settings::default(),
            Some(format!("Konfiguracja pominięta: {e}")),
        ),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("medalcraft-rt")
        .build()?;
    let (handle, engine_task, build_error) = {
        let _guard = runtime.enter();
        match crate::compose(&settings) {
            Ok(services) => {
                let (h, t) = medalcraft_engine::spawn(services, settings.clone());
                (Some(h), Some(t), None)
            }
            Err(e) => (None, None, Some(e.to_string())),
        }
    };

    let ui = MainWindow::new()?;
    let state = Rc::new(RefCell::new(GuiState {
        settings: settings.clone(),
        config_path: config_path.clone(),
        ..GuiState::default()
    }));
    ui.set_clip_dir(
        settings_io::clip_directory(&settings)
            .display()
            .to_string()
            .into(),
    );
    ui.set_engine_ready(handle.is_some());
    if let Some(e) = build_error.or(load_error) {
        ui.set_message_text(e.into());
        if handle.is_none() {
            ui.set_state_kind("error".into());
            ui.set_state_text("Nagrywanie niedostępne".into());
        }
    }
    load_form(&ui, &state.borrow());

    // Environment probe (FFmpeg, encoders, displays, microphones) off the UI thread.
    {
        let weak = ui.as_weak();
        let settings = settings.clone();
        let state_settings = settings.clone();
        std::thread::spawn(move || {
            let report = medalcraft_runtime::probe(&settings);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let mut text = match &report.ffmpeg {
                    Ok(v) => format!("FFmpeg: {v}\n"),
                    Err(e) => format!("FFmpeg: niedostępny — {e}\n"),
                };
                for (backend, names, zero_copy) in &report.encoders {
                    text.push_str(&format!(
                        "Enkoder {backend:?}: {}{}\n",
                        names.join(", "),
                        if *zero_copy {
                            " (bez kopii przez CPU)"
                        } else {
                            ""
                        }
                    ));
                }
                text.push_str(&format!(
                    "Audio per-aplikacja: {}",
                    if report.per_application_audio {
                        "tak"
                    } else {
                        "nie"
                    }
                ));
                ui.set_probe_text(text.into());
                let displays: Vec<SharedString> = if report.displays.is_empty() {
                    vec!["0".into()]
                } else {
                    report
                        .displays
                        .iter()
                        .map(|d| {
                            format!(
                                "{}: {}×{}{}",
                                d.index,
                                d.width,
                                d.height,
                                if d.primary { " (główny)" } else { "" }
                            )
                            .into()
                        })
                        .collect()
                };
                ui.set_display_options(ModelRc::new(VecModel::from(displays.clone())));
                let mut mics = vec![
                    SharedString::from("Wyłączony"),
                    SharedString::from("Domyślny"),
                ];
                mics.extend(
                    report
                        .microphones
                        .iter()
                        .map(|(_, n)| SharedString::from(n.as_str())),
                );
                ui.set_microphone_options(ModelRc::new(VecModel::from(mics)));
                // Re-apply the form now that device lists are known.
                let values =
                    form::from_settings(&state_settings, &report.microphones, displays.len());
                ui.set_s_display(values.display);
                ui.set_s_microphone(values.microphone);
                MIC_CACHE.with(|m| *m.borrow_mut() = report.microphones.clone());
                DISPLAY_COUNT.with(|d| *d.borrow_mut() = displays.len());
            });
        });
    }

    // Status stream.
    if let Some(h) = &handle {
        let weak = ui.as_weak();
        let mut rx = h.watch();
        runtime.spawn(async move {
            loop {
                let snap = snapshot(&rx.borrow_and_update().clone());
                let ok = weak
                    .upgrade_in_event_loop(move |ui| {
                        STATE.with(|s| {
                            if let Some(state) = s.borrow().as_ref() {
                                apply_snapshot(&ui, &mut state.borrow_mut(), snap);
                            }
                        });
                    })
                    .is_ok();
                if !ok || rx.changed().await.is_err() {
                    break;
                }
            }
        });
        let weak = ui.as_weak();
        let mut events = h.events();
        runtime.spawn(async move {
            while let Ok(event) = events.recv().await {
                let (text, error) = match event {
                    EngineEvent::ClipSaved(r) => (format!("Zapisano klip: {}", r.title), false),
                    EngineEvent::SaveFailed(m) => (format!("Nie zapisano klipu: {m}"), true),
                    EngineEvent::GameDetected(g) => (format!("Wykryto grę: {g}"), false),
                    EngineEvent::CaptureFailed(m) => (format!("Błąd przechwytywania: {m}"), true),
                    EngineEvent::Warning(m) => (m, true),
                    _ => continue,
                };
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    STATE.with(|s| {
                        if let Some(state) = s.borrow().as_ref() {
                            show_toast(&ui, state, text, error);
                        }
                    });
                });
            }
        });
    }
    STATE.with(|s| *s.borrow_mut() = Some(Rc::clone(&state)));

    // Callbacks.
    let h = handle.clone();
    ui.on_save_clip(move || send(&h, Command::SaveClip { seconds: None }));
    let (h, weak) = (handle.clone(), ui.as_weak());
    ui.on_toggle_capture(move || {
        let capturing = weak.upgrade().is_some_and(|ui| ui.get_capturing());
        send(
            &h,
            if capturing {
                Command::StopCapture
            } else {
                Command::StartCapture
            },
        );
    });
    let st = Rc::clone(&state);
    ui.on_open_clip(move |id| {
        if let Some(c) = find_clip(&st, &id) {
            open_path(&c.path);
        }
    });
    let st = Rc::clone(&state);
    ui.on_reveal_clip(move |id| {
        if let Some(c) = find_clip(&st, &id) {
            reveal_path(&c.path);
        }
    });
    let h = handle.clone();
    ui.on_delete_clip(move |id| send(&h, Command::DeleteClip(id.to_string())));
    let h = handle.clone();
    ui.on_rename_clip(move |id, title| {
        send(
            &h,
            Command::RenameClip {
                id: id.to_string(),
                title: title.to_string(),
            },
        )
    });
    let h = handle.clone();
    ui.on_upload_clip(move |id| send(&h, Command::UploadClip(id.to_string())));
    let st = Rc::clone(&state);
    ui.on_open_folder(move || {
        let dir = settings_io::clip_directory(&st.borrow().settings);
        let _ = std::fs::create_dir_all(&dir);
        open_path(&dir);
    });
    let h = handle.clone();
    ui.on_refresh_library(move || send(&h, Command::RefreshLibrary));
    let (st, weak) = (Rc::clone(&state), ui.as_weak());
    ui.on_filter_changed(move || {
        if let Some(ui) = weak.upgrade() {
            apply_library(&ui, &mut st.borrow_mut());
        }
    });
    let (st, weak) = (Rc::clone(&state), ui.as_weak());
    ui.on_reset_settings(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = st.borrow_mut();
            s.microphones = MIC_CACHE.with(|m| m.borrow().clone());
            s.displays = DISPLAY_COUNT.with(|d| *d.borrow());
            load_form(&ui, &s);
            ui.set_settings_error("".into());
            ui.set_settings_info("".into());
        }
    });
    let (st, weak, h) = (Rc::clone(&state), ui.as_weak(), handle.clone());
    ui.on_save_settings(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mics = MIC_CACHE.with(|m| m.borrow().clone());
        let base = st.borrow().settings.clone();
        let updated = form::to_settings(&base, &read_form(&ui), &mics);
        let path = st.borrow().config_path.clone();
        match settings_io::save(&path, &updated) {
            Ok(()) => {
                ui.set_settings_error("".into());
                ui.set_settings_info(format!("Zapisano: {}", path.display()).into());
                st.borrow_mut().settings = updated.clone();
                send(&h, Command::ReloadSettings(Box::new(updated)));
            }
            Err(e) => {
                ui.set_settings_info("".into());
                ui.set_settings_error(format!("Nie zapisano: {e}").into());
            }
        }
    });
    let h = handle.clone();
    ui.on_cloud_sign_in(move || send(&h, Command::CloudSignIn));
    let h = handle.clone();
    ui.on_cloud_sign_out(move || send(&h, Command::CloudSignOut));

    ui.run()?;

    STATE.with(|s| s.borrow_mut().take());
    if let Some(h) = handle {
        let _ = runtime.block_on(h.send(Command::Shutdown));
    }
    if let Some(task) = engine_task {
        let _ =
            runtime.block_on(async { tokio::time::timeout(Duration::from_secs(10), task).await });
    }
    runtime.shutdown_timeout(Duration::from_secs(2));
    Ok(())
}

thread_local! {
    static STATE: RefCell<Option<Rc<RefCell<GuiState>>>> = const { RefCell::new(None) };
    static MIC_CACHE: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static DISPLAY_COUNT: RefCell<usize> = const { RefCell::new(0) };
}
