//! Start with the session. A file in the folder that every desktop reads; in Flatpak the
//! portal makes it, because the sandbox does not see that folder.
use super::{APP_ID, menu, sandbox};
use crate::autostart::BACKGROUND;
use ashpd::desktop::background::{BackgroundProxy, BackgroundRequestOptions};
use std::{
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    time::Duration,
};

/// The desktop may ask the user, and the window waits for the answer.
const PATIENCE: Duration = Duration::from_secs(20);

pub enum Entry {
    File {
        path: PathBuf,
        text: String,
    },
    /// Nobody can ask the portal about the state, so a file of ours remembers it.
    Portal {
        command: Vec<String>,
        mark: PathBuf,
    },
}

fn folder(name: &str, rest: &str) -> Option<PathBuf> {
    let own = std::env::var_os(name).map(PathBuf::from);
    let own = own.filter(|p| p.is_absolute());
    own.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(rest)))
}

impl Entry {
    pub fn new(exe: &Path, profile: Option<(&str, &Path)>) -> Option<Self> {
        let name = profile.map_or(APP_ID.to_owned(), |(name, _)| format!("{APP_ID}-{name}"));
        let mut arguments = vec![BACKGROUND.to_owned()];
        if let Some((_, config)) = profile {
            arguments.extend(["--config".into(), config.to_str()?.into()]);
        }
        if sandbox::inside() {
            // There is one file for the application, whatever the profile.
            profile.is_none().then_some(())?;
            arguments.insert(0, "medalcraft-desktop".into());
            return Some(Self::Portal {
                command: arguments,
                mark: folder("XDG_CONFIG_HOME", ".config")?.join("medalcraft-autostart"),
            });
        }
        // The program inside of an AppImage is there only while it runs.
        let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let program = image.filter(|i| i.is_file()).unwrap_or(exe.into());
        Some(Self::File {
            path: folder("XDG_CONFIG_HOME", ".config")?.join(format!("autostart/{name}.desktop")),
            text: entry(program.to_str()?, &arguments)?,
        })
    }

    pub fn enabled(&self) -> bool {
        match self {
            Self::File { path, .. } => std::fs::read_to_string(path).is_ok_and(|t| is_on(&t)),
            Self::Portal { mark, .. } => mark.exists(),
        }
    }

    pub fn enable(&self) -> Result<()> {
        match self {
            Self::File { path, text } => {
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                std::fs::write(path, text)
            }
            Self::Portal { command, mark } => {
                if !ask(command.clone(), true)? {
                    return Err(Error::new(
                        ErrorKind::PermissionDenied,
                        "the desktop refused",
                    ));
                }
                std::fs::write(mark, "")
            }
        }
    }

    pub fn remove(&self) -> Result<()> {
        let path = match self {
            Self::File { path, .. } => path,
            Self::Portal { command, mark } => {
                ask(command.clone(), false)?;
                mark
            }
        };
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

fn entry(program: &str, arguments: &[String]) -> Option<String> {
    let words = std::iter::once(program).chain(arguments.iter().map(String::as_str));
    let words: Vec<String> = words.map(menu::argument).collect();
    // A line break would make a second key out of the rest.
    let exec = words.join(" ");
    (!exec.contains(['\n', '\r'])).then(|| {
        format!(
            "[Desktop Entry]\nType=Application\nName=MedalCraft\nIcon={APP_ID}\nExec={exec}\n\
             TryExec={}\nX-GNOME-Autostart-enabled=true\n",
            program.replace('\\', r"\\")
        )
    })
}

/// The settings of a desktop switch an entry off without removing it.
fn is_on(entry: &str) -> bool {
    let has = |line: &str| entry.lines().any(|l| l.trim().eq_ignore_ascii_case(line));
    !has("Hidden=true") && !has("X-GNOME-Autostart-enabled=false")
}

/// Whether the desktop agreed. On a thread of its own: the caller may be in a runtime.
fn ask(command: Vec<String>, on: bool) -> Result<bool> {
    let question = async move {
        // Not the connection shared by the other portals, which must outlive this thread.
        let bus = ashpd::zbus::Connection::session().await?;
        let portal = BackgroundProxy::with_connection(bus).await?;
        let options = BackgroundRequestOptions::default()
            .set_reason("Recording games in the background")
            .set_auto_start(on)
            .set_command(command)
            .set_dbus_activatable(false);
        let answer = portal.request_background(None, options).await?.response()?;
        Ok::<_, ashpd::Error>(answer.auto_start())
    };
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            match tokio::time::timeout(PATIENCE, question).await {
                Ok(answer) => answer.map_err(Error::other),
                Err(_) => Err(ErrorKind::TimedOut.into()),
            }
        })
    });
    let failed = |_| Error::other("the question about the start failed");
    thread.join().map_err(failed)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_starts_the_program_in_the_background() {
        let arguments = [
            BACKGROUND.to_owned(),
            "--config".into(),
            "/a b/x.toml".into(),
        ];
        let text = entry("/games/M.AppImage", &arguments).unwrap();
        let exec = "\nExec=\"/games/M.AppImage\" \"--background\" \"--config\" \"/a b/x.toml\"\n";
        assert!(text.contains(exec), "{text}");
        assert!(is_on(&text));
        assert!(!is_on(&format!("{text}Hidden=true\n")));
        assert_eq!(entry("/a\nExec=b", &arguments), None);
    }

    #[test]
    fn goes_on_and_off() {
        let folder = tempfile::tempdir().unwrap();
        let entry = Entry::File {
            path: folder.path().join("autostart/x.desktop"),
            text: entry("/a", &[]).unwrap(),
        };
        assert!(!entry.enabled());
        entry.remove().unwrap();
        entry.enable().unwrap();
        assert!(entry.enabled());
        entry.remove().unwrap();
        assert!(!entry.enabled());
    }
}
