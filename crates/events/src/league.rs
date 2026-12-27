//! League of Legends and Teamfight Tactics: the Live Client Data API, which the game itself
//! opens on this computer during a match. Documentation: <https://developer.riotgames.com/docs/lol>.
use crate::{Fight, Reporter, Told, Unread, client, read_json};
use medalcraft_core::events::Happened;
use reqwest::{Certificate, Client};
use serde_json::Value;
use std::time::Duration;

/// The only root that is trusted here: the game signs its answers with a certificate of Riot,
/// from <https://static.developer.riotgames.com/docs/lol/riotgames.pem>.
const ROOT: &[u8] = include_bytes!("riotgames.pem");

const EVERY: Duration = Duration::from_secs(1);
/// Between the matches, or while the game is loading.
const WAIT: Duration = Duration::from_secs(4);
/// The game gives the time of an event in its own time; a pause would move it far.
const LATEST: Duration = Duration::from_secs(10);
/// Kills with a longer pause are not one fight.
const FIGHT: Duration = Duration::from_secs(15);

pub(crate) async fn follow(address: String, to: Reporter) {
    let https = address.starts_with("https:");
    let root = Certificate::from_pem(ROOT).and_then(|root| {
        client()
            .https_only(https)
            .add_root_certificate(root)
            .build()
    });
    let Ok(client) = root else {
        tracing::warn!("League of Legends cannot be asked");
        return;
    };
    let mut game: Option<Game> = None;
    loop {
        match &mut game {
            None => game = Game::meet(&client, &address).await,
            Some(now) => match now.news(&client, &address).await {
                Ok(told) => {
                    to.heard();
                    to.tell(told);
                }
                Err(_) => game = None,
            },
        }
        tokio::time::sleep(if game.is_some() { EVERY } else { WAIT }).await;
    }
}

struct Game {
    /// Every way in which the game may call the player in its events.
    names: Vec<String>,
    champion: Option<String>,
    /// The next event to read.
    next: u64,
    fight: Fight,
}

/// "Name#TAG" without the tag.
fn plain(name: &str) -> &str {
    name.split_once('#').map_or(name, |(name, _)| name)
}

fn names(player: &Value) -> impl Iterator<Item = &str> {
    let keys = ["riotId", "riotIdGameName", "summonerName"];
    let all = keys.into_iter().filter_map(|k| player[k].as_str());
    all.filter(|n| !n.is_empty())
}

fn events(list: &Value) -> &[Value] {
    list["Events"].as_array().map_or(&[], Vec::as_slice)
}

fn number(event: &Value) -> Option<u64> {
    event["EventID"].as_u64()
}

impl Game {
    /// `None` without a match, and for somebody who only watches one.
    async fn meet(client: &Client, address: &str) -> Option<Self> {
        let ask = async |what: &str| {
            let url = format!("{address}/liveclientdata/{what}");
            read_json(client, &url).await.ok()
        };
        let me = ask("activeplayername").await?;
        let players = ask("playerlist").await?;
        let list = ask("eventdata").await?;
        Self::new(&me, &players, &list)
    }

    fn new(me: &Value, players: &Value, list: &Value) -> Option<Self> {
        let me = me.as_str().filter(|n| !n.is_empty())?;
        let players = players.as_array().map_or(&[][..], Vec::as_slice);
        let whole = players.iter().find(|p| names(p).any(|n| n == me));
        let own = whole.or_else(|| {
            let mut all = players.iter();
            all.find(|p| names(p).any(|n| plain(n) == plain(me)))
        })?;
        let mut all: Vec<String> = [me, plain(me)].map(Into::into).into();
        all.extend(names(own).flat_map(|n| [n.to_owned(), plain(n).to_owned()]));
        let champion = own["championName"].as_str().filter(|n| !n.is_empty());
        // What was before is not news.
        let last = events(list).iter().filter_map(number).max();
        Some(Self {
            names: all,
            champion: champion.map(Into::into),
            next: last.map_or(0, |n| n + 1),
            fight: Fight::new(),
        })
    }

    async fn news(&mut self, client: &Client, address: &str) -> Result<Vec<Told>, Unread> {
        let url = |what: &str| format!("{address}/liveclientdata/{what}");
        let list = read_json(client, &url("eventdata")).await?;
        if !events(&list).iter().any(|e| number(e) >= Some(self.next)) {
            return Ok(Vec::new());
        }
        // The time in the game is needed only now.
        let stats = read_json(client, &url("gamestats")).await?;
        Ok(self.told(&list, &stats))
    }

    fn told(&mut self, list: &Value, stats: &Value) -> Vec<Told> {
        let now = stats["gameTime"].as_f64().unwrap_or(0.0);
        // Tactics have no champion of the player.
        let tactics = stats["gameMode"].as_str() == Some("TFT");
        let champion = self.champion.clone().filter(|_| !tactics);
        let mut all = Vec::new();
        for e in events(list) {
            let Some(id) = number(e).filter(|id| *id >= self.next) else {
                continue;
            };
            self.next = id + 1;
            let time = e["EventTime"].as_f64().unwrap_or(now).max(0.0);
            let at = Duration::try_from_secs_f64(time).unwrap_or_default();
            let ago = Duration::try_from_secs_f64(now - time).unwrap_or_default();
            let is_me = |key: &str| {
                let name = e[key].as_str().unwrap_or_default();
                self.names.iter().any(|n| n == name)
            };
            let what = match e["EventName"].as_str() {
                Some("ChampionKill") if is_me("KillerName") => Happened::Kill { headshot: false },
                Some("ChampionKill") if is_me("VictimName") => Happened::Death,
                Some("Multikill") if is_me("KillerName") => {
                    let kills = e["KillStreak"].as_u64().and_then(|n| u8::try_from(n).ok());
                    let Some(kills @ 2..) = kills else { continue };
                    Happened::Row(kills)
                }
                // Not in the sample of the documentation, but the game sends it.
                Some("GameEnd") => Happened::MatchEnd {
                    won: e["Result"].as_str().map(|r| r == "Win"),
                },
                _ => continue,
            };
            let row = match what {
                Happened::Kill { .. } => self.fight.kill(at, FIGHT),
                _ => self.fight.row,
            };
            if matches!(what, Happened::Death | Happened::MatchEnd { .. }) {
                self.fight.end();
            }
            all.push(Told {
                what,
                place: champion.clone(),
                row,
                ago: ago.min(LATEST),
            });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn players() -> Value {
        json!([
            {
                "championName": "Jinx", "isBot": false, "isDead": false, "level": 6,
                "rawChampionName": "game_character_displayname_Jinx", "riotId": "Some One#EUNE",
                "riotIdGameName": "Some One", "riotIdTagLine": "EUNE",
                "summonerName": "Some One#EUNE", "team": "ORDER"
            },
            {
                "championName": "Annie", "isBot": true, "riotId": "Other#EUW",
                "riotIdGameName": "Other", "summonerName": "Other#EUW", "team": "CHAOS"
            }
        ])
    }

    /// Like the sample of Riot, with the numbers that a real game gives.
    fn list(more: &[Value]) -> Value {
        let mut all = vec![json!({ "EventName": "GameStart", "EventTime": 0.02 })];
        all.extend(more.iter().cloned());
        for (n, e) in all.iter_mut().enumerate() {
            e["EventID"] = json!(n);
        }
        json!({ "Events": all })
    }

    fn kill(who: &str, whom: &str, time: f64) -> Value {
        json!({
            "EventName": "ChampionKill", "EventTime": time, "KillerName": who,
            "VictimName": whom, "Assisters": ["Player 1"]
        })
    }

    fn end(result: &str, time: f64) -> Value {
        json!({ "EventName": "GameEnd", "EventTime": time, "Result": result })
    }

    fn stats(time: f64) -> Value {
        json!({ "gameMode": "CLASSIC", "gameTime": time, "mapName": "Map11", "mapNumber": 11 })
    }

    #[test]
    fn only_events_of_the_player_count() {
        let me = json!("Some One#EUNE");
        let mut game = Game::new(&me, &players(), &list(&[])).unwrap();
        let mut all = vec![
            kill("Some One", "Other", 100.0),
            kill("Other", "Third", 101.0),
            kill("Some One", "Third", 104.5),
            json!({
                "EventName": "Multikill", "EventTime": 104.5, "KillerName": "Some One",
                "KillStreak": 2
            }),
            json!({ "EventName": "Ace", "EventTime": 104.5, "Acer": "Other", "AcingTeam": "CHAOS" }),
            kill("Turret_T2_L_03_A", "Some One", 105.0),
        ];
        let told = game.told(&list(&all), &stats(106.0));
        let what: Vec<_> = told.iter().map(|t| t.what).collect();
        let one = Happened::Kill { headshot: false };
        assert_eq!(what, [one, one, Happened::Row(2), Happened::Death]);
        assert_eq!(told[0].ago, Duration::from_secs(6));
        assert_eq!(told[2].ago, Duration::from_millis(1500));
        assert_eq!(told[0].place.as_deref(), Some("Jinx"));
        let row = told[0].row;
        assert!(told[..3].iter().all(|t| t.row == row));
        assert!(game.told(&list(&all), &stats(107.0)).is_empty());

        all.push(kill("Some One#EUNE", "Other", 110.0));
        all.push(end("Win", 111.0));
        let told = game.told(&list(&all), &stats(500.0));
        assert_ne!(told[0].row, row, "after a death");
        assert_eq!(told[1].what, Happened::MatchEnd { won: Some(true) });
        assert_eq!(told[1].ago, LATEST, "after a pause");
    }

    #[test]
    fn what_was_before_is_not_news_and_a_spectator_is_no_player() {
        let before = list(&[kill("Some One", "Other", 10.0)]);
        let me = json!("Some One#EUNE");
        let mut game = Game::new(&me, &players(), &before).unwrap();
        assert!(game.told(&before, &stats(11.0)).is_empty());
        for me in [
            json!(""),
            json!({ "error": "Spectator" }),
            json!("Nobody#1"),
        ] {
            assert!(Game::new(&me, &players(), &before).is_none());
        }
        let mut tactics = stats(9.0);
        tactics["gameMode"] = json!("TFT");
        let mut game = Game::new(&me, &players(), &list(&[])).unwrap();
        let told = game.told(&list(&[end("Lose", 9.0)]), &tactics);
        assert_eq!(told[0].what, Happened::MatchEnd { won: Some(false) });
        assert_eq!(told[0].place, None);
    }

    #[test]
    fn the_root_of_riot_is_a_certificate() {
        let root = Certificate::from_pem(ROOT).unwrap();
        client().add_root_certificate(root).build().unwrap();
    }
}
