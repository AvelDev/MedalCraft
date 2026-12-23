//! Game classification heuristics. Pure functions over process facts so they can be
//! tested with fixtures on any OS. A launcher is never a game by itself.
use medalcraft_core::detection::{GraphicsApi, Runtime};
use std::collections::{HashMap, HashSet};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classification {
    pub name: String,
    /// The program itself; under Wine the Windows one.
    pub file: String,
    pub runtime: Runtime,
    pub steam_app_id: Option<String>,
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
    ("javaw.exe", "Minecraft"), // only with a Minecraft command line, see below
    ("robloxplayerbeta.exe", "Roblox"),
    ("wow.exe", "World of Warcraft"),
    ("diablo iv.exe", "Diablo IV"),
    ("hearthstone.exe", "Hearthstone"),
    ("starcraft ii.exe", "StarCraft II"),
    ("thefinals.exe", "THE FINALS"),
    ("deltaforce-win64-shipping.exe", "Delta Force"),
    ("escapefromtarkov.exe", "Escape from Tarkov"),
    ("osu!.exe", "osu!"),
    ("hl2_linux", "Half-Life 2"),
    ("csgo_linux64", "Counter-Strike"),
    ("dota2", "Dota 2"),
    ("cs2", "Counter-Strike 2"),
];

/// Store library folders; the next path segment is the game's folder name.
const LIBRARY_MARKERS: &[&str] = &[
    "/steamapps/common/",
    "/epic games/",
    "/gog games/",
    "/gog galaxy/games/",
    "/riot games/",
    "/xboxgames/",
    "/ubisoft game launcher/games/",
    "/ea games/",
    "/heroic/",
    "/games/lutris/",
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

    pub fn classify(&self, p: &ProcessFacts) -> Option<Classification> {
        let file = p.file_name.to_lowercase();
        if file.is_empty() || self.ignored.contains(&file) {
            return None;
        }
        let env = |key: &str| {
            p.environ
                .iter()
                .find_map(|e| e.strip_prefix(key)?.strip_prefix('=').map(str::to_owned))
        };
        let steam_app_id = env("SteamAppId")
            .or_else(|| env("SteamGameId"))
            .filter(|id| !id.is_empty() && id != "0");
        let proton = env("STEAM_COMPAT_DATA_PATH").is_some();
        // For Wine/Proton the interesting process is the Windows executable being run.
        let wine = wine_target(p);
        let runtime = if proton {
            Runtime::Proton
        } else if wine.is_some() || env("WINEPREFIX").is_some() {
            Runtime::Wine
        } else {
            Runtime::Native
        };
        let (eff_file, eff_path) = match &wine {
            Some((f, path)) => (f.clone(), Some(path.clone())),
            None => (p.file_name.clone(), p.exe.clone()),
        };
        let effective = eff_file.to_lowercase();
        if self.ignored.contains(&effective) {
            return None;
        }
        let stem = eff_file
            .rsplit_once('.')
            .filter(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
            .map_or(eff_file.as_str(), |(s, _)| s)
            .to_owned();
        let make = |name: String| {
            Some(Classification {
                name,
                file: eff_file.clone(),
                runtime,
                steam_app_id: steam_app_id.clone(),
            })
        };

        if self.extra.contains(&file) || self.extra.contains(&effective) {
            return make(stem);
        }
        if let Some(title) = self.known.get(&effective) {
            if effective == "javaw.exe" {
                let is_minecraft = p
                    .cmd
                    .iter()
                    .any(|a| a.to_lowercase().contains("net.minecraft"));
                return is_minecraft.then(|| title.clone()).and_then(make);
            }
            return make(title.clone());
        }
        if EXCLUDED_PARTS.iter().any(|part| effective.contains(part))
            || is_runtime_helper(&effective)
        {
            return None;
        }
        let original_path = eff_path.unwrap_or_default().replace('\\', "/");
        let path = original_path.to_lowercase();
        for marker in LIBRARY_MARKERS {
            if let Some(idx) = path.find(marker) {
                let folder = original_path[idx + marker.len()..]
                    .split('/')
                    .next()
                    .unwrap_or("");
                let lower = folder.to_lowercase();
                if folder.is_empty()
                    || NON_GAME_FOLDERS.iter().any(|n| lower.starts_with(n))
                    || STORE_TOOLS.contains(&lower.as_str())
                {
                    return None;
                }
                return make(folder.to_owned());
            }
        }
        // Steam sets SteamAppId for games it launches (Linux, incl. Proton).
        if steam_app_id.is_some() && !effective.starts_with("steam") && !belongs_to_system(&path) {
            return make(stem);
        }
        None
    }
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

/// Graphics API hint from `/proc/<pid>/maps` (Linux). Unknown when nothing matches.
pub fn graphics_from_maps(maps: &str) -> GraphicsApi {
    let mut vulkan = false;
    let mut gl = false;
    for line in maps.lines() {
        let lower = line.to_lowercase();
        if lower.ends_with("/d3d11.dll")
            || lower.ends_with("/d3d12.dll")
            || lower.ends_with("/d3d9.dll")
            || lower.ends_with("/dxgi.dll")
        {
            return GraphicsApi::DirectX;
        }
        vulkan |= lower.contains("libvulkan.so");
        gl |= lower.contains("libgl.so") || lower.contains("libglx");
    }
    if vulkan {
        GraphicsApi::Vulkan
    } else if gl {
        GraphicsApi::OpenGl
    } else {
        GraphicsApi::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let cs = c
            .classify(&facts("cs2.exe", r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"))
            .unwrap();
        assert_eq!(cs.name, "Counter-Strike 2");
        let hades = c
            .classify(&facts(
                "Hades2.exe",
                r"C:\Program Files (x86)\Steam\steamapps\common\Hades II\Ship\Hades2.exe",
            ))
            .unwrap();
        assert_eq!(hades.name, "Hades II");
        let epic = c
            .classify(&facts(
                "RocketLeague.exe",
                r"C:\Program Files\Epic Games\rocketleague\Binaries\Win64\RocketLeague.exe",
            ))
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
            assert_eq!(c.classify(&facts(file, exe)), None, "{file}");
        }
    }

    #[test]
    fn tools_started_by_a_steam_game_are_not_games() {
        let c = GameCatalog::new(&[], &[]);
        let inherited = |file: &str, exe: &str| {
            let mut p = facts(file, exe);
            p.environ = vec!["SteamAppId=480".into()];
            c.classify(&p).map(|c| c.name)
        };
        let elsewhere = inherited("gra.x86_64", "/mnt/gry/gra/gra.x86_64");
        assert_eq!(elsewhere.as_deref(), Some("gra.x86_64"));
        let tool = "/usr/libexec/gstreamer-1.0/gst-plugin-scanner";
        assert_eq!(inherited("gst-plugin-scanner", tool), None);
        let mut wine = facts("wine64-preloader", "/opt/wine/bin/wine64-preloader");
        wine.environ = vec!["SteamAppId=480".into()];
        wine.cmd = vec![r"C:\windows\system32\xalia.exe".into()];
        assert_eq!(c.classify(&wine), None);
        wine.cmd = vec![r"Z:\gry\gra.exe".into()];
        assert_eq!(c.classify(&wine).unwrap().name, "gra");
    }

    #[test]
    fn user_lists_override_heuristics() {
        let c = GameCatalog::new(&["MyIndie.EXE".into()], &["cs2.exe".into()]);
        assert_eq!(
            c.classify(&facts("myindie.exe", r"C:\x\myindie.exe"))
                .unwrap()
                .name,
            "myindie"
        );
        assert_eq!(c.classify(&facts("cs2.exe", r"C:\x\cs2.exe")), None);
        // Someone who does want to record a desktop pet can still ask for it.
        let c = GameCatalog::new(&["bongocat.exe".into()], &[]);
        let cat = facts("BongoCat.exe", r"C:\steamapps\common\BongoCat\BongoCat.exe");
        assert_eq!(c.classify(&cat).unwrap().name, "BongoCat");
    }

    #[test]
    fn minecraft_needs_its_command_line() {
        let c = GameCatalog::new(&[], &[]);
        let mut p = facts("javaw.exe", r"C:\Java\bin\javaw.exe");
        p.cmd = vec!["javaw.exe".into(), "net.minecraft.client.main.Main".into()];
        assert_eq!(c.classify(&p).unwrap().name, "Minecraft");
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
        let g = c.classify(&p).unwrap();
        assert_eq!(g.runtime, Runtime::Proton);
        assert_eq!(g.steam_app_id.as_deref(), Some("123456"));
        assert_eq!(g.name, "Cool Game");
        // Steam runtime helpers with SteamAppId are not games.
        let reaper = ProcessFacts {
            file_name: "reaper".into(),
            environ: vec!["SteamAppId=123456".into()],
            ..ProcessFacts::default()
        };
        assert_eq!(c.classify(&reaper), None);
    }

    #[test]
    fn graphics_hints_from_maps() {
        let dx = "7f00-7f10 r-xp 0 08:01 1 /home/u/pfx/drive_c/windows/system32/d3d11.dll\n";
        assert_eq!(graphics_from_maps(dx), GraphicsApi::DirectX);
        let vk = "7f00 r-xp /usr/lib/x86_64-linux-gnu/libvulkan.so.1.3\n";
        assert_eq!(graphics_from_maps(vk), GraphicsApi::Vulkan);
        assert_eq!(
            graphics_from_maps("/usr/lib/libGLX_mesa.so.0"),
            GraphicsApi::OpenGl
        );
        assert_eq!(graphics_from_maps(""), GraphicsApi::Unknown);
    }
}
