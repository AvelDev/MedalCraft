//! Settings persistence: TOML on disk plus environment overrides.
use medalcraft_core::{Error, Result, config::Settings};
use std::path::{Path, PathBuf};

pub const ENV_CONFIG: &str = "MEDALCRAFT_CONFIG";
pub const ENV_GOOGLE_CLIENT_ID: &str = "MEDALCRAFT_GOOGLE_CLIENT_ID";
pub const ENV_GOOGLE_CLIENT_SECRET: &str = "MEDALCRAFT_GOOGLE_CLIENT_SECRET";

fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("dev", "MedalCraft", "MedalCraft")
}

/// `MEDALCRAFT_CONFIG`, else the platform config directory (`.../MedalCraft/config.toml`).
pub fn default_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os(ENV_CONFIG).filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    standard_config_path()
}

fn standard_config_path() -> PathBuf {
    project_dirs()
        .map(|d| d.config_dir().join("config.toml"))
        .unwrap_or_else(|| PathBuf::from("medalcraft.toml"))
}

/// One spelling for every way to name the same file, also before it exists.
fn normalized(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// `None` for the usual settings file, else a short name for things kept apart from it.
pub fn profile(config: &Path) -> Option<String> {
    let path = normalized(config);
    (path != normalized(&standard_config_path())).then(|| {
        // FNV-1a: the same in every version of the application.
        let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{hash:016x}")
    })
}

/// Upload queue: in the data directory, or next to a settings file given by the user.
pub fn uploads_path(config: &Path) -> PathBuf {
    match profile(config) {
        None => data_dir().join("uploads.sqlite"),
        Some(_) => config.with_extension("uploads.sqlite"),
    }
}

/// The program and the words for clips saved with the voice, once they are downloaded.
pub fn voice_path(config: &Path) -> PathBuf {
    match profile(config) {
        None => data_dir().join("voice"),
        Some(_) => config.with_extension("voice"),
    }
}

/// Address and token which games got to say what happens in them, and the files with it.
pub fn events_path(config: &Path) -> PathBuf {
    match profile(config) {
        None => data_dir().join("events.json"),
        Some(_) => config.with_extension("events.json"),
    }
}

/// The version whose changes were read, for the page "What's new".
pub fn news_path(config: &Path) -> PathBuf {
    match profile(config) {
        None => data_dir().join("news.txt"),
        Some(_) => config.with_extension("news.txt"),
    }
}

/// Local state (upload queue database, logs). Never synced anywhere.
pub fn data_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".medalcraft"))
}

/// Clip folder: configured path, else `<Videos>/MedalCraft`, else `~/MedalCraft`.
pub fn clip_directory(settings: &Settings) -> PathBuf {
    if !settings.clips.directory.as_os_str().is_empty() {
        return settings.clips.directory.clone();
    }
    let user = directories::UserDirs::new();
    user.as_ref()
        .and_then(|u| u.video_dir().map(Path::to_path_buf))
        .or_else(|| user.as_ref().map(|u| u.home_dir().to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MedalCraft")
}

/// Why a settings file was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable(String),
    Syntax(String),
    /// A typing error, or a file of a newer version.
    UnknownKey,
    Value(String),
}

/// A file that exists but cannot be used. Falling back to the defaults would record with
/// settings nobody chose, so the front ends stop here and ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    pub path: PathBuf,
    /// Counted from 1.
    pub line: Option<usize>,
    /// With its section, as in `capture.fps`.
    pub key: Option<String>,
    pub problem: Problem,
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.path.display())?;
        if let Some(line) = self.line {
            write!(f, ", line {line}")?;
        }
        if let Some(key) = &self.key {
            write!(f, ", {key}")?;
        }
        match &self.problem {
            Problem::UnknownKey => write!(f, ": unknown key"),
            Problem::Unreadable(e) | Problem::Syntax(e) | Problem::Value(e) => write!(f, ": {e}"),
        }
    }
}

impl From<Rejected> for Error {
    fn from(r: Rejected) -> Self {
        Self::config(r.to_string())
    }
}

/// (number, key with its section) of every line that names one.
fn keys(text: &str) -> impl Iterator<Item = (usize, String)> + '_ {
    let mut section = String::new();
    text.lines().enumerate().filter_map(move |(i, line)| {
        let line = line.trim();
        let key = if let Some(header) = line.strip_prefix('[') {
            section = header.split(']').next()?.trim().to_owned();
            section.clone()
        } else {
            let (key, _) = line.split_once('=').filter(|_| !line.starts_with('#'))?;
            let key = key.trim().trim_matches('"');
            match section.as_str() {
                "" => key.to_owned(),
                section => format!("{section}.{key}"),
            }
        };
        Some((i + 1, key))
    })
}

fn check(text: &str, path: &Path) -> std::result::Result<Settings, Rejected> {
    let rejected = |line, key, problem| Rejected {
        path: path.to_owned(),
        line,
        key,
        problem,
    };
    let settings: Settings = toml::from_str(text).map_err(|e| {
        let line = e.span().map(|s| {
            text.as_bytes()[..s.start.min(text.len())]
                .split(|b| *b == b'\n')
                .count()
        });
        let message = e.message().trim().to_owned();
        let key = line.and_then(|n| keys(text).find(|(at, _)| *at == n));
        let problem = if message.starts_with("unknown field") {
            Problem::UnknownKey
        } else if ["unknown variant", "invalid "]
            .iter()
            .any(|p| message.starts_with(p))
            && toml::from_str::<toml::Table>(text).is_ok()
        {
            Problem::Value(message)
        } else {
            return rejected(line, None, Problem::Syntax(message));
        };
        rejected(line, key.map(|(_, k)| k), problem)
    })?;
    settings.validate().map_err(|e| {
        let message = match e {
            Error::InvalidConfig(m) => m,
            e => e.to_string(),
        };
        // These messages begin with the name of the key.
        let end = message.find([' ', '=', ':']).unwrap_or(message.len());
        let key = Some(message[..end].to_owned()).filter(|k| k.contains('.'));
        let line = keys(text).find(|(_, k)| Some(k) == key.as_ref());
        rejected(line.map(|(n, _)| n), key, Problem::Value(message))
    })?;
    Ok(settings)
}

pub fn parse(text: &str) -> Result<Settings> {
    Ok(check(text, Path::new("config.toml"))?)
}

pub fn apply_env(settings: &mut Settings) {
    if settings.cloud.client_id.is_empty()
        && let Ok(id) = std::env::var(ENV_GOOGLE_CLIENT_ID)
    {
        settings.cloud.client_id = id.trim().to_owned();
    }
}

/// Load settings; a missing file yields defaults (nothing is written implicitly).
pub fn load(path: &Path) -> std::result::Result<Settings, Rejected> {
    let mut settings = match std::fs::read_to_string(path) {
        Ok(text) => check(&text, path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => {
            return Err(Rejected {
                path: path.to_owned(),
                line: None,
                key: None,
                problem: Problem::Unreadable(e.to_string()),
            });
        }
    };
    apply_env(&mut settings);
    Ok(settings)
}

/// Replace a refused file with `settings`. Its copy, whose path is returned, comes first;
/// without the copy nothing changes.
pub fn start_over(path: &Path, settings: &Settings) -> Result<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let old = std::fs::read(path)?;
    let (copy, mut file) = (1..1000)
        .map(|n| path.with_file_name(format!("{name}.old{n}")))
        .find_map(|copy| match std::fs::File::create_new(&copy) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
            result => Some(result.map(|file| (copy, file))),
        })
        .ok_or_else(|| Error::config("too many copies of old settings"))??;
    std::io::Write::write_all(&mut file, &old)?;
    file.sync_all()?;
    save(path, settings)?;
    Ok(copy)
}

/// Folder of the logs and of the reports made from them. Next to settings kept in another
/// place, so that copies of the program do not mix.
pub fn logs_path(config: &Path) -> PathBuf {
    match profile(config) {
        None => data_dir().join("logs"),
        Some(_) => config.with_extension("logs"),
    }
}

/// Remove the settings with their old copies, the upload queue and what was read. The folders go too when
/// nothing else is in them. Clips and what the library knows about them are not here.
pub fn forget(path: &Path) -> Result<()> {
    let queue = uploads_path(path);
    let news = news_path(path);
    let mut files = vec![path.to_owned(), path.with_extension("toml.tmp")];
    files.extend([news.with_extension("tmp"), news]);
    files.extend(["", "-wal", "-shm", "-journal"].map(|end| {
        let mut name = queue.clone().into_os_string();
        name.push(end);
        name.into()
    }));
    let old = format!(
        "{}.old",
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
    let copies = std::fs::read_dir(folder.unwrap_or(Path::new(".")));
    files.extend(copies.into_iter().flatten().flatten().filter_map(|f| {
        let name = f.file_name().into_string().ok()?;
        let number = name.strip_prefix(&old)?;
        let ours = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        ours.then(|| f.path())
    }));
    let mut result = Ok(());
    for file in files {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(error = %e, "a file of the settings was not removed");
                result = Err(e.into());
            }
            _ => {}
        }
    }
    if profile(path).is_none() {
        // `config` or `data`, then the two folders with the name of the application.
        for file in [path, &queue] {
            for folder in file.ancestors().skip(1).take(3) {
                if std::fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
    }
    result
}

/// Validate and atomically write settings (temporary file + rename).
pub fn save(path: &Path, settings: &Settings) -> Result<()> {
    settings.validate()?;
    let mut persisted = settings.clone();
    // Environment-provided values are not copied into the file.
    if std::env::var(ENV_GOOGLE_CLIENT_ID).is_ok_and(|v| v.trim() == persisted.cloud.client_id) {
        persisted.cloud.client_id.clear();
    }
    let text = toml::to_string_pretty(&persisted)
        .map_err(|e| Error::config(format!("serialize settings: {e}")))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::config::{TargetMode, Trigger};

    #[test]
    fn parses_partial_files_with_defaults() {
        let s = parse(
            r#"
            [capture]
            fps = 30
            target = "game-window"
            [detection]
            trigger = "always"
            extra_games = ["mygame.exe"]
            "#,
        )
        .unwrap();
        assert_eq!(s.capture.fps, 30);
        assert_eq!(s.capture.target, TargetMode::GameWindow);
        assert_eq!(s.detection.trigger, Trigger::Always);
        assert_eq!(s.replay.duration_seconds, 120);
    }

    #[test]
    fn rejects_unknown_keys_and_invalid_values() {
        assert!(parse("[capture]\nfsp = 30\n").is_err());
        assert!(parse("[capture]\nfps = 0\n").is_err());
        assert!(parse("[capture]\nencoder = \"magic\"\n").is_err());
    }

    #[test]
    fn forgetting_removes_only_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("a.toml");
        let own = [
            "a.toml",
            "a.toml.old1",
            "a.toml.old12",
            "a.uploads.sqlite",
            "a.uploads.sqlite-wal",
            "a.news.txt",
        ];
        let others = ["b.toml", "a.toml.old", "a.toml.oldest", "a.mp4"];
        for name in own.iter().chain(&others) {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        forget(&config).unwrap();
        for name in own {
            assert!(!dir.path().join(name).exists(), "{name}");
        }
        for name in others {
            assert!(dir.path().join(name).exists(), "{name}");
        }
        forget(&config).unwrap();
    }

    fn refused(text: &str) -> (Option<usize>, Option<String>, Problem) {
        let r = check(text, Path::new("x.toml")).unwrap_err();
        (r.line, r.key, r.problem)
    }

    #[test]
    fn a_refused_file_tells_the_place() {
        let key = |k: &str| Some(k.to_owned());
        let unknown = refused("[capture]\nfps = 30\n\n[ui]\n# x = 1\nnew = true\n");
        assert_eq!(unknown, (Some(6), key("ui.new"), Problem::UnknownKey));
        let section = refused("[capture]\nfps = 30\n[new]\na = 1\n");
        assert_eq!(section, (Some(3), key("new"), Problem::UnknownKey));
        for (text, line, name) in [
            ("[capture]\nfps = 0\n", 2, "capture.fps"),
            ("[capture]\nfps = \"x\"\n", 2, "capture.fps"),
            ("[capture]\n\nencoder = \"magic\"\n", 3, "capture.encoder"),
            ("[hotkeys]\nrecording = \"Foo+1\"\n", 2, "hotkeys.recording"),
        ] {
            let (at, k, problem) = refused(text);
            assert_eq!((at, k), (Some(line), key(name)), "{text}");
            assert!(matches!(problem, Problem::Value(_)), "{problem:?}");
        }
        let (line, k, problem) = refused("[capture]\nfps = 30\nźle\n");
        assert_eq!((line, k), (Some(3), None));
        assert!(matches!(problem, Problem::Syntax(_)), "{problem:?}");
    }

    #[test]
    fn only_a_missing_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(load(&path).unwrap().capture, Settings::default().capture);
        assert!(!path.exists());
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        for bad in [path.as_path(), dir.path()] {
            let r = load(bad).unwrap_err();
            assert!(matches!(r.problem, Problem::Unreadable(_)), "{r}");
        }
    }

    #[test]
    fn starting_over_keeps_every_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (n, old) in ["a = 1", "b = 2"].iter().enumerate() {
            std::fs::write(&path, old).unwrap();
            assert!(load(&path).is_err());
            let copy = start_over(&path, &Settings::default()).unwrap();
            assert_eq!(
                copy,
                path.with_file_name(format!("config.toml.old{}", n + 1))
            );
            assert_eq!(std::fs::read_to_string(copy).unwrap(), *old);
            load(&path).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        // Without a copy there is no new file either.
        assert!(start_over(dir.path(), &Settings::default()).is_err());
    }

    #[test]
    fn repository_default_config_is_valid() {
        let text = include_str!("../../../config/default.toml");
        parse(text).unwrap();
    }

    #[test]
    fn only_another_settings_file_gets_its_own_state() {
        let standard = standard_config_path();
        assert_eq!(profile(&standard), None);
        assert_eq!(uploads_path(&standard), data_dir().join("uploads.sqlite"));

        let other = std::env::temp_dir().join("trial").join("config.toml");
        let again = std::env::temp_dir()
            .join("trial")
            .join(".")
            .join("config.toml");
        let id = profile(&other).unwrap();
        assert_eq!(profile(&again), Some(id.clone()));
        assert_ne!(profile(&other.with_extension("b.toml")), Some(id));
        assert_eq!(
            uploads_path(&other),
            other.with_file_name("config.uploads.sqlite")
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        assert_eq!(load(&path).unwrap().capture.fps, 60);
        let mut s = Settings::default();
        s.capture.fps = 144;
        s.clips.hotkey = "Alt+F10".into();
        save(&path, &s).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.capture.fps, 144);
        assert_eq!(loaded.clips.hotkey, "Alt+F10");
        let mut bad = s.clone();
        bad.capture.fps = 1000;
        assert!(save(&path, &bad).is_err());
    }

    #[test]
    fn clip_directory_prefers_configuration() {
        let mut s = Settings::default();
        assert!(clip_directory(&s).ends_with("MedalCraft"));
        s.clips.directory = PathBuf::from("/tmp/clips");
        assert_eq!(clip_directory(&s), PathBuf::from("/tmp/clips"));
    }
}
