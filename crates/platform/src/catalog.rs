//! Game classification heuristics. Pure functions over process facts so they can be
//! tested with fixtures on any OS. A launcher is never a game by itself.
use crate::stores::{Found, Stores};
use medalcraft_core::{
    config::plain_name,
    detection::{Evidence, Runtime},
    programs::Category,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// What the detector knows about a process, independent of the OS API used.
#[derive(Clone, Debug, Default)]
pub struct ProcessFacts {
    /// Executable file name, e.g. `cs2.exe` or `hl2_linux`.
    pub file_name: String,
    /// Full executable path when readable.
    pub exe: Option<String>,
    pub cmd: Vec<String>,
    /// `KEY=value` entries (Linux only; empty elsewhere).
    pub environ: Vec<String>,
}

impl ProcessFacts {
    pub fn env(&self, key: &str) -> Option<String> {
        self.environ
            .iter()
            .find_map(|e| e.strip_prefix(key)?.strip_prefix('=').map(str::to_owned))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classification {
    pub name: String,
    pub why: Evidence,
    /// The program itself; under Wine the Windows one.
    pub file: String,
    pub runtime: Runtime,
    pub steam_app_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Game(Classification),
    /// Surely something else, however it behaves.
    No,
    /// Nobody knows it: its behaviour may show more. `real` is its place on this computer.
    Open {
        name: String,
        file: String,
        runtime: Runtime,
        real: PathBuf,
    },
}

/// Executables of popular titles whose install path does not reveal a store library.
const KNOWN: &[(&str, &str)] = &[
    ("cs2.exe", "Counter-Strike 2"),
    ("valorant-win64-shipping.exe", "VALORANT"),
    ("league of legends.exe", "League of Legends"),
    ("fortniteclient-win64-shipping.exe", "Fortnite"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("overwatch.exe", "Overwatch 2"),
    ("rocketleague.exe", "Rocket League"),
    ("gta5.exe", "Grand Theft Auto V"),
    ("gta5_enhanced.exe", "Grand Theft Auto V"),
    ("rdr2.exe", "Red Dead Redemption 2"),
    ("eldenring.exe", "Elden Ring"),
    ("dota2.exe", "Dota 2"),
    ("rainbowsix.exe", "Rainbow Six Siege"),
    ("rainbowsix_vulkan.exe", "Rainbow Six Siege"),
    ("tslgame.exe", "PUBG: Battlegrounds"),
    ("cod.exe", "Call of Duty"),
    ("destiny2.exe", "Destiny 2"),
    ("cyberpunk2077.exe", "Cyberpunk 2077"),
    ("witcher3.exe", "The Witcher 3"),
    ("bg3.exe", "Baldur's Gate 3"),
    ("bg3_dx11.exe", "Baldur's Gate 3"),
    ("helldivers2.exe", "Helldivers 2"),
    ("marvel-win64-shipping.exe", "Marvel Rivals"),
    ("deadlock.exe", "Deadlock"),
    ("project8.exe", "Deadlock"),
    ("minecraft.windows.exe", "Minecraft"),
    ("javaw.exe", "Minecraft"), // these only with a Minecraft command line, see below
    ("java.exe", "Minecraft"),
    ("java", "Minecraft"),
    ("robloxplayerbeta.exe", "Roblox"),
    ("wow.exe", "World of Warcraft"),
    ("diablo iv.exe", "Diablo IV"),
    ("hearthstone.exe", "Hearthstone"),
    ("starcraft ii.exe", "StarCraft II"),
    ("thefinals.exe", "THE FINALS"),
    ("deltaforce-win64-shipping.exe", "Delta Force"),
    ("escapefromtarkov.exe", "Escape from Tarkov"),
    ("osu!.exe", "osu!"),
    ("rustclient.exe", "Rust"),
    ("deadbydaylight.exe", "Dead by Daylight"),
    ("deadbydaylight-egs-shipping.exe", "Dead by Daylight"),
    ("deadbydaylight-win64-shipping.exe", "Dead by Daylight"),
    ("sotgame.exe", "Sea of Thieves"),
    ("ffxiv_dx11.exe", "Final Fantasy XIV"),
    ("genshinimpact.exe", "Genshin Impact"),
    ("starrail.exe", "Honkai: Star Rail"),
    ("zenlesszonezero.exe", "Zenless Zone Zero"),
    ("wowclassic.exe", "World of Warcraft Classic"),
    ("sc2_x64.exe", "StarCraft II"),
    ("diablo iii64.exe", "Diablo III"),
    ("heroesofthestorm_x64.exe", "Heroes of the Storm"),
    ("warcraft iii.exe", "Warcraft III"),
    ("hl2_linux", "Half-Life 2"),
    ("csgo_linux64", "Counter-Strike"),
    ("dota2", "Dota 2"),
    ("cs2", "Counter-Strike 2"),
];

/// Steam keeps its manifests next to this folder.
const STEAM_MARKER: &str = "/steamapps/common/";

/// Store library folders; the next path segment is the game's folder name.
const LIBRARY_MARKERS: &[(&str, Evidence)] = &[
    (STEAM_MARKER, Evidence::Steam),
    ("/epic games/", Evidence::Epic),
    ("/gog games/", Evidence::Gog),
    ("/gog galaxy/games/", Evidence::Gog),
    ("/riot games/", Evidence::Riot),
    ("/xboxgames/", Evidence::Xbox),
    ("/ubisoft game launcher/games/", Evidence::Ubisoft),
    ("/ea games/", Evidence::Ea),
    ("/games/heroic/", Evidence::Heroic),
    ("/games/lutris/", Evidence::Lutris),
];

/// Substrings of executable names that are never the game itself.
const EXCLUDED_PARTS: &[&str] = &[
    "crash",
    "report",
    "launcher",
    "updater",
    "update",
    "setup",
    "install",
    "unins",
    "redist",
    "dxsetup",
    "vcredist",
    "vc_redist",
    "easyanticheat",
    "battleye",
    "beservice",
    "anticheat",
    "helper",
    "service",
    "webhelper",
    "overlay",
    "cefprocess",
    "browser",
    "bootstrap",
    "prereq",
    "touchup",
    "cleanup",
    "steamerrorreporter",
    "riotclient",
    "vanguard",
    "epicgames",
    "galaxyclient",
    "steam.exe",
    "steamwebhelper",
    "leagueclient",
    "start_protected_game",
    "unrealeditor",
    "unrealinsights",
];

const NON_GAME_FOLDERS: &[&str] = &[
    "steamworks shared",
    "steam controller configs",
    "steamvr",
    "proton",
    "steam linux runtime",
    "launcher",
    "directx",
    "riot client",
    "epic online services",
    "ue_",      // Unreal Engine, the editor
    "prefixes", // Wine folders of Heroic
];

/// Programs sold in game stores that are not games. They often run all day, so taking
/// them for a game would mean recording without a break. `extra_games` overrides this.
const STORE_TOOLS: &[&str] = &[
    "3dmark",
    "aseprite",
    "blender",
    "bongocat",
    "borderless gaming",
    "crosshair x",
    "desktop mate",
    "displayfusion",
    "fpsvr",
    "godot engine",
    "krita",
    "lossless scaling",
    "obs studio",
    "ovr toolkit",
    "rivatuner statistics server",
    "soundpad",
    "vtube studio",
    "wallpaper_engine",
    "xsoverlay",
];

const BROWSERS: &[&str] = &[
    "arc",
    "brave",
    "browser", // Yandex
    "chrome",
    "chromium",
    "duckduckgo",
    "firefox",
    "floorp",
    "iexplore",
    "librewolf",
    "msedge",
    "opera",
    "opera_gx",
    "thorium",
    "tor",
    "vivaldi",
    "waterfox",
    "zen",
];

/// Players of music and films.
const PLAYERS: &[&str] = &[
    "aimp",
    "amazon music",
    "applemusic",
    "audacious",
    "celluloid",
    "cider",
    "clementine",
    "deezer",
    "dopamine",
    "foobar2000",
    "haruna",
    "itunes",
    "jellyfinmediaplayer",
    "kodi",
    "microsoft.media.player",
    "mpc-be",
    "mpc-be64",
    "mpc-hc",
    "mpc-hc64",
    "mpv",
    "mpvnet",
    "musicbee",
    "plex",
    "plexamp",
    "potplayer",
    "potplayer64",
    "potplayermini",
    "potplayermini64",
    "qobuz",
    "rhythmbox",
    "smplayer",
    "spotify",
    "stremio",
    "strawberry",
    "tidal",
    "totem",
    "video.ui",
    "vlc",
    "winamp",
    "wmplayer",
    "youtube music",
];

/// What kind of sound a program makes, when it is neither a game nor a program for talking.
pub fn sound_category(file: &str) -> Category {
    let name = plain_name(file);
    if BROWSERS.contains(&name.as_str()) {
        Category::Browser
    } else if PLAYERS.contains(&name.as_str()) {
        Category::Music
    } else {
        Category::Other
    }
}

/// Programs that may cover the whole screen or use the graphics card like a game does.
/// Names without `.exe`, so they work on both systems.
const NOT_GAMES: &[&str] = &[
    // Browsers
    "arc",
    "brave",
    "chrome",
    "chromium",
    "firefox",
    "librewolf",
    "msedge",
    "opera",
    "thorium",
    "vivaldi",
    "waterfox",
    "zen",
    // Players
    "celluloid",
    "foobar2000",
    "haruna",
    "itunes",
    "jellyfinmediaplayer",
    "kodi",
    "microsoft.media.player",
    "mpc-be",
    "mpc-be64",
    "mpc-hc",
    "mpc-hc64",
    "mpv",
    "mpvnet",
    "plex",
    "potplayer",
    "potplayer64",
    "potplayermini",
    "potplayermini64",
    "smplayer",
    "spotify",
    "stremio",
    "totem",
    "video.ui",
    "vlc",
    "wmplayer",
    // Programs for work, also with 3D
    "3dsmax",
    "acad",
    "acrobat",
    "afterfx",
    "blender",
    "cinema 4d",
    "code",
    "davinci resolve",
    "devenv",
    "excel",
    "figma",
    "freecad",
    "fusion360",
    "gimp",
    "godot",
    "houdini",
    "idea64",
    "illustrator",
    "inkscape",
    "kdenlive",
    "krita",
    "maya",
    "obsidian",
    "photoshop",
    "powerpnt",
    "resolve",
    "rider64",
    "robloxstudiobeta",
    "sldworks",
    "soffice.bin",
    "substance painter",
    "unity",
    "winword",
    "zbrush",
    // Talking
    "discord",
    "discordcanary",
    "discordptb",
    "ms-teams",
    "signal",
    "skype",
    "slack",
    "teams",
    "teamspeak",
    "telegram",
    "ts3client_win64",
    "vesktop",
    "whatsapp",
    "zoom",
    // Other computers in a window
    "anydesk",
    "mstsc",
    "parsecd",
    "remmina",
    "rustdesk",
    "teamviewer",
    "virtualboxvm",
    "vmconnect",
    "vmplayer",
    "vmware",
    "vncviewer",
    // Launchers
    "battle.net",
    "eadesktop",
    "galaxyclient",
    "heroic",
    "itch",
    "lutris",
    "origin",
    "playnite.desktopapp",
    "playnite.fullscreenapp",
    "steam",
    "ubisoftconnect",
    "upc",
    // Recording and tools
    "gamebar",
    "java",
    "javaw",
    "lively",
    "medal",
    "medalcraft-cli",
    "medalcraft-desktop",
    "nvidia app",
    "nvidia overlay",
    "obs",
    "obs64",
    "rainmeter",
    "rtss",
    "streamlabs obs",
    "vtube studio",
    "wallpaper32",
    "wallpaper64",
];

#[derive(Clone, Debug, Default)]
pub struct GameCatalog {
    known: HashMap<String, String>,
    extra: HashSet<String>,
    ignored: HashSet<String>,
}

impl GameCatalog {
    pub fn new(extra: &[String], ignored: &[String]) -> Self {
        let lower = |v: &[String]| v.iter().map(|s| s.trim().to_lowercase()).collect();
        Self {
            known: KNOWN
                .iter()
                .map(|(exe, name)| (exe.to_string(), name.to_string()))
                .collect(),
            extra: lower(extra),
            ignored: lower(ignored),
        }
    }

    pub fn classify(&self, p: &ProcessFacts, stores: &Stores) -> Verdict {
        let file = p.file_name.to_lowercase();
        if file.is_empty() || self.ignored.contains(&file) {
            return Verdict::No;
        }
        let steam_app_id = p
            .env("SteamAppId")
            .or_else(|| p.env("SteamGameId"))
            .filter(|id| !id.is_empty() && id != "0");
        let proton = p.env("STEAM_COMPAT_DATA_PATH").is_some();
        // For Wine/Proton the interesting process is the Windows executable being run.
        let wine = wine_target(p);
        let runtime = if proton {
            Runtime::Proton
        } else if wine.is_some() || p.env("WINEPREFIX").is_some() {
            Runtime::Wine
        } else {
            Runtime::Native
        };
        let (eff_file, eff_path) = match &wine {
            Some((f, path)) => (f.clone(), unix_path(p, path)),
            None => (
                p.file_name.clone(),
                p.exe.clone().unwrap_or_default().replace('\\', "/"),
            ),
        };
        let effective = eff_file.to_lowercase();
        if self.ignored.contains(&effective) {
            return Verdict::No;
        }
        let stem = stem_of(&eff_file).to_owned();
        let game = |name: Option<String>, why| {
            Verdict::Game(Classification {
                name: name.unwrap_or_else(|| plain_unreal(&stem).to_owned()),
                why,
                file: eff_file.clone(),
                runtime,
                steam_app_id: steam_app_id.clone(),
            })
        };
        let known = self.known.get(&effective).filter(|_| {
            !["java", "java.exe", "javaw.exe"].contains(&effective.as_str()) || is_minecraft(p)
        });

        if self.extra.contains(&file) || self.extra.contains(&effective) {
            let name = known.cloned().or_else(|| match shelf(&eff_path, stores) {
                Shelf::Game(found) => found.name,
                _ => None,
            });
            return game(name, Evidence::Added);
        }
        if let Some(title) = known {
            // Where it comes from says more than being on a list.
            let why = match shelf(&eff_path, stores) {
                Shelf::Game(found) => found.why,
                _ => Evidence::Known,
            };
            return game(Some(title.clone()), why);
        }
        if EXCLUDED_PARTS.iter().any(|part| effective.contains(part))
            || is_runtime_helper(&effective)
            || NOT_GAMES.contains(&plain_name(&effective).as_str())
        {
            return Verdict::No;
        }
        match shelf(&eff_path, stores) {
            Shelf::Game(found) => return game(found.name, found.why),
            Shelf::Tool => return Verdict::No,
            Shelf::Empty => {}
        }
        if belongs_to_system(&eff_path.to_lowercase()) || effective.starts_with("steam") {
            return Verdict::No;
        }
        // Launchers of Linux leave their variables to the games.
        if let Some(found) = crate::stores::from_launcher(p) {
            return game(found.name, found.why);
        }
        if let Some(id) = &steam_app_id {
            return game(stores.steam_app(id), Evidence::Steam);
        }
        if eff_path.is_empty() {
            return Verdict::No;
        }
        Verdict::Open {
            name: plain_unreal(&stem).to_owned(),
            file: eff_file,
            runtime,
            real: eff_path.into(),
        }
    }
}

enum Shelf {
    Game(Found),
    /// Sold in a store, but not a game.
    Tool,
    Empty,
}

/// Which store the program lies in.
fn shelf(path: &str, stores: &Stores) -> Shelf {
    let lower = path.to_lowercase();
    // Longer or shorter in lower case only with rare letters; then the folder is not cut.
    let original = if lower.len() == path.len() {
        path
    } else {
        &lower
    };
    let marked = LIBRARY_MARKERS.iter().find_map(|(marker, why)| {
        let at = lower.find(marker)?;
        let folder = original.get(at + marker.len()..)?.split_once('/')?.0;
        Some((*marker, *why, at, folder))
    });
    let Some((marker, why, at, folder)) = marked else {
        return stores.owner(path).map_or(Shelf::Empty, Shelf::Game);
    };
    let plain = folder.to_lowercase();
    if folder.is_empty()
        || NON_GAME_FOLDERS.iter().any(|n| plain.starts_with(n))
        || STORE_TOOLS.contains(&plain.as_str())
    {
        return Shelf::Tool;
    }
    let mut name = None;
    if marker == STEAM_MARKER {
        let library = original.get(..at + "/steamapps".len()).unwrap_or_default();
        let (title, tool) = stores.steam_folder(library, folder);
        if tool {
            return Shelf::Tool;
        }
        name = title;
    } else if let Some(found) = stores.owner(path) {
        return Shelf::Game(found);
    } else if let Some(found) = crate::stores::beside(path.as_ref()) {
        name = found.name;
    }
    let name = name.or_else(|| Some(folder.to_owned()));
    Shelf::Game(Found { name, why })
}

fn stem_of(file: &str) -> &str {
    file.rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
        .map_or(file, |(s, _)| s)
}

/// `Game-Win64-Shipping` is how Unreal calls the program of `Game`.
pub fn plain_unreal(stem: &str) -> &str {
    let lower = stem.to_ascii_lowercase();
    [
        "-win64-shipping",
        "-wingdk-shipping",
        "-win32-shipping",
        "-linux-shipping",
    ]
    .iter()
    .find_map(|end| stem.get(..lower.strip_suffix(end)?.len()))
    .filter(|s| !s.is_empty())
    .unwrap_or(stem)
}

/// Where a program of Wine lies on the disk.
fn unix_path(p: &ProcessFacts, path: &str) -> String {
    let mut chars = path.chars();
    let (Some(letter), Some(':')) = (chars.next(), chars.next()) else {
        return path.to_owned();
    };
    let rest = chars.as_str();
    if letter.eq_ignore_ascii_case(&'z') {
        return rest.to_owned();
    }
    let prefix = p.env("WINEPREFIX").or_else(|| {
        let data = p.env("STEAM_COMPAT_DATA_PATH")?;
        Some(format!("{data}/pfx"))
    });
    match prefix {
        Some(prefix) if letter.eq_ignore_ascii_case(&'c') => format!("{prefix}/drive_c{rest}"),
        Some(prefix) => format!("{prefix}/dosdevices/{}:{rest}", letter.to_ascii_lowercase()),
        None => path.to_owned(),
    }
}

/// The program itself on this disk; under Wine not its loader.
pub fn real_program(p: &ProcessFacts) -> Option<String> {
    match wine_target(p) {
        Some((_, path)) => Some(unix_path(p, &path)),
        None => p.exe.clone(),
    }
}

/// Titles from the list above for programs that can be nothing else.
pub fn known_title(file: &str) -> Option<&'static str> {
    let file = file.trim().to_lowercase();
    let mut known = KNOWN.iter().filter(|(exe, _)| !is_runtime(exe));
    known.find(|(exe, _)| *exe == file).map(|(_, name)| *name)
}

/// Programs that run games of others, so their icon says nothing about the game.
pub fn is_runtime(file: &str) -> bool {
    const RUNTIMES: &[&str] = &[
        "java",
        "javaw",
        "electron",
        "nw",
        "love",
        "lovec",
        "mono",
        "dotnet",
        "node",
        "ruby",
        "wscript",
        "mshta",
        "dosbox",
        "dosbox-x",
        "scummvm",
        "retroarch",
        "adl",
        "gamelaunchhelper",
        "flashplayer",
    ];
    let name = plain_name(file);
    RUNTIMES.contains(&name.as_str())
        || ["python", "wine", "proton", "godot_v", "flashplayer"]
            .iter()
            .any(|p| name.starts_with(p))
}

/// Mods replace the program, but the files of the game and its folder stay.
fn is_minecraft(p: &ProcessFacts) -> bool {
    p.cmd.iter().any(|a| {
        let a = a.replace('\\', "/").to_lowercase();
        ["net.minecraft", "com/mojang/minecraft", "--gamedir"]
            .iter()
            .any(|part| a.contains(part))
    })
}

/// Children of a game inherit its variables, also the tools of the system and of Wine.
fn belongs_to_system(path: &str) -> bool {
    ["/usr/", "/bin/", "/sbin/", "/lib"]
        .iter()
        .any(|p| path.starts_with(p))
        || ["/windows/", "/pressure-vessel/", "/steam-runtime"]
            .iter()
            .any(|p| path.contains(p))
}

/// Name of the program for a list the user picks from; helpers of the system are left out.
pub fn program(p: &ProcessFacts) -> Option<String> {
    let file = wine_target(p).map_or_else(|| p.file_name.clone(), |(file, _)| file);
    (!file.is_empty() && !is_runtime_helper(&file.to_lowercase())).then_some(file)
}

fn is_runtime_helper(file: &str) -> bool {
    const EXACT: &[&str] = &[
        "bash",
        "sh",
        "explorer.exe",
        "services.exe",
        "winedevice.exe",
        "plugplay.exe",
        "rpcss.exe",
        "tabtip.exe",
        "conhost.exe",
        "start.exe",
        "svchost.exe",
        "wineboot.exe",
    ];
    const PREFIX: &[&str] = &[
        "reaper",
        "pressure-vessel",
        "srt-bwrap",
        "wineserver",
        "wine64-preloader",
        "wine-preloader",
        "proton",
        "python",
        "steam-runtime",
    ];
    EXACT.contains(&file) || PREFIX.iter().any(|h| file.starts_with(h))
}

/// `(file name, full path)` of the Windows executable a Wine loader runs.
fn wine_target(p: &ProcessFacts) -> Option<(String, String)> {
    let loader = p.file_name.to_lowercase();
    if !(loader.starts_with("wine") || loader.ends_with("-preloader")) {
        return None;
    }
    let candidate = p.cmd.iter().find(|a| a.to_lowercase().ends_with(".exe"))?;
    let path = candidate.replace('\\', "/");
    let file = path.rsplit('/').next()?.to_owned();
    Some((file, path))
}

/// Titles with a protection system that leaves no trace next to the program.
const PROTECTED: &[&str] = &[
    "bf6.exe",
    "cod.exe",
    "cs2",
    "cs2.exe",
    "csgo_linux64",
    "deadlock.exe",
    "project8.exe",
    "destiny2.exe",
    "diablo iv.exe",
    "dota2",
    "dota2.exe",
    "genshinimpact.exe",
    "gta5.exe",
    "gta5_enhanced.exe",
    "helldivers2.exe",
    "league of legends.exe",
    "marvel-win64-shipping.exe",
    "overwatch.exe",
    "robloxplayerbeta.exe",
    "rocketleague.exe",
    "starrail.exe",
    "valorant-win64-shipping.exe",
    "wow.exe",
    "wowclassic.exe",
    "zenlesszonezero.exe",
];

/// Files and folders of protection systems in the folder of a game.
const PROTECTION: &[&str] = &[
    "AntiCheatExpert",
    "BattlEye",
    "EAAntiCheat.GameServiceLauncher.exe",
    "EasyAntiCheat",
    "GameGuard",
    "start_protected_game.exe",
];

/// Folders with many programs: what lies in them belongs to no single game.
const SHARED_FOLDERS: &[&str] = &[
    "common",
    "drive_c",
    "ea games",
    "epic games",
    "games",
    "program files",
    "program files (x86)",
    "riot games",
    "xboxgames",
];

/// Whether the game has a protection system. Looks only at names on the disk; `program` is
/// often a few folders below the one with the game.
pub fn is_protected(file: &str, program: &Path) -> bool {
    const LEVELS: usize = 5;
    let own = |folder: &&Path| {
        folder
            .file_name()
            .is_some_and(|n| !SHARED_FOLDERS.contains(&n.to_string_lossy().to_lowercase().as_str()))
    };
    PROTECTED.contains(&file.to_lowercase().as_str())
        || program
            .ancestors()
            .skip(1)
            .take(LEVELS)
            .take_while(own)
            .any(|folder| PROTECTION.iter().any(|p| folder.join(p).exists()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(c: &GameCatalog, p: &ProcessFacts) -> Option<Classification> {
        match c.classify(p, &Stores::default()) {
            Verdict::Game(game) => Some(game),
            _ => None,
        }
    }

    fn facts(file: &str, exe: &str) -> ProcessFacts {
        ProcessFacts {
            file_name: file.into(),
            exe: Some(exe.into()),
            ..ProcessFacts::default()
        }
    }

    #[test]
    fn known_titles_and_store_folders() {
        let c = GameCatalog::new(&[], &[]);
        let cs = check(&c, &facts("cs2.exe", r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"))
            .unwrap();
        assert_eq!(cs.name, "Counter-Strike 2");
        let hades = check(
            &c,
            &facts(
                "Hades2.exe",
                r"C:\Program Files (x86)\Steam\steamapps\common\Hades II\Ship\Hades2.exe",
            ),
        )
        .unwrap();
        assert_eq!(hades.name, "Hades II");
        let epic = check(
            &c,
            &facts(
                "RocketLeague.exe",
                r"C:\Program Files\Epic Games\rocketleague\Binaries\Win64\RocketLeague.exe",
            ),
        )
        .unwrap();
        assert_eq!(epic.name, "Rocket League");
    }

    #[test]
    fn launchers_helpers_and_tools_are_not_games() {
        let c = GameCatalog::new(&[], &[]);
        for (file, exe) in [
            ("steam.exe", r"C:\Program Files (x86)\Steam\steam.exe"),
            (
                "EpicGamesLauncher.exe",
                r"C:\Program Files\Epic Games\Launcher\EpicGamesLauncher.exe",
            ),
            (
                "UnityCrashHandler64.exe",
                r"D:\steamapps\common\Some Game\UnityCrashHandler64.exe",
            ),
            (
                "EasyAntiCheat_EOS.exe",
                r"D:\steamapps\common\Some Game\EasyAntiCheat_EOS.exe",
            ),
            (
                "vc_redist.x64.exe",
                r"D:\steamapps\common\Steamworks Shared\_CommonRedist\vc_redist.x64.exe",
            ),
            (
                "RiotClientServices.exe",
                r"C:\Riot Games\Riot Client\RiotClientServices.exe",
            ),
            (
                "BongoCat.exe",
                r"C:\Program Files (x86)\Steam\steamapps\common\BongoCat\BongoCat.exe",
            ),
            (
                "wallpaper64.exe",
                r"D:\steamapps\common\wallpaper_engine\wallpaper64.exe",
            ),
            ("notepad.exe", r"C:\Windows\notepad.exe"),
            ("javaw.exe", r"C:\Program Files\Java\bin\javaw.exe"),
        ] {
            assert_eq!(check(&c, &facts(file, exe)), None, "{file}");
        }
    }

    #[test]
    fn tools_started_by_a_steam_game_are_not_games() {
        let c = GameCatalog::new(&[], &[]);
        let inherited = |file: &str, exe: &str| {
            let mut p = facts(file, exe);
            p.environ = vec!["SteamAppId=480".into()];
            check(&c, &p).map(|c| c.name)
        };
        let elsewhere = inherited("game.x86_64", "/mnt/games/game/game.x86_64");
        assert_eq!(elsewhere.as_deref(), Some("game.x86_64"));
        let tool = "/usr/libexec/gstreamer-1.0/gst-plugin-scanner";
        assert_eq!(inherited("gst-plugin-scanner", tool), None);
        let mut wine = facts("wine64-preloader", "/opt/wine/bin/wine64-preloader");
        wine.environ = vec!["SteamAppId=480".into()];
        wine.cmd = vec![r"C:\windows\system32\xalia.exe".into()];
        assert_eq!(check(&c, &wine), None);
        wine.cmd = vec![r"Z:\games\game.exe".into()];
        assert_eq!(check(&c, &wine).unwrap().name, "game");
    }

    #[test]
    fn user_lists_override_heuristics() {
        let c = GameCatalog::new(&["MyIndie.EXE".into()], &["cs2.exe".into()]);
        assert_eq!(
            check(&c, &facts("myindie.exe", r"C:\x\myindie.exe"))
                .unwrap()
                .name,
            "myindie"
        );
        assert_eq!(check(&c, &facts("cs2.exe", r"C:\x\cs2.exe")), None);
        // Someone who does want to record a desktop pet can still ask for it.
        let c = GameCatalog::new(&["bongocat.exe".into()], &[]);
        let cat = facts("BongoCat.exe", r"C:\steamapps\common\BongoCat\BongoCat.exe");
        assert_eq!(check(&c, &cat).unwrap().name, "BongoCat");
    }

    #[test]
    fn minecraft_needs_its_command_line() {
        let c = GameCatalog::new(&[], &[]);
        let mut p = facts("javaw.exe", r"C:\Java\bin\javaw.exe");
        p.cmd = vec!["javaw.exe".into(), "net.minecraft.client.main.Main".into()];
        assert_eq!(check(&c, &p).unwrap().name, "Minecraft");
    }

    #[test]
    fn proton_game_from_environment() {
        let c = GameCatalog::new(&[], &[]);
        let p = ProcessFacts {
            file_name: "wine64-preloader".into(),
            exe: Some(
                "/home/u/.local/share/Steam/steamapps/common/Proton 9.0/files/bin/wine64-preloader"
                    .into(),
            ),
            cmd: vec![
                r"Z:\home\u\.local\share\Steam\steamapps\common\Cool Game\Game-Win64-Shipping.exe"
                    .into(),
            ],
            environ: vec![
                "SteamAppId=123456".into(),
                "STEAM_COMPAT_DATA_PATH=/home/u/.local/share/Steam/steamapps/compatdata/123456"
                    .into(),
            ],
        };
        let g = check(&c, &p).unwrap();
        assert_eq!(g.runtime, Runtime::Proton);
        assert_eq!(g.steam_app_id.as_deref(), Some("123456"));
        assert_eq!(g.name, "Cool Game");
        // Steam runtime helpers with SteamAppId are not games.
        let reaper = ProcessFacts {
            file_name: "reaper".into(),
            environ: vec!["SteamAppId=123456".into()],
            ..ProcessFacts::default()
        };
        assert_eq!(check(&c, &reaper), None);
    }

    #[test]
    fn protected_games_are_known_by_name_or_by_their_files() {
        assert!(is_protected("CS2.exe", Path::new("")));
        assert!(!is_protected("witcher3.exe", Path::new("")));
        let dir = tempfile::tempdir().unwrap();
        let common = dir.path().join("steamapps/common");
        let deep = "Shooter/Shooter/Binaries/Win64";
        std::fs::create_dir_all(common.join(deep)).unwrap();
        std::fs::create_dir_all(common.join("Other")).unwrap();
        std::fs::create_dir_all(common.join("Shooter/EasyAntiCheat")).unwrap();
        // Of no single game.
        std::fs::create_dir_all(common.join("BattlEye")).unwrap();
        let check = |place: &str| is_protected("a.exe", &common.join(place).join("a.exe"));
        assert!(check(deep));
        assert!(!check("Other"));
    }

    fn open(p: &ProcessFacts) -> bool {
        let verdict = GameCatalog::new(&[], &[]).classify(p, &Stores::default());
        matches!(verdict, Verdict::Open { .. })
    }

    #[test]
    fn says_where_a_game_comes_from() {
        let c = GameCatalog::new(&["my.exe".into()], &[]);
        for (file, exe, why) in [
            (
                "cs2.exe",
                r"D:\steamapps\common\Counter-Strike\cs2.exe",
                Evidence::Steam,
            ),
            ("cs2.exe", r"D:\cs2.exe", Evidence::Known),
            ("a.exe", r"D:\XboxGames\Las\Content\a.exe", Evidence::Xbox),
            (
                "a.exe",
                r"C:\Program Files\EA Games\Las\a.exe",
                Evidence::Ea,
            ),
            ("my.exe", r"D:\Riot Games\Las\my.exe", Evidence::Added),
        ] {
            assert_eq!(check(&c, &facts(file, exe)).unwrap().why, why, "{exe}");
        }
    }

    #[test]
    fn ordinary_programs_are_never_asked_about() {
        for (file, exe) in [
            (
                "chrome.exe",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            ),
            ("firefox", "/usr/lib/firefox/firefox"),
            ("vlc", "/snap/vlc/1/usr/bin/vlc"),
            (
                "PotPlayerMini64.exe",
                r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe",
            ),
            (
                "Discord.exe",
                r"C:\Users\u\AppData\Local\Discord\app-1\Discord.exe",
            ),
            ("Code.exe", r"D:\Apps\VS Code\Code.exe"),
            ("blender.exe", r"C:\Program Files\Blender\blender.exe"),
            ("POWERPNT.EXE", r"C:\Program Files\Office\POWERPNT.EXE"),
            (
                "VirtualBoxVM.exe",
                r"C:\Program Files\Oracle\VirtualBoxVM.exe",
            ),
            ("mstsc.exe", r"C:\Windows\System32\mstsc.exe"),
            ("steam", "/home/u/.local/share/Steam/ubuntu12_32/steam"),
            ("obs64.exe", r"D:\obs\bin\64bit\obs64.exe"),
            ("UbisoftConnect.exe", r"C:\Ubisoft\UbisoftConnect.exe"),
            (
                "LeagueClientUx.exe",
                r"C:\Riot Games\League of Legends\LeagueClientUx.exe",
            ),
            (
                "UnrealEditor.exe",
                r"D:\Epic Games\UE_5.7\Engine\UnrealEditor.exe",
            ),
            ("javaw.exe", r"C:\Java\bin\javaw.exe"),
            ("Paint.exe", r"C:\Windows\Paint.exe"),
            ("tajny.exe", ""),
        ] {
            let p = facts(file, exe);
            assert!(!open(&p), "{file}");
            assert_eq!(check(&GameCatalog::new(&[], &[]), &p), None, "{file}");
        }
        assert!(open(&facts("Ship.exe", r"D:\Games\Ship\Ship.exe")));
        assert!(open(&facts("ship", "/home/u/games/ship/ship")));
    }

    #[test]
    fn modded_minecraft_and_servers_of_other_programs() {
        let c = GameCatalog::new(&[], &[]);
        for (file, line, expected) in [
            (
                "java",
                r"java -cp /x/com/mojang/minecraft/1.21/client.jar Knot",
                true,
            ),
            ("javaw.exe", r"javaw --gameDir C:\games\.mc", true),
            ("java.exe", "java -jar server.jar", false),
        ] {
            let mut p = facts(file, "/opt/java/bin/java");
            p.cmd = vec![line.into()];
            assert_eq!(check(&c, &p).is_some(), expected, "{line}");
        }
    }

    #[test]
    fn games_of_linux_get_the_names_of_their_stores() {
        let home = tempfile::tempdir().unwrap();
        let steam = home.path().join(".local/share/Steam");
        let game = steam.join("steamapps/common/chlodna_dolina");
        std::fs::create_dir_all(&game).unwrap();
        let manifest = "\"AppState\"\n{\n\"appid\" \"4242\"\n\"name\" \"Chłodna Dolina\"\n\"installdir\" \"chlodna_dolina\"\n}";
        std::fs::write(steam.join("steamapps/appmanifest_4242.acf"), manifest).unwrap();
        let steam_only = Stores::with(Vec::new(), vec![steam.clone()]);
        let place = std::fs::canonicalize(&game).unwrap();
        assert_eq!(steam_only.steam_folders(4242), [place]);
        assert!(steam_only.steam_folders(424).is_empty());
        let stores = Stores::with(vec![], vec![steam.clone()]);
        let c = GameCatalog::new(&[], &[]);
        let name = |p: &ProcessFacts| match c.classify(p, &stores) {
            Verdict::Game(g) => (g.name, g.why, g.runtime),
            other => panic!("{other:?}"),
        };
        let unix = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
        let native = facts("valley.x86_64", &unix(&game.join("valley.x86_64")));
        let expected = "Chłodna Dolina".to_owned();
        assert_eq!(
            name(&native),
            (expected.clone(), Evidence::Steam, Runtime::Native)
        );
        // Proton, also when the game was installed inside its prefix.
        let mut proton = facts("wine64-preloader", "/opt/proton/files/bin/wine64-preloader");
        proton.environ = vec![
            "SteamAppId=4242".into(),
            "STEAM_COMPAT_DATA_PATH=/not/here/4242".into(),
        ];
        for exe in [
            format!("Z:{}", unix(&game.join("bin/valley.exe"))),
            r"C:\Games\valley.exe".into(),
        ] {
            proton.cmd = vec![exe];
            assert_eq!(
                name(&proton),
                (expected.clone(), Evidence::Steam, Runtime::Proton)
            );
        }
        let mut lutris = facts("wine64", "/opt/wine/bin/wine64");
        lutris.cmd = vec!["wine64".into(), r"C:\game\game.exe".into()];
        lutris.environ = vec![
            "WINEPREFIX=/not/here".into(),
            "LUTRIS_GAME_UUID=1".into(),
            "GAME_NAME=Old Game".into(),
        ];
        assert_eq!(
            name(&lutris),
            ("Old Game".into(), Evidence::Lutris, Runtime::Wine)
        );
        // The tools of Wine have the same variables.
        lutris.cmd = vec![r"C:\windows\system32\winecfg.exe".into()];
        assert_eq!(c.classify(&lutris, &stores), Verdict::No);
    }

    #[test]
    fn programs_of_wine_have_a_place_on_the_disk() {
        let mut p = ProcessFacts::default();
        assert_eq!(unix_path(&p, "Z:/games/a.exe"), "/games/a.exe");
        assert_eq!(unix_path(&p, "/games/a.exe"), "/games/a.exe");
        assert_eq!(unix_path(&p, "C:/a.exe"), "C:/a.exe");
        p.environ = vec!["STEAM_COMPAT_DATA_PATH=/data/1".into()];
        assert_eq!(unix_path(&p, "C:/a.exe"), "/data/1/pfx/drive_c/a.exe");
        assert_eq!(unix_path(&p, "E:/a.exe"), "/data/1/pfx/dosdevices/e:/a.exe");
    }

    #[test]
    fn names_of_unreal_lose_their_ending() {
        assert_eq!(plain_unreal("Ship-Win64-Shipping"), "Ship");
        assert_eq!(plain_unreal("Ship"), "Ship");
        assert_eq!(plain_unreal("-Win64-Shipping"), "-Win64-Shipping");
    }
}
