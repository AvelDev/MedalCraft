//! Lists of installed games in the registry and in the folder of Epic. Only reading.
use crate::stores::{Installed, epic_item, read_text, tidy};
use ::windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
            RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
        },
    },
    core::{HSTRING, PWSTR, w},
};
use medalcraft_core::detection::Evidence;
use std::{collections::HashSet, path::PathBuf};

struct Key(HKEY);

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the path is NUL-terminated and `key` is live; it is closed by `drop`.
        let status = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) };
        (status == ERROR_SUCCESS).then_some(Self(key))
    }

    fn children(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut name = [0u16; 256]; // the longest name of a key and its NUL
        for index in 0.. {
            let mut size = name.len() as u32;
            let text = Some(PWSTR(name.as_mut_ptr()));
            // SAFETY: `text` and `size` describe the live buffer.
            let status =
                unsafe { RegEnumKeyExW(self.0, index, text, &mut size, None, None, None, None) };
            if status != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..size as usize]));
        }
        out
    }

    fn text(&self, child: &str, value: &str) -> Option<String> {
        let (child, value) = (HSTRING::from(child), HSTRING::from(value));
        let mut buffer = [0u16; 1024];
        let mut size = size_of_val(&buffer) as u32;
        // SAFETY: `buffer` and `size` describe a live buffer; a longer value is an error.
        let status = unsafe {
            RegGetValueW(
                self.0,
                &child,
                &value,
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        (status == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&buffer[..end]))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed only here.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// 32-bit programs, and all launchers are such, have a branch of their own.
fn software(path: &str) -> impl Iterator<Item = Key> + '_ {
    [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE"),
        (HKEY_CURRENT_USER, "SOFTWARE"),
    ]
    .into_iter()
    .filter_map(move |(root, base)| Key::open(root, &format!(r"{base}\{path}")))
}

pub fn steam() -> Option<PathBuf> {
    Key::open(HKEY_CURRENT_USER, r"SOFTWARE\Valve")?
        .text("Steam", "SteamPath")
        .map(PathBuf::from)
}

/// The icon that Steam gives to an installed game.
pub fn steam_icon(id: u32) -> Option<PathBuf> {
    let icon = software(r"Microsoft\Windows\CurrentVersion\Uninstall")
        .find_map(|key| key.text(&format!("Steam App {id}"), "DisplayIcon"))?;
    // For some games this is the program itself, and that one is looked at anyway.
    let icon = icon.trim().trim_matches('"');
    icon.to_lowercase().ends_with(".ico").then(|| icon.into())
}

/// The launcher that removes a game is the one that installed it.
fn launcher(entry: &str, uninstall: &str) -> Option<Evidence> {
    let uninstall = uninstall.to_lowercase();
    if entry.starts_with("Riot Game ") {
        Some(Evidence::Riot)
    } else if uninstall.contains("battle.net") && uninstall.contains("--uid=") {
        Some(Evidence::BattleNet)
    } else if uninstall.contains("uplay://") || entry.starts_with("Uplay Install ") {
        Some(Evidence::Ubisoft)
    } else {
        None
    }
}

pub fn installed() -> Vec<Installed> {
    let mut out = Vec::new();
    for key in software(r"GOG.com\Games") {
        for game in key.children() {
            let (folder, name) = (key.text(&game, "path"), key.text(&game, "gameName"));
            // An addition lies in the folder of its game.
            if key.text(&game, "dependsOn").is_none()
                && let (Some(folder), Some(name)) = (folder, name)
            {
                let program = key.text(&game, "exe").unwrap_or_default();
                let new = Installed::new(&folder, &name, Evidence::Gog);
                out.extend(new.map(|n| n.with_picture(&program)));
            }
        }
    }
    for key in software(r"Microsoft\Windows\CurrentVersion\Uninstall") {
        for entry in key.children() {
            let uninstall = key.text(&entry, "UninstallString").unwrap_or_default();
            if let Some(why) = launcher(&entry, &uninstall)
                && let Some(folder) = key.text(&entry, "InstallLocation")
                && let Some(name) = key.text(&entry, "DisplayName")
            {
                let icon = key.text(&entry, "DisplayIcon").unwrap_or_default();
                out.extend(Installed::new(&folder, &name, why).map(|n| n.with_picture(&icon)));
            }
        }
    }
    for key in software(r"Ubisoft\Launcher\Installs") {
        for game in key.children() {
            let Some(folder) = key.text(&game, "InstallDir") else {
                continue;
            };
            let plain = folder.trim_end_matches(['/', '\\']);
            let name = plain.rsplit(['/', '\\']).next().unwrap_or_default();
            let new = Installed::new(&folder, name, Evidence::Ubisoft);
            // The name above is better than the one of a folder.
            out.extend(new.filter(|n| !out.iter().any(|o: &Installed| o.same_folder(n))));
        }
    }
    let data = std::env::var_os("ProgramData").map(PathBuf::from);
    let items =
        data.and_then(|d| std::fs::read_dir(d.join(r"Epic\EpicGamesLauncher\Data\Manifests")).ok());
    for file in items.into_iter().flatten().flatten().map(|f| f.path()) {
        if file.extension().is_some_and(|e| e == "item") {
            out.extend(read_text(&file).and_then(|t| epic_item(&t)));
        }
    }
    out
}

/// Programs that Windows took for games, as lower-case paths with forward slashes. The Game
/// Bar and the user can add others there, so this is only a hint.
pub fn marked() -> HashSet<String> {
    let Some(key) = Key::open(HKEY_CURRENT_USER, r"System\GameConfigStore\Children") else {
        return HashSet::new();
    };
    let children = key.children();
    let paths = children
        .iter()
        .filter_map(|c| key.text(c, "MatchedExeFullPath"));
    paths.map(|p| p.replace('\\', "/").to_lowercase()).collect()
}

/// Name of the product from the description of an exe file.
pub fn product(file: &str) -> Option<String> {
    let file = HSTRING::from(file);
    // SAFETY: the buffer has the size the system asked for, and the pointers it returns lead
    // into that buffer, which outlives them.
    let name = unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u32; size as usize / 4 + 1];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut text, mut length) = (std::ptr::null_mut(), 0);
        let block = data.as_ptr().cast();
        let languages = w!(r"\VarFileInfo\Translation");
        let found = VerQueryValueW(block, languages, &mut text, &mut length).as_bool();
        if !found || length < 4 {
            return None;
        }
        let language = *text.cast::<[u16; 2]>();
        let path = format!(
            r"\StringFileInfo\{:04x}{:04x}\ProductName",
            language[0], language[1]
        );
        if !VerQueryValueW(block, &HSTRING::from(path), &mut text, &mut length).as_bool() {
            return None;
        }
        let units = std::slice::from_raw_parts(text.cast::<u16>(), length as usize);
        String::from_utf16_lossy(units.split(|c| *c == 0).next()?)
    };
    // What engines write when the author did not change it.
    let empty = [
        "bootstrappackagedgame",
        "unreal engine",
        "unrealgame",
        "unity",
        "godot engine",
    ];
    tidy(&name).filter(|n| !empty.contains(&n.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_launchers_of_games_count() {
        let net = r#""C:\ProgramData\Battle.net\Agent\Blizzard Uninstaller.exe" --lang=plPL --uid=xx --displayname="X""#;
        assert_eq!(launcher("X", net), Some(Evidence::BattleNet));
        assert_eq!(launcher("Riot Game x.live", ""), Some(Evidence::Riot));
        let uplay = r#""C:\Ubisoft\UbisoftConnect.exe" uplay://uninstall/1"#;
        assert_eq!(launcher("1", uplay), Some(Evidence::Ubisoft));
        assert_eq!(launcher("7-Zip", r"C:\7-Zip\Uninstall.exe"), None);
    }

    #[test]
    fn reads_this_computer_without_failing() {
        let _ = (installed(), marked(), steam());
        let shell = std::env::var("SystemRoot").unwrap() + r"\explorer.exe";
        assert!(product(&shell).is_some());
        assert_eq!(product(r"C:\not\here.exe"), None);
    }
}
