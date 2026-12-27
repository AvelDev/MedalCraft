//! Icons of programs and games, kept as small pictures next to the clips. They stay when the
//! program is gone, and nothing is asked over the network.
use crate::{
    catalog::{is_runtime, known_title, plain_unreal},
    pictures,
    stores::{self, Stores},
};
use medalcraft_core::{
    config::plain_name,
    detection::ProcessInfo,
    library::{Icon, IconStore, game_icon_key, icon_number, icon_path},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// A picture of this size looks good everywhere; for a smaller one the search goes on.
const GOOD: u32 = 48;
/// A program with more names than this runs anything.
const NAMES: usize = 4;

/// The icon of a program from its own file.
pub fn of_program(program: &Path) -> Option<Icon> {
    let icon = pictures::of_program(program);
    // Programs of Windows keep theirs in another place, and only the system knows where.
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    let icon = icon.or_else(|| crate::windows::icon::of_program(program, 64));
    icon
}

/// What is known about a game whose icon is wanted.
#[derive(Debug, Default)]
struct Wanted {
    key: String,
    program: Option<PathBuf>,
    steam: Option<u32>,
    /// From the list of a store.
    picture: Option<PathBuf>,
}

impl Wanted {
    /// The icon the store shows was chosen for this game. The one in the program comes next,
    /// because it may be of the engine; a runtime has only its own. Last the small pictures.
    fn find(&self, stores: &Stores) -> Option<Icon> {
        let own = self.program.iter();
        let place = |p: &PathBuf| p.to_string_lossy().replace('\\', "/");
        let mut files: Vec<PathBuf> = Vec::new();
        let steam = self.steam.or_else(|| {
            let mut own = own.clone();
            own.find_map(|p| stores.steam_id(&place(p)))
        });
        files.extend(steam.iter().flat_map(|id| stores.steam_pictures(*id)));
        files.extend(own.clone().flat_map(|p| stores::pictures_beside(p)));
        files.extend(own.clone().filter_map(|p| stores.picture(&place(p))));
        files.extend(self.picture.clone());
        files.extend(own.cloned());
        if self.key == game_icon_key("Minecraft") {
            files.extend(minecraft());
        }
        let mut best: Option<Icon> = None;
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let icon = match name.to_lowercase() {
                n if is_runtime(&n) => None,
                n if [".ico", ".png", ".jpg"].iter().any(|e| n.ends_with(e)) => {
                    pictures::of_file(&file)
                }
                _ => of_program(&file),
            };
            let Some(icon) = icon else { continue };
            if icon.width >= GOOD {
                return Some(icon);
            }
            if best.as_ref().is_none_or(|b| b.width < icon.width) {
                best = Some(icon);
            }
        }
        best
    }
}

/// Minecraft runs in Java, whose cup says nothing. The game keeps its icon among its files,
/// and the launcher has the same block of grass.
fn minecraft() -> Vec<PathBuf> {
    let place = |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
    let game = [
        place("APPDATA", ".minecraft"),
        place("HOME", ".minecraft"),
        place("HOME", "Library/Application Support/minecraft"),
    ];
    let mut found: Vec<PathBuf> = game.iter().flatten().filter_map(|g| block(g)).collect();
    let launchers = [
        (
            "ProgramFiles(x86)",
            "Minecraft Launcher/MinecraftLauncher.exe",
        ),
        ("ProgramFiles(x86)", "Minecraft/MinecraftLauncher.exe"),
        (
            "SystemDrive",
            "/XboxGames/Minecraft Launcher/Content/Minecraft.exe",
        ),
    ];
    found.extend(
        launchers
            .iter()
            .filter_map(|(name, rest)| place(name, rest)),
    );
    found
}

/// The largest icon in the files of Minecraft; an index tells where each of them is.
fn block(game: &Path) -> Option<PathBuf> {
    let assets = game.join("assets");
    let indexes = std::fs::read_dir(assets.join("indexes")).ok()?.flatten();
    let mut indexes: Vec<PathBuf> = indexes.map(|f| f.path()).collect();
    indexes.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    indexes.iter().take(8).find_map(|index| {
        let json: serde_json::Value = serde_json::from_str(&stores::read_text(index)?).ok()?;
        let hash = |side: u32| {
            let name = format!("icons/icon_{side}x{side}.png");
            let hash = json.get("objects")?.get(name)?.get("hash")?.as_str()?;
            let good = hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
            good.then(|| assets.join("objects").join(&hash[..2]).join(hash))
        };
        let mut found = [256, 128, 48, 32].into_iter().filter_map(hash);
        found.find(|p| p.is_file())
    })
}

/// Kept in the same folder as the icons, so it goes with the library.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Notes {
    /// Numbers of the keys of old games that were looked for.
    searched: BTreeSet<String>,
    /// Which games a program was, for the lists in the settings.
    programs: BTreeMap<String, BTreeSet<String>>,
}

pub struct LocalIcons {
    /// Folder with the clips.
    library: PathBuf,
    notes: Mutex<Option<Notes>>,
}

impl LocalIcons {
    pub fn new(library: PathBuf) -> Self {
        Self {
            library,
            notes: Mutex::default(),
        }
    }

    fn notes_file(&self) -> PathBuf {
        self.library.join(".medalcraft/icons/games.json")
    }

    /// Reads the notes for the first time and writes them when they were changed.
    fn with_notes<T>(&self, change: impl FnOnce(&mut Notes) -> (T, bool)) -> T {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        let notes = notes.get_or_insert_with(|| {
            let text = stores::read_text(&self.notes_file());
            text.and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default()
        });
        let (result, changed) = change(notes);
        if changed && let Err(e) = self.write_notes(notes) {
            tracing::debug!(error = %e, "notes about icons were not kept");
        }
        result
    }

    /// A folder that is not there now, for example on another disk, is not made again.
    fn prepare(&self, to: &Path) -> std::io::Result<()> {
        if !self.library.is_dir() {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        to.parent().map_or(Ok(()), std::fs::create_dir_all)
    }

    fn write_notes(&self, notes: &Notes) -> Result<(), Box<dyn std::error::Error>> {
        let to = self.notes_file();
        self.prepare(&to)?;
        let part = to.with_extension("tmp");
        std::fs::write(&part, serde_json::to_vec_pretty(notes)?)?;
        Ok(std::fs::rename(&part, to)?)
    }

    fn write(&self, to: &Path, icon: &Icon) -> Result<(), Box<dyn std::error::Error>> {
        self.prepare(to)?;
        let part = to.with_extension("tmp");
        let mut encoder = png::Encoder::new(
            BufWriter::new(File::create(&part)?),
            icon.width,
            icon.height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&icon.rgba)?;
        writer.finish()?;
        Ok(std::fs::rename(&part, to)?)
    }

    /// Size of the icon that is kept, or 0.
    fn kept(&self, key: &str) -> u32 {
        let file = File::open(icon_path(&self.library, key)).ok();
        let reader = file.and_then(|f| {
            png::Decoder::new(std::io::BufReader::new(f))
                .read_info()
                .ok()
        });
        reader.map_or(0, |r| r.info().width)
    }

    /// A small icon gives way to a better one, and a good one stays for ever.
    fn improve(&self, stores: &Stores, wanted: &Wanted) -> bool {
        let old = self.kept(&wanted.key);
        let Some(icon) = wanted.find(stores).filter(|i| i.width > old) else {
            return false;
        };
        let done = self.write(&icon_path(&self.library, &wanted.key), &icon);
        if let Err(e) = &done {
            tracing::debug!(error = %e, "an icon was not kept");
        }
        done.is_ok()
    }
}

impl IconStore for LocalIcons {
    fn keep(&self, key: &str, program: &Path) {
        let to = icon_path(&self.library, key);
        let made = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        // A new version of a program may have a new icon.
        let fresh = match (made(&to), made(program)) {
            (Some(kept), Some(program)) => kept >= program,
            (kept, None) => kept.is_some(),
            (None, _) => false,
        };
        if fresh {
            return;
        }
        let Some(icon) = of_program(program) else {
            return;
        };
        if let Err(e) = self.write(&to, &icon) {
            tracing::debug!(error = %e, "an icon was not kept");
        }
    }

    fn keep_game(&self, game: &ProcessInfo) -> bool {
        let file = plain_name(&game.file);
        let named = self.with_notes(|notes| {
            let names = notes.programs.entry(file).or_default();
            let new = names.len() < NAMES && names.insert(game.name.clone());
            (new, new)
        });
        let wanted = Wanted {
            key: game_icon_key(&game.name),
            program: Some(game.executable.clone()).filter(|p| !p.as_os_str().is_empty()),
            steam: game.steam_app_id.as_ref().and_then(|id| id.parse().ok()),
            picture: None,
        };
        let new = self.kept(&wanted.key) < GOOD && self.improve(&Stores::load(), &wanted);
        named || new
    }

    fn find_games(&self, names: &[String]) -> bool {
        let number = |key: &str| format!("{:016x}", icon_number(key));
        let mut keys: Vec<String> = names.iter().map(|n| game_icon_key(n)).collect();
        keys.sort();
        keys.dedup();
        self.with_notes(|notes| {
            keys.retain(|k| !notes.searched.contains(&number(k)));
            ((), false)
        });
        keys.retain(|k| self.kept(k) == 0);
        if keys.is_empty() {
            return false;
        }
        let found = self.search(&keys, &Stores::load());
        self.with_notes(|notes| {
            notes.searched.extend(keys.iter().map(|k| number(k)));
            ((), true)
        });
        tracing::info!(games = keys.len(), found, "icons for older clips");
        found > 0
    }

    fn game_names(&self) -> HashMap<String, String> {
        self.with_notes(|notes| {
            let one = notes.programs.iter().filter(|(_, names)| names.len() == 1);
            let one = one.filter_map(|(file, names)| Some((file.clone(), names.first()?.clone())));
            (one.collect(), false)
        })
    }
}

impl LocalIcons {
    fn search(&self, keys: &[String], stores: &Stores) -> usize {
        let steam: HashMap<String, u32> = stores
            .steam_games()
            .into_iter()
            .map(|(id, name)| (game_icon_key(&name), id))
            .collect();
        // Windows remembers where games were. The store files next to them have the names.
        let mut places: HashMap<String, Option<PathBuf>> = HashMap::new();
        for path in crate::detection::marked().into_iter().map(PathBuf::from) {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            if !pictures::is_local(&path) || !path.is_file() {
                continue;
            }
            let own = known_title(&file).map(str::to_owned);
            let own = own.or_else(|| stores::beside(&path)?.name);
            let stem = file.strip_suffix(".exe").unwrap_or(&file);
            let sure = own.is_some();
            let name = own.unwrap_or_else(|| plain_unreal(stem).to_owned());
            let place = places.entry(game_icon_key(&name));
            // Two programs called alike can be two games, and a wrong icon is worse than none.
            place
                .and_modify(|p| *p = p.take().filter(|_| sure))
                .or_insert(Some(path));
        }
        let found = keys.iter().filter(|key| {
            let picture = stores.picture_of(|name| game_icon_key(name) == **key);
            let wanted = Wanted {
                key: (*key).clone(),
                program: places.get(*key).cloned().flatten(),
                steam: steam.get(*key).copied(),
                picture,
            };
            self.improve(stores, &wanted)
        });
        found.count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pictures::made::*, stores::Installed};
    use image::ImageFormat;
    use medalcraft_core::{
        detection::{Evidence, GraphicsApi, Runtime},
        library::program_icon_key,
        media::ProcessIdentity,
    };

    const RED: [u8; 4] = [200, 30, 40, 255];
    const BLUE: [u8; 4] = [20, 60, 220, 255];
    const GREEN: [u8; 4] = [30, 160, 60, 255];

    fn put(path: PathBuf, data: impl AsRef<[u8]>) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    }

    fn png(side: u32, color: [u8; 4]) -> Vec<u8> {
        encoded(&plain(side, color), ImageFormat::Png)
    }

    fn exe(side: u32, color: [u8; 4]) -> Vec<u8> {
        program(&[(side, png(side, color))])
    }

    fn color(icon: Option<Icon>) -> Option<[u8; 4]> {
        icon.map(|i| i.rgba[..4].try_into().unwrap())
    }

    fn game(name: &str, program: &Path) -> ProcessInfo {
        ProcessInfo {
            identity: ProcessIdentity {
                pid: 7,
                started_at_unix_ms: 1,
            },
            name: name.into(),
            executable: program.into(),
            file: program.file_name().unwrap().to_string_lossy().into_owned(),
            parent: None,
            why: Evidence::Known,
            runtime: Runtime::Native,
            graphics: GraphicsApi::Unknown,
            steam_app_id: None,
            window: None,
        }
    }

    fn library() -> (tempfile::TempDir, LocalIcons) {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        std::fs::create_dir(&clips).unwrap();
        (dir, LocalIcons::new(clips))
    }

    fn kept(store: &LocalIcons, name: &str) -> Option<[u8; 4]> {
        color(pictures::of_file(&icon_path(
            &store.library,
            &game_icon_key(name),
        )))
    }

    #[test]
    fn the_icon_of_the_store_comes_before_the_one_of_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let find = |program: PathBuf, stores: &Stores| {
            let wanted = Wanted {
                program: Some(program),
                ..Wanted::default()
            };
            color(wanted.find(stores))
        };
        let none = Stores::default();
        // Xbox names its pictures; one that leads out of the folder is not read.
        let xbox = put(root.join("x/game.exe"), exe(256, BLUE));
        put(root.join("foreign.png"), png(300, GREEN));
        put(root.join("x/img/logo.png"), png(100, RED));
        put(
            root.join("x/MicrosoftGame.config"),
            r#"<Game><ShellVisuals Square150x150Logo="..\foreign.png" StoreLogo="img\logo.png"/></Game>"#,
        );
        assert_eq!(find(xbox.clone(), &none), Some(RED));
        std::fs::remove_file(root.join("x/img/logo.png")).unwrap();
        assert_eq!(find(xbox, &none), Some(BLUE));
        // GOG
        let gog = put(root.join("g/bin/game.exe"), exe(64, BLUE));
        put(root.join("g/goggame-7.ico"), ico(&[(64, png(64, RED))]));
        assert_eq!(find(gog, &none), Some(RED));
        // The small picture of Steam is better only than nothing.
        let steam = root.join("steam");
        let game = steam.join("steamapps/common/game/game.exe");
        put(
            steam.join("steamapps/appmanifest_987654321.acf"),
            "\"appid\" \"987654321\"\n\"name\" \"Old Game\"\n\"installdir\" \"game\"\n",
        );
        let cache = steam.join("appcache/librarycache/987654321");
        let jpg = encoded(&plain(32, [255; 4]), ImageFormat::Jpeg);
        put(cache.join(format!("{}.jpg", "0a".repeat(20))), jpg);
        put(
            cache.join("header.jpg"),
            encoded(&plain(400, RED), ImageFormat::Jpeg),
        );
        let stores = Stores::with(vec![], vec![steam.clone()]);
        put(game.clone(), "nothing");
        assert_eq!(find(game.clone(), &stores), Some([255; 4]));
        put(game.clone(), exe(16, BLUE));
        assert_eq!(find(game.clone(), &stores), Some([255; 4]));
        put(game.clone(), exe(48, BLUE));
        assert_eq!(find(game, &stores), Some(BLUE));
        assert_eq!(stores.steam_games(), [(987_654_321, "Old Game".into())]);
        // A list of a store: its launcher is not the game.
        let own = put(root.join("e/game.exe"), exe(64, GREEN));
        let launcher = put(root.join("shop/launcher.exe"), exe(64, BLUE));
        let folder = root.join("e");
        let listed = |picture: &str| {
            let new = Installed::new(&folder.to_string_lossy(), "E", Evidence::Epic).unwrap();
            Stores::with(vec![new.with_picture(picture)], vec![])
        };
        let launcher = launcher.to_string_lossy().into_owned();
        assert_eq!(find(own.clone(), &listed(&launcher)), Some(GREEN));
        let ico = put(root.join("shop/e.ico"), ico(&[(64, png(64, RED))]));
        let ico = format!("\"{}\",0", ico.display());
        assert_eq!(find(own.clone(), &listed(&ico)), Some(RED));
        assert!(listed("game.exe").picture_of(|n| n == "E").is_some());
        assert!(
            listed("../shop/launcher.exe")
                .picture_of(|_| true)
                .is_none()
        );
        assert!(listed("").picture_of(|_| true).is_none());
    }

    #[test]
    fn a_runtime_does_not_lend_its_icon() {
        let dir = tempfile::tempdir().unwrap();
        for file in [
            "javaw.exe",
            "python3.12.exe",
            "wine64-preloader",
            "love.exe",
        ] {
            let wanted = Wanted {
                program: Some(put(dir.path().join(file), exe(64, RED))),
                ..Wanted::default()
            };
            assert!(wanted.find(&Stores::default()).is_none(), "{file}");
        }
        let (hash, old) = ("ab".repeat(20), "cd".repeat(20));
        let game = dir.path().join("minecraft");
        put(
            game.join("assets/indexes/5.json"),
            format!(
                r#"{{"objects":{{"icons/icon_32x32.png":{{"hash":"{old}"}},"icons/icon_256x256.png":{{"hash":"{hash}"}},"icons/icon_128x128.png":{{"hash":"../../bad"}}}}}}"#
            ),
        );
        assert_eq!(block(&game), None);
        let small = put(game.join("assets/objects/cd").join(&old), png(32, RED));
        assert_eq!(block(&game), Some(small));
        let large = put(game.join("assets/objects/ab").join(&hash), png(64, GREEN));
        assert_eq!(block(&game), Some(large.clone()));
        // Its files have no ending.
        assert_eq!(color(pictures::of_file(&large)), Some(GREEN));
    }

    #[test]
    fn a_game_keeps_its_first_good_icon() {
        let (dir, store) = library();
        let at = |folder: &str| dir.path().join(folder).join("game.exe");
        let first = put(at("a"), exe(32, RED));
        let other = put(at("b"), exe(64, GREEN));
        assert!(store.keep_game(&game("Green Game", &first)));
        assert!(store.keep_game(&game("Second", &other)));
        // The same program, but two games.
        assert_eq!(kept(&store, "Green Game"), Some(RED));
        assert_eq!(kept(&store, "second "), Some(GREEN));
        assert!(!store.game_names().contains_key("game"));
        // Another place and a better icon, then a new version with another one.
        let moved = put(at("c"), exe(64, BLUE));
        assert!(store.keep_game(&game("green  game", &moved)));
        assert_eq!(kept(&store, "Green Game"), Some(BLUE));
        put(at("c"), exe(128, GREEN));
        assert!(!store.keep_game(&game("green  game", &moved)));
        assert_eq!(kept(&store, "Green Game"), Some(BLUE));
        // Without the program and in another place of the library.
        std::fs::remove_file(&moved).unwrap();
        assert!(!store.keep_game(&game("green  game", &moved)));
        std::fs::rename(&store.library, dir.path().join("new")).unwrap();
        let store = LocalIcons::new(dir.path().join("new"));
        assert_eq!(kept(&store, "Green Game"), Some(BLUE));
        // Names of files and notes say nothing about the place of the game.
        let folder = store.library.join(".medalcraft/icons");
        let here = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        for file in std::fs::read_dir(&folder).unwrap().flatten() {
            let name = file.file_name().to_string_lossy().to_lowercase();
            assert!(!name.contains(&here) && !name.ends_with(".tmp"), "{name}");
        }
        let notes = std::fs::read_to_string(store.notes_file()).unwrap();
        assert!(!notes.to_lowercase().contains(&here), "{notes}");
    }

    #[test]
    fn a_library_that_is_gone_is_not_made_again() {
        let (dir, store) = library();
        let program = put(dir.path().join("game.exe"), exe(64, RED));
        std::fs::remove_dir(&store.library).unwrap();
        store.keep_game(&game("Game", &program));
        store.keep("program:game", &program);
        store.find_games(&["Game".into()]);
        assert!(!store.library.exists());
    }

    #[test]
    fn older_games_are_looked_for_once() {
        let (dir, store) = library();
        let program = put(dir.path().join("e/game.exe"), exe(64, RED));
        let folder = dir.path().join("e");
        let listed = Installed::new(&folder.to_string_lossy(), "Old Game", Evidence::Epic);
        let stores = Stores::with(vec![listed.unwrap().with_picture("game.exe")], vec![]);
        let keys = ["old game", "There Is No Such Game 5519"].map(game_icon_key);
        assert_eq!(store.search(&keys, &stores), 1);
        assert_eq!(kept(&store, "Old Game"), Some(RED));
        let names = [
            "Old Game".to_owned(),
            "There Is No Such Game 5519".to_owned(),
        ];
        store.find_games(&names);
        let made = |s: &LocalIcons| s.notes_file().metadata().unwrap().modified().unwrap();
        let first = made(&store);
        let notes = std::fs::read_to_string(store.notes_file()).unwrap();
        assert!(!notes.contains("Such"));
        // After a new start too.
        let store = LocalIcons::new(store.library.clone());
        assert!(!store.find_games(&names));
        assert_eq!(made(&store), first);
        // Broken notes are like none.
        std::fs::write(store.notes_file(), "{\"searched\": 7").unwrap();
        let store = LocalIcons::new(store.library.clone());
        assert!(store.game_names().is_empty());
        assert!(store.keep_game(&game("Other", &program)));
        assert_eq!(store.game_names()["game"], "Other");
    }

    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    #[test]
    fn an_icon_stays_without_its_program() {
        let (dir, store) = library();
        let windows = std::env::var_os("SystemRoot").unwrap();
        let program = dir.path().join("Game.exe");
        std::fs::copy(Path::new(&windows).join("explorer.exe"), &program).unwrap();
        let key = program_icon_key("Game.exe");
        store.keep(&key, &program);
        let to = icon_path(&store.library, &key);
        assert!(store.kept(&key) >= GOOD);
        assert_eq!(pictures::of_file(&to), of_program(&program));
        std::fs::remove_file(&program).unwrap();
        store.keep(&key, &program);
        assert!(to.is_file());
        // Without an icon there is nothing, and no leftovers.
        store.keep(&program_icon_key("x.exe"), Path::new("C:/nothing/x.exe"));
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn programs_keep_their_icons_by_their_files() {
        let (dir, store) = library();
        let key = program_icon_key("Game.exe");
        store.keep(&key, &put(dir.path().join("game.exe"), exe(64, RED)));
        assert_eq!(store.kept(&key), 64);
    }
}
