//! What the game stores left on the disk about installed games. Only reads local files; a
//! missing or broken one means that nothing is known and the caller falls back.
use crate::catalog::ProcessFacts;
use medalcraft_core::detection::Evidence;
use std::path::{Path, PathBuf};

/// A bigger file is not one of those read here.
const MAX_FILE: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// `None` when only the place says that it is a game.
    pub name: Option<String>,
    pub why: Evidence,
}

/// A folder that a store registered as a game.
#[derive(Clone, Debug)]
pub struct Installed {
    folder: String,
    name: String,
    why: Evidence,
    /// An `.ico` file, or a program of the game with its icon.
    picture: Option<PathBuf>,
}

impl Installed {
    /// `None` for a folder that holds more than one game, e.g. the root of a disk.
    pub fn new(folder: &str, name: &str, why: Evidence) -> Option<Self> {
        let mut folder = folder.trim().replace('\\', "/").to_lowercase();
        while folder.ends_with('/') {
            folder.pop();
        }
        let name = tidy(name)?;
        (folder.matches('/').count() >= 1).then(|| {
            folder.push('/');
            Self {
                folder,
                name,
                why,
                picture: None,
            }
        })
    }

    /// `place` as the stores write it: a full path, or a file in the folder of the game. A
    /// program from outside of that folder would be the launcher of the store.
    pub fn with_picture(mut self, place: &str) -> Self {
        let place = place.replace('"', "").replace('\\', "/");
        // "game.exe,0": the number of the icon.
        let place = match place.rsplit_once(',') {
            Some((file, number)) if number.trim().parse::<i32>().is_ok() => file.trim(),
            _ => place.trim(),
        };
        let lower = place.to_lowercase();
        let full = if lower.contains(':') || lower.starts_with('/') {
            Some(PathBuf::from(place))
        } else {
            plain_part(place).map(|p| Path::new(&self.folder).join(p))
        };
        let inside = |p: &PathBuf| {
            let p = p.to_string_lossy().to_lowercase().replace('\\', "/");
            p.starts_with(&self.folder) && !p.contains("/../")
        };
        self.picture = match () {
            () if lower.ends_with(".ico") => full,
            () if lower.ends_with(".exe") => full.filter(inside),
            () => None,
        };
        self
    }

    pub fn same_folder(&self, other: &Self) -> bool {
        self.folder == other.folder
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stores {
    installed: Vec<Installed>,
    /// Folders of the Steam client.
    steam: Vec<PathBuf>,
}

impl Stores {
    /// Read the lists of the stores of this computer.
    pub fn load() -> Self {
        #[cfg(all(target_os = "windows", feature = "windows-native"))]
        return Self {
            installed: crate::windows::stores::installed(),
            steam: crate::windows::stores::steam().into_iter().collect(),
        };
        #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
        {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let places = [
                ".steam/steam",
                ".local/share/Steam",
                ".var/app/com.valvesoftware.Steam/.local/share/Steam",
                "snap/steam/common/.local/share/Steam",
            ];
            let steam = home.iter().flat_map(|h| places.map(|p| h.join(p)));
            Self {
                installed: Vec::new(),
                steam: steam.filter(|p| p.is_dir()).collect(),
            }
        }
    }

    #[cfg(test)]
    pub fn with(installed: Vec<Installed>, steam: Vec<PathBuf>) -> Self {
        Self { installed, steam }
    }

    /// The game whose folder holds this program. `path` uses forward slashes.
    pub fn owner(&self, path: &str) -> Option<Found> {
        self.owner_of(path).map(|i| Found {
            name: Some(i.name.clone()),
            why: i.why,
        })
    }

    /// The picture that a store registered for the game with this program.
    pub fn picture(&self, path: &str) -> Option<PathBuf> {
        self.owner_of(path)?.picture.clone()
    }

    fn owner_of(&self, path: &str) -> Option<&Installed> {
        let path = path.to_lowercase();
        let owners = self
            .installed
            .iter()
            .filter(|i| path.starts_with(&i.folder));
        // A game may be installed in a folder of another one.
        owners.max_by_key(|i| i.folder.len())
    }

    /// Pictures that the stores keep of an installed game with this name.
    pub fn picture_of(&self, is: impl Fn(&str) -> bool) -> Option<PathBuf> {
        let mut same = self.installed.iter().filter(|i| is(&i.name));
        same.find_map(|i| i.picture.clone())
    }

    /// Number of the game that lies in a library of Steam.
    pub fn steam_id(&self, path: &str) -> Option<u32> {
        const MARKER: &str = "/steamapps/common/";
        let at = path.to_ascii_lowercase().find(MARKER)?;
        let folder = path.get(at + MARKER.len()..)?.split('/').next()?;
        let library = path.get(..at + "/steamapps".len())?;
        let mut all = manifests(Path::new(library));
        let here = |text: &String| {
            vdf_value(text, "installdir").is_some_and(|d| d.to_lowercase() == folder.to_lowercase())
        };
        vdf_value(&all.find(here)?, "appid")?.parse().ok()
    }

    /// Every game installed by Steam.
    pub fn steam_games(&self) -> Vec<(u32, String)> {
        let libraries = self.steam.iter().flat_map(|client| steam_libraries(client));
        let texts = libraries.flat_map(|l| manifests(&l.join("steamapps")).collect::<Vec<_>>());
        texts
            .filter_map(|text| {
                let id = vdf_value(&text, "appid")?.parse().ok()?;
                Some((id, tidy(&vdf_value(&text, "name")?)?))
            })
            .collect()
    }

    /// Where Steam put this game; more than one folder when copies were left behind.
    pub fn steam_folders(&self, id: u32) -> Vec<PathBuf> {
        let libraries = self.steam.iter().flat_map(|client| steam_libraries(client));
        let mut all: Vec<PathBuf> = libraries
            .filter_map(|l| {
                let apps = l.join("steamapps");
                let text = read_text(&apps.join(format!("appmanifest_{id}.acf")))?;
                let folder = plain_part(&vdf_value(&text, "installdir")?)?;
                let folder = std::fs::canonicalize(apps.join("common").join(folder)).ok()?;
                folder.is_dir().then_some(folder)
            })
            .collect();
        all.sort();
        all.dedup();
        all
    }

    /// What Steam keeps of a game on this disk, the best first.
    pub fn steam_pictures(&self, id: u32) -> Vec<PathBuf> {
        let mut all = Vec::new();
        #[cfg(all(target_os = "windows", feature = "windows-native"))]
        all.extend(crate::windows::stores::steam_icon(id));
        for client in &self.steam {
            // Icons of its shortcuts on Linux.
            for shared in client.ancestors().skip(1).take(2) {
                let icons = ["icons/hicolor", ".local/share/icons/hicolor"];
                for (icons, size) in icons
                    .iter()
                    .flat_map(|i| [256, 128, 96, 64].map(|s| (i, s)))
                {
                    all.push(
                        shared.join(format!("{icons}/{size}x{size}/apps/steam_icon_{id}.png")),
                    );
                }
            }
        }
        all.retain(|p| p.is_file());
        for client in &self.steam {
            let cache = client.join("appcache/librarycache");
            // The icon is the one picture that is named by its content alone.
            let files = std::fs::read_dir(cache.join(id.to_string()));
            let files = files.into_iter().flatten().flatten().map(|f| f.path());
            let icon = |p: &PathBuf| {
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                name.len() == 40
                    && name.bytes().all(|b| b.is_ascii_hexdigit())
                    && p.extension().is_some_and(|e| e == "jpg" || e == "png")
            };
            all.extend(files.filter(icon));
            all.push(cache.join(format!("{id}_icon.jpg")));
        }
        all
    }

    /// Name of the game in this folder of a Steam library, and whether Steam sells it as
    /// a program that is not a game.
    pub fn steam_folder(&self, library: &str, folder: &str) -> (Option<String>, bool) {
        for text in manifests(Path::new(library)) {
            let here = vdf_value(&text, "installdir")
                .is_some_and(|d| d.to_lowercase() == folder.to_lowercase());
            if here {
                let id = vdf_value(&text, "appid").and_then(|id| id.parse().ok());
                let tool = id.is_some_and(|id| self.is_steam_tool(id));
                return (vdf_value(&text, "name").and_then(|n| tidy(&n)), tool);
            }
        }
        (None, false)
    }

    /// For a game started by Steam that runs outside its library.
    pub fn steam_app(&self, id: &str) -> Option<String> {
        let id: u32 = id.parse().ok()?;
        for client in &self.steam {
            for library in steam_libraries(client) {
                let manifest = library.join(format!("steamapps/appmanifest_{id}.acf"));
                if let Some(name) = read_text(&manifest).and_then(|t| vdf_value(&t, "name")) {
                    return tidy(&name);
                }
            }
        }
        None
    }

    fn is_steam_tool(&self, id: u32) -> bool {
        self.steam.iter().any(|client| {
            let file = format!("appcache/appinfo/appinfo_{:02x}.vdf", shard(id));
            let kind = std::fs::read(client.join(file))
                .ok()
                .and_then(|data| steam_type(&data, id));
            const GAME: u32 = 1 | 8; // a demo is a game too
            const TOOL: u32 = 2 | 4;
            kind.is_some_and(|k| k & TOOL != 0 && k & GAME == 0)
        })
    }
}

fn steam_libraries(client: &Path) -> Vec<PathBuf> {
    let list = read_text(&client.join("steamapps/libraryfolders.vdf"));
    let others = list.iter().flat_map(|l| vdf_values(l, "path"));
    let mut all: Vec<PathBuf> = others.map(PathBuf::from).collect();
    all.push(client.into());
    all
}

/// Descriptions of the games in a library of Steam.
fn manifests(library: &Path) -> impl Iterator<Item = String> + use<> {
    let files = std::fs::read_dir(library).into_iter().flatten().flatten();
    files.map(|f| f.path()).filter_map(|file| {
        let name = file.file_name()?.to_string_lossy();
        (name.starts_with("appmanifest_") && name.ends_with(".acf"))
            .then(|| read_text(&file))
            .flatten()
    })
}

/// A path that stays in its folder.
fn plain_part(path: &str) -> Option<PathBuf> {
    use std::path::Component;
    let path = PathBuf::from(path.replace('\\', "/"));
    let inside = |c| matches!(c, Component::Normal(_));
    (path.components().next().is_some() && path.components().all(inside)).then_some(path)
}

/// Folders above the program that can be the one of its game.
fn folders(program: &Path) -> impl Iterator<Item = &Path> {
    // The deepest known layout is <game>/Engine/Binaries/Win64/<file>.
    let above = program.ancestors().skip(1).take(5);
    // Not a disk or a folder shared by many programs.
    above.take_while(|f| f.parent().is_some_and(|p| p.parent().is_some()))
}

/// Pictures that a store puts next to the game itself.
pub fn pictures_beside(program: &Path) -> Vec<PathBuf> {
    for folder in folders(program) {
        if let Some(text) = read_text(&folder.join("MicrosoftGame.config")) {
            let logos = [
                "Square150x150Logo",
                "Square480x480Logo",
                "StoreLogo",
                "Square44x44Logo",
            ];
            let logos = logos.iter().filter_map(|l| attribute(&text, l));
            return logos
                .filter_map(|l| Some(folder.join(plain_part(&l)?)))
                .collect();
        }
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut icons: Vec<PathBuf> = files
            .map(|f| f.path())
            .filter(|p| {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                let name = name.to_lowercase();
                name.starts_with("goggame-") && name.ends_with(".ico")
            })
            .collect();
        if !icons.is_empty() {
            icons.sort();
            return icons;
        }
    }
    Vec::new()
}

/// Files that a store puts next to the game itself, so the lists above are not needed.
/// `program` is a real path on this computer.
pub fn beside(program: &Path) -> Option<Found> {
    for folder in folders(program) {
        let found = |name: Option<String>, why| Some(Found { name, why });
        if let Some(text) = read_text(&folder.join("MicrosoftGame.config")) {
            // The name may be only a key of a resource.
            let name = attribute(&text, "DefaultDisplayName")
                .filter(|n| !n.to_lowercase().starts_with("ms-resource"));
            return found(name.and_then(|n| tidy(&n)), Evidence::Xbox);
        }
        if let Some(text) = read_text(&folder.join("__Installer/installerdata.xml")) {
            return found(ea_title(&text), Evidence::Ea);
        }
        if let Some(name) = gog_name(folder) {
            return found(tidy(&name), Evidence::Gog);
        }
        // Epic keeps only its own files there, without the name.
        if folder.join(".egstore").is_dir() {
            let name = folder.file_name().map(|n| n.to_string_lossy());
            return found(name.and_then(|n| tidy(&n)), Evidence::Epic);
        }
    }
    None
}

/// GOG writes one `goggame-<id>.info` for the game and one for every addition to it.
fn gog_name(folder: &Path) -> Option<String> {
    let files = std::fs::read_dir(folder).ok()?.flatten();
    let info = files.filter(|f| {
        let name = f.file_name().to_string_lossy().to_lowercase();
        name.starts_with("goggame-") && name.ends_with(".info")
    });
    let mut any = None;
    for file in info {
        let Some(json) = read_json(&file.path()) else {
            continue;
        };
        let text = |key: &str| json.get(key)?.as_str().map(str::to_owned);
        let name = text("name");
        if text("rootGameId").is_none() || text("rootGameId") == text("gameId") {
            return name;
        }
        any = any.or(name);
    }
    any
}

/// A game started by Heroic or Lutris; both tell its name to the programs they start.
pub fn from_launcher(p: &ProcessFacts) -> Option<Found> {
    let env = |key: &str| p.env(key).filter(|v| !v.trim().is_empty());
    if env("LUTRIS_GAME_UUID").is_some() {
        let name = env("GAME_NAME").and_then(|n| tidy(&n));
        return Some(Found {
            name,
            why: Evidence::Lutris,
        });
    }
    let app = env("HEROIC_APP_NAME")?;
    // The variables of the program, so that Flatpak needs no special care.
    let config = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env("HOME")?).join(".config")))
        .map(|c| c.join("heroic"));
    let title = config.and_then(|c| heroic_title(&c, &env("HEROIC_APP_RUNNER")?, &app));
    Some(Found {
        name: title.and_then(|t| tidy(&t)),
        why: Evidence::Heroic,
    })
}

fn heroic_title(config: &Path, runner: &str, app: &str) -> Option<String> {
    let read = |file: &str| read_json(&config.join(file));
    let title = |game: &serde_json::Value| game.get("title")?.as_str().map(str::to_owned);
    let file = match runner {
        "legendary" => {
            return title(read("legendaryConfig/legendary/installed.json")?.get(app)?);
        }
        "gog" => "store_cache/gog_library.json",
        "sideload" => "sideload_apps/library.json",
        _ => return None,
    };
    let list = read(file)?;
    let games = list.get("games")?.as_array()?;
    let same = |g: &&serde_json::Value| g.get("app_name").and_then(|n| n.as_str()) == Some(app);
    title(games.iter().find(same)?)
}

/// Letters and digits only: the same title is written in more than one way.
#[cfg(all(target_os = "linux", feature = "linux-native"))]
fn plain(title: &str) -> String {
    let letters = title.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// The variables of a game of Heroic or Lutris with this title of its window, for a sandbox
/// that sees no processes.
#[cfg(all(target_os = "linux", feature = "linux-native"))]
pub fn by_title(home: &Path, title: &str) -> Option<Vec<String>> {
    let wanted = Some(plain(title)).filter(|t| !t.is_empty())?;
    for config in [".config", ".var/app/com.heroicgameslauncher.hgl/config"] {
        let config = home.join(config);
        let read = |file: &str| read_json(&config.join("heroic").join(file));
        let mut games: Vec<(&str, String, String)> = Vec::new();
        let title = |g: &serde_json::Value| Some(g.get("title")?.as_str()?.to_owned());
        let installed = read("legendaryConfig/legendary/installed.json");
        for (app, game) in installed.iter().filter_map(|i| i.as_object()).flatten() {
            games.extend(title(game).map(|t| ("legendary", app.clone(), t)));
        }
        for (runner, file) in [
            ("gog", "store_cache/gog_library.json"),
            ("sideload", "sideload_apps/library.json"),
        ] {
            let list = read(file);
            let list = list.iter().filter_map(|l| l.get("games")?.as_array());
            for game in list.flatten() {
                let app = game.get("app_name").and_then(|a| a.as_str());
                games.extend(app.zip(title(game)).map(|(a, t)| (runner, a.into(), t)));
            }
        }
        if let Some((runner, app, _)) = games.into_iter().find(|g| plain(&g.2) == wanted) {
            return Some(vec![
                format!("HEROIC_APP_NAME={app}"),
                format!("HEROIC_APP_RUNNER={runner}"),
                format!("XDG_CONFIG_HOME={}", config.display()),
            ]);
        }
    }
    // Lutris keeps the names in a database, but has a file `<name>-<number>.yml` for each.
    [
        ".local/share/lutris/games",
        ".config/lutris/games",
        ".var/app/net.lutris.Lutris/data/lutris/games",
    ]
    .iter()
    .flat_map(|folder| std::fs::read_dir(home.join(folder)).into_iter().flatten())
    .flatten()
    .any(|file| {
        let name = file.file_name().to_string_lossy().into_owned();
        let name = name.strip_suffix(".yml").and_then(|n| n.rsplit_once('-'));
        name.is_some_and(|(slug, _)| plain(slug) == wanted)
    })
    .then(|| vec!["LUTRIS_GAME_UUID=1".into(), format!("GAME_NAME={title}")])
}

/// Number of the game that Steam runs now, as it writes down itself.
#[cfg(all(target_os = "linux", feature = "linux-native"))]
pub fn steam_runs(home: &Path) -> Option<String> {
    let files = [
        ".steam/registry.vdf",
        ".var/app/com.valvesoftware.Steam/.steam/registry.vdf",
    ];
    let mut texts = files.iter().filter_map(|f| read_text(&home.join(f)));
    texts.find_map(|t| vdf_value(&t, "RunningAppID").filter(|id| id != "0"))
}

/// A manifest of the Epic Games Launcher (`*.item`).
pub fn epic_item(text: &str) -> Option<Installed> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let value = |key: &str| json.get(key)?.as_str();
    let kinds: Vec<&str> = json
        .get("AppCategories")
        .and_then(|c| c.as_array())
        .map(|c| c.iter().filter_map(|k| k.as_str()).collect())
        .unwrap_or_default();
    let addition = kinds.contains(&"addons") && !kinds.contains(&"addons/launchable");
    if addition || kinds.iter().any(|k| k.starts_with("plugins")) {
        return None;
    }
    let game = Installed::new(
        value("InstallLocation")?,
        value("DisplayName")?,
        Evidence::Epic,
    )?;
    Some(game.with_picture(value("LaunchExecutable").unwrap_or_default()))
}

/// Older games of EA have another layout of the same file.
fn ea_title(xml: &str) -> Option<String> {
    for tag in ["<gameTitle", "<title"] {
        let all: Vec<&str> = xml
            .match_indices(tag)
            .filter_map(|(at, _)| {
                let rest = &xml[at + tag.len()..];
                rest.starts_with(['>', ' ']).then_some(rest)
            })
            .collect();
        let english = all
            .iter()
            .find(|t| t.split('>').next().is_some_and(|a| a.contains("en_US")));
        if let Some(element) = english.or(all.first()) {
            let text = element.split_once('>')?.1.split('<').next()?;
            return tidy(&unescape(text));
        }
    }
    None
}

fn attribute(xml: &str, name: &str) -> Option<String> {
    let rest = &xml[xml.find(&format!("{name}="))? + name.len() + 1..];
    let quote = rest.chars().next().filter(|q| ['"', '\''].contains(q))?;
    Some(unescape(rest[1..].split(quote).next()?))
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|e| *e < 12);
        let char = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            code => {
                let code = code.strip_prefix('#')?;
                let number = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => code.parse(),
                };
                char::from_u32(number.ok()?)
            }
        });
        let used = match (char, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                e + 1
            }
            _ => {
                out.push('&');
                1
            }
        };
        rest = &rest[used..];
    }
    out + rest
}

/// The name becomes a folder and a label, so without signs of trademarks and new lines.
pub fn tidy(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .filter(|c| !['™', '®', '©'].contains(c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(100).collect();
    (!name.is_empty()).then_some(name)
}

/// `"key"  "value"`, one on a line, as Steam writes it.
fn vdf_values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |line| {
        let rest = line.trim().strip_prefix('"')?;
        let (name, rest) = rest.split_once('"')?;
        let value = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
        name.eq_ignore_ascii_case(key)
            .then(|| value.replace("\\\\", "\\").replace("\\\"", "\""))
    })
}

fn vdf_value(text: &str, key: &str) -> Option<String> {
    vdf_values(text, key).next()
}

pub fn read_text(file: &Path) -> Option<String> {
    let size = std::fs::metadata(file).ok()?.len();
    let data = (size <= MAX_FILE)
        .then(|| std::fs::read(file).ok())
        .flatten()?;
    if let Some(wide) = data.strip_prefix(&[0xff, 0xfe]) {
        let units = wide.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c));
        return Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()));
    }
    let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
    Some(String::from_utf8_lossy(data).into_owned())
}

fn read_json(file: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&read_text(file)?).ok()
}

/// Which of the 256 files of Steam describes this application (format of November 2026,
/// https://github.com/SteamDatabase/SteamAppInfo).
fn shard(id: u32) -> u8 {
    let mut h = id;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h as u8
}

/// Kind of the application as flags: 1 = game, 2 = application, 4 = tool, 8 = demo.
fn steam_type(data: &[u8], id: u32) -> Option<u32> {
    const MAGIC: u32 = 0x0756_442A;
    const HEADER: usize = 44;
    /// Fields of an entry between its size and its type.
    const BEFORE_TYPE: usize = 4 + 4 + 8 + 1 + 20;
    let number = |at: usize| {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    if number(0)? != MAGIC {
        return None;
    }
    let mut at = HEADER;
    for _ in 0..number(16)? {
        if number(at)? == id {
            return number(at + 16 + BEFORE_TYPE).filter(|kind| *kind != 0);
        }
        at = at.checked_add(16)?.checked_add(number(at + 12)? as usize)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    const MANIFEST: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"777\"\n\t\"name\"\t\t\"Mój Świat™: \\\"Game\\\"\"\n\t\"installdir\"\t\t\"moj_swiat\"\n}\n";

    #[test]
    fn steam_manifests_name_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("steamapps");
        write(apps.join("appmanifest_1.acf"), "\"AppState\"\n{ broken");
        std::fs::write(apps.join("appmanifest_2.acf"), [0xff, 0xfe, 0x00]).unwrap();
        write(apps.join("appmanifest_777.acf"), MANIFEST);
        let library = apps.to_string_lossy();
        let stores = Stores::default();
        let name = Some("Mój Świat: \"Game\"".to_owned());
        assert_eq!(
            stores.steam_folder(&library, "Moj_Swiat"),
            (name.clone(), false)
        );
        assert_eq!(stores.steam_folder(&library, "other"), (None, false));
        assert_eq!(stores.steam_folder("/not/here", "other"), (None, false));
        // Found also from another library, by its number.
        let client = tempfile::tempdir().unwrap();
        let folders = format!(
            "\"libraryfolders\"\n{{\n\"1\"\n{{\n\"path\"\t\"{}\"\n}}\n}}",
            dir.path().display().to_string().replace('\\', "\\\\")
        );
        write(client.path().join("steamapps/libraryfolders.vdf"), &folders);
        let stores = Stores::with(vec![], vec!["/not/here".into(), client.path().into()]);
        assert_eq!(stores.steam_app("777"), name);
        assert_eq!(stores.steam_app("778"), None);
        assert_eq!(stores.steam_app("../777"), None);
    }

    /// One file of Steam with an application of each kind in it.
    fn shard_file(apps: &[(u32, u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let head = [0x0756_442A, 1, 0, 256, apps.len() as u32, 0, 0, 0, 0, 0, 0];
        out.extend(head.iter().flat_map(|n: &u32| n.to_le_bytes()));
        for (n, (id, kind)) in apps.iter().enumerate() {
            let more = 3 * n; // the entries differ in length
            for field in [*id, 0, 0, (37 + 4 + more) as u32] {
                out.extend(field.to_le_bytes());
            }
            out.extend([9; 37]);
            out.extend(kind.to_le_bytes());
            out.extend(vec![7; more]);
        }
        out
    }

    #[test]
    fn steam_tells_games_from_tools() {
        let data = shard_file(&[(5, 2), (6, 1), (7, 4), (8, 0)]);
        let kinds = [5, 6, 7, 8, 9].map(|id| steam_type(&data, id));
        assert_eq!(kinds, [Some(2), Some(1), Some(4), None, None]);
        for cut in 0..data.len() {
            let _ = steam_type(&data[..cut], 7);
        }
        let mut endless = data.clone();
        endless[HEADER_SUMMARY..HEADER_SUMMARY + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(steam_type(&endless, 7), None);

        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("steamapps");
        write(apps.join("appmanifest_777.acf"), MANIFEST);
        let info = dir.path().join("appcache/appinfo");
        std::fs::create_dir_all(&info).unwrap();
        let file = info.join(format!("appinfo_{:02x}.vdf", shard(777)));
        std::fs::write(file, shard_file(&[(777, 2)])).unwrap();
        let stores = Stores::with(vec![], vec![dir.path().into()]);
        assert!(stores.steam_folder(&apps.to_string_lossy(), "moj_swiat").1);
    }
    const HEADER_SUMMARY: usize = 44 + 12;

    #[test]
    fn epic_manifests_without_additions() {
        let item = |kinds: &str| {
            epic_item(&format!(
                r#"{{"DisplayName":"Green Valley","InstallLocation":"D:\\Games\\valley","AppCategories":[{kinds}]}}"#
            ))
        };
        let stores = Stores::with(vec![item(r#""public","games""#).unwrap()], vec![]);
        let found = stores.owner("d:/Games/Valley/bin/game.exe").unwrap();
        assert_eq!(found.name.as_deref(), Some("Green Valley"));
        assert_eq!(found.why, Evidence::Epic);
        assert_eq!(stores.owner("D:/Games/valley2/game.exe"), None);
        assert!(item(r#""addons""#).is_none());
        assert!(item(r#""plugins/engine""#).is_none());
        assert!(epic_item("{").is_none());
        assert!(epic_item(r#"{"DisplayName":"X"}"#).is_none());
        assert!(Installed::new("D:\\", "Disk", Evidence::Epic).is_none());
    }

    #[test]
    fn the_inner_of_two_folders_wins() {
        let at = |folder, name| Installed::new(folder, name, Evidence::Ubisoft).unwrap();
        let stores = Stores::with(
            vec![at("C:/Games/A", "A"), at("C:/Games/A/addon", "B")],
            vec![],
        );
        let name = |path| stores.owner(path).unwrap().name.unwrap();
        assert_eq!(name("C:/games/a/addon/b.exe"), "B");
        assert_eq!(name("C:/games/a/a.exe"), "A");
    }

    #[test]
    fn files_beside_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let program = |game: &str| root.join(game).join("bin/x64/game.exe");
        write(
            root.join("x/MicrosoftGame.config"),
            r#"<?xml version="1.0"?><Game><ShellVisuals DefaultDisplayName="Lód &amp; Ogień" /></Game>"#,
        );
        write(
            root.join("res/MicrosoftGame.config"),
            r#"<Game><ShellVisuals DefaultDisplayName="ms-resource:Name" /></Game>"#,
        );
        write(
            root.join("ea/__Installer/installerdata.xml"),
            r#"<D><gameTitles><gameTitle locale="de_DE">Rennen</gameTitle><gameTitle locale="en_US">Racing&#x2122; 5</gameTitle></gameTitles></D>"#,
        );
        write(
            root.join("old/__Installer/installerdata.xml"),
            r#"<D><localeInfo locale="en_US"><title>Old Game</title></localeInfo></D>"#,
        );
        write(
            root.join("gog/goggame-2.info"),
            r#"{"gameId":"2","rootGameId":"1","name":"Dodatek"}"#,
        );
        write(
            root.join("gog/goggame-1.info"),
            r#"{"gameId":"1","rootGameId":"1","name":"Wieża"}"#,
        );
        write(root.join("bad/goggame-1.info"), "{");
        write(root.join("Port/.egstore/a.manifest"), "");
        let found = |game| beside(&program(game)).map(|f| (f.name.unwrap_or_default(), f.why));
        let is = |name: &str, why| Some((name.to_owned(), why));
        assert_eq!(found("x"), is("Lód & Ogień", Evidence::Xbox));
        assert_eq!(found("res"), is("", Evidence::Xbox));
        assert_eq!(found("ea"), is("Racing 5", Evidence::Ea));
        assert_eq!(found("old"), is("Old Game", Evidence::Ea));
        assert_eq!(found("gog"), is("Wieża", Evidence::Gog));
        assert_eq!(found("bad"), None);
        assert_eq!(found("Port"), is("Port", Evidence::Epic));
        assert_eq!(found("nothing"), None);
    }

    #[test]
    fn launchers_of_linux_name_their_games() {
        let home = tempfile::tempdir().unwrap();
        let heroic = home.path().join(".config/heroic");
        write(
            heroic.join("legendaryConfig/legendary/installed.json"),
            r#"{"abc":{"title":"Forest"}}"#,
        );
        write(
            heroic.join("store_cache/gog_library.json"),
            r#"{"games":[{"app_name":"7","title":"Morze"}]}"#,
        );
        let ask = |vars: &[&str]| {
            let mut environ: Vec<String> = vars.iter().map(|v| (*v).into()).collect();
            environ.push(format!("HOME={}", home.path().display()));
            from_launcher(&ProcessFacts {
                environ,
                ..ProcessFacts::default()
            })
        };
        let named = |vars: &[&str]| ask(vars).unwrap().name;
        let epic = ["HEROIC_APP_NAME=abc", "HEROIC_APP_RUNNER=legendary"];
        assert_eq!(named(&epic).as_deref(), Some("Forest"));
        let gog = ["HEROIC_APP_NAME=7", "HEROIC_APP_RUNNER=gog"];
        assert_eq!(named(&gog).as_deref(), Some("Morze"));
        let other = ["HEROIC_APP_NAME=8", "HEROIC_APP_RUNNER=gog"];
        assert_eq!(named(&other), None);
        let lutris = ["LUTRIS_GAME_UUID=1-2", "GAME_NAME=Old Game"];
        assert_eq!(named(&lutris).as_deref(), Some("Old Game"));
        assert_eq!(ask(&["GAME_NAME=Not from Lutris"]), None);
    }

    #[test]
    fn names_are_tidy() {
        assert_eq!(tidy("  Game®\n Two ").as_deref(), Some("Game Two"));
        assert_eq!(tidy("™"), None);
        assert_eq!(unescape("a &b; & c &#65;"), "a &b; & c A");
    }
}
