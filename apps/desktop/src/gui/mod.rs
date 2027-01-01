//! Slint front-end. Runs the Slint event loop on the main thread and the engine on a
//! Tokio runtime; data crosses over as plain values via `invoke_from_event_loop`.
//!
//! `Gui` owns everything the UI needs. Slint callbacks and worker threads reach it through
//! `with`, always on the UI thread.
mod account;
mod broken;
mod clipboard;
mod demo;
mod drag;
mod editor;
mod events;
mod fit;
mod frame;
mod friends;
#[cfg(test)]
mod gallery;
mod games;
mod gif;
mod hotkeys;
mod icons;
mod lanes;
mod lang;
mod layers;
mod length;
mod limiter;
mod live;
mod look;
mod marks;
mod meters;
mod news;
#[cfg(test)]
mod offscreen;
mod outside;
mod overlay;
mod overwrite;
mod pair;
mod panel;
mod player;
mod presence;
mod region;
mod releases;
mod report;
mod screen;
mod season;
mod second;
mod settings;
mod shelf;
mod sound;
mod text;
mod tray;
#[cfg(feature = "updates")]
mod updates;
mod vitals;
mod voice;
mod welcome;

#[cfg(test)]
pub(crate) use text::clips_label;

use chrono::Local;
use clipboard::What;
use editor::Editing;
use lang::{tr, trn};
use medalcraft_core::{
    community::RelationChange,
    config::{Settings, plain_name},
    edit::ClipEdit,
    hotkey::HotkeyAction,
    label,
    library::{ARCHIVE, ClipKind, ClipPatch, ClipRecord},
};
use medalcraft_engine::{
    Command, EngineEvent, EngineHandle, EngineStatus, StopReason, config as settings_io, storage,
    uploads::UploadPhase,
};
use medalcraft_platform::{
    autostart::Autostart,
    closing::{self, Closed},
    instance::{self, Pressed, Request, Start},
    overlay::Overlay,
};
use pair::{Copied, Copy};
use player::{Signal, Viewer};
use shelf::{Query, Sort};
use slint::{
    ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, SharedString, VecModel,
    platform::Key,
};
use sound::Sound;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{Arc, Condvar, Mutex, PoisonError, atomic::AtomicBool},
    time::{Duration, Instant},
};

slint::include_modules!();

const TOAST_TIME: Duration = Duration::from_secs(7);
/// How often a missing clip folder is looked for.
const FOLDER_RETRY: Duration = Duration::from_secs(10);
const MAX_NOTICES: usize = 30;
const RECENT: usize = 12;
/// The accounts and Google Drive. Without them the window has no trace of either, whatever an
/// older settings file says; the file keeps its values.
const ONLINE: bool = cfg!(feature = "cloud");

pub(crate) fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

thread_local! {
    static GUI: RefCell<Option<Gui>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut Gui)) {
    GUI.with(|g| match g.try_borrow_mut() {
        Ok(mut g) => {
            if let Some(g) = g.as_mut() {
                f(g);
            }
        }
        Err(_) => tracing::warn!("nested UI call ignored"),
    });
}

fn look_for_folder_later() {
    slint::Timer::single_shot(FOLDER_RETRY, || with(Gui::look_for_folder));
}

/// Run on the UI thread from any thread.
fn post(f: impl FnOnce(&mut Gui) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with(f));
}

/// Recently shown thumbnails; the list asks only for visible clips. Pictures are decoded
/// in a separate thread, because even a few of them would hold up scrolling.
struct Thumbnails {
    ready: RefCell<VecDeque<(PathBuf, Image)>>,
    waiting: RefCell<HashMap<PathBuf, Vec<Weak<Cells>>>>,
    /// Pictures to decode; the newest request goes first.
    queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)>,
}

impl Thumbnails {
    /// About 0.7 MB each.
    const KEEP: usize = 48;
    /// Older requests belong to clips that have already been scrolled away.
    const QUEUE: usize = 64;

    fn new() -> Self {
        let queue = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
        let jobs = Arc::clone(&queue);
        std::thread::spawn(move || {
            loop {
                let path = {
                    let (list, added) = &*jobs;
                    let list = list.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut list = added
                        .wait_while(list, |l: &mut Vec<PathBuf>| l.is_empty())
                        .unwrap_or_else(PoisonError::into_inner);
                    list.pop()
                };
                let Some(path) = path else { continue };
                let pixels = Image::load_from_path(&path).ok().and_then(|i| i.to_rgb8());
                let done = slint::invoke_from_event_loop(move || {
                    let thumbnails = GUI.with(|g| {
                        let gui = g.try_borrow().ok()?;
                        Some(Rc::clone(&gui.as_ref()?.thumbnails))
                    });
                    if let Some(t) = thumbnails {
                        t.decoded(path, pixels.map(Image::from_rgb8));
                    }
                });
                if done.is_err() {
                    return; // the window is closed
                }
            }
        });
        Self {
            ready: RefCell::default(),
            waiting: RefCell::default(),
            queue,
        }
    }

    fn find(&self, path: &Path) -> Option<Image> {
        let mut ready = self.ready.borrow_mut();
        let i = ready.iter().position(|(p, _)| p == path)?;
        let hit = ready.remove(i)?;
        let image = hit.1.clone();
        ready.push_back(hit);
        Some(image)
    }

    /// The file has another picture now.
    fn forget(&self, path: &Path) {
        self.ready.borrow_mut().retain(|(p, _)| p != path);
    }

    fn keep(&self, path: PathBuf, image: Image) {
        let mut ready = self.ready.borrow_mut();
        if ready.len() >= Self::KEEP {
            ready.pop_front();
        }
        ready.push_back((path, image));
    }

    /// A picture that is not ready yet arrives later as a change of the row.
    fn get(&self, path: &Path, cells: &Weak<Cells>) -> Option<Image> {
        if let Some(image) = self.find(path) {
            return Some(image);
        }
        let mut waiting = self.waiting.borrow_mut();
        if let Some(list) = waiting.get_mut(path) {
            if !list.iter().any(|c| c.ptr_eq(cells)) {
                list.push(Weak::clone(cells));
            }
            return None;
        }
        waiting.insert(path.to_path_buf(), vec![Weak::clone(cells)]);
        let (list, added) = &*self.queue;
        let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
        list.push(path.to_path_buf());
        if list.len() > Self::QUEUE {
            waiting.remove(&list.remove(0));
        }
        added.notify_one();
        None
    }

    fn decoded(&self, path: PathBuf, image: Option<Image>) {
        let cells = self.waiting.borrow_mut().remove(&path).unwrap_or_default();
        // A broken picture keeps its placeholder.
        let Some(image) = image else { return };
        self.keep(path.clone(), image);
        for cells in cells.iter().filter_map(Weak::upgrade) {
            cells.picture_ready(&path);
        }
    }
}

/// Clips of one row (or grid) whose pictures load on first display.
struct Cells {
    items: RefCell<Vec<(ClipItem, Option<PathBuf>)>>,
    thumbnails: Rc<Thumbnails>,
    notify: ModelNotify,
    me: Weak<Cells>,
}

impl Cells {
    fn new(items: Vec<(ClipItem, Option<PathBuf>)>, thumbnails: &Rc<Thumbnails>) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            items: RefCell::new(items),
            thumbnails: Rc::clone(thumbnails),
            notify: ModelNotify::default(),
            me: Weak::clone(me),
        })
    }

    fn picture_ready(&self, path: &Path) {
        let row = |(_, p): &(ClipItem, Option<PathBuf>)| p.as_deref() == Some(path);
        let row = self.items.borrow().iter().position(row);
        if let Some(row) = row {
            self.notify.row_changed(row);
        }
    }

    /// Same clips in the same places: refresh only what changed.
    fn update(&self, new: Vec<(ClipItem, Option<PathBuf>)>) -> bool {
        {
            let old = self.items.borrow();
            if old.len() != new.len() || old.iter().zip(&new).any(|(a, b)| a.0.id != b.0.id) {
                return false;
            }
        }
        for (i, item) in new.into_iter().enumerate() {
            if self.items.borrow()[i] != item {
                self.items.borrow_mut()[i] = item;
                self.notify.row_changed(i);
            }
        }
        true
    }
}

impl Model for Cells {
    type Data = ClipItem;
    fn row_count(&self) -> usize {
        self.items.borrow().len()
    }
    fn row_data(&self, row: usize) -> Option<ClipItem> {
        let (mut item, path) = self.items.borrow().get(row).cloned()?;
        if let Some(image) = path.and_then(|p| self.thumbnails.get(&p, &self.me)) {
            item.thumbnail = image;
            item.has_thumbnail = true;
        }
        Some(item)
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Place {
    view: String,
    clip: String,
}

impl Place {
    fn new(view: &str, clip: &str) -> Self {
        Self {
            view: view.into(),
            clip: clip.into(),
        }
    }
}

struct Gui {
    ui: MainWindow,
    runtime: tokio::runtime::Handle,
    /// Missing until FFmpeg is found.
    engine: Option<EngineHandle>,
    engine_task: Option<tokio::task::JoinHandle<()>>,
    settings: Settings,
    config_path: PathBuf,
    microphones: Vec<(String, String)>,
    /// The hardware check has started.
    probed: bool,
    /// Its result.
    probe: Option<Arc<medalcraft_runtime::ProbeReport>>,
    reporting: report::Reporting,
    /// The previous run crashed and the user has not heard about it.
    crashed: bool,
    /// The steps of the first start are still ahead.
    first_run: bool,
    displays: usize,
    /// Of the computer, in bytes.
    memory: Option<u64>,
    second: second::Second,
    layers: layers::State,
    screen: screen::Screen,
    looks: look::Looks,
    listening: voice::Listening,
    airing: live::Airing,
    season: season::Season,
    reading: news::Reading,

    status: EngineStatus,
    /// Only the tray icon is left; the views are not refreshed.
    hidden: bool,
    /// Messages above the game, unless switched off.
    overlay: Option<Overlay>,
    /// Nothing is shown above the game now.
    quiet: bool,
    /// The quick settings above the game.
    panel: panel::Panel,
    /// Found, but its recording has not been announced yet.
    new_game: bool,
    /// The overlay tells about the event that is being handled.
    told: bool,
    /// Latest status that the hidden window has not shown yet.
    unseen: Option<EngineStatus>,
    tray: Option<Tray>,
    logo: tray::Logo,
    /// Last message of the system: its text, time and clip.
    notified: Option<(String, Instant, String)>,
    ticker: slint::Timer,
    autostart: Option<Autostart>,
    /// State of the entry when it was last read.
    autostart_on: bool,
    autostart_read: Instant,
    /// Sample of the microphone without and with the noise reduction.
    mic_test: Option<[Arc<[f32]>; 2]>,
    /// Stops the sample that is playing.
    mic_playing: Option<Arc<AtomicBool>>,
    query: Query,
    columns: usize,
    selected: HashSet<String>,
    /// Clips as shown in the library, in order.
    shown: Vec<ClipRecord>,
    rows: Vec<Rc<Cells>>,
    headed: Vec<bool>,
    recent: Option<Rc<Cells>>,
    thumbnails: Rc<Thumbnails>,

    history: Vec<Place>,
    at: usize,
    viewer: Viewer,
    editing: Option<Editing>,
    /// Files that the engine exchanges for their edited versions now.
    overwriting: Vec<String>,
    lanes: lanes::Lanes,
    community: demo::Community,
    account: account::Session,
    friends: friends::Friends,

    /// Programs whose question was closed without an answer.
    later: HashSet<String>,
    toasts: Rc<VecModel<Toast>>,
    next_toast: i32,
    /// Messages about clips that are still being written, `None` where there was no window.
    promised: VecDeque<Option<i32>>,
    notices: Rc<VecModel<Notice>>,
    unread: i32,
    /// The engine did not start, because the clip folder is missing.
    no_folder: bool,
    /// Why it did not start, as last told.
    start_problem: Option<String>,
    /// A clip that was not saved while there was no window.
    unsaved: Option<String>,
    /// Bytes of the logs, read when the settings open.
    logs: u64,
    /// Size, position, full screen and maximized, as last written to the logs.
    window_look: Option<(slint::PhysicalSize, slint::PhysicalPosition, bool, bool)>,
    /// Clips the open dialog is about.
    subject: Vec<String>,
    clipboard: Option<arboard::Clipboard>,
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    shared_clipboard: clipboard::Shared,
    copying: fit::Copying,
    pull: drag::Pull,
    /// The share window of the system, where there is one.
    sharing: Option<Rc<dyn medalcraft_core::share::ShareWindow>>,
    meters_read: Instant,
}

impl Gui {
    /// Recording, hotkeys and the library, with the current settings.
    fn start_engine(&mut self) -> bool {
        std::thread::spawn(sound::prepare);
        let guard = self.runtime.enter();
        let built = crate::compose(&self.settings, &self.config_path);
        let app = self.ui.global::<App>();
        app.set_engine_ready(built.is_ok());
        let services = match built {
            Ok(services) => services,
            Err(e) => {
                drop(guard);
                let e = e.to_string();
                self.no_folder = e.contains("the clip folder");
                if self.no_folder {
                    // A disk may come later than the start of the system.
                    look_for_folder_later();
                }
                let e = text::translate(&e);
                app.set_state_kind("error".into());
                app.set_state_text(tr!("Recording unavailable").into());
                app.set_message(e.as_str().into());
                self.tray_problem(tr!("Recording unavailable"));
                self.refresh_library();
                if self.start_problem.replace(e.clone()).as_ref() == Some(&e) {
                    return false; // told already
                }
                if self.hidden {
                    // Windows takes messages only once the icon is there.
                    slint::Timer::single_shot(Duration::from_secs(3), move || {
                        with(|g| g.problem(&e));
                    });
                } else if self.place().view != "welcome" {
                    self.problem(&e);
                }
                return false;
            }
        };
        (self.no_folder, self.start_problem) = (false, None);
        let (engine, task) = medalcraft_engine::spawn(services, self.settings.clone());
        let mut status = engine.watch();
        tokio::spawn(async move {
            loop {
                let s = status.borrow_and_update().clone();
                post(move |g| g.apply_status(s));
                if status.changed().await.is_err() {
                    break;
                }
            }
        });
        let mut events = engine.events();
        tokio::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match events.recv().await {
                    Ok(e) => post(move |g| g.event(e)),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
            }
        });
        drop(guard);
        self.engine = Some(engine);
        self.engine_task = Some(task);
        self.tray_ready();
        self.viewer
            .set_ffmpeg(medalcraft_runtime::locate_ffmpeg(&self.settings).ok());
        true
    }

    fn look_for_folder(&mut self) {
        if self.engine.is_some() || !self.no_folder {
            return;
        }
        let folder = settings_io::clip_directory(&self.settings);
        // A disk of another computer can take its time to answer.
        std::thread::spawn(move || {
            let there = std::fs::create_dir_all(folder).is_ok();
            post(move |g| {
                if there && g.engine.is_none() && g.no_folder {
                    g.start_engine();
                } else {
                    look_for_folder_later();
                }
            });
        });
    }

    fn send(&self, command: Command) {
        if let Some(h) = &self.engine
            && let Err(e) = h.try_send(command)
        {
            tracing::warn!(error = %e, "command dropped");
        }
    }

    fn latest(&self) -> &EngineStatus {
        self.unseen.as_ref().unwrap_or(&self.status)
    }

    fn toggle_capture(&mut self) {
        self.send(if self.latest().is_capturing() {
            Command::StopCapture
        } else {
            Command::StartCapture
        });
    }

    fn toggle_recording(&mut self) {
        self.send(if self.latest().recording.is_some() {
            Command::StopRecording
        } else {
            Command::StartRecording
        });
    }

    fn clip(&self, id: &str) -> Option<ClipRecord> {
        let status = self.latest();
        let mut all = status.clips.iter().chain(&status.trash);
        all.find_map(|c| c.file(id)).cloned()
    }

    /// The game that a program is, or the program when nobody knows it.
    fn name_of(&self, file: &str) -> String {
        let status = self.latest();
        let current = status.game_file.as_deref() == Some(file);
        let known = status.game.as_ref().filter(|_| current);
        let known = known.or_else(|| status.game_names.get(&plain_name(file)));
        let listed = || medalcraft_platform::catalog::known_title(file);
        let asked = || {
            status
                .unsure
                .iter()
                .find(|u| u.file.eq_ignore_ascii_case(file))
        };
        known
            .map(String::as_str)
            .or_else(listed)
            .or_else(|| asked().map(|u| u.name.as_str()))
            .unwrap_or(file)
            .to_owned()
    }

    fn is_picture(&self, id: &str) -> bool {
        self.clip(id)
            .is_some_and(|c| c.kind == ClipKind::Screenshot)
    }

    /// The clips behind these ids of cards.
    fn picked<'a>(
        &'a self,
        ids: impl IntoIterator<Item = &'a String>,
    ) -> impl Iterator<Item = &'a ClipRecord> {
        let ids: HashSet<&String> = ids.into_iter().collect();
        let clips = self.status.clips.iter();
        clips.filter(move |c| ids.contains(&c.id))
    }

    fn place(&self) -> Place {
        self.history[self.at].clone()
    }

    fn cloud_ready(&self) -> bool {
        self.settings.cloud.enabled && self.status.cloud.available && self.status.cloud.signed_in
    }

    /// `other`: the clip has another picture, which is not copied together with this one.
    fn primary_text(&self, c: &ClipRecord, other: bool) -> &'static str {
        if c.kind == ClipKind::Screenshot {
            tr!("Copy picture")
        } else if (ONLINE && c.link.is_some()) || (self.cloud_ready() && c.remote_id.is_some()) {
            tr!("Copy link")
        } else if self.cloud_ready() {
            tr!("Upload and copy link")
        } else if c.second.is_some() && !other {
            tr!("Copy both files")
        } else if other && c.pair.as_ref().is_some_and(|p| p.second) {
            tr!("Copy the second screen")
        } else if other {
            tr!("Copy the game")
        } else {
            tr!("Copy file")
        }
    }

    fn item(&self, c: &ClipRecord, trashed: bool) -> (ClipItem, Option<PathBuf>) {
        // Work on any of the two files is work on the clip.
        let mut uploads = self.status.cloud.uploads.iter().rev();
        let upload = uploads
            .clone()
            .find(|u| u.is_active() && c.file(&u.clip_id).is_some())
            .or_else(|| uploads.find(|u| c.file(&u.clip_id).is_some()));
        let smaller = self.status.shrinking.as_ref();
        let smaller = smaller.filter(|r| c.file(&r.clip_id).is_some());
        let shrinks = !trashed && c.files().any(|f| f.shrink);
        let mut renders = self.status.renders.iter();
        let render = renders.find(|r| c.file(&r.clip_id).is_some());
        let (status, status_text, progress) = if let Some(r) = render {
            (
                "busy",
                tr!("Preparing {percent}%", percent = r.percent),
                r.percent as f32 / 100.0,
            )
        } else if let Some(u) = upload.filter(|u| u.is_active()) {
            let part = u.confirmed_bytes as f32 / u.total_bytes.max(1) as f32;
            let text = match &u.phase {
                UploadPhase::Uploading => {
                    tr!(
                        "Uploading {percent}%",
                        percent = format!("{:.0}", part * 100.0)
                    )
                }
                UploadPhase::Retrying { in_seconds } => {
                    tr!("Trying again in {seconds} s", seconds = in_seconds)
                }
                _ => tr!("Waiting to upload").into(),
            };
            ("busy", text, part)
        } else if let Some(r) = smaller {
            let text = tr!("Shrinking {percent}%", percent = r.percent);
            ("smaller", text, -1.0)
        } else if shrinks {
            ("smaller", tr!("Waiting to shrink").into(), -1.0)
        } else if ONLINE && c.remote_id.is_some() {
            ("cloud", tr!("In Google Drive").into(), -1.0)
        } else if upload.is_some_and(|u| matches!(u.phase, UploadPhase::Failed(_))) {
            ("error", tr!("Not uploaded").into(), -1.0)
        } else {
            ("disk", tr!("On the disk").into(), -1.0)
        };
        let length = c.edit.as_ref().map_or(c.duration_ms, |e| {
            e.clone().clamped(c.duration_ms).output_ms()
        });
        let item = ClipItem {
            id: c.id.clone().into(),
            title: c.title.clone().into(),
            game: shelf::game(c).into(),
            when: text::when(c.created_unix_ms, Local::now()).into(),
            duration: if c.duration_ms == 0 {
                SharedString::default()
            } else {
                text::duration(length).into()
            },
            kind: match c.kind {
                ClipKind::Clip => "clip",
                ClipKind::Recording => "recording",
                ClipKind::Screenshot => "screenshot",
            }
            .into(),
            size: text::human_size(c.bytes()).into(),
            favorite: c.favorite,
            edited: c.files().any(shelf::is_edited),
            draft: c.files().any(|f| f.draft.is_some()),
            paired: c.second.is_some(),
            selected: self.selected.contains(&c.id),
            trashed,
            status: status.into(),
            status_text: status_text.into(),
            progress,
            shrinks,
            smaller: smaller.map_or(-1.0, |r| r.percent as f32 / 100.0),
            primary: self.primary_text(c, false).into(),
            ..ClipItem::default()
        };
        (item, c.thumbnail.clone())
    }

    // ---- status -----------------------------------------------------------------------

    fn apply_status(&mut self, s: EngineStatus) {
        self.show_screens(false);
        self.show_in_tray(&s);
        self.follow_quiet();
        self.show_in_panel(&s);
        if self.hidden {
            self.unseen = Some(s);
            self.refresh_status();
            return;
        }
        let app = self.ui.global::<App>();
        let (kind, state) = text::state(&s);
        let replay = f64::from(s.settings.reach_seconds());
        let buffered = s.buffered.as_secs_f64().min(replay);
        let capturing = s.is_capturing();
        app.set_state_kind(kind.into());
        app.set_state_text(state.into());
        app.set_capturing(capturing);
        let alone = s.recording.as_ref().is_some_and(|r| r.screen);
        app.set_recording_screen(alone);
        // The game that runs next to it is not what is recorded.
        let game = s.game.clone().filter(|_| !alone);
        app.set_game(game.unwrap_or_default().into());
        app.set_game_why(s.game_why.map_or("", text::why).into());
        app.set_pipeline(
            if s.pipeline.is_empty() || !capturing {
                String::new()
            } else {
                let tracks = match s.audio_tracks {
                    0 => tr!("no sound").to_owned(),
                    n => trn!("{n} audio track", "{n} audio tracks", n),
                };
                format!("{}, {tracks}", s.pipeline)
            }
            .into(),
        );
        app.set_buffer_text(
            tr!(
                "{now} of {all}, {size}",
                now = text::minutes(buffered as u64),
                all = text::minutes(replay as u64),
                size = text::human_size(s.buffer_bytes as u64)
            )
            .into(),
        );
        app.set_buffer_fraction((buffered / replay) as f32);
        app.set_hotkey(s.hotkey.clone().unwrap_or_default().into());
        app.set_save_key(
            s.save_key()
                .map(|k| k.keys.as_str())
                .unwrap_or_default()
                .into(),
        );
        app.set_recording(s.recording.is_some());
        if let Some(r) = &s.recording {
            app.set_recording_time(text::minutes(r.seconds).into());
            app.set_recording_size(text::human_size(r.bytes).into());
        }
        app.set_hotkey_held(s.is_held(HotkeyAction::SaveClip));
        app.set_recording_hotkey_held(s.is_held(HotkeyAction::ToggleRecording));
        app.set_screenshot_hotkey_held(s.is_held(HotkeyAction::TakeScreenshot));
        let key = |action| s.key(action).map(|k| k.keys.as_str()).unwrap_or_default();
        app.set_recording_hotkey(key(HotkeyAction::ToggleRecording).into());
        app.set_screenshot_hotkey(key(HotkeyAction::TakeScreenshot).into());
        app.set_save_text(
            if s.saving > 0 {
                tr!("Saving the clip")
            } else {
                tr!("Save clip")
            }
            .into(),
        );
        let problem = s
            .last_error
            .as_deref()
            .map(text::translate)
            .or_else(|| s.library_problem.as_deref().map(text::translate))
            .or_else(|| text::hotkey_problem(&s))
            .or_else(|| s.audio_problem.as_deref().map(text::translate))
            .or_else(|| text::space_problem(&s.usage))
            .unwrap_or_default();
        app.set_message(problem.into());
        self.follow_test(&s);
        self.follow_keys(&s);
        self.follow_marks(&s);
        self.show_second_status(&s);
        live::show_status(&self.ui, s.live.as_ref());
        self.show_camera_status(&s);

        let old = std::mem::replace(&mut self.status, s);
        self.follow_season();
        self.refresh_status();
        self.follow_events(&old);
        let new = &self.status;
        if old.usage != new.usage {
            self.refresh_storage();
        }
        if old.unsure != new.unsure {
            self.show_questions();
        }
        if old.icons != new.icons {
            games::refresh(&self.ui);
        }
        if old.game_names != new.game_names {
            self.show_games();
            self.name_second_scopes();
        }
        let changed = old.library_ready != new.library_ready
            || old.library_problem != new.library_problem
            || old.clips != new.clips
            || old.trash != new.trash
            || old.albums != new.albums
            || old.renders != new.renders
            || old.shrinking != new.shrinking
            || old.cloud != new.cloud;
        if changed {
            let ui = self.ui.clone_strong();
            let lib = ui.global::<Lib>();
            let (cursor, focused) = (lib.get_cursor(), lib.get_focused());
            let (at, rows) = (self.find_card(&cursor), self.rows.first().map(Rc::as_ptr));
            self.refresh_library();
            self.refresh_cloud();
            // New rows and a deleted card take the focus with them.
            let rebuilt = rows != self.rows.first().map(Rc::as_ptr);
            if let Some((row, column)) = at
                && rebuilt
                && self.place().view == "library"
            {
                let to = match self.find_card(&cursor) {
                    None if !self.rows.is_empty() => {
                        let row = row.min(self.rows.len() - 1);
                        Some((row, column.min(self.rows[row].row_count() - 1)))
                    }
                    now => now.filter(|_| !focused.is_empty()),
                };
                if let Some(to) = to {
                    Self::focus_card_soon(to);
                }
            }
        }
        self.offer_report();
    }

    fn refresh_library(&mut self) {
        let now = Local::now();
        let lib = self.ui.global::<Lib>();
        let s = &self.status;
        let known: HashSet<&str> = s.clips.iter().map(|c| c.id.as_str()).collect();
        self.selected.retain(|id| known.contains(id.as_str()));
        if self
            .query
            .album()
            .is_some_and(|a| !s.albums.iter().any(|b| b == a))
        {
            self.query.section = "all".into();
        }
        let count = |f: &dyn Fn(&ClipRecord) -> bool| s.clips.iter().filter(|c| f(c)).count();
        lib.set_loading(!s.library_ready && self.engine.is_some());
        lib.set_unavailable(self.no_folder || s.library_problem.is_some());
        lib.set_count_all(s.clips.len() as i32);
        lib.set_count_recordings(count(&|c| c.kind == ClipKind::Recording) as i32);
        lib.set_count_screenshots(count(&|c| c.kind == ClipKind::Screenshot) as i32);
        lib.set_count_drafts(count(&|c| c.files().any(|f| f.draft.is_some())) as i32);
        lib.set_count_favorites(count(&|c| c.favorite) as i32);
        lib.set_count_uploaded(count(&|c| c.files().any(|f| f.remote_id.is_some())) as i32);
        lib.set_count_trash(s.trash.len() as i32);
        lib.set_albums(model(
            s.albums
                .iter()
                .map(|name| Album {
                    name: name.into(),
                    count: count(&|c| c.albums.contains(name)) as i32,
                })
                .collect(),
        ));
        let limit = storage::limit_bytes(&self.settings.storage);
        let used = text::human_size(s.usage.clips);
        lib.set_total_size(
            limit
                .map_or(used.clone(), |l| {
                    tr!("{used} of {all}", used = used, all = text::human_size(l))
                })
                .into(),
        );
        lib.set_over_limit(limit.is_some_and(|l| s.usage.clips > l));
        lib.set_trash_note(text::trash_note(&self.settings.storage).into());
        self.refresh_storage();

        let q = &self.query;
        self.shown = shelf::select(&s.clips, &s.trash, q, now.date_naive());
        let size: u64 = self.shown.iter().map(ClipRecord::bytes).sum();
        lib.set_section(q.section.as_str().into());
        lib.set_section_title(
            match q.section.as_str() {
                "all" => tr!("All"),
                "recordings" => tr!("Long recordings"),
                "screenshots" => tr!("Screenshots"),
                "drafts" => tr!("Drafts"),
                "trash" => tr!("Trash"),
                "favorites" => tr!("Favorites"),
                "uploaded" => tr!("Uploaded"),
                _ => q.album().unwrap_or_default(),
            }
            .into(),
        );
        lib.set_found(self.shown.len() as i32);
        lib.set_found_text(
            if self.shown.is_empty() {
                String::new()
            } else {
                format!(
                    "{}, {}",
                    text::items_label(&self.shown),
                    text::human_size(size)
                )
            }
            .into(),
        );
        lib.set_filtered(q.filtered());
        lib.set_selected(self.selected.len() as i32);
        lib.set_selected_text(
            tr!(
                "Selected: {items}",
                items = text::items_label(self.picked(&self.selected))
            )
            .into(),
        );
        self.show_filters(&lib);

        let trashed = q.section == "trash";
        let grouped = !trashed && matches!(q.sort, Sort::Newest | Sort::Oldest);
        let layout = shelf::rows(&self.shown, self.columns, grouped, now);
        let headed: Vec<bool> = layout
            .iter()
            .map(|r| r.iter().any(|c| c.heading.is_some()))
            .collect();
        let rows: Vec<Vec<_>> = layout
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        let mut item = self.item(&self.shown[cell.index], trashed);
                        if let Some((day, game)) = &cell.heading {
                            item.0.heading = day.into();
                            item.0.heading_game = game.into();
                        }
                        item
                    })
                    .collect()
            })
            .collect();
        let same = self.headed == headed
            && self.rows.len() == rows.len()
            && self
                .rows
                .iter()
                .zip(rows.clone())
                .all(|(old, new)| old.update(new));
        if !same {
            if !lib.get_focused().is_empty() {
                // The focused card is about to disappear; without a focus no key would work.
                lib.set_focused(SharedString::default());
                self.ui.invoke_take_focus();
            }
            self.rows = rows
                .into_iter()
                .map(|r| Cells::new(r, &self.thumbnails))
                .collect();
            lib.set_rows(model(
                self.rows
                    .iter()
                    .zip(&headed)
                    .map(|(cells, headed)| ClipRow {
                        headed: *headed,
                        cells: ModelRc::from(Rc::clone(cells) as Rc<dyn Model<Data = ClipItem>>),
                    })
                    .collect(),
            ));
            self.headed = headed;
        }

        let videos = |c: &&ClipRecord| c.kind != ClipKind::Screenshot;
        let mut newest: Vec<&ClipRecord> = self.status.clips.iter().filter(videos).collect();
        newest.sort_by_key(|c| std::cmp::Reverse(c.created_unix_ms));
        let recent: Vec<_> = newest
            .iter()
            .take(RECENT)
            .map(|c| self.item(c, false))
            .collect();
        if !self
            .recent
            .as_ref()
            .is_some_and(|r| r.update(recent.clone()))
        {
            let cells = Cells::new(recent, &self.thumbnails);
            lib.set_recent(ModelRc::from(
                Rc::clone(&cells) as Rc<dyn Model<Data = ClipItem>>
            ));
            self.recent = Some(cells);
        }
        self.refresh_open_clip();
    }

    fn show_filters(&self, lib: &Lib) {
        let q = &self.query;
        let entry = |id: &str, text: &str, checked: bool| MenuItem {
            id: id.into(),
            text: text.into(),
            checked,
            danger: false,
            hidden: false,
        };
        let mut names: Vec<&str> = self.status.clips.iter().map(shelf::game).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        let mut games = vec![entry("", tr!("All games"), q.game.is_none())];
        games.extend(
            names
                .iter()
                .map(|n| entry(n, n, q.game.as_deref() == Some(n))),
        );
        lib.set_games(model(games));
        let dates = [
            ("", tr!("All time"), None),
            ("1", tr!("Today"), Some(1)),
            ("7", tr!("Last 7 days"), Some(7)),
            ("30", tr!("Last 30 days"), Some(30)),
        ];
        let statuses = [
            ("", tr!("All"), None),
            ("disk", tr!("Only on the disk"), Some("disk")),
            ("cloud", tr!("In Google Drive"), Some("cloud")),
            ("edited", tr!("Edited"), Some("edited")),
        ];
        let sorts = [
            ("newest", tr!("Newest"), Sort::Newest),
            ("oldest", tr!("Oldest"), Sort::Oldest),
            ("longest", tr!("Longest"), Sort::Longest),
            ("largest", tr!("Largest"), Sort::Largest),
            ("name", tr!("Name"), Sort::Name),
        ];
        lib.set_dates(model(
            dates.map(|(i, t, v)| entry(i, t, q.days == v)).to_vec(),
        ));
        lib.set_statuses(model(
            statuses
                .iter()
                .filter(|(i, ..)| ONLINE || !["disk", "cloud"].contains(i))
                .map(|(i, t, v)| entry(i, t, q.status.as_deref() == *v))
                .collect(),
        ));
        lib.set_sorts(model(
            sorts.map(|(i, t, v)| entry(i, t, q.sort == v)).to_vec(),
        ));
        lib.set_game_chosen(q.game.is_some());
        lib.set_date_chosen(q.days.is_some());
        lib.set_status_chosen(q.status.is_some());
        lib.set_game_text(q.game.as_deref().unwrap_or(tr!("Game")).into());
        lib.set_date_text(
            dates
                .iter()
                .find(|d| d.2 == q.days && d.2.is_some())
                .map_or(tr!("Date"), |d| d.1)
                .into(),
        );
        lib.set_status_text(
            statuses
                .iter()
                .find(|d| d.2 == q.status.as_deref() && d.2.is_some())
                .map_or(tr!("Status"), |d| d.1)
                .into(),
        );
        lib.set_sort_text(
            sorts
                .iter()
                .find(|d| d.2 == q.sort)
                .map_or("", |d| d.1)
                .into(),
        );
    }

    /// Clip shown by the player or the editor after its metadata changed.
    fn refresh_open_clip(&mut self) {
        let place = self.place();
        if place.view != "clip" && (place.view != "editor" || place.clip.is_empty()) {
            return;
        }
        let mut cards = self.status.clips.iter();
        let Some(card) = cards.find(|c| c.file(&place.clip).is_some()).cloned() else {
            // A new version can have another id; the engine tells it in a moment.
            if self.status.library_ready && !self.overwriting.contains(&place.clip) {
                self.viewer.close();
                self.editing = None;
                self.history.retain(|p| p.clip != place.clip);
                if self.history.is_empty() {
                    self.history.push(Place::new("library", ""));
                }
                self.at = self.history.len() - 1;
                self.enter();
            }
            return;
        };
        let c = card.file(&place.clip).unwrap_or(&card);
        let mut item = self.item(&card, false).0;
        if item.paired {
            // The name and the work are those of the card, the rest of the viewed file.
            let alone = ClipRecord {
                second: None,
                ..c.clone()
            };
            let own = self.item(&alone, false).0;
            item.primary = self.primary_text(c, true).into();
            (item.id, item.size, item.duration) = (own.id, own.size, own.duration);
        }
        self.show_marks();
        let edit = self.ui.global::<Edit>();
        edit.set_title(item.title.clone());
        edit.set_share_text(item.primary.clone());
        let picture = c.kind == ClipKind::Screenshot;
        let mut details = Vec::new();
        if picture {
            let size = self.ui.global::<crate::gui::Player>().get_frame().size();
            if size.width > 0 {
                details.push((tr!("Picture"), format!("{}×{}", size.width, size.height)));
            }
        } else {
            details.push((tr!("Length"), item.duration.to_string()));
        }
        if let Some(i) = self.viewer.info() {
            details.push((
                tr!("Picture"),
                format!("{}×{}, {:.0} {}", i.width, i.height, i.fps, tr!("fps")),
            ));
            details.push((tr!("Codec"), i.codec.to_uppercase()));
        }
        details.push((tr!("Size"), item.size.to_string()));
        if !picture {
            details.push((tr!("Audio"), text::tracks(c)));
        }
        details.push((tr!("Status"), item.status_text.to_string()));
        if !c.albums.is_empty() {
            details.push((tr!("Albums"), c.albums.join(", ")));
        }
        details.push((
            tr!("File"),
            c.path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ));
        let player = self.ui.global::<crate::gui::Player>();
        player.set_details(model(
            details
                .into_iter()
                .map(|(label, value)| Detail {
                    label: label.into(),
                    value: value.into(),
                })
                .collect(),
        ));
        player.set_screen(i32::from(c.id != card.id));
        player.set_clip(item);
    }

    /// Texts made in Rust, once more after the language has changed. Those of the Slint files
    /// follow by themselves; messages already on the screen stay as they were.
    fn relabel(&mut self) {
        let status = self.latest().clone();
        self.apply_status(status);
        self.show_choices();
        self.follow_lengths();
        self.show_probe();
        self.show_encoder();
        self.show_step();
        self.show_questions();
        self.show_second();
        self.show_edit_state();
        self.show_look_page();
        self.relabel_news();
        self.show_people(self.ui.global::<Friends>().get_fresh());
        self.refresh_library();
        self.refresh_cloud();
        let f = self.ui.global::<Form>();
        if f.get_mic_test() == "idle" {
            f.set_mic_text(text::microphone_hint().into());
        }
        if self.engine.is_none() && self.start_problem.is_some() {
            self.ui
                .global::<App>()
                .set_state_text(tr!("Recording unavailable").into());
            self.tray_problem(tr!("Recording unavailable"));
        }
    }

    // ---- navigation -------------------------------------------------------------------

    fn go(&mut self, place: Place) {
        if place == self.place() {
            return;
        }
        self.leave();
        self.history.truncate(self.at + 1);
        self.history.push(place);
        self.at += 1;
        self.enter();
    }

    fn travel(&mut self, by: isize) {
        let Some(at) = self
            .at
            .checked_add_signed(by)
            .filter(|i| *i < self.history.len())
        else {
            return;
        };
        self.leave();
        self.at = at;
        self.enter();
    }

    /// Stop what the current view started; unsaved edits become a draft.
    fn leave(&mut self) {
        if self.place().view == "settings" {
            self.forget_microphone();
            self.stop_voice_test();
            self.ui.global::<Form>().set_programs_state("idle".into());
            self.forget_previews();
            self.close_camera();
        }
        self.keep_draft();
        self.editing = None;
        self.viewer.close();
        self.send(Command::HoldClip(None));
        self.ui.global::<App>().set_fullscreen(false);
    }

    /// The file of the clip on the screen must not change.
    fn hold_clip(&self) {
        let place = self.place();
        let open = matches!(place.view.as_str(), "clip" | "editor") && !place.clip.is_empty();
        if open {
            self.send(Command::HoldClip(Some(place.clip)));
        }
    }

    fn enter(&mut self) {
        let place = self.place();
        self.hold_clip();
        tracing::debug!(view = %place.view, "view");
        let app = self.ui.global::<App>();
        app.set_can_back(self.at > 0);
        app.set_can_forward(self.at + 1 < self.history.len());
        let edit = self.ui.global::<Edit>();
        edit.set_open(false);
        self.show_overwriting();
        match place.view.as_str() {
            // The file is not touched before the work ends; then this comes again.
            "clip" | "editor" if self.is_overwritten(&place.clip) => self.reset_stage(),
            "clip" => {
                self.open_player(&place.clip);
                self.show_poster(&place.clip);
            }
            "friends" => self.load_friends(),
            "news" => self.read_news(),
            "editor" if !place.clip.is_empty() => {
                self.open_editor(&place.clip);
                self.show_poster(&place.clip);
            }
            "settings" => {
                settings::measure_logs(settings_io::logs_path(&self.config_path));
                // Trial encodings wake the graphics card, so not at every start.
                if !std::mem::replace(&mut self.probed, true) {
                    settings::probe(self.settings.clone());
                }
            }
            _ => {}
        }
        self.ui.global::<App>().set_view(place.view.as_str().into());
        self.show_look();
        self.follow_season();
        self.refresh_open_clip();
        self.ui.invoke_take_focus();
        self.ui.global::<Lib>().set_focused(SharedString::default());
        // A menu that opened this view closes only now and gives the focus back to a card
        // that is gone. The new list also needs a height before it can scroll to a card.
        slint::Timer::single_shot(Duration::from_millis(50), || {
            with(|g| {
                if g.ui.global::<App>().get_dialog().is_empty() {
                    g.ui.invoke_take_focus();
                }
                let cursor = g.ui.global::<Lib>().get_cursor();
                if g.place().view == "library"
                    && let Some(at) = g.find_card(&cursor)
                {
                    g.focus_card(at);
                }
            });
        });
    }

    fn reset_stage(&self) {
        let player = self.ui.global::<crate::gui::Player>();
        player.set_has_frame(false);
        player.set_error(SharedString::default());
        player.set_playing(false);
        player.set_position(0.0);
        self.ui.global::<Mix>().set_tracks(0);
    }

    /// The picture from the card, until the first one of the film is ready.
    fn show_poster(&self, id: &str) {
        let Some(c) = self.clip(id) else { return };
        // An edit may change the picture, and then another one would flash.
        let changed = [&c.draft, &c.edit]
            .into_iter()
            .flatten()
            .any(|e| !e.is_noop(c.duration_ms));
        if changed || c.kind == ClipKind::Screenshot {
            return;
        }
        let poster = c.thumbnail.and_then(|path| self.thumbnails.find(&path));
        if let Some(poster) = poster {
            let player = self.ui.global::<crate::gui::Player>();
            player.set_frame(poster);
            player.set_has_frame(true);
        }
    }

    fn open_player(&mut self, id: &str) {
        let Some(c) = self.clip(id) else { return };
        self.reset_stage();
        if c.kind == ClipKind::Screenshot {
            self.open_picture(c);
            return;
        }
        let edit = c
            .edit
            .unwrap_or_else(|| ClipEdit::whole(c.duration_ms))
            .clamped(c.duration_ms);
        self.ui
            .global::<crate::gui::Player>()
            .set_duration(edit.output_ms() as f32 / 1000.0);
        self.viewer.load(&c.path, edit, true, true);
    }

    fn open_picture(&mut self, c: ClipRecord) {
        self.ui
            .global::<crate::gui::Player>()
            .set_frame(Image::default());
        std::thread::spawn(move || {
            let picture = decode(&c.path);
            post(move |g| {
                if g.place() != Place::new("clip", &c.id) {
                    return;
                }
                let player = g.ui.global::<crate::gui::Player>();
                match picture {
                    Some(p) => {
                        player.set_frame(Image::from_rgba8(p));
                        player.set_has_frame(true);
                        g.refresh_open_clip();
                    }
                    None => player.set_error(tr!("The file is damaged or missing.").into()),
                }
            });
        });
    }

    fn copy_picture(path: PathBuf) {
        std::thread::spawn(move || {
            let picture = decode(&path);
            let shared = picture
                .as_ref()
                .filter(|_| medalcraft_core::session::is_wayland());
            let png = shared.and_then(png);
            post(move |g| {
                let Some(p) = picture else {
                    g.toast("error", tr!("Not copied: the file is damaged."), None);
                    return;
                };
                let data = arboard::ImageData {
                    width: p.width() as usize,
                    height: p.height() as usize,
                    bytes: p.as_bytes().into(),
                };
                if png.is_some_and(|png| g.copy_from_window(What::Png(png)))
                    || g.clipboard("picture", |c| c.set_image(data))
                {
                    g.toast("ok", tr!("Picture copied. Paste it with Ctrl+V."), None);
                }
            });
        });
    }

    fn signal(&mut self, signal: Signal) {
        if !self.viewer.accept(&signal) {
            return;
        }
        let player = self.ui.global::<crate::gui::Player>();
        match signal {
            Signal::Loaded { info: Err(e), .. } => player.set_error(e.into()),
            Signal::Loaded { info: Ok(_), .. } => {
                if self.editing.is_some() {
                    self.start_editing();
                } else {
                    self.show_player_lanes();
                }
                self.refresh_open_clip();
            }
            Signal::Frame { picture, .. } => {
                player.set_frame(Image::from_rgb8(picture));
                player.set_has_frame(true);
            }
            Signal::Ended { .. } => {}
        }
        self.show_position();
    }

    fn show_position(&self) {
        let player = self.ui.global::<crate::gui::Player>();
        let to = self.viewer.range().1;
        player.set_position(self.viewer.shown(self.viewer.position) as f32);
        player.set_duration(self.viewer.shown(to) as f32);
        player.set_playing(self.viewer.is_playing());
    }

    fn seek(&mut self, position: f64) {
        self.viewer.seek(self.viewer.source_of(position));
        self.show_position();
    }

    fn set_volume(&self) {
        let p = self.ui.global::<crate::gui::Player>();
        self.viewer
            .set_volume(if p.get_muted() { 0.0 } else { p.get_volume() });
    }

    // ---- messages ---------------------------------------------------------------------

    fn toast(&mut self, kind: &str, text: &str, clip: Option<&ClipRecord>) {
        if let Some(id) = self.push_toast(kind, text, clip, false) {
            slint::Timer::single_shot(TOAST_TIME, move || with(|g| g.dismiss(id)));
        }
    }

    /// Stays until dismissed. `None` when it went to the notifications of the system.
    fn push_toast(
        &mut self,
        kind: &str,
        text: &str,
        clip: Option<&ClipRecord>,
        report: bool,
    ) -> Option<i32> {
        if self.hidden {
            // An error also stays in the notification centre.
            if !self.told || kind != "ok" {
                self.notify(kind, text, clip);
            }
            return None;
        }
        // The same message again replaces the old one.
        if let Some(i) = self.toasts.iter().position(|t| t.text == text) {
            self.toasts.remove(i);
        }
        while self.toasts.row_count() >= 3 {
            self.toasts.remove(0);
        }
        self.next_toast += 1;
        let id = self.next_toast;
        self.toasts.push(Toast {
            id,
            text: text.into(),
            kind: kind.into(),
            clip: clip.map(|c| c.id.clone()).unwrap_or_default().into(),
            picture: clip.is_some_and(|c| c.kind == ClipKind::Screenshot),
            primary: clip.map_or("", |c| self.primary_text(c, false)).into(),
            report,
            retry: false,
        });
        Some(id)
    }

    /// A clip is on its way to the disk.
    fn promise(&mut self, text: &str) {
        // The system must not take the next clip of the same length for a repeated message.
        self.notified = None;
        let id = self.push_toast("ok", text, None, false);
        if let Some(id) = id {
            slint::Timer::single_shot(TOAST_TIME, move || with(|g| g.dismiss(id)));
        }
        self.promised.push_back(id);
    }

    /// The message gets the name of the clip and its buttons, if it is still there.
    fn keep_promise(&mut self, text: &str, clip: &ClipRecord) {
        let Some(id) = self.promised.pop_front().flatten() else {
            if let Some(last) = &mut self.notified
                && last.2.is_empty()
            {
                last.2 = clip.id.clone();
            }
            return;
        };
        let Some(i) = self.toasts.iter().position(|t| t.id == id) else {
            return;
        };
        // A new number, so that the time to read it begins again.
        self.next_toast += 1;
        let id = self.next_toast;
        let toast = Toast {
            id,
            text: text.into(),
            clip: clip.id.as_str().into(),
            primary: self.primary_text(clip, false).into(),
            ..self.toasts.row_data(i).unwrap_or_default()
        };
        self.toasts.set_row_data(i, toast);
        slint::Timer::single_shot(TOAST_TIME, move || with(|g| g.dismiss(id)));
    }

    fn dismiss(&mut self, id: i32) {
        if let Some(i) = self.toasts.iter().position(|t| t.id == id) {
            self.toasts.remove(i);
        }
    }

    fn notice(&mut self, kind: &str, text: &str, clip: &str) {
        self.notices.insert(
            0,
            Notice {
                text: text.into(),
                when: Local::now().format("%H:%M").to_string().into(),
                kind: kind.into(),
                clip: clip.into(),
            },
        );
        if self.notices.row_count() > MAX_NOTICES {
            self.notices.remove(MAX_NOTICES);
        }
        self.unread += 1;
        self.ui.global::<App>().set_unread(self.unread);
    }

    fn event(&mut self, event: EngineEvent) {
        self.told = self.show_overlay(&event);
        self.test_event(&event);
        self.handle(event);
        self.told = false;
    }

    fn handle(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::OverlayAsked => self.toggle_panel(),
            EngineEvent::SaveStarted { length, .. } => {
                self.signal_sound(Sound::Saved);
                let time = text::duration(length.as_millis() as u64);
                self.promise(&tr!("Clip saved, {time}", time = time));
            }
            // The player heard about it when the key went down; only the window learns more.
            EngineEvent::ClipSaved { clip: c, short } => {
                let text = if short {
                    tr!(
                        "Clip saved: {title}. It has only {time}, because there was nothing earlier to save.",
                        title = c.title,
                        time = text::length((c.duration_ms / 1000) as u32)
                    )
                } else {
                    tr!("Clip saved: {title}", title = c.title)
                };
                self.keep_promise(&text, &c);
                self.notice("ok", &text, &c.id);
            }
            EngineEvent::ClipImported(c) => {
                let text = tr!("Imported: {title}", title = c.title);
                self.toast("ok", &text, None);
                if !self.hidden && self.place() == Place::new("editor", "") {
                    self.status.clips.insert(0, c.clone());
                    self.go(Place::new("editor", &c.id));
                }
            }
            EngineEvent::ClipsImported(n) => {
                let text = tr!("Imported: {title}", title = text::clips_label(n));
                self.toast("ok", &text, None);
            }
            EngineEvent::ClipsExported(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.toast("ok", &tr!("Exported: {name}", name = name), None);
            }
            EngineEvent::CopySaved(c) => {
                let text = tr!("New clip saved: {title}", title = c.title);
                self.toast("ok", &text, None);
                self.notice("ok", &text, &c.id);
            }
            EngineEvent::Overwritten { ids, clips } => self.overwritten(&ids, &clips),
            EngineEvent::OverwriteFailed { ids, why } => self.not_overwritten(&ids, why.as_deref()),
            EngineEvent::FileReady {
                clip_id,
                path,
                megabytes,
            } => {
                let what = Copied::of(self.card(&clip_id).as_ref(), &clip_id);
                self.copied(&[path], what, Some(megabytes));
            }
            EngineEvent::DragPreparing => self.drag_takes_time(),
            EngineEvent::DragReady(files) => self.drag_ready(files),
            EngineEvent::BothReady {
                game,
                second,
                megabytes,
                ..
            } => self.copied(&[game, second], Copied::Both, Some(megabytes)),
            EngineEvent::FilmReady {
                path, megabytes, ..
            } => self.copied(&[path], Copied::Film, Some(megabytes)),
            EngineEvent::SecondMissing(why) => {
                let why = text::no_second(&why);
                let text = tr!("The second screen is not recorded: {why}. The game is.", why = why);
                self.toast("info", &text, None);
                self.notice("info", &text, "");
            }
            EngineEvent::CameraMissing(why) => {
                let why = text::no_camera(&why);
                let text = tr!("The camera is not recorded: {why}. The game is.", why = why);
                self.toast("info", &text, None);
                self.notice("info", &text, "");
            }
            EngineEvent::SecondNotSaved(m) => {
                self.signal_sound(Sound::Failed);
                let why = text::translate(&m);
                self.unsaved(tr!("The game is saved, but the second screen is not: {why}", why = why));
            }
            EngineEvent::LinkReady { clip_id, url } => {
                if self.copy_from_window(What::Text(&url))
                    || self.clipboard(&url, |c| c.set_text(&url))
                {
                    self.toast("ok", tr!("Link copied. Paste it in a chat."), None);
                    if let Some(c) = self.clip(&clip_id) {
                        self.notice("ok", &tr!("Link ready: {title}", title = c.title), &clip_id);
                    }
                }
            }
            EngineEvent::GameDetected(g) => self.toast("info", &tr!("Game detected: {game}", game = g), None),
            EngineEvent::GameUnsure(program) => {
                self.ask_about(&program);
                self.show_questions();
            }
            EngineEvent::SaveUndone => {
                if let Some(id) = self.promised.pop_front().flatten() {
                    self.dismiss(id);
                }
            }
            EngineEvent::SaveBusy => self.toast(
                "info",
                tr!("This clip is already being saved."),
                None,
            ),
            EngineEvent::SaveFailed(m) => {
                self.signal_sound(Sound::Failed);
                let text = tr!("Clip not saved: {why}", why = text::translate(&m));
                if m.starts_with("nothing to save") {
                    self.problem(&text);
                } else {
                    self.unsaved(text);
                }
            }
            EngineEvent::Trashed(clips) => {
                let text = match &clips[..] {
                    [c] if c.kind == ClipKind::Screenshot => {
                        tr!("Screenshot moved to the trash.").into()
                    },
                    [_] => tr!("Clip moved to the trash.").into(),
                    many => tr!("Moved to the trash: {items}.", items = text::items_label(many)),
                };
                self.toast("info", &text, None);
            }
            EngineEvent::CaptureFailed(m) => self.problem(&tr!("Recording stopped: {why}", why = text::translate(&m))),
            EngineEvent::ScreenshotSaved(c) => {
                self.signal_sound(Sound::Saved);
                let text = tr!("Screenshot saved: {title}", title = c.title);
                self.toast("ok", &text, Some(&c));
                self.notice("ok", &text, &c.id);
            }
            EngineEvent::ScreenshotFailed(m) => {
                self.signal_sound(Sound::Failed);
                self.problem(&tr!("Screenshot not saved: {why}", why = text::translate(&m)));
            }
            EngineEvent::ScreenSeen(seen) => self.screen_seen(seen),
            EngineEvent::RecordingStarted => {
                self.toast("info", tr!("Long recording started."), None);
            }
            EngineEvent::MarkAdded { seconds } => {
                let text = tr!("Marker added: {time}.", time = text::minutes(seconds));
                self.toast("ok", &text, None);
            }
            EngineEvent::NothingToMark => {
                self.toast(
                    "info",
                    tr!("Markers work in a long recording. There is none now."),
                    None,
                );
            }
            EngineEvent::RecordingStopped(StopReason::GameEnded) => {
                self.toast("info", tr!("The recording ended, because the game was closed."), None);
            }
            EngineEvent::RecordingStopped(StopReason::LowSpace) => {
                self.problem(tr!("The recording ended, because the disk is running out of space."));
            }
            EngineEvent::RecordingStopped(StopReason::CaptureLost) => {
                self.problem(tr!("The recording ended, because the picture did not come back for a minute."));
            }
            EngineEvent::RecordingSaved(c) => {
                self.signal_sound(Sound::Saved);
                let text = tr!("Recording saved: {title}", title = c.title);
                self.toast("ok", &text, Some(&c));
                self.notice("ok", &text, &c.id);
            }
            EngineEvent::RecordingRecovered(c) => {
                let text = tr!("Interrupted recording recovered: {title}", title = c.title);
                self.toast("ok", &text, Some(&c));
                self.notice("ok", &text, &c.id);
            }
            EngineEvent::RecordingFailed(m) => {
                self.signal_sound(Sound::Failed);
                self.problem(&tr!("Long recording: {why}", why = text::translate(&m)));
            }
            EngineEvent::LowSpace(free) => self.problem(&tr!("The disk with the clips has {free} left. New clips may not be saved.", 
                free = text::human_size(free)
            )),
            EngineEvent::OverLimit { used, limit } => self.problem(&tr!("Clips take {used} and the limit is {limit}. Delete some or change the limit in the settings.", 
                used = text::human_size(used),
                limit = text::human_size(limit)
            )),
            EngineEvent::CleanedUp { trashed, purged } => {
                let text = text::cleaned(trashed, purged);
                self.toast("ok", &text, None);
                self.notice("ok", &text, "");
            }
            EngineEvent::Warning(m) => self.problem(&text::translate(&m)),
            EngineEvent::LiveAsked
            | EngineEvent::LiveStarted
            | EngineEvent::LiveStopped(_)
            | EngineEvent::LiveFailed(_)
            | EngineEvent::LiveLost(..)
            | EngineEvent::LiveBack(_) => self.live_event(event),
            EngineEvent::VoiceReady
            | EngineEvent::VoiceLevel(_)
            | EngineEvent::VoiceHeard(_)
            | EngineEvent::VoiceFailed(_) => self.voice_event(event),
            _ => {}
        }
    }

    fn signal_sound(&self, sound: Sound) {
        let ui = &self.settings.ui;
        if ui.save_sound {
            sound::play(sound, ui.save_sound_volume);
        }
    }

    fn problem(&mut self, text: &str) {
        if let Some(id) = self.push_toast("error", text, None, true) {
            slint::Timer::single_shot(TOAST_TIME, move || with(|g| g.dismiss(id)));
        }
        self.notice("error", text, "");
    }

    /// The engine keeps the clip for some time, so it can be written again.
    fn unsaved(&mut self, text: String) {
        self.push_toast("error", &text, None, true);
        self.notice("error", &text, "");
        self.offer_retry(text);
    }

    /// Without a window the offer waits until it is shown.
    fn offer_retry(&mut self, text: String) {
        if self.hidden {
            self.unsaved = Some(text);
            return;
        }
        if let Some(i) = self.toasts.iter().position(|t| t.text == text)
            && let Some(mut toast) = self.toasts.row_data(i)
        {
            toast.retry = true;
            self.toasts.set_row_data(i, toast);
        }
    }

    /// The clipboard object stays alive: on Linux it serves the copied data.
    /// Trials must not take the clipboard from the person at the computer: with
    /// `MEDALCRAFT_TEST_CLIPBOARD` they write `what` to that file instead.
    fn put_on_clipboard(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut arboard::Clipboard) -> Result<(), arboard::Error>,
    ) -> Result<(), String> {
        if let Some(file) = std::env::var_os("MEDALCRAFT_TEST_CLIPBOARD") {
            return std::fs::write(file, what).map_err(|e| e.to_string());
        }
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        match &mut self.clipboard {
            Some(c) => f(c).map_err(|e| e.to_string()),
            None => Err(tr!("the clipboard is unavailable").into()),
        }
    }

    /// Tells the user when it does not work.
    fn clipboard(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut arboard::Clipboard) -> Result<(), arboard::Error>,
    ) -> bool {
        let result = self.put_on_clipboard(what, f);
        if let Err(e) = &result {
            self.toast("error", &tr!("Not copied: {why}", why = e), None);
        }
        result.is_ok()
    }

    // ---- actions ----------------------------------------------------------------------

    fn patch(&self, id: &str, patch: ClipPatch) {
        self.send(Command::PatchClips {
            ids: vec![id.into()],
            patch,
        });
    }

    fn act(&mut self, action: &str, id: &str) {
        let clip = self.clip(id);
        if clip.is_some() {
            tracing::debug!(action, clip = %label::clip(id), "action");
        } else {
            tracing::debug!(action, "action");
        }
        // What concerns the clip as a whole goes by its card, also when the second picture
        // is on the screen.
        let card = self.card(id);
        let whole = card.as_ref().map_or(id, |c| c.id.as_str()).to_owned();
        match action {
            "open" if clip.is_some() => self.go(Place::new("clip", id)),
            "edit"
                if clip
                    .as_ref()
                    .is_some_and(|c| c.kind != ClipKind::Screenshot) =>
            {
                self.go(Place::new("editor", id))
            }
            "primary" => self.share(id),
            "copy-viewed" => self.share_file(id),
            "show-game" => self.show_screen(false),
            "show-second" => self.show_screen(true),
            "copy-both" => {
                if card.is_some() {
                    self.copy(Copy::Both(whole));
                }
            }
            "copy-game" => self.copy(Copy::One(whole)),
            "copy-second" => {
                if let Some(second) = card.and_then(|c| c.second) {
                    self.copy(Copy::One(second.id));
                }
            }
            "film" => {
                if let Some(card) = card {
                    let layout = self.settings.second.film.layout;
                    self.copy(Copy::Film(card.id, layout));
                }
            }
            "fit" => {
                let viewed = ["clip", "editor"].contains(&self.place().view.as_str());
                if let Some(card) = card {
                    self.copy_once(pair::copy(&card, id, viewed));
                }
            }
            "keep-size" => self.send(Command::KeepSize(whole)),
            "frame" => self.save_frame(),
            "gif" => self.ask_about_gif(),
            "trim-subject" => {
                self.ui.global::<App>().set_dialog(SharedString::default());
                if let Some(id) = self.copying.long.take() {
                    self.go(Place::new("editor", &id));
                }
            }
            "cancel" => self.send(Command::CancelTransfer(id.into())),
            "select" => {
                if !self.selected.remove(id) {
                    self.selected.insert(id.into());
                }
                self.refresh_library();
            }
            "favorite" => {
                if let Some(c) = clip {
                    self.patch(&whole, ClipPatch::Favorite(!c.favorite));
                }
            }
            "trash" => {
                self.trash(vec![whole]);
            }
            "restore" => self.send(Command::RestoreClips(vec![whole])),
            "retry" => self.send(Command::RetryClip),
            "reveal" => {
                if let Some(c) = clip {
                    reveal_path(&c.path);
                }
            }
            "external" => {
                if let Some(c) = clip {
                    open_path(&c.path);
                }
            }
            "newer" | "older" => {
                let i = self.shown.iter().position(|c| c.id == whole);
                let next = i.and_then(|i| {
                    if action == "newer" {
                        i.checked_sub(1)
                    } else {
                        Some(i + 1)
                    }
                });
                if let Some(c) = next.and_then(|i| self.shown.get(i)) {
                    // Browsing does not fill the history.
                    let place = Place::new("clip", &c.id);
                    self.leave();
                    self.history.truncate(self.at + 1);
                    self.history[self.at] = place;
                    self.enter();
                }
            }
            "rename" => {
                if let Some(c) = card {
                    self.dialog("rename", vec![whole], &c.title, "");
                }
            }
            "albums" => self.album_dialog(vec![whole]),
            "export" => {
                if let Some(c) = card {
                    export_dialog(vec![whole], c.title);
                }
            }
            "save-sound" => {
                if let Some(c) = clip {
                    outside::sound_dialog(c.id, card.map_or(c.title, |card| card.title));
                }
            }
            "share-window" => self.ask_to_share(id),
            "new-album" => {
                let subject = if self.ui.global::<App>().get_dialog() == "albums" {
                    self.subject.clone()
                } else {
                    Vec::new()
                };
                self.dialog("new-album", subject, "", "");
            }
            "delete-album" => {
                if let Some(name) = self.query.album().map(str::to_owned) {
                    let text = tr!(
                        "The album “{name}” disappears, but its clips stay.",
                        name = name
                    );
                    self.dialog("delete-album", vec![name], "", &text);
                }
            }
            "purge" => {
                if let Some(c) = card {
                    let text = tr!(
                        "“{title}” will be deleted from the disk. This cannot be undone.",
                        title = c.title
                    );
                    self.dialog("purge", vec![whole], "", &text);
                }
            }
            "quit" => self.quit(),
            "empty-trash" => {
                let text = tr!(
                    "Deleted from the disk: {items}. This cannot be undone.",
                    items = text::items_label(&self.status.trash)
                );
                self.dialog("empty-trash", Vec::new(), "", &text);
            }
            _ => tracing::debug!(action, "nothing to do"),
        }
    }

    /// The main button of a card.
    fn share(&mut self, id: &str) {
        let Some(card) = self.card(id) else { return };
        let link = (ONLINE && card.link.is_some()) || self.cloud_ready();
        match pair::copy(&card, id, false) {
            // A link leads to one file.
            Copy::Both(id) if link => self.share_file(&id),
            Copy::One(id) => self.share_file(&id),
            both => self.copy(both),
        }
    }

    /// One file: a picture, a link or the clip that is on the screen.
    fn share_file(&mut self, id: &str) {
        let Some(c) = self.clip(id) else { return };
        if c.kind == ClipKind::Screenshot {
            Self::copy_picture(c.path);
            return;
        }
        if (ONLINE && c.link.is_some()) || self.cloud_ready() {
            if c.link.is_none() {
                self.toast(
                    "info",
                    tr!("Preparing the link. It is copied by itself."),
                    None,
                );
            }
            self.send(Command::ShareClip(id.into()));
        } else {
            self.copy(Copy::One(c.id));
        }
    }

    fn trash(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        if self.place().view == "clip"
            && self
                .card(&self.place().clip)
                .is_some_and(|c| c.id == ids[0])
        {
            // Windows does not move a file that a decoder still reads.
            self.viewer.close();
        }
        self.send(Command::TrashClips(ids));
        self.selected.clear();
    }

    fn bulk(&mut self, action: &str) {
        let ids: Vec<String> = self
            .shown
            .iter()
            .map(|c| c.id.clone())
            .filter(|id| self.selected.contains(id))
            .collect();
        tracing::debug!(action, clips = ids.len(), "action for many");
        match action {
            "trash" => self.trash(ids),
            "favorite" => {
                let patch = ClipPatch::Favorite(true);
                self.send(Command::PatchClips { ids, patch });
                self.selected.clear();
            }
            "albums" => return self.album_dialog(ids),
            "export" => {
                export_dialog(ids, "MedalCraft".into());
                self.selected.clear();
            }
            _ => self.selected.clear(),
        }
        self.refresh_library();
    }

    fn dialog(&mut self, kind: &str, subject: Vec<String>, value: &str, text: &str) {
        self.subject = subject;
        self.viewer.pause();
        self.show_position();
        let app = self.ui.global::<App>();
        app.set_dialog_text(value.into());
        app.set_dialog_subject(text.into());
        // Close first so that the new dialog takes the focus.
        app.set_dialog(SharedString::default());
        let (weak, kind) = (self.ui.as_weak(), SharedString::from(kind));
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<App>().set_dialog(kind);
            }
        });
    }

    fn album_dialog(&mut self, ids: Vec<String>) {
        let text = match ids.as_slice() {
            [] => return,
            [id] => self.clip(id).map(|c| c.title).unwrap_or_default(),
            _ => text::items_label(self.picked(&ids)),
        };
        self.dialog("albums", ids, "", &text);
        self.show_album_choices();
    }

    fn show_album_choices(&self) {
        let clips: Vec<ClipRecord> = self.subject.iter().filter_map(|id| self.clip(id)).collect();
        self.ui.global::<App>().set_dialog_albums(model(
            self.status
                .albums
                .iter()
                .map(|name| CheckItem {
                    name: name.into(),
                    on: !clips.is_empty() && clips.iter().all(|c| c.albums.contains(name)),
                })
                .collect(),
        ));
    }

    fn toggle_album(&mut self, name: &str) {
        let choices = self.ui.global::<App>().get_dialog_albums();
        let Some((i, mut choice)) = choices.iter().enumerate().find(|(_, a)| a.name == name) else {
            return;
        };
        choice.on = !choice.on;
        self.send(Command::PatchClips {
            ids: self.subject.clone(),
            patch: ClipPatch::Album {
                name: name.into(),
                member: choice.on,
            },
        });
        choices.set_row_data(i, choice);
    }

    fn accept_dialog(&mut self) {
        let app = self.ui.global::<App>();
        let kind = app.get_dialog();
        let value = app.get_dialog_text().trim().to_owned();
        app.set_dialog(SharedString::default());
        tracing::debug!(dialog = %kind, "accepted");
        let subject = std::mem::take(&mut self.subject);
        match kind.as_str() {
            "rename" if !value.is_empty() => {
                if let Some(id) = subject.into_iter().next() {
                    self.send(Command::RenameClip { id, title: value });
                }
            }
            "new-album" if !value.is_empty() => {
                self.send(Command::CreateAlbum(value.clone()));
                if !subject.is_empty() {
                    self.send(Command::PatchClips {
                        ids: subject,
                        patch: ClipPatch::Album {
                            name: value.clone(),
                            member: true,
                        },
                    });
                    self.toast("ok", &tr!("Added to the album: {name}", name = value), None);
                }
                self.selected.clear();
            }
            "albums" => {
                self.selected.clear();
                self.refresh_library();
            }
            "delete-album" => {
                for name in subject {
                    self.send(Command::DeleteAlbum(name));
                }
            }
            "purge" => {
                for id in subject {
                    self.send(Command::PurgeClip(id));
                }
            }
            "empty-trash" => self.send(Command::EmptyTrash),
            "cleanup" => self.save_form(true),
            "delete-account" => self.delete_account(),
            "remove-friend" | "block" => {
                let change = match kind.as_str() {
                    "block" => RelationChange::Block,
                    _ => RelationChange::Remove,
                };
                if let Some(id) = subject.first() {
                    self.change_friend(change, id);
                }
            }
            "rename-skin" => {
                if let Some(old) = subject.first() {
                    self.rename_skin(old, &value);
                }
            }
            "delete-skin" => {
                if let Some(name) = subject.first() {
                    self.delete_skin(name);
                }
            }
            "tray" => self.close_to_tray(),
            "copy-sound" => self.save_copy(),
            "gif" => {
                if let Some(id) = subject.into_iter().next() {
                    self.copy_gif(id);
                }
            }
            "fit" => self.accept_size(),
            "go-live" => self.go_live(),
            "quit-live" => self.quit_now(),
            "overwrite" => {
                if app.get_dialog_mute() {
                    self.save_ui(|ui| ui.confirm_overwrite = false);
                }
                if subject.first() == self.editing_id().as_ref() {
                    self.overwrite();
                }
            }
            _ => {}
        }
    }

    fn pick(&mut self, filter: &str, value: &str) {
        let some = (!value.is_empty()).then(|| value.to_owned());
        tracing::debug!(filter, on = some.is_some(), "library filter");
        match filter {
            "game" => self.query.game = some,
            "date" => self.query.days = value.parse().ok(),
            "status" => self.query.status = some,
            _ => {
                self.query.sort = match value {
                    "oldest" => Sort::Oldest,
                    "longest" => Sort::Longest,
                    "largest" => Sort::Largest,
                    "name" => Sort::Name,
                    _ => Sort::Newest,
                }
            }
        }
        self.refresh_library();
    }

    fn search(&mut self, text: &str) {
        self.query.text = text.into();
        self.refresh_library();
        if !text.is_empty() && self.place().view != "library" {
            // Searching keeps the text field focused.
            self.leave();
            self.history.truncate(self.at + 1);
            self.history.push(Place::new("library", ""));
            self.at += 1;
            let app = self.ui.global::<App>();
            app.set_can_back(true);
            app.set_can_forward(false);
            self.ui.global::<Edit>().set_open(false);
            app.set_view("library".into());
            self.show_look();
        }
    }

    // ---- window -----------------------------------------------------------------------

    /// Keeps the window as the application wants it. A size event that arrives before a
    /// change is applied brings the old state back, so this also runs from the ticker.
    fn keep_full_screen(&mut self) {
        let wanted = self.ui.global::<App>().get_fullscreen();
        if self.ui.window().is_fullscreen() != wanted {
            tracing::debug!(wanted, "full screen");
            self.ui.window().set_fullscreen(wanted);
        }
    }

    fn watch_window(&mut self) {
        self.keep_full_screen();
        let window = self.ui.window();
        let (size, at) = (window.size(), window.position());
        tray::sharpen_icon(window, self.logo.emblem());
        // It has to hear about the press that begins a drag.
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        if self.window_look.is_none() {
            self.window_clipboard();
        }
        let window = self.ui.window();
        // The width and the height are told one after the other.
        let look = (size, at, window.is_fullscreen(), window.is_maximized());
        if self.window_look.replace(look) == Some(look) {
            return;
        }
        tracing::debug!(
            width = size.width,
            height = size.height,
            x = at.x,
            y = at.y,
            scale = window.scale_factor(),
            full_screen = window.is_fullscreen(),
            wanted = self.ui.global::<App>().get_fullscreen(),
            maximized = window.is_maximized(),
            "window changed"
        );
    }

    // ---- clip grid --------------------------------------------------------------------

    fn find_card(&self, id: &str) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find_map(|(row, cells)| {
            let items = cells.items.borrow();
            Some((row, items.iter().position(|(c, _)| c.id == id)?))
        })
    }

    /// Scroll to a card and give it the focus.
    fn focus_card(&self, (row, column): (usize, usize)) {
        let Some(id) = self
            .rows
            .get(row)
            .and_then(|r| Some(r.items.borrow().get(column)?.0.id.clone()))
        else {
            return;
        };
        let lib = self.ui.global::<Lib>();
        let heads = self.headed.iter().take(row).filter(|h| **h).count();
        lib.set_wanted_row(row as i32);
        lib.set_wanted_heads(heads as i32);
        lib.set_wanted(id);
    }

    /// After a new list is laid out: the old cards would take the focus with them.
    fn focus_card_soon(at: (usize, usize)) {
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            with(|g| g.focus_card(at));
        });
    }

    /// From another control the keys first return to the last card.
    fn walk(&self, step: shelf::Step) {
        let lib = self.ui.global::<Lib>();
        let at = self.find_card(&lib.get_cursor());
        let lengths: Vec<usize> = self.rows.iter().map(|r| r.row_count()).collect();
        let to = match at {
            Some(at) if !lib.get_focused().is_empty() => shelf::step(&lengths, at, step),
            Some(at) => Some(at),
            None => Some((0, 0)),
        };
        if let Some(to) = to {
            self.focus_card(to);
        }
    }

    // ---- keyboard ---------------------------------------------------------------------

    fn key(&mut self, text: &str, ctrl: bool, shift: bool) -> bool {
        let is = |k: Key| SharedString::from(k) == text;
        let place = self.place();
        let editing = self.editing.is_some();
        let opened = place.view == "clip";
        let picture = opened && self.is_picture(&place.clip);
        let watching = editing || opened;
        if is(Key::F12) && ctrl && shift {
            self.default_look();
            return true;
        }
        let app = self.ui.global::<App>();
        if place.view == "welcome" {
            return false;
        }
        if ctrl {
            match text.to_lowercase().as_str() {
                "f" => self.ui.invoke_focus_search(),
                "z" if editing && !shift => self.travel_edits(-1),
                "y" | "z" if editing => self.travel_edits(1),
                "s" if editing => self.save_chosen(),
                // The picture that is on the screen; a card means both.
                "c" if editing => self.finish_edit("share"),
                "c" if opened => self.share_file(&place.clip),
                "c" if place.view == "library" && self.query.section != "trash" => {
                    let focused = self.ui.global::<Lib>().get_focused();
                    if focused.is_empty() {
                        return false;
                    }
                    self.share(&focused);
                }
                "a" if place.view == "library" && self.query.section != "trash" => {
                    self.selected = self.shown.iter().map(|c| c.id.clone()).collect();
                    self.refresh_library();
                }
                _ => return false,
            }
            return true;
        }
        if is(Key::Escape) {
            if app.get_fullscreen() {
                app.set_fullscreen(false);
            } else if !self.selected.is_empty() {
                self.selected.clear();
                self.refresh_library();
            } else if watching {
                self.travel(-1);
            } else {
                return false;
            }
            return true;
        }
        if is(Key::F2) {
            let id = match place.view.as_str() {
                "clip" => Some(place.clip.clone()),
                "library" if self.query.section != "trash" => {
                    shelf::one_clip(&self.ui.global::<Lib>().get_focused(), &self.selected)
                }
                _ => None,
            };
            if let Some(id) = &id {
                self.act("rename", id);
            }
            return id.is_some();
        }
        if is(Key::Delete) {
            match place.view.as_str() {
                "library" => self.bulk("trash"),
                "clip" => self.act("trash", &place.clip),
                "editor" => self.remove_selected(),
                _ => return false,
            }
            return true;
        }
        if place.view == "library" {
            use shelf::Step;
            let steps = [
                (Key::LeftArrow, Step::Left),
                (Key::RightArrow, Step::Right),
                (Key::UpArrow, Step::Up),
                (Key::DownArrow, Step::Down),
                (Key::PageUp, Step::PageUp),
                (Key::PageDown, Step::PageDown),
                (Key::Home, Step::First),
                (Key::End, Step::Last),
            ];
            if let Some((_, step)) = steps.into_iter().find(|(k, _)| is(*k)) {
                self.walk(step);
                return true;
            }
            let focused = self.ui.global::<Lib>().get_focused();
            if is(Key::Space) && !focused.is_empty() && self.query.section != "trash" {
                self.act("select", &focused);
                if let Some(at) = self.find_card(&focused) {
                    self.focus_card(at); // not under the bar of the selection
                }
                return true;
            }
        }
        if !watching {
            return false;
        }
        let lower = text.to_lowercase();
        if picture && lower != "f" {
            return false;
        }
        if is(Key::Space) || lower == "k" {
            self.viewer.toggle();
        } else if is(Key::LeftArrow) || is(Key::RightArrow) {
            let sign = if is(Key::LeftArrow) { -1 } else { 1 };
            if shift {
                let to = self.viewer.position + f64::from(sign);
                self.viewer.seek(to);
            } else {
                self.viewer.step(sign);
            }
        } else {
            match lower.as_str() {
                "m" => {
                    let p = self.ui.global::<crate::gui::Player>();
                    p.set_muted(!p.get_muted());
                    self.set_volume();
                }
                "f" if !editing => app.set_fullscreen(!app.get_fullscreen()),
                "e" if !editing => self.act("edit", &place.clip),
                "v" => {
                    let second = self.ui.global::<crate::gui::Player>().get_screen() == 1;
                    self.show_screen(!second);
                }
                "s" if editing && !shift => self.split(),
                "s" => self.save_frame(),
                "g" => self.ask_about_gif(),
                "b" => self.toggle_mark(),
                "n" => return self.jump_to_mark(1),
                "p" => return self.jump_to_mark(-1),
                "i" if editing => self.mark(true),
                "o" if editing => self.mark(false),
                _ => return false,
            }
        }
        self.show_position();
        true
    }
}

/// Pixels can go to another thread, an image cannot.
fn decode(path: &Path) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    Image::load_from_path(path).ok()?.to_rgba8()
}

/// For other programs, which do not know our pixels.
fn png(picture: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Option<Vec<u8>> {
    let (w, h) = (picture.width(), picture.height());
    let picture = image::RgbaImage::from_raw(w, h, picture.as_bytes().to_vec())?;
    let mut data = std::io::Cursor::new(Vec::new());
    let result = picture.write_to(&mut data, image::ImageFormat::Png);
    result.ok().map(|()| data.into_inner())
}

fn open_path(path: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        tracing::warn!(error = %e, "cannot open a file or a folder");
    }
}

/// Show a file selected in the file manager.
fn reveal_path(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer does not understand the usual quoting of the whole argument.
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    if let Some(parent) = path.parent() {
        open_path(parent);
    }
}

fn import_dialog() {
    let task = async {
        let files = rfd::AsyncFileDialog::new()
            .set_title(tr!("Import a video"))
            .add_filter(
                tr!("Videos and exported clips"),
                &["mp4", "mkv", "webm", "mov", ARCHIVE],
            )
            .pick_files()
            .await;
        with(|g| {
            if let Some(files) = files {
                let paths = files.iter().map(|f| f.path().to_path_buf()).collect();
                g.send(Command::ImportClips(paths));
                g.toast("info", tr!("Importing the video."), None);
            }
        });
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

/// One file with everything about these clips.
fn export_dialog(ids: Vec<String>, name: String) {
    let command = |path| Command::ExportClips { ids, path };
    save_as(
        tr!("Export"),
        (tr!("Exported clips"), ARCHIVE),
        &name,
        command,
    );
}

/// Asks for a place for a new file of this kind: its name for people and its extension.
fn save_as(
    title: &str,
    (kind, extension): (&str, &'static str),
    name: &str,
    command: impl FnOnce(PathBuf) -> Command + 'static,
) {
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter(kind, &[extension])
        .set_file_name(format!("{name}.{extension}"));
    let task = async move {
        let file = dialog.save_file().await;
        with(|g| {
            if let Some(file) = file {
                let mut path = file.path().to_path_buf();
                if !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(extension))
                {
                    path.add_extension(extension);
                }
                g.send(command(path));
            }
        });
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

fn connect(ui: &MainWindow) {
    ui.on_window_changed(|| with(Gui::watch_window));
    let app = ui.global::<App>();
    app.on_go(|v| with(|g| g.go(Place::new(&v, ""))));
    app.on_back(|| with(|g| g.travel(-1)));
    app.on_forward(|| with(|g| g.travel(1)));
    app.on_act(|action, id| with(|g| g.act(&action, &id)));
    app.on_save_clip(|| with(|g| g.send(Command::SaveClip { seconds: None })));
    app.on_toggle_capture(|| with(Gui::toggle_capture));
    app.on_not_a_game(|| with(Gui::not_a_game));
    app.on_answer(|answer, file| with(|g| g.answer_question(&answer, &file)));
    app.on_toggle_recording(|| with(Gui::toggle_recording));
    app.on_take_screenshot(|| with(|g| g.send(Command::TakeScreenshot)));
    app.on_dismiss(|id| with(|g| g.dismiss(id)));
    app.on_notices_seen(|| {
        with(|g| {
            g.unread = 0;
            g.ui.global::<App>().set_unread(0);
        });
    });
    app.on_dialog_accept(|| with(Gui::accept_dialog));
    app.on_toggle_album(|name| with(|g| g.toggle_album(&name)));
    app.on_import(import_dialog);
    app.on_release_focus(|| with(|g| g.ui.invoke_take_focus()));
    app.on_open_folder(|| {
        with(|g| {
            let dir = settings_io::clip_directory(&g.status.settings);
            // A disk that is asleep or gone takes seconds to answer.
            std::thread::spawn(move || match std::fs::create_dir_all(&dir) {
                Ok(()) => open_path(&dir),
                Err(_) => post(|g| g.problem(text::no_folder())),
            });
        });
    });
    ui.on_key(|text, ctrl, shift| {
        let mut used = false;
        with(|g| used = g.key(&text, ctrl, shift));
        used
    });

    let lib = ui.global::<Lib>();
    lib.on_search(|t| with(|g| g.search(&t)));
    lib.on_open_section(|s| {
        with(|g| {
            g.query.section = s.to_string();
            g.selected.clear();
            g.refresh_library();
        });
    });
    lib.on_pick(|f, v| with(|g| g.pick(&f, &v)));
    lib.on_clear_filters(|| {
        with(|g| {
            g.query.clear();
            g.ui.global::<Lib>().set_query(SharedString::default());
            g.refresh_library();
        });
    });
    lib.on_set_columns(|n| {
        // Called while the layout is computed: change the model afterwards.
        slint::Timer::single_shot(Duration::ZERO, move || {
            with(|g| {
                let n = usize::try_from(n).unwrap_or(1).max(1);
                if g.columns != n {
                    g.columns = n;
                    g.refresh_library();
                }
            });
        });
    });
    lib.on_enter_grid(|| {
        with(|g| {
            if g.place().view == "library" {
                g.ui.global::<Lib>().set_cursor(SharedString::default());
                g.walk(shelf::Step::First);
            }
        });
    });
    lib.on_bulk(|a| with(|g| g.bulk(&a)));

    let player = ui.global::<crate::gui::Player>();
    player.on_clock(|s| text::clock(s).into());
    player.on_toggle(|| {
        with(|g| {
            g.viewer.toggle();
            g.show_position();
        });
    });
    player.on_seek(|t| with(|g| g.seek(f64::from(t))));
    player.on_step(|n| {
        with(|g| {
            g.viewer.step(n);
            g.show_position();
        });
    });
    player.on_volume_changed(|| with(|g| g.set_volume()));
    player.on_viewport(|w, h| {
        slint::Timer::single_shot(Duration::ZERO, move || {
            with(|g| {
                let size = |v: i32| u32::try_from(v).unwrap_or(0);
                g.viewer.set_viewport((size(w), size(h)));
                g.show_position();
            });
        });
    });

    let demo = ui.global::<Demo>();
    demo.on_refilter(|| with(|g| g.community.show(&g.ui)));
    demo.on_act(|action, title| {
        with(|g| match action.as_str() {
            "open" => {
                g.community.open(&g.ui, &title);
                g.go(Place::new("post", ""));
            }
            "like" => g.community.like(&g.ui, &title),
            _ => g.community.save(&g.ui, &title),
        });
    });
    demo.on_comment(|t| with(|g| g.community.comment(&g.ui, &t)));

    editor::connect(ui);
    lanes::connect(ui);
    drag::connect(ui);
    fit::connect(ui);
    gif::connect(ui);
    marks::connect(ui);
    second::connect(ui);
    layers::connect(ui);
    screen::connect(ui);
    settings::connect(ui);
    voice::connect(ui);
    live::connect(ui);
    events::connect(ui);
    look::connect(ui);
    account::connect(ui);
    friends::connect(ui);
    welcome::connect(ui);
    report::connect(ui);
    news::connect(ui);
    tray::connect(ui);
}

/// A later start shows the window of this one, or asks for what a hotkey does.
fn listen(instance: &mut instance::Instance) {
    instance.listen(|request| {
        let (done, shown) = std::sync::mpsc::channel();
        if let Request::Press(action) = request {
            let _ = slint::invoke_from_event_loop(move || {
                with(|g| {
                    if g.engine.is_some() {
                        g.send(Command::Press(action));
                        let _ = done.send(());
                    }
                });
            });
            return shown.recv_timeout(Duration::from_secs(5)).is_ok();
        }
        let _ = slint::invoke_from_event_loop(move || {
            if broken::show_again() {
                let _ = done.send(());
                return;
            }
            with(|g| {
                g.show_window();
                let _ = done.send(());
            });
        });
        shown.recv_timeout(Duration::from_secs(10)).is_ok()
    });
}

/// Longer than the engine waits for clips being saved.
const CLOSING_PATIENCE: Duration = Duration::from_secs(330);

/// Exit code for the installer: 0 when nothing ran, 10 when something was ended.
pub fn close_others() -> Result<i32, Box<dyn std::error::Error>> {
    match closing::close_others(CLOSING_PATIENCE)? {
        Closed::NothingRan => Ok(0),
        Closed::Ended => Ok(10),
        Closed::StillRuns => Err("MedalCraft is still running".into()),
    }
}

/// The installer replaces the file only after the normal end of the application.
fn quit_for_installer() {
    tracing::info!("asked to end");
    #[cfg(feature = "updates")]
    updates::replaced();
    // The event loop may not exist yet.
    while slint::invoke_from_event_loop(|| {
        let _ = slint::quit_event_loop();
    })
    .is_err()
    {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Wayland takes the icon of a window from the desktop file of this name. Only after the
/// first window is made.
fn name_windows() -> Result<(), slint::PlatformError> {
    #[cfg(target_os = "linux")]
    slint::set_xdg_app_id("io.github.aveldev.MedalCraft")?;
    Ok(())
}

pub fn run(options: crate::Options) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = options
        .config
        .unwrap_or_else(settings_io::default_config_path);
    let profile = settings_io::profile(&config_path);
    let autostart = Autostart::new(profile.as_deref().map(|p| (p, config_path.as_path())));
    if options.remove_autostart {
        return Ok(autostart.map_or(Ok(()), |a| a.set(false))?);
    }
    let key = profile.unwrap_or_else(|| "main".into());
    if options.remove_data {
        return match instance::start_quietly(&key) {
            Start::First(_lock) => {
                #[cfg(all(target_os = "linux", feature = "linux-native"))]
                {
                    medalcraft_platform::linux::menu::remove()?;
                    if let Some(a) = autostart.filter(Autostart::enabled) {
                        a.set(false)?;
                    }
                }
                Ok(medalcraft_runtime::forget(&config_path)?)
            }
            _ => Err("MedalCraft is running".into()),
        };
    }
    if let Some(action) = options.press {
        return match instance::press(&key, action)? {
            Pressed::Done => Ok(()),
            Pressed::NotRunning => Err("MedalCraft is not running".into()),
            Pressed::NoAnswer => Err("MedalCraft did not carry out the command".into()),
        };
    }
    let start = if options.background {
        instance::start_quietly(&key)
    } else {
        instance::start(&key)
    };
    let mut instance = match start {
        Start::First(i) => i,
        Start::Shown => return Ok(()),
        Start::NoAnswer if options.background => return Ok(()),
        Start::NoAnswer => return Err("MedalCraft is already running but does not answer".into()),
    };
    // Only the copy that stays writes to the folder.
    let ended = medalcraft_logs::open(&settings_io::logs_path(&config_path));
    let own_settings = key != "main";
    tracing::info!(own_settings, background = options.background, "started");
    vitals::watch();
    if own_settings {
        vitals::crash_for_tests();
    }
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    medalcraft_platform::linux::menu::add();
    closing::listen(quit_for_installer);
    // Also in the background: otherwise nobody would know that nothing is recorded.
    let mut listening = false;
    let mut background = options.background;
    let (mut settings, old_file) = match settings_io::load(&config_path) {
        Ok(s) => (s, None),
        Err(rejected) => {
            let opened = || {
                listen(&mut instance);
                listening = true;
            };
            // Whoever answers wants to see the application.
            background = false;
            match broken::ask(&rejected, opened)? {
                Some(chosen) => chosen,
                None => return Ok(()),
            }
        }
    };
    settings.drop_retired();
    // Before anything is written to the folders.
    let newcomer = welcome::is_first_run(&config_path, &settings_io::clip_directory(&settings));
    // Saved with the first change of the settings; an update finds it there. Whoever has clips
    // but never changed a setting has used the application in English.
    if newcomer {
        settings.ui.language = lang::first().into();
    }
    let reading = news::Reading::open(settings_io::news_path(&config_path), newcomer);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("medalcraft-rt")
        .build()?;

    if options.default_look {
        settings.look.reset();
        if let Err(e) = settings_io::save(&config_path, &settings) {
            tracing::warn!(error = %e, "the default look is not saved");
        }
    }
    lang::choose(&settings.ui);
    let ui = MainWindow::new()?;
    name_windows()?;
    let app = ui.global::<App>();
    app.set_version(env!("CARGO_PKG_VERSION").into());
    app.set_engine_ready(false);
    app.set_online(ONLINE);
    app.set_community(ONLINE && settings.ui.community_preview);
    let toasts = Rc::new(VecModel::default());
    let notices = Rc::new(VecModel::default());
    app.set_toasts(ModelRc::from(Rc::clone(&toasts)));
    app.set_notices(ModelRc::from(Rc::clone(&notices)));
    connect(&ui);
    games::connect(&ui, settings_io::clip_directory(&settings));

    let viewer = Viewer::new(None, Arc::new(|s| post(move |g| g.signal(s))));
    // Slider and text changes in the editor reach the preview at this pace.
    // The full screen state is checked too.
    let ticker = slint::Timer::default();
    ticker.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(60),
        || {
            with(|g| {
                g.follow_edit();
                g.save_draft_soon();
                g.keep_full_screen();
                g.follow_autostart();
                g.follow_look();
                g.follow_levels();
            });
        },
    );
    let tray = tray::create();
    lang::show();
    let mut gui = Gui {
        community: demo::Community::new(&ui),
        account: account::Session::default(),
        friends: friends::Friends::default(),
        ui: ui.clone_strong(),
        runtime: runtime.handle().clone(),
        engine: None,
        engine_task: None,
        settings: settings.clone(),
        config_path,
        microphones: Vec::new(),
        probed: false,
        probe: None,
        reporting: report::Reporting::default(),
        crashed: ended.is_some_and(|e| e.is_crash()),
        first_run: false,
        displays: 1,
        memory: medalcraft_platform::system::memory(),
        second: second::Second::default(),
        layers: layers::State::default(),
        screen: screen::Screen::default(),
        looks: look::Looks::default(),
        listening: voice::Listening::default(),
        airing: live::Airing::default(),
        season: season::Season::default(),
        reading,
        status: EngineStatus {
            settings: settings.clone(),
            ..EngineStatus::default()
        },
        hidden: false,
        overlay: None,
        quiet: false,
        panel: panel::Panel::default(),
        new_game: false,
        told: false,
        unseen: None,
        tray,
        logo: tray::Logo::default(),
        notified: None,
        ticker,
        autostart_on: autostart.as_ref().is_some_and(Autostart::enabled),
        autostart_read: Instant::now(),
        mic_test: None,
        mic_playing: None,
        autostart,
        query: Query::default(),
        columns: 1,
        selected: HashSet::new(),
        shown: Vec::new(),
        rows: Vec::new(),
        headed: Vec::new(),
        recent: None,
        thumbnails: Rc::new(Thumbnails::new()),
        history: vec![Place::new("home", "")],
        at: 0,
        viewer,
        editing: None,
        overwriting: Vec::new(),
        lanes: lanes::Lanes::default(),
        later: HashSet::new(),
        toasts,
        next_toast: 0,
        promised: VecDeque::new(),
        notices,
        unread: 0,
        no_folder: false,
        start_problem: None,
        unsaved: None,
        logs: 0,
        window_look: None,
        subject: Vec::new(),
        clipboard: None,
        #[cfg(all(target_os = "linux", feature = "linux-native"))]
        shared_clipboard: clipboard::Shared::default(),
        copying: fit::Copying::default(),
        pull: drag::Pull::default(),
        sharing: outside::share_window(&ui),
        meters_read: Instant::now(),
    };
    let background = background && gui.starts_hidden();
    gui.set_volume();
    gui.follow_overlay();
    gui.load_form();
    gui.show_news();
    gui.change_server();
    gui.forget_microphone();
    gui.close_camera();
    gui.start();
    gui.refresh_library();
    gui.refresh_cloud();
    if let Some(copy) = old_file {
        let text = tr!(
            "Running with the default settings. The old file: {file}",
            file = copy.display()
        );
        gui.toast("info", &text, None);
        gui.notice("info", &text, "");
    }
    gui.tell_about_look();
    GUI.with(|g| *g.borrow_mut() = Some(gui));

    if !listening {
        listen(&mut instance);
    }
    medalcraft_platform::tray::on_notice(|| {
        // Not from inside the window procedure of the icon.
        post(Gui::open_notified);
    });
    #[cfg(not(windows))]
    settings::find_tray(&ui);
    if background {
        tray::expect_icon(30);
    } else {
        ui.show()?;
    }
    with(Gui::offer_report);
    #[cfg(feature = "updates")]
    let updates = (!own_settings)
        .then(|| updates::start(runtime.handle(), settings_io::data_dir().join("updates")))
        .flatten();
    tracing::info!(background, "ready");
    // Goes on while the window or the tray icon exists.
    slint::run_event_loop()?;
    tracing::info!("closing");
    ui.hide()?;

    with(Gui::leave);
    let presence = GUI.with(|g| g.borrow_mut().as_mut()?.take_presence());
    if let Some(presence) = presence {
        runtime.block_on(presence.stop());
    }
    let engine = GUI.with(|g| {
        let gui = g.borrow_mut().take()?;
        gui.engine.zip(gui.engine_task)
    });
    #[cfg(feature = "updates")]
    let last = engine.as_ref().map(|(h, _)| h.clone());
    if let Some((h, mut task)) = engine {
        runtime.block_on(async {
            let _ = h.send(Command::Shutdown).await;
            // The engine itself limits how long it waits for the clips being saved.
            while tokio::time::timeout(Duration::from_secs(10), &mut task)
                .await
                .is_err()
                && h.status().saving + h.status().making > 0
            {}
        });
    }
    runtime.shutdown_timeout(Duration::from_secs(2));
    #[cfg(all(target_os = "linux", feature = "linux-native"))]
    medalcraft_platform::linux::kwin::stop();
    #[cfg(feature = "updates")]
    if let Some(updates) = updates {
        let status = last.map(|h| h.status());
        updates.install(medalcraft_updates::policy::Work {
            files: status.map_or(0, |s| s.saving + s.making),
            ..Default::default()
        });
    }
    tracing::info!("closed");
    Ok(())
}
