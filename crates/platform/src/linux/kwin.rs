//! Windows of a KDE Plasma session under Wayland. A small script inside KWin tells about them
//! over the session bus, and leaves the message above the game out of the recordings. In a
//! sandbox this is also the only way to learn which programs run.
use super::sandbox;
use crate::{catalog::ProcessFacts, processes::Row};
use medalcraft_core::{detection::GameWindow, session::is_wayland};
use serde::Deserialize;
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zbus::{
    blocking::{Connection, Proxy, connection, fdo::DBusProxy},
    message::Header,
    names::BusName,
};

const SCRIPT: &str = include_str!("kwin.js");
const PLUGIN: &str = super::APP_ID;
const KWIN: &str = "org.kde.KWin";
const PATIENCE: Duration = Duration::from_secs(2);
/// Whether KWin is still the same one.
const CHECK: Duration = Duration::from_secs(10);
/// A desktop without KWin is not asked every time.
const RETRY: Duration = Duration::from_secs(60);
/// Longer than any honest list.
const LONGEST: usize = 1 << 20;

type Result<T> = std::result::Result<T, zbus::Error>;

/// A window as `describe` in kwin.js tells about it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Seen {
    id: String,
    pub pid: u32,
    pub class: String,
    pub desktop: String,
    pub title: String,
    width: u32,
    height: u32,
    pub full: bool,
    pub minimized: bool,
    pub active: bool,
    pub monitor: String,
}

impl Seen {
    pub fn window(&self) -> GameWindow {
        let mut hash = DefaultHasher::new();
        self.id.hash(&mut hash);
        let side = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        GameWindow {
            // Only to tell one from another; nothing can be captured with it.
            handle: hash.finish() | 1,
            minimized: self.minimized,
            size: Some((side(self.width), side(self.height))),
        }
    }

    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

impl From<&Seen> for super::x11::TopWindow {
    fn from(w: &Seen) -> Self {
        Self {
            pid: w.pid,
            window: w.window(),
            area: w.area(),
            whole_screen: w.full,
        }
    }
}

type News = Arc<Mutex<Option<Vec<Seen>>>>;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Windows {
    /// The connection of KWin; anybody on the bus may call us.
    kwin: String,
    news: News,
    first: Mutex<Option<mpsc::Sender<()>>>,
}

#[zbus::interface(name = "io.github.aveldev.MedalCraft.Windows")]
impl Windows {
    fn report(&self, windows: &str, #[zbus(header)] header: Header<'_>) {
        let sender = header.sender().map(|s| s.as_str());
        if sender != Some(self.kwin.as_str()) || windows.len() > LONGEST {
            return;
        }
        match serde_json::from_str(windows) {
            Ok(list) => {
                *lock(&self.news) = Some(list);
                if let Some(first) = lock(&self.first).take() {
                    let _ = first.send(());
                }
            }
            Err(e) => tracing::debug!(error = %e, "KWin told about its windows in another way"),
        }
    }
}

struct Script {
    bus: Connection,
    kwin: String,
    news: News,
    checked: Instant,
    file: PathBuf,
}

fn owner(bus: &Connection) -> Result<String> {
    let name = BusName::try_from(KWIN)?;
    Ok(DBusProxy::new(bus)?.get_name_owner(name)?.to_string())
}

fn scripting(bus: &Connection) -> Result<Proxy<'static>> {
    Proxy::new(bus, KWIN, "/Scripting", "org.kde.kwin.Scripting")
}

fn script(service: &str, pid: Option<u32>) -> String {
    let pid = pid.map_or(String::new(), |p| p.to_string());
    let words = [
        ("@SERVICE@", service),
        ("@APP@", super::APP_ID),
        ("@PID@", &pid),
    ];
    words
        .into_iter()
        .fold(SCRIPT.to_owned(), |s, (word, value)| s.replace(word, value))
}

impl Script {
    fn load() -> Result<Self> {
        let bus = connection::Builder::session()?
            .method_timeout(PATIENCE)
            .build()?;
        let kwin = owner(&bus)?;
        let news = News::default();
        let (told, first) = mpsc::channel();
        bus.object_server().at(
            "/io/github/aveldev/MedalCraft/Windows",
            Windows {
                kwin: kwin.clone(),
                news: Arc::clone(&news),
                first: Mutex::new(Some(told)),
            },
        )?;
        let Some(service) = bus.unique_name() else {
            return Err(zbus::Error::InvalidReply);
        };
        // KWin reads it from the outside of a sandbox.
        let folder = sandbox::shared_folder();
        let folder = folder.ok_or_else(|| zbus::Error::Failure("no folder to share".into()))?;
        let file = folder.join(format!("kwin-{}.js", std::process::id()));
        let own = (!sandbox::inside()).then(std::process::id);
        std::fs::write(&file, script(service.as_str(), own))
            .map_err(|e| zbus::Error::InputOutput(Arc::new(e)))?;
        let script = Self {
            bus,
            kwin,
            news,
            checked: Instant::now(),
            file,
        };
        let scripting = scripting(&script.bus)?;
        // One left by a copy that did not end well.
        let _: Result<bool> = scripting.call("unloadScript", &(PLUGIN,));
        let path = script.file.to_string_lossy().into_owned();
        let id: i32 = scripting.call("loadScript", &(path, PLUGIN))?;
        if id < 0 {
            return Err(zbus::Error::Failure("KWin refused the script".into()));
        }
        let place = format!("/Scripting/Script{id}");
        let loaded = Proxy::new(&script.bus, KWIN, place, "org.kde.kwin.Script")?;
        loaded.call::<_, _, ()>("run", &())?;
        // The first question should already get an answer.
        let _ = first.recv_timeout(Duration::from_millis(500));
        tracing::info!("KWin tells about the windows");
        Ok(script)
    }

    fn is_alive(&mut self) -> bool {
        self.checked = Instant::now();
        owner(&self.bus).is_ok_and(|o| o == self.kwin)
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        if let Ok(scripting) = scripting(&self.bus) {
            let _: Result<bool> = scripting.call("unloadScript", &(PLUGIN,));
        }
        let _ = std::fs::remove_file(&self.file);
    }
}

#[derive(Default)]
struct State {
    script: Option<Script>,
    failed: Option<Instant>,
    /// When each process was seen for the first time, for a sandbox.
    births: HashMap<u32, u64>,
    /// Title and full screen of a process when it was described.
    described: HashMap<u32, (String, bool)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Whether this desktop can be asked at all.
pub fn is_here() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    is_wayland() && desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"))
}

/// `None` when KWin does not tell. The first call loads the script; not on the UI thread.
pub fn windows() -> Option<Vec<Seen>> {
    if !is_here() {
        return None;
    }
    let mut state = lock(&STATE);
    let state = state.get_or_insert_default();
    let waits = match &state.script {
        Some(script) => script.checked.elapsed() < CHECK,
        None => state.failed.is_some_and(|f| f.elapsed() < RETRY),
    };
    if !waits {
        apart(|| state.follow());
    }
    let news = state.script.as_ref()?.news.clone();
    lock(&news).clone()
}

/// The bus is asked with calls that wait, which a thread of a runtime may not make.
fn apart(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        let _ = s.spawn(f).join();
    });
}

impl State {
    fn follow(&mut self) {
        if self.script.as_mut().is_some_and(|s| !s.is_alive()) {
            tracing::info!("KWin was started again");
            self.script = None;
        }
        if self.script.is_some() {
            return;
        }
        match Script::load() {
            Ok(script) => (self.script, self.failed) = (Some(script), None),
            Err(e) => {
                tracing::warn!(error = %e, "KWin does not tell about the windows");
                self.failed = Some(Instant::now());
            }
        }
    }
}

/// Takes the script out of KWin. For the end of the application.
pub fn stop() {
    if let Some(state) = lock(&STATE).take() {
        apart(|| drop(state));
    }
}

/// The process of the active window.
pub fn active_pid() -> Option<u32> {
    windows()?.iter().find(|w| w.active).map(|w| w.pid)
}

// ---------------------------------------------------------------------------------------
// Programs without a table of processes
// ---------------------------------------------------------------------------------------

/// Programs with a window, in place of the table that a sandbox does not see.
pub fn rows() -> Vec<Row> {
    let windows = windows().unwrap_or_default();
    let mut state = lock(&STATE);
    let births = &mut state.get_or_insert_default().births;
    births.retain(|pid, _| windows.iter().any(|w| w.pid == *pid));
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_millis() as u64);
    let mut rows: Vec<Row> = Vec::new();
    for w in &windows {
        if rows.iter().all(|r| r.pid != w.pid) {
            rows.push(Row {
                pid: w.pid,
                parent: 0,
                file: file_of(w),
                started_at_unix_ms: *births.entry(w.pid).or_insert(now),
            });
        }
    }
    rows
}

/// Proton names the windows of a game after its number in Steam.
fn steam_id(w: &Seen) -> Option<&str> {
    let id = w.class.strip_prefix("steam_app_")?;
    (id != "0" && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Wine calls the windows after the program, KWin the others after their desktop file.
fn file_of(w: &Seen) -> String {
    match steam_id(w) {
        // Without "steam": that would be a part of the client.
        Some(id) => format!("app-{id}"),
        None if w.class.is_empty() => w.desktop.clone(),
        None => w.class.clone(),
    }
}

fn main_window(windows: &[Seen], pid: u32) -> Option<&Seen> {
    let own = windows.iter().filter(|w| w.pid == pid);
    own.max_by_key(|w| w.area())
}

/// Whether `describe` may say something else than the last time. A window gets its title and
/// fills the screen only some time after it was opened.
pub fn has_news(pid: u32) -> bool {
    let windows = windows().unwrap_or_default();
    let Some(w) = main_window(&windows, pid) else {
        return false;
    };
    let state = lock(&STATE);
    let known = state.as_ref().and_then(|s| s.described.get(&pid));
    known.is_none_or(|(title, full)| *title != w.title || *full != w.full)
}

/// What the variables of the process would say.
pub fn describe(row: &Row) -> ProcessFacts {
    let windows = windows().unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let window = main_window(&windows, row.pid);
    if let Some(w) = window {
        let mut state = lock(&STATE);
        let described = &mut state.get_or_insert_default().described;
        described.retain(|pid, _| windows.iter().any(|w| w.pid == *pid));
        described.insert(row.pid, (w.title.clone(), w.full));
    }
    let environ = window.map(|w| facts(w, &windows, home.as_deref()));
    ProcessFacts {
        file_name: row.file.clone(),
        environ: environ.unwrap_or_default(),
        ..ProcessFacts::default()
    }
}

fn facts(w: &Seen, all: &[Seen], home: Option<&Path>) -> Vec<String> {
    if let Some(id) = steam_id(w) {
        return vec![format!("SteamAppId={id}"), "STEAM_COMPAT_DATA_PATH=".into()];
    }
    let Some(home) = home else {
        return Vec::new();
    };
    if let Some(found) = crate::stores::by_title(home, &w.title) {
        return found;
    }
    // A game made for Linux has a window like every program, but Steam writes down which
    // game it runs.
    let taken = |id: &str| all.iter().any(|w| steam_id(w) == Some(id));
    match crate::stores::steam_runs(home).filter(|id| w.full && !taken(id)) {
        Some(id) => vec![format!("SteamAppId={id}")],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(class: &str, title: &str, full: bool) -> Seen {
        Seen {
            pid: 7,
            class: class.into(),
            title: title.into(),
            full,
            ..Seen::default()
        }
    }

    #[test]
    fn reads_what_the_script_writes() {
        let text = r#"[{"id":"{a}","pid":12,"class":"steam_app_620","desktop":"","title":"P",
            "width":2560,"height":1440,"full":true,"minimized":false,"active":true,
            "monitor":"DP-1"}]"#;
        let all: Vec<Seen> = serde_json::from_str(text).unwrap();
        assert_eq!(all[0].window().size, Some((2560, 1440)));
        assert!(all[0].window().handle != 0 && all[0].full);
        assert_eq!(file_of(&all[0]), "app-620");
        let facts = facts(&all[0], &all, None);
        assert_eq!(facts[0], "SteamAppId=620");
        for word in [
            "id", "pid", "class", "desktop", "title", "width", "height", "full",
        ] {
            assert!(SCRIPT.contains(&format!("        {word}: ")), "{word}");
        }
        let script = script(":1.5", Some(44));
        assert!(script.contains("\":1.5\"") && script.contains("[44]") && !script.contains('@'));
    }

    #[test]
    fn a_game_without_a_process_is_still_known() {
        use crate::{
            catalog::{GameCatalog, Verdict},
            stores::Stores,
        };
        let home = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            ".steam/registry.vdf",
            "\"Registry\"\n{\n\"RunningAppID\"\t\t\"570\"\n}",
        );
        write(
            ".var/app/com.heroicgameslauncher.hgl/config/heroic/sideload_apps/library.json",
            r#"{"games":[{"app_name":"x1","title":"Żółw: Wyprawa"}]}"#,
        );
        write(
            ".local/share/lutris/games/dungeon-keeper-1690000000.yml",
            "",
        );
        let catalog = GameCatalog::new(&[], &[]);
        let name = |w: Seen| {
            let p = ProcessFacts {
                file_name: file_of(&w),
                environ: facts(&w, std::slice::from_ref(&w), Some(home.path())),
                ..ProcessFacts::default()
            };
            match catalog.classify(&p, &Stores::default()) {
                Verdict::Game(c) => Some((c.name, c.why)),
                _ => None,
            }
        };
        use medalcraft_core::detection::Evidence as E;
        let (found, why) = name(seen("wyprawa.exe", "Żółw: Wyprawa", false)).unwrap();
        assert_eq!((found.as_str(), why), ("Żółw: Wyprawa", E::Heroic));
        let (found, why) = name(seen("keeper.exe", "Dungeon Keeper", false)).unwrap();
        assert_eq!((found.as_str(), why), ("Dungeon Keeper", E::Lutris));
        assert_eq!(name(seen("kobold", "Koboldy", true)).unwrap().1, E::Steam);
        assert_eq!(name(seen("org.kde.dolphin", "Dom", false)), None);
        assert_eq!(name(seen("steam", "Steam", true)), None);
    }
}
