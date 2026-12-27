//! Games outside the stores and lists: files of a game engine next to the program, the way
//! it uses the screen and the graphics card. Nothing here touches the program itself.
use crate::{catalog::plain_unreal, stores::tidy};
use std::path::Path;

/// Use of the 3D part of the graphics card, in percent. Measured on an RTX 4070: a film in
/// 4K drawn over the whole screen takes about 3, so more is needed from a program without
/// any other trace of a game.
const DRAWS: f32 = 2.0;
const DRAWS_A_LOT: f32 = 10.0;
/// Films are decoded by a part of the card that games leave alone.
const DECODES: f32 = 1.0;
/// Questions disturb, so the program has to look like a game for a while.
pub const SURE_AFTER: u32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub draws: f32,
    pub decodes: f32,
}

/// What lies next to a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Traces {
    /// Unity, Unreal, Godot and others.
    pub engine: bool,
    /// A browser or a program made of one, so never a game to ask about.
    pub web: bool,
    /// Title written by the engine.
    pub title: Option<String>,
}

/// `program` is a real path on this computer.
pub fn look(program: &Path) -> Traces {
    let (Some(folder), Some(file)) = (program.parent(), program.file_name()) else {
        return Traces::default();
    };
    let file = file.to_string_lossy();
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".x86_64"))
        .unwrap_or(&file);
    let has = |names: &[&str]| names.iter().any(|n| folder.join(n).exists());
    let data = folder.join(format!("{stem}_Data"));
    let engine = has(&[
        "UnityPlayer.dll",
        "UnityPlayer.so",
        "steam_api64.dll",
        "steam_api.dll",
        "libsteam_api.so",
        "EOSSDK-Win64-Shipping.dll",
        "data.win",       // GameMaker
        "game.unx",       // GameMaker on Linux
        "renpy",          // Ren'Py
        "js/rpg_core.js", // RPG Maker, inside a small browser
        "www/js/rpg_core.js",
        "js/rmmz_core.js",
    ]) || data.is_dir()
        || folder.join(format!("{stem}.pck")).is_file() // Godot
        || plain_unreal(stem) != stem;
    let web = !engine
        && has(&[
            "chrome_100_percent.pak",
            "chrome_proxy.exe",
            "icudtl.dat",
            "libcef.dll",
            "libcef.so",
            "xul.dll",
            "libxul.so",
        ]);
    // The company and the title, one on a line.
    let title =
        crate::stores::read_text(&data.join("app.info")).and_then(|t| tidy(t.lines().nth(1)?));
    Traces { engine, web, title }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judgement {
    Game,
    /// Maybe a game: ask when it stays so.
    Maybe,
    No,
}

/// What was known before the program did anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// Files of a game engine.
    Engine,
    /// Windows took it for a game. It is wrong now and then, so this alone is not enough.
    Marked,
    None,
}

/// `whole_screen` is `None` where windows of others cannot be seen (Wayland); `load` is
/// `None` when it is not known.
pub fn judge(hint: Hint, whole_screen: Option<bool>, load: Option<Load>) -> Judgement {
    let load = load.unwrap_or_default();
    let whole = whole_screen == Some(true);
    let film = load.decodes >= DECODES;
    match hint {
        Hint::Engine if whole || load.draws >= DRAWS => Judgement::Game,
        Hint::Marked if whole => Judgement::Game,
        _ if (whole || hint == Hint::Marked) && load.draws >= DRAWS_A_LOT && !film => {
            Judgement::Maybe
        }
        _ => Judgement::No,
    }
}

/// Time in nanoseconds that each client of a DRM device spent in the 3D and in the video
/// part of the card, from `/proc/<pid>/fdinfo` (Linux). The driver of NVIDIA tells nothing.
pub fn drm_time(fdinfo: &str) -> Option<(String, u64, u64)> {
    let mut client = None;
    let (mut draws, mut decodes) = (0, 0);
    for line in fdinfo.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let time = || value.trim().strip_suffix("ns")?.trim().parse::<u64>().ok();
        match key {
            "drm-client-id" => client = Some(value.trim().to_owned()),
            "drm-engine-gfx" | "drm-engine-render" | "drm-engine-gpu" => {
                draws += time().unwrap_or(0);
            }
            "drm-engine-dec" | "drm-engine-video" | "drm-engine-vcn" => {
                decodes += time().unwrap_or(0);
            }
            _ => {}
        }
    }
    client.map(|c| (c, draws, decodes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_and_browsers_leave_files() {
        let dir = tempfile::tempdir().unwrap();
        let of = |name: &str, files: &[&str], program: &str| {
            let folder = dir.path().join(name);
            for file in files {
                let path = folder.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "Company\nGreen Forest™\n").unwrap();
            }
            look(&folder.join(program))
        };
        let unity = of(
            "u",
            &["UnityPlayer.dll", "Forest_Data/app.info"],
            "Forest.exe",
        );
        assert!(unity.engine && !unity.web);
        assert_eq!(unity.title.as_deref(), Some("Green Forest"));
        assert!(of("ul", &["Forest_Data/app.info"], "Forest.x86_64").engine);
        assert!(of("g", &["game.pck"], "game.exe").engine);
        assert!(of("ue", &[], "Ship-Win64-Shipping.exe").engine);
        let maker = of("rpg", &["www/js/rpg_core.js", "icudtl.dat"], "Game.exe");
        assert!(maker.engine && !maker.web);
        let app = of("e", &["chrome_100_percent.pak", "icudtl.dat"], "Notes.exe");
        assert!(app.web && !app.engine);
        assert_eq!(of("n", &["readme.txt"], "program.exe"), Traces::default());
        assert_eq!(look(Path::new("")), Traces::default());
    }

    #[test]
    fn asks_only_about_what_looks_like_a_game() {
        use Hint::{Engine, Marked, None as Nothing};
        use Judgement::{Game, Maybe, No};
        let load = |draws, decodes| Some(Load { draws, decodes });
        for (hint, whole, load, expected) in [
            // A game in a window and one that covers the screen, before the first measure.
            (Engine, Some(false), load(4.0, 0.0), Game),
            (Engine, Some(true), None, Game),
            // Its window under Wayland cannot be seen.
            (Engine, None, load(30.0, 0.0), Game),
            // A program made with an engine that only waits.
            (Engine, Some(false), load(0.3, 0.0), No),
            (Engine, Some(false), None, No),
            // Windows takes some tools for games.
            (Marked, Some(true), None, Game),
            (Marked, Some(false), load(4.0, 0.0), No),
            (Marked, Some(false), load(40.0, 0.0), Maybe),
            // An unknown program over the whole screen: a game, a film, a presentation.
            (Nothing, Some(true), load(45.0, 0.0), Maybe),
            (Nothing, Some(true), load(3.0, 0.0), No),
            (Nothing, Some(true), load(25.0, 12.0), No),
            (Nothing, Some(true), None, No),
            // Modelling in a window.
            (Nothing, Some(false), load(80.0, 0.0), No),
            (Nothing, None, load(80.0, 0.0), No),
        ] {
            let got = judge(hint, whole, load);
            assert_eq!(got, expected, "{hint:?} {whole:?} {load:?}");
        }
    }

    #[test]
    fn reads_the_time_of_the_card() {
        let info = "pos:\t0\nflags:\t02100002\ndrm-driver:\tamdgpu\ndrm-client-id:\t42\n\
                    drm-engine-gfx:\t1500 ns\ndrm-engine-dec:\t7 ns\ndrm-memory-vram:\t9 KiB\n";
        assert_eq!(drm_time(info), Some(("42".into(), 1500, 7)));
        assert_eq!(drm_time("pos:\t0\nflags:\t02\n"), None);
        assert_eq!(
            drm_time("drm-client-id: 1\ndrm-engine-render: bad ns"),
            Some(("1".into(), 0, 0))
        );
    }
}
