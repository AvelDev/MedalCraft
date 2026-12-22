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

pub fn parse(text: &str) -> Result<Settings> {
    let settings: Settings =
        toml::from_str(text).map_err(|e| Error::config(format!("config.toml: {e}")))?;
    settings.validate()?;
    Ok(settings)
}

pub fn apply_env(settings: &mut Settings) {
    if settings.cloud.client_id.is_empty()
        && let Ok(id) = std::env::var(ENV_GOOGLE_CLIENT_ID)
    {
        settings.cloud.client_id = id.trim().to_owned();
    }
}

/// Load settings; a missing file yields defaults (nothing is written implicitly).
pub fn load(path: &Path) -> Result<Settings> {
    let mut settings = match std::fs::read_to_string(path) {
        Ok(text) => parse(&text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e.into()),
    };
    apply_env(&mut settings);
    Ok(settings)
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
    fn repository_default_config_is_valid() {
        let text = include_str!("../../../config/default.toml");
        parse(text).unwrap();
    }

    #[test]
    fn only_another_settings_file_gets_its_own_state() {
        let standard = standard_config_path();
        assert_eq!(profile(&standard), None);
        assert_eq!(uploads_path(&standard), data_dir().join("uploads.sqlite"));

        let other = std::env::temp_dir().join("proba").join("config.toml");
        let again = std::env::temp_dir()
            .join("proba")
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
