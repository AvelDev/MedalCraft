//! Language of everything the user reads. The texts in the code are English; translations
//! come from `lang/<code>/LC_MESSAGES/medalcraft-desktop.po`, shared with the Slint files.
//! A text without a translation stays English.
use medalcraft_core::config::{LANGUAGES, UiSettings, language_for};
use std::{fmt::Display, path::Path};

/// Names of `LANGUAGES`, in the same order.
pub const NAMES: [&str; LANGUAGES.len()] = [
    "English (US)",
    "العربية",
    "български",
    "繁體中文",
    "简体中文",
    "Wikang Tagalog",
    "Français (FR)",
    "Ελληνικά",
    "Español (ES)",
    "Bahasa Indonesia",
    "日本語",
    "한국어",
    "Nederlands",
    "Deutsch",
    "Polski",
    "Português (BR)",
    "Русский",
    "Limba Română",
    "ภาษาไทย",
    "Türkçe",
    "Tiếng Việt",
    "Italiano",
];

/// Languages of the list that write a decimal point.
const POINT: [&str; 8] = ["en", "ar", "zh-Hant", "zh-Hans", "fil", "ja", "ko", "th"];

pub struct Catalog {
    code: &'static str,
    /// Which of the plural forms belongs to the number.
    plural: fn(usize) -> usize,
    /// In the order of `KEYS`; more than one text for a plural.
    texts: &'static [&'static [&'static str]],
}

#[allow(clippy::all, clippy::pedantic)]
mod table {
    use super::Catalog;
    include!(concat!(env!("OUT_DIR"), "/lang.rs"));
}
use table::{CATALOGS, KEYS};

#[cfg(not(test))]
mod chosen {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CHOSEN: AtomicUsize = AtomicUsize::new(0);
    pub fn get() -> usize {
        CHOSEN.load(Ordering::Relaxed)
    }
    pub fn set(index: usize) {
        CHOSEN.store(index, Ordering::Relaxed);
    }
}

/// Tests run side by side, each with its own language.
#[cfg(test)]
mod chosen {
    use std::cell::Cell;
    thread_local! {
        static CHOSEN: Cell<usize> = const { Cell::new(0) };
    }
    pub fn get() -> usize {
        CHOSEN.get()
    }
    pub fn set(index: usize) {
        CHOSEN.set(index);
    }
}

pub fn code() -> &'static str {
    LANGUAGES[chosen::get()]
}

fn catalog() -> Option<&'static Catalog> {
    CATALOGS.iter().find(|c| c.code == code())
}

/// For the texts made in Rust. Those in the windows follow after `show`.
pub fn choose(ui: &UiSettings) {
    chosen::set(ui.language_index());
}

/// The language for somebody without a settings file: chosen in the installer, else the first
/// one of the system that the interface has, else English.
pub fn first() -> &'static str {
    let program = std::env::current_exe().unwrap_or_default();
    let installed = installed(&program.with_file_name("language.ini"));
    installed
        .or_else(|| of_system(sys_locale::get_locales()))
        .unwrap_or(LANGUAGES[0])
}

/// From the file that installer/medalcraft.iss writes.
fn installed(file: &Path) -> Option<&'static str> {
    let text = std::fs::read_to_string(file).ok()?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("language="))
        .and_then(language_for)
}

fn of_system(locales: impl IntoIterator<Item = String>) -> Option<&'static str> {
    locales.into_iter().find_map(|l| language_for(&l))
}

/// For the texts in the windows. Slint takes the language of the system when it makes its
/// first component, so this comes after every new one.
pub fn show() {
    let code = catalog().map_or("", |c| c.code);
    if let Err(e) = slint::select_bundled_translation(code) {
        tracing::warn!(error = %e, code, "language not set");
    }
    choose_east_asian_fonts();
}

/// Fonts of the systems with Chinese characters. The first one draws what it can, because
/// the same character looks different in each language, and the next ones fill the gaps.
const EAST_ASIAN: [(&str, [&str; 2]); 4] = [
    ("zh-Hans", ["Microsoft YaHei UI", "Noto Sans CJK SC"]),
    ("zh-Hant", ["Microsoft JhengHei UI", "Noto Sans CJK TC"]),
    ("ja", ["Yu Gothic UI", "Noto Sans CJK JP"]),
    ("ko", ["Malgun Gothic", "Noto Sans CJK KR"]),
];

/// Slint asks the system for one font for all Chinese characters, without the language, and
/// leaves an empty place where that font has none: Windows gives one without the simplified.
fn choose_east_asian_fonts() {
    use slint::fontique_012::fontique::{FallbackKey, Script};
    let mut fonts = slint::fontique_012::shared_collection();
    let mut names = EAST_ASIAN;
    names.sort_by_key(|(language, _)| *language != code());
    let list = |fonts: &mut slint::fontique_012::fontique::Collection, names: &[&str]| {
        let found = names.iter().filter_map(|name| fonts.family_id(name));
        found.collect::<Vec<_>>()
    };
    let all: Vec<&str> = names.iter().flat_map(|(_, f)| *f).collect();
    let all = list(&mut fonts, &all);
    let japanese = list(&mut fonts, &EAST_ASIAN[2].1);
    for (script, own) in [(b"Hani", &all), (b"Hira", &japanese), (b"Kana", &japanese)] {
        // Nothing known here: what the system proposes stays.
        if !own.is_empty() {
            let key = FallbackKey::new(Script::from_bytes(*script), None);
            fonts.set_fallbacks(key, own.iter().copied());
        }
    }
}

fn forms(ctx: &str, id: &str) -> Option<(&'static Catalog, &'static [&'static str])> {
    let catalog = catalog()?;
    let at = KEYS.binary_search(&(ctx, id)).ok()?;
    let forms = catalog.texts[at];
    (!forms.is_empty()).then_some((catalog, forms))
}

pub fn get(ctx: &str, id: &'static str) -> &'static str {
    forms(ctx, id).map_or(id, |(_, f)| f[0])
}

pub fn plural(ctx: &str, one: &'static str, many: &'static str, n: usize) -> String {
    let text = match forms(ctx, one) {
        Some((catalog, forms)) => forms[(catalog.plural)(n).min(forms.len() - 1)],
        None if n == 1 => one,
        None => many,
    };
    fill(text, &[("n", &n)])
}

/// Puts the values in the places of their names, `{name}`. One pass, because a value, such
/// as the title of a clip, may have braces of its own.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        let name = &rest[start + 1..start + len];
        match values.iter().find(|(n, _)| *n == name) {
            Some((_, value)) => out.push_str(&value.to_string()),
            None => out.push_str(&rest[start..=start + len]),
        }
        rest = &rest[start + len + 1..];
    }
    out + rest
}

/// What stands before the fraction of a number.
pub fn point() -> &'static str {
    if POINT.contains(&code()) { "." } else { "," }
}

/// `1.5` as people write it.
pub fn decimal(number: &str) -> String {
    number.replace('.', point())
}

/// `tr!("Save clip")`, `tr!("Recording: {game}", game = name)`; `tr!("date" => "May")` when
/// one English text needs several translations.
macro_rules! tr {
    ($ctx:literal => $id:literal) => { $crate::gui::lang::get($ctx, $id) };
    ($id:literal) => { $crate::gui::lang::get("", $id) };
    ($ctx:literal => $id:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::gui::lang::fill(tr!($ctx => $id), &[$((stringify!($name), &$value)),+])
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::gui::lang::fill(tr!($id), &[$((stringify!($name), &$value)),+])
    };
}

/// `trn!("{n} clip", "{n} clips", 5)`
macro_rules! trn {
    ($ctx:literal => $one:literal, $many:literal, $n:expr) => {
        $crate::gui::lang::plural($ctx, $one, $many, $n)
    };
    ($one:literal, $many:literal, $n:expr) => {
        $crate::gui::lang::plural("", $one, $many, $n)
    };
}

/// Marks a text of a table for the translators; it is translated when it is used.
macro_rules! text_id {
    ($id:literal) => {
        $id
    };
}

pub(crate) use {text_id, tr, trn};

#[cfg(test)]
pub fn use_language(code: &str) {
    choose(&UiSettings {
        language: code.into(),
        ..UiSettings::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, path::Path};

    /// Placeholders of a text, sorted.
    fn places(text: &str) -> Vec<&str> {
        let mut found: Vec<&str> = text
            .split('{')
            .skip(1)
            .filter_map(|part| Some(part.split_once('}')?.0))
            .collect();
        found.sort_unstable();
        found
    }

    /// The literal at the beginning of `text` and what follows it.
    fn literal(text: &str) -> Option<(String, &str)> {
        let mut rest = text.trim_start().strip_prefix('"')?;
        let mut out = String::new();
        loop {
            let at = rest.find(['"', '\\'])?;
            out.push_str(&rest[..at]);
            if rest[at..].starts_with('"') {
                return Some((out, &rest[at + 1..]));
            }
            let escaped = &rest[at + 1..];
            // A line broken in the code goes on at its first letter.
            rest = match escaped.strip_prefix('\n') {
                Some(next) => next.trim_start(),
                None => {
                    out.push(escaped.chars().next()?);
                    &escaped[1..]
                }
            };
        }
    }

    /// Every text for translation in the code: its context and itself.
    fn used() -> BTreeSet<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut used = BTreeSet::new();
        for (folder, calls) in [
            ("ui", &["@tr("][..]),
            ("src/gui", &["tr!(", "trn!(", "text_id!("]),
        ] {
            for file in std::fs::read_dir(root.join(folder)).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() || path.ends_with("lang.rs") {
                    continue;
                }
                let code = std::fs::read_to_string(path).unwrap().replace('\r', "");
                for call in calls {
                    for (at, _) in code.match_indices(call) {
                        // `include_str!(` ends with `tr!(` too.
                        if code[..at].ends_with(|c: char| c == '_' || c.is_alphanumeric()) {
                            continue;
                        }
                        let Some((first, rest)) = literal(&code[at + call.len()..]) else {
                            continue;
                        };
                        let key = match rest.trim_start().strip_prefix("=>") {
                            Some(rest) => (first, literal(rest).unwrap().0),
                            None => (String::new(), first),
                        };
                        used.insert(key);
                    }
                }
            }
        }
        used
    }

    #[test]
    fn every_language_of_the_list_has_a_file_and_a_name() {
        let mut listed: Vec<&str> = LANGUAGES[1..].to_vec();
        listed.sort_unstable();
        let mut files: Vec<&str> = CATALOGS.iter().map(|c| c.code).collect();
        files.sort_unstable();
        assert_eq!(listed, files);
        let at = |code| NAMES[LANGUAGES.iter().position(|c| *c == code).unwrap()];
        assert_eq!(at("pl"), "Polski");
        assert_eq!(at("zh-Hans"), "简体中文");
        assert_eq!(at("it"), "Italiano");
    }

    #[test]
    fn files_have_the_texts_of_the_code_and_no_others() {
        let used = used();
        assert!(used.len() > 700, "{}", used.len());
        let known: BTreeSet<(String, String)> = KEYS
            .iter()
            .map(|(ctx, id)| ((*ctx).to_owned(), (*id).to_owned()))
            .collect();
        let missing: Vec<_> = used.difference(&known).collect();
        assert!(missing.is_empty(), "in no file: {missing:#?}");
        let old: Vec<_> = known.difference(&used).collect();
        assert!(old.is_empty(), "not used any more: {old:#?}");
    }

    #[test]
    fn polish_is_complete() {
        let polish = CATALOGS.iter().find(|c| c.code == "pl").unwrap();
        let missing: Vec<_> = KEYS
            .iter()
            .zip(polish.texts)
            .filter(|(_, t)| t.is_empty())
            .collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn translations_keep_the_placeholders() {
        for c in CATALOGS {
            assert_eq!(c.texts.len(), KEYS.len());
            for ((_, id), forms) in KEYS.iter().zip(c.texts) {
                for text in *forms {
                    // A form for exactly one or two things may do without the number.
                    let wordy = forms.len() > 1 && !text.contains("{n}");
                    if !wordy {
                        assert_eq!(places(text), places(id), "{}: {id} / {text}", c.code);
                    }
                }
            }
        }
    }

    #[test]
    fn plural_rules_point_at_existing_forms() {
        for c in CATALOGS {
            let last = (0..=200).map(c.plural).max().unwrap();
            for ((_, id), forms) in KEYS.iter().zip(c.texts) {
                if id.contains("{n}") && !forms.is_empty() {
                    assert_eq!(forms.len(), last + 1, "{}: {id}", c.code);
                }
            }
        }
    }

    #[test]
    fn a_missing_text_and_an_unknown_language_are_english() {
        for code in ["pl", "xx", "", "en"] {
            use_language(code);
            assert_eq!(get("", "Not in any file"), "Not in any file");
            assert_eq!(plural("", "{n} x", "{n} xs", 1), "1 x");
            assert_eq!(plural("", "{n} x", "{n} xs", 5), "5 xs");
        }
        use_language("xx");
        assert_eq!(get("", "Save clip"), "Save clip");
        // The same words in another context are another text.
        use_language("pl");
        assert_eq!(get("nowhere", "Save clip"), "Save clip");
    }

    #[test]
    fn the_language_changes_at_once() {
        assert_eq!(get("", "Save clip"), "Save clip");
        use_language("pl");
        assert_eq!(get("", "Save clip"), "Zapisz klip");
        assert_eq!(decimal("1.5"), "1,5");
        use_language("de");
        assert_ne!(get("", "Save clip"), "Save clip");
        use_language("en");
        assert_eq!(get("", "Save clip"), "Save clip");
        assert_eq!(decimal("1.5"), "1.5");
    }

    #[test]
    fn the_first_language_is_that_of_the_installer_or_the_system() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("language.ini");
        assert_eq!(installed(&file), None);
        std::fs::write(&file, "[setup]\r\nlanguage=zh_Hant\r\n").unwrap();
        assert_eq!(installed(&file), Some("zh-Hant"));
        std::fs::write(&file, "[setup]\r\nlanguage=klingon\r\n").unwrap();
        assert_eq!(installed(&file), None);

        let system = |list: &[&str]| of_system(list.iter().map(|l| (*l).to_owned()));
        assert_eq!(system(&["cs-CZ", "de-DE", "en-US"]), Some("de"));
        assert_eq!(system(&["C"]), None);
    }

    /// The names in the installer are codes of this list, and each language has every text.
    #[test]
    fn the_installer_speaks_the_languages_of_the_application() {
        let text = include_str!("../../../../installer/languages.iss");
        let named: BTreeSet<&str> = text
            .lines()
            .filter_map(|l| l.strip_prefix("Name: \"")?.split_once('"'))
            .map(|(name, _)| name)
            .collect();
        let codes: BTreeSet<String> = named.iter().map(|n| n.replace('_', "-")).collect();
        let mut wanted: BTreeSet<String> = LANGUAGES.iter().map(|l| (*l).to_owned()).collect();
        // Inno Setup has no file for it.
        wanted.remove("fil");
        assert_eq!(codes, wanted);
        let keys = |name: &str| -> BTreeSet<&str> {
            let own = text.lines().filter_map(|l| l.strip_prefix(name));
            own.filter_map(|l| Some(l.strip_prefix('.')?.split_once('=')?.0))
                .collect()
        };
        for name in &named {
            assert!(keys("en").len() > 5);
            assert_eq!(keys(name), keys("en"), "{name}");
        }
    }

    #[test]
    fn values_go_where_the_translation_wants_them() {
        let (a, b): (&dyn Display, &dyn Display) = (&"{b}", &2);
        assert_eq!(fill("{b}: {a}!", &[("a", a), ("b", b)]), "2: {b}!");
        assert_eq!(fill("{c} { x", &[("a", a)]), "{c} { x");
    }

    #[test]
    fn counts_in_words_of_the_language() {
        let clips = |code: &str, n| {
            use_language(code);
            crate::gui::clips_label(n)
        };
        assert_eq!(
            (clips("en", 1), clips("en", 0)),
            ("1 clip".into(), "0 clips".into())
        );
        let polish = [1, 3, 5, 12, 22].map(|n| clips("pl", n));
        assert_eq!(
            polish,
            ["1 klip", "3 klipy", "5 klipów", "12 klipów", "22 klipy"]
        );
        // Russian has a form of its own for 21; Japanese has one for everything.
        assert_eq!(
            clips("ru", 21).replace("21", ""),
            clips("ru", 1).replace('1', "")
        );
        assert_ne!(
            clips("ru", 5).replace('5', ""),
            clips("ru", 2).replace('2', "")
        );
        assert_eq!(
            clips("ja", 1).replace('1', ""),
            clips("ja", 7).replace('7', "")
        );
        // Arabic: 3–10 and 11–99 differ.
        assert_ne!(
            clips("ar", 3).replace('3', ""),
            clips("ar", 11).replace("11", "")
        );
    }
}
