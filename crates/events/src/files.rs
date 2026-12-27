//! The files with which Counter-Strike 2 and Dota 2 post their state. They are in the folders
//! of the games only while the user wants them there.
use medalcraft_core::{
    Error, Result,
    events::{EventGame, Link},
};
use serde::{Deserialize, Serialize};
use std::{
    io::ErrorKind,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Where Steam put the game with this number.
pub type Folders = Arc<dyn Fn(u32) -> Vec<PathBuf> + Send + Sync>;

/// Both games read every file that begins like this.
pub(crate) const CFG: &str = "gamestate_integration_medalcraft.cfg";

/// Below the ports that systems give out by themselves.
const PORTS: std::ops::Range<u16> = 28_100..32_000;

/// Where the games post, and what proves that it is them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Door {
    pub port: u16,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
struct State {
    door: Door,
    /// Our files: a game can be moved to another disk later.
    files: Vec<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct Files {
    pub state: PathBuf,
    pub folders: Folders,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::backend("no random numbers"))?;
    Ok(bytes)
}

fn is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn free_port() -> Result<u16> {
    for _ in 0..50 {
        let n = u16::from_le_bytes(random()?);
        let port = PORTS.start + n % (PORTS.end - PORTS.start);
        if is_free(port) {
            return Ok(port);
        }
    }
    Err(Error::backend("no free port"))
}

/// What of the state the game is asked for. `allplayers_id` comes only to those who watch a
/// match or a replay, which is how they are told apart.
fn cfg(game: EventGame, door: &Door) -> String {
    let (path, data): (_, &[&str]) = match game {
        EventGame::Cs2 => (
            "cs2",
            &[
                "provider",
                "map",
                "round",
                "player_id",
                "player_state",
                "player_match_stats",
                "allplayers_id",
            ],
        ),
        _ => ("dota2", &["provider", "map", "player", "hero"]),
    };
    let data: String = data
        .iter()
        .map(|d| format!("    \"{d}\" \"1\"\n"))
        .collect();
    let Door { port, token } = door;
    format!(
        "\"MedalCraft\"\n{{\n  \"uri\" \"http://127.0.0.1:{port}/{path}\"\n  \"timeout\" \"2.0\"\n  \
         \"buffer\" \"0.1\"\n  \"throttle\" \"0.2\"\n  \"heartbeat\" \"30.0\"\n  \"auth\"\n  {{\n    \
         \"token\" \"{token}\"\n  }}\n  \"data\"\n  {{\n{data}  }}\n}}\n"
    )
}

/// The place for the file in the folder of the game, when the game is really there.
fn place(game: EventGame, folder: &Path) -> Option<PathBuf> {
    let (configs, own) = match game {
        EventGame::Cs2 => ("game/csgo/cfg", ""),
        EventGame::Dota2 => ("game/dota/cfg", "gamestate_integration"),
        _ => return None,
    };
    let configs = folder.join(configs);
    configs.is_dir().then(|| configs.join(own).join(CFG))
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, text.as_bytes())
}

/// Only a file with our name, whatever the list says.
fn remove(path: &Path) -> std::io::Result<()> {
    if path.file_name().is_none_or(|n| n != CFG) {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl Files {
    fn load(&self) -> Option<State> {
        serde_json::from_slice(&std::fs::read(&self.state).ok()?).ok()
    }

    fn save(&self, state: &State) -> Result<()> {
        let text = serde_json::to_string(state).map_err(|_| Error::backend("no state"))?;
        Ok(write_private(&self.state, &text)?)
    }

    pub fn remove_all(&self) -> Result<()> {
        // Without the list nothing was ever written.
        let Some(state) = self.load() else {
            return Ok(());
        };
        // Every file is tried, also after one that cannot be removed.
        let failed: Vec<_> = state.files.iter().filter_map(|f| remove(f).err()).collect();
        match failed.into_iter().next() {
            // The list stays for another try.
            Some(e) => Err(e.into()),
            None => Ok(std::fs::remove_file(&self.state)?),
        }
    }

    /// Files for the games that are on and none for the others. Tells where the games post now.
    pub fn prepare(&self, on: &[EventGame]) -> (Option<Door>, Vec<(EventGame, Link)>) {
        let needs = |g: &EventGame| g.steam_id().is_some();
        let failed = |e: Error| {
            // The error of a file has its path.
            let kind = match &e {
                Error::Io(e) => e.kind().to_string(),
                _ => "other".into(),
            };
            tracing::warn!(kind, "the file for a game was not changed");
        };
        if !on.iter().any(needs) {
            if let Err(e) = self.remove_all() {
                failed(e);
            }
            return (None, on.iter().map(|g| (*g, Link::Ready)).collect());
        }
        let link = |g: &EventGame, link| (*g, if needs(g) { link } else { Link::Ready });
        let (mut links, door) = match self.write(on) {
            Ok(done) => done,
            Err(e) => {
                failed(e);
                return (None, on.iter().map(|g| link(g, Link::Failed)).collect());
            }
        };
        links.extend(on.iter().filter(|g| !needs(g)).map(|g| (*g, Link::Ready)));
        links.sort_by_key(|l| l.0);
        (Some(door), links)
    }

    fn write(&self, on: &[EventGame]) -> Result<(Vec<(EventGame, Link)>, Door)> {
        let old = self.load();
        let mut files = old.as_ref().map(|s| s.files.clone()).unwrap_or_default();
        let door = match old.map(|s| s.door) {
            Some(door) if is_free(door.port) => door,
            other => Door {
                port: free_port()?,
                token: match other {
                    Some(door) => door.token,
                    None => random::<32>()?.iter().map(|b| format!("{b:02x}")).collect(),
                },
            },
        };
        let games = on
            .iter()
            .filter_map(|g| Some((*g, (self.folders)(g.steam_id()?))));
        let games: Vec<(EventGame, Vec<PathBuf>)> = games
            .map(|(g, folders)| (g, folders.iter().filter_map(|f| place(g, f)).collect()))
            .collect();
        let wanted: Vec<PathBuf> = games.iter().flat_map(|(_, p)| p.clone()).collect();
        // First the list: files that are not on it would never be removed.
        files.extend(
            wanted
                .iter()
                .filter(|f| !files.contains(f))
                .cloned()
                .collect::<Vec<_>>(),
        );
        let mut state = State {
            door: door.clone(),
            files,
        };
        self.save(&state)?;
        state
            .files
            .retain(|f| wanted.contains(f) || remove(f).is_err());
        self.save(&state)?;
        let mut links = Vec::new();
        for (game, places) in games {
            let text = cfg(game, &door);
            let written = places.iter().filter(|p| {
                let same = std::fs::read_to_string(p).is_ok_and(|t| t == text);
                let done = same || write_private(p, &text).is_ok();
                if !done {
                    tracing::warn!(game = game.name(), "the file for the game was not written");
                }
                done
            });
            let link = match (written.count(), places.len()) {
                (_, 0) => Link::NotFound,
                (0, _) => Link::Failed,
                _ => Link::Ready,
            };
            links.push((game, link));
        }
        Ok((links, door))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_stays_does_not_keep_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["a", "b", "c"].map(|d| dir.path().join(d).join(CFG));
        for path in &paths {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        std::fs::write(&paths[0], "x").unwrap();
        // A folder cannot be removed as a file.
        std::fs::create_dir(&paths[1]).unwrap();
        std::fs::write(&paths[2], "x").unwrap();
        let files = Files {
            state: dir.path().join("events.json"),
            folders: Arc::new(|_| Vec::new()),
        };
        let door = Door {
            port: PORTS.start,
            token: "t".into(),
        };
        let state = State {
            door,
            files: paths.to_vec(),
        };
        files.save(&state).unwrap();
        assert!(files.remove_all().is_err() && files.state.exists());
        assert!(!paths[0].exists() && !paths[2].exists());
        std::fs::remove_dir(&paths[1]).unwrap();
        files.remove_all().unwrap();
        assert!(!files.state.exists());
    }

    #[test]
    fn files_are_in_the_games_only_while_they_are_on() {
        let dir = tempfile::tempdir().unwrap();
        let cs = dir.path().join("cs");
        let dota = dir.path().join("dota");
        std::fs::create_dir_all(cs.join("game/csgo/cfg")).unwrap();
        std::fs::create_dir_all(dota.join("game/dota/cfg")).unwrap();
        let theirs = cs.join("game/csgo/cfg/gamestate_integration_other.cfg");
        std::fs::write(&theirs, "x").unwrap();
        let games = [(730, cs.clone()), (570, dota.clone())];
        let files = Files {
            state: dir.path().join("events.json"),
            folders: Arc::new(move |id| {
                let found = games.iter().filter(|g| g.0 == id);
                found.map(|g| g.1.clone()).collect()
            }),
        };
        use EventGame::*;
        // Nothing is on: nothing is touched.
        assert!(files.prepare(&[]).0.is_none() && !files.state.exists());
        let (none, links) = files.prepare(&[League]);
        assert!(none.is_none() && !files.state.exists());
        assert_eq!(links, [(League, Link::Ready)]);

        let (door, links) = files.prepare(&[Cs2, Dota2]);
        let door = door.unwrap();
        assert_eq!(links, [(Cs2, Link::Ready), (Dota2, Link::Ready)]);
        assert_eq!(door.token.len(), 64);
        let cs_file = cs.join("game/csgo/cfg").join(CFG);
        let dota_file = dota.join("game/dota/cfg/gamestate_integration").join(CFG);
        let text = std::fs::read_to_string(&cs_file).unwrap();
        assert!(text.contains(&door.token) && text.contains(&format!(":{}/cs2\"", door.port)));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        assert!(dota_file.is_file());

        // The same address next time; a taken one is replaced in the files too.
        let (again, _) = files.prepare(&[Cs2]);
        assert!(again.unwrap() == door);
        assert!(!dota_file.exists());
        let taken = TcpListener::bind(("127.0.0.1", door.port)).unwrap();
        let (other, _) = files.prepare(&[Cs2]);
        let other = other.unwrap();
        assert!(other.port != door.port && other.token == door.token);
        let text = std::fs::read_to_string(&cs_file).unwrap();
        assert!(text.contains(&format!(":{}/", other.port)));
        drop(taken);

        files.remove_all().unwrap();
        assert!(!cs_file.exists() && !files.state.exists() && theirs.exists());
        files.remove_all().unwrap();
    }

    #[test]
    fn a_list_cannot_remove_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("photo.png");
        std::fs::write(&other, "x").unwrap();
        remove(&other).unwrap();
        assert!(other.exists());
    }
}
