//! Listens to games that tell other programs on this computer what happens in them. Only
//! interfaces which the makers opened for that are used:
//!
//! - Counter-Strike 2 and Dota 2: Game State Integration. The game posts its state to an address
//!   from a file in its folder (`gsi`).
//! - League of Legends and Teamfight Tactics: Live Client Data API (`league`).
//! - Rocket League: Stats API (`rocket`).
//! - osu! has none. When the player runs tosu or gosumemory, their address is read (`osu`).
//!
//! Everything stays on 127.0.0.1. Names of players and the token never go to logs.
#![forbid(unsafe_code)]
mod files;
mod gsi;
mod league;
mod osu;
mod rocket;
mod valve;

use files::{Door, Files};
use medalcraft_core::{
    Result,
    clock::SessionClock,
    events::{EventGame, Followed, GameEvents, GameNews, Happened, Happening, Link},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    task::{JoinHandle, JoinSet},
};

pub use files::Folders;

/// Where the games themselves answer.
#[derive(Clone, Debug)]
struct Places {
    league: String,
    osu: String,
    rocket: (&'static str, u16),
}

impl Default for Places {
    fn default() -> Self {
        Self {
            league: "https://127.0.0.1:2999".into(),
            osu: "http://127.0.0.1:24050".into(),
            rocket: ("127.0.0.1", 49123),
        }
    }
}

/// One thing that a game said about the player.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    what: Happened,
    place: Option<String>,
    row: u64,
    /// How long ago it was.
    ago: Duration,
}

/// Passes on what one game says.
#[derive(Clone)]
struct Reporter {
    news: mpsc::Sender<GameNews>,
    game: EventGame,
    heard: Arc<AtomicBool>,
}

impl Reporter {
    fn new(news: &mpsc::Sender<GameNews>, game: EventGame) -> Self {
        Self {
            news: news.clone(),
            game,
            heard: Arc::default(),
        }
    }

    /// The game answers.
    fn heard(&self) {
        if !self.heard.swap(true, Ordering::Relaxed) {
            tracing::info!(game = self.game.name(), "the game says what happens in it");
            let _ = self.news.try_send(GameNews::Link(self.game, Link::Heard));
        }
    }

    fn tell(&self, told: impl IntoIterator<Item = Told>) {
        for t in told {
            let _ = self.news.try_send(GameNews::Happened(Happening {
                game: self.game,
                at: SessionClock::now().saturating_sub(t.ago),
                what: t.what,
                place: t.place,
                row: t.row,
            }));
        }
    }
}

/// Numbers of rows are different also after a listener started again.
fn first_row() -> u64 {
    SessionClock::now().as_micros() as u64
}

/// A row of kills made one after another, in games without rounds.
struct Fight {
    row: u64,
    last: Option<Duration>,
}

impl Fight {
    fn new() -> Self {
        Self {
            row: first_row(),
            last: None,
        }
    }

    /// The row of a kill at this time.
    fn kill(&mut self, at: Duration, gap: Duration) -> u64 {
        if self.last.is_some_and(|l| at.saturating_sub(l) > gap) {
            self.row += 1;
        }
        self.last = Some(at);
        self.row
    }

    fn end(&mut self) {
        self.row += 1;
        self.last = None;
    }
}

/// See the documentation of the crate.
pub struct LocalGames {
    files: Files,
    places: Places,
    keeper: Option<(watch::Sender<Followed>, JoinHandle<()>)>,
}

impl LocalGames {
    /// `state`: a file for the address and the token which the games got. `folders`: where
    /// Steam put a game with this number.
    pub fn new(state: PathBuf, folders: Folders) -> Self {
        Self {
            files: Files { state, folders },
            places: Places::default(),
            keeper: None,
        }
    }
}

impl GameEvents for LocalGames {
    fn follow(&mut self, wanted: Followed, news: &mpsc::Sender<GameNews>) {
        if let Some((keeper, task)) = &self.keeper
            && !task.is_finished()
        {
            keeper.send_replace(wanted);
            return;
        }
        let (tx, rx) = watch::channel(wanted);
        let work = keep(rx, self.files.clone(), self.places.clone(), news.clone());
        self.keeper = Some((tx, tokio::spawn(work)));
    }
}

/// Takes our files out of the folders of the games and forgets the token.
pub fn forget(state: PathBuf, folders: Folders) -> Result<()> {
    Files { state, folders }.remove_all()
}

/// Ends when nobody wants anything any more, together with everything it started.
async fn keep(
    mut wanted: watch::Receiver<Followed>,
    files: Files,
    places: Places,
    news: mpsc::Sender<GameNews>,
) {
    let mut listeners = JoinSet::new();
    let mut prepared: Option<(Vec<EventGame>, Option<Door>)> = None;
    loop {
        let now = wanted.borrow_and_update().clone();
        // First: the files are written for an address that is free.
        listeners.shutdown().await;
        if prepared.as_ref().is_none_or(|(on, _)| *on != now.on) {
            let (files, on) = (files.clone(), now.on.clone());
            let done = tokio::task::spawn_blocking(move || files.prepare(&on)).await;
            let (door, links) = done.unwrap_or_default();
            for (game, link) in links {
                let _ = news.try_send(GameNews::Link(game, link));
            }
            prepared = Some((now.on, door));
        }
        let door = prepared.as_ref().and_then(|p| p.1.clone());
        let posting = |g: &EventGame| g.steam_id().is_some();
        if let Some(door) = door
            && now.playing.iter().any(posting)
        {
            let games = now.playing.iter().copied().filter(posting);
            let games: Vec<_> = games.map(|g| Reporter::new(&news, g)).collect();
            listeners.spawn(gsi::serve(door, games));
        }
        for game in &now.playing {
            let to = Reporter::new(&news, *game);
            match game {
                EventGame::League => {
                    listeners.spawn(league::follow(places.league.clone(), to));
                }
                EventGame::Osu => {
                    listeners.spawn(osu::follow(places.osu.clone(), to));
                }
                EventGame::RocketLeague => {
                    listeners.spawn(rocket::follow(places.rocket, to));
                }
                EventGame::Cs2 | EventGame::Dota2 => {}
            }
        }
        if wanted.changed().await.is_err() {
            return;
        }
    }
}

/// Asks only this computer: no proxy, no other address.
fn client() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .tls_built_in_root_certs(false)
        .timeout(Duration::from_secs(3))
}

/// More than any of these programs says at once.
const LONGEST: usize = 8 << 20;

async fn read_json(
    client: &reqwest::Client,
    url: &str,
) -> std::result::Result<serde_json::Value, Unread> {
    let mut answer = client.get(url).send().await.map_err(|_| Unread::Silent)?;
    if !answer.status().is_success() {
        return Err(Unread::Refused);
    }
    let mut body = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|_| Unread::Silent)? {
        body.extend_from_slice(&part);
        if body.len() > LONGEST {
            return Err(Unread::Refused);
        }
    }
    serde_json::from_slice(&body).map_err(|_| Unread::Refused)
}

/// Errors have no text: it would hold the address and perhaps names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unread {
    /// Nobody answers there.
    Silent,
    Refused,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn a_pause_ends_a_fight() {
        let mut fight = Fight::new();
        let gap = Duration::from_secs(18);
        let mut kill = |s| fight.kill(Duration::from_secs(s), gap);
        let first = kill(10);
        assert_eq!((kill(28), kill(46)), (first, first));
        assert_ne!(kill(65), first);
    }

    async fn next(news: &mut mpsc::Receiver<GameNews>) -> GameNews {
        let wait = Duration::from_secs(20);
        tokio::time::timeout(wait, news.recv())
            .await
            .expect("news")
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_is_heard_from_the_file_to_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("cs2/game/csgo/cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let game = dir.path().join("cs2");
        let folders: Folders = Arc::new(move |id| match id {
            730 => vec![game.clone()],
            _ => Vec::new(),
        });
        let state = dir.path().join("data/events.json");
        let mut games = LocalGames::new(state.clone(), folders);
        let (tx, mut news) = mpsc::channel(32);
        let mut wanted = Followed {
            on: vec![EventGame::Cs2, EventGame::Dota2, EventGame::League],
            playing: vec![],
        };
        games.follow(wanted.clone(), &tx);
        use EventGame::*;
        let expected = [
            (Cs2, Link::Ready),
            (Dota2, Link::NotFound),
            (League, Link::Ready),
        ];
        for (game, link) in expected {
            assert_eq!(next(&mut news).await, GameNews::Link(game, link));
        }
        let file = cfg.join(files::CFG);
        let text = std::fs::read_to_string(&file).unwrap();
        let after = |start: &str| {
            let rest = text.split_once(start).unwrap().1;
            rest.split_once('"').unwrap().0.to_owned()
        };
        let token = after("\"token\" \"");
        let host = after("\"uri\" \"http://").replace("/cs2", "");

        wanted.playing = vec![EventGame::Cs2];
        games.follow(wanted.clone(), &tx);
        let post = async |kills: u32| {
            let body = valve::tests::cs2(kills, kills, 100).to_string();
            let body = body.replace("TOKEN", &token);
            let mut stream = loop {
                match tokio::net::TcpStream::connect(&host).await {
                    Ok(s) => break s,
                    Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            };
            let head = format!(
                "POST /cs2 HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            stream.write_all((head + &body).as_bytes()).await.unwrap();
            let mut answer = [0; 15];
            stream.read_exact(&mut answer).await.unwrap();
            assert_eq!(&answer, b"HTTP/1.1 200 OK");
        };
        post(0).await;
        post(1).await;
        assert_eq!(
            next(&mut news).await,
            GameNews::Link(EventGame::Cs2, Link::Heard)
        );
        let GameNews::Happened(kill) = next(&mut news).await else {
            panic!("no kill")
        };
        assert_eq!(kill.place.as_deref(), Some("Mirage"));
        assert_eq!(kill.what, Happened::Kill { headshot: false });

        // Turned off, nothing stays: neither the file nor the listener.
        games.follow(Followed::default(), &tx);
        let gone = async |path: &Path| {
            for _ in 0..500 {
                if !path.exists() {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            false
        };
        assert!(gone(&file).await && gone(&state).await);
        assert!(tokio::net::TcpStream::connect(&host).await.is_err());
    }
}
