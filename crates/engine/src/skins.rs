//! A skin in a file of its own, to give to somebody. A file from somebody is not trusted: it
//! is small, it is text, every key in it is known and every value is checked. It can name a
//! font, but no file, address or code, and nothing is loaded because of it.
use medalcraft_core::look::{Skin, Table, Value, skin_name};
use serde::Serialize;
use std::{io::Read, path::Path};

/// End of the name of the file
pub const EXTENSION: &str = "medalcraft-skin";
/// A full skin takes less than 1 KB.
pub const LARGEST: u64 = 16 * 1024;
const VERSION: i64 = 1;

/// Why a file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Unreadable(String),
    TooLarge,
    /// Not a text, or not in this format
    NotASkin,
    /// Made by a later version of the program
    Newer,
    Name,
    /// The key with an unknown name or a wrong value
    Key(String),
}

#[derive(Serialize)]
struct File<'a> {
    medalcraft_skin: i64,
    name: &'a str,
    #[serde(flatten)]
    skin: &'a Skin,
}

pub fn write(path: &Path, name: &str, skin: &Skin) -> medalcraft_core::Result<()> {
    std::fs::write(path, to_text(name, skin)?)?;
    Ok(())
}

fn to_text(name: &str, skin: &Skin) -> medalcraft_core::Result<String> {
    let file = File {
        medalcraft_skin: VERSION,
        name,
        skin,
    };
    toml::to_string_pretty(&file)
        .map_err(|e| medalcraft_core::Error::config(format!("serialize a skin: {e}")))
}

/// The name and the skin.
pub fn read(path: &Path) -> Result<(String, Skin), Refused> {
    let unreadable = |e: std::io::Error| Refused::Unreadable(e.to_string());
    let mut bytes = Vec::new();
    // Not the size that the file claims: it could be something that never ends.
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let mut limited = file.take(LARGEST + 1);
    limited.read_to_end(&mut bytes).map_err(unreadable)?;
    from_bytes(&bytes)
}

fn from_bytes(bytes: &[u8]) -> Result<(String, Skin), Refused> {
    if bytes.len() as u64 > LARGEST {
        return Err(Refused::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Refused::NotASkin)?;
    let text = text.trim_start_matches('\u{feff}');
    let mut table: Table = toml::from_str(text).map_err(|_| Refused::NotASkin)?;
    match table.remove("medalcraft_skin") {
        Some(Value::Whole(VERSION)) => {}
        Some(Value::Whole(v)) if v > VERSION => return Err(Refused::Newer),
        _ => return Err(Refused::NotASkin),
    }
    let name = match table.remove("name") {
        Some(Value::Text(name)) => skin_name(&name),
        _ => None,
    };
    let name = name.ok_or(Refused::Name)?;
    let skin = Skin::strict(table).map_err(|key| Refused::Key(shown(&key)))?;
    Ok((name, skin))
}

/// The key comes from the file and goes to the screen.
fn shown(key: &str) -> String {
    let known = |c: &char| c.is_ascii_alphanumeric() || "_-".contains(*c);
    key.chars().filter(known).take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::{
        color::Rgb,
        look::{Mode, Palette},
    };

    fn skin() -> Skin {
        let mut skin = Skin {
            mode: Mode::Light,
            palette: Palette::Forest,
            accent: Some(Rgb(0x112233)),
            font: "system:Comic Sans MS".into(),
            text_size: 125,
            ..Skin::default()
        };
        skin.light.background = Some(Rgb(0xfafafa));
        skin
    }

    #[test]
    fn a_skin_there_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.medalcraft-skin");
        for skin in [skin(), Skin::default()] {
            write(&path, "Mój „skin” \"1\"", &skin).unwrap();
            assert_eq!(read(&path), Ok(("Mój „skin” \"1\"".into(), skin)));
            assert!(std::fs::metadata(&path).unwrap().len() < 1024);
        }
    }

    #[test]
    fn malformed_files_are_refused() {
        let head = "medalcraft_skin = 1\nname = \"x\"\n";
        let with = |more: &str| from_bytes(format!("{head}{more}").as_bytes());
        assert!(with("").is_ok());
        let not = |bytes: &[u8]| assert_eq!(from_bytes(bytes), Err(Refused::NotASkin));
        not(b"");
        not(b"\xff\xfe\x00\x01");
        not(b"MZ\x90\x00");
        not(b"name = \"x\"");
        not(b"medalcraft_skin = \"1\"\nname = \"x\"");
        not(b"medalcraft_skin = 0\nname = \"x\"");
        not(b"<svg onload=alert(1)>");
        not("[".repeat(10_000).as_bytes());
        not(format!("a = {}", "[".repeat(10_000)).as_bytes());
        not(format!("{head}name = \"twice\"").as_bytes());
        let newer = from_bytes(b"medalcraft_skin = 2\nname = \"x\"\nnew = 1");
        assert_eq!(newer, Err(Refused::Newer));
        let large = " ".repeat(LARGEST as usize + 1);
        assert_eq!(from_bytes(large.as_bytes()), Err(Refused::TooLarge));
        for name in ["\"\"", "5", "\"a\\u202Eb\"", "[]"] {
            let text = format!("medalcraft_skin = 1\nname = {name}");
            assert_eq!(from_bytes(text.as_bytes()), Err(Refused::Name), "{name}");
        }
        for (more, key) in [
            ("url = \"https://example.com\"", "url"),
            ("font = \"file:///c:/x.ttf\"", "font"),
            ("font = \"system:../x\"", "font"),
            ("accent = \"#12345g\"", "accent"),
            ("accent = 3", "accent"),
            ("side_bar = 100000", "side_bar"),
            ("text_size = 100.5", "text_size"),
            ("rounding = nan", "rounding"),
            ("mode = [\"dark\"]", "mode"),
            ("event = \"winter\"", "event"),
            ("skins = []", "skins"),
            ("\"<b>zły</b>\" = 1", "bzyb"),
            ("[dark]\ntext = \"#fff\"", "dark"),
        ] {
            assert_eq!(with(more), Err(Refused::Key(key.into())), "{more}");
        }
    }

    #[test]
    fn an_endless_or_missing_file_ends_quickly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(read(dir.path()), Err(Refused::Unreadable(_))));
        let missing = dir.path().join("x");
        assert!(matches!(read(&missing), Err(Refused::Unreadable(_))));
        let large = dir.path().join("large");
        std::fs::File::create(&large)
            .unwrap()
            .set_len(1 << 30)
            .unwrap();
        assert_eq!(read(&large), Err(Refused::TooLarge));
    }
}
