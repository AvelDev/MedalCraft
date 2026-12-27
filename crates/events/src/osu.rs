//! osu! has no interface of its own. Players who show their results on a stream run tosu or
//! gosumemory, and these answer on this computer: <https://github.com/tosuapp/tosu/wiki>.
//! MedalCraft only reads what they say and never touches the game.
use crate::{Reporter, Told, Unread, client, read_json};
use chrono::{DateTime, Utc};
use medalcraft_core::events::{Happened, Play};
use serde_json::Value;
use std::time::Duration;

const EVERY: Duration = Duration::from_millis(500);
const WAIT: Duration = Duration::from_secs(5);
/// Older results belong to a replay from the list of scores.
const OLD_HOURS: i64 = 24;
/// Answers between the map and its results; after more the map was given up.
const BETWEEN: u32 = 4;

pub(crate) async fn follow(address: String, to: Reporter) {
    let Ok(client) = client().build() else {
        return;
    };
    let mut tracker = Tracker::default();
    // The second one is how gosumemory calls it.
    let urls = ["/json/v2", "/json"].map(|path| format!("{address}{path}"));
    let mut url = 0;
    loop {
        let mut wait = EVERY;
        match read_json(&client, &urls[url]).await {
            Ok(state) => {
                if let Some(now) = Now::read(&state) {
                    to.heard();
                    to.tell(tracker.told(now));
                }
            }
            Err(e) => {
                tracker = Tracker::default();
                wait = WAIT;
                if e == Unread::Refused {
                    url = 1 - url;
                }
            }
        }
        tokio::time::sleep(wait).await;
    }
}

/// The two programs say the same in different shapes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Now {
    playing: bool,
    /// The screen with the results.
    results: bool,
    /// Whoever is signed in, and whoever made these results.
    own: String,
    player: String,
    title: Option<String>,
    misses: u64,
    slider_breaks: u64,
    accuracy: f64,
    points: f64,
    made: Option<DateTime<Utc>>,
}

impl Now {
    fn read(state: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let title = |v: &Value| v.as_str().filter(|t| !t.is_empty()).map(Into::into);
        let number = |v: &Value| v.as_f64().unwrap_or(0.0);
        let count = |v: &Value| v.as_u64().unwrap_or(0);
        let made = state["resultsScreen"]["createdAt"].as_str();
        let made = made.and_then(|t| t.parse().ok());
        // `menu` is only in the older shape.
        if let Some(screen) = state["menu"]["state"].as_u64() {
            let play = &state["gameplay"];
            return Some(Self {
                playing: screen == 2,
                results: screen == 7,
                own: String::new(),
                player: text(&play["name"]),
                title: title(&state["menu"]["bm"]["metadata"]["title"]),
                misses: count(&play["hits"]["0"]),
                slider_breaks: count(&play["hits"]["sliderBreaks"]),
                accuracy: number(&play["accuracy"]),
                points: number(&play["pp"]["current"]),
                made,
            });
        }
        let screen = state["state"]["number"].as_u64()?;
        let results = screen == 7;
        let shown = &state[if results { "resultsScreen" } else { "play" }];
        Some(Self {
            playing: screen == 2,
            results,
            own: text(&state["profile"]["name"]),
            player: text(&shown["playerName"]),
            title: title(&state["beatmap"]["title"]),
            misses: count(&shown["hits"]["0"]),
            slider_breaks: count(&state["play"]["hits"]["sliderBreaks"]),
            accuracy: number(&shown["accuracy"]),
            points: number(&shown["pp"]["current"]),
            made: made.filter(|_| results),
        })
    }

    /// Of somebody else, or an old one of the player.
    fn is_replay(&self) -> bool {
        let known = !self.own.is_empty() && !self.player.is_empty();
        let old = |made: DateTime<Utc>| (Utc::now() - made).num_hours() >= OLD_HOURS;
        (known && self.own != self.player) || self.made.is_some_and(old)
    }
}

/// A finished map is one that was played a moment before its results.
#[derive(Default)]
struct Tracker {
    played: Option<Now>,
    /// Answers since then.
    away: u32,
}

impl Tracker {
    fn told(&mut self, now: Now) -> Option<Told> {
        if now.playing {
            // The next map, or the same one from the beginning.
            self.played = (!now.is_replay()).then_some(now);
            self.away = 0;
            return None;
        }
        if !now.results {
            self.away += 1;
            self.played.take_if(|_| self.away > BETWEEN);
            return None;
        }
        let played = self.played.take()?;
        if now.is_replay() {
            return None;
        }
        let breaks = played.slider_breaks.max(now.slider_breaks);
        let points = now.points.max(0.0).round() as u32;
        Some(Told {
            what: Happened::Play(Play {
                full_combo: now.misses == 0 && breaks == 0,
                points: (points > 0).then_some(points),
                accuracy: (now.accuracy.clamp(0.0, 100.0) * 100.0).round() as u32,
            }),
            place: now.title,
            row: 0,
            ago: Duration::ZERO,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The parts that are read, in the shape from the wiki of tosu.
    fn tosu(state: u32, player: &str, misses: u32, breaks: u32) -> Value {
        json!({
            "client": "stable",
            "state": { "number": state, "name": "x" },
            "profile": { "id": 1, "name": "Me", "pp": 3382 },
            "beatmap": { "title": "circles!", "artist": "nekodex", "mapper": "peppy" },
            "play": {
                "playerName": player, "score": 1, "accuracy": 97.0,
                "hits": { "0": misses, "50": 0, "100": 3, "300": 90, "sliderBreaks": breaks },
                "pp": { "current": 300.2, "fc": 400.0 }
            },
            "resultsScreen": {
                "playerName": player, "accuracy": 98.534,
                "hits": { "0": misses, "50": 0, "100": 3, "300": 90 },
                "rank": "S", "maxCombo": 500, "pp": { "current": 411.6, "fc": 411.6 },
                "createdAt": Utc::now().to_rfc3339()
            }
        })
    }

    fn run(states: &[Value]) -> Vec<Told> {
        let mut tracker = Tracker::default();
        let told = states.iter().filter_map(|s| tracker.told(Now::read(s)?));
        told.collect()
    }

    #[test]
    fn a_finished_map_is_told_once() {
        let told = run(&[
            tosu(5, "", 0, 0),
            tosu(2, "Me", 0, 0),
            tosu(7, "Me", 0, 0),
            tosu(7, "Me", 0, 0),
            tosu(5, "Me", 0, 0),
        ]);
        let play = Play {
            full_combo: true,
            points: Some(412),
            accuracy: 9853,
        };
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].what, Happened::Play(play));
        assert_eq!(told[0].place.as_deref(), Some("circles!"));
        for (misses, breaks) in [(1, 0), (0, 1)] {
            let told = run(&[2, 7].map(|state| tosu(state, "Me", misses, breaks)));
            assert!(matches!(told[0].what, Happened::Play(p) if !p.full_combo));
        }
    }

    #[test]
    fn replays_and_given_up_maps_do_not_count() {
        assert!(run(&[2, 7].map(|state| tosu(state, "Other", 0, 0))).is_empty());
        let mut left = vec![tosu(2, "Me", 0, 0)];
        left.extend(vec![tosu(5, "Me", 0, 0); 20]);
        left.push(tosu(7, "Me", 0, 0));
        assert!(run(&left).is_empty(), "results opened from the list");
        // An own replay from last year.
        let mut old = tosu(7, "Me", 0, 0);
        old["resultsScreen"]["createdAt"] = json!("2025-01-05T10:00:00.000Z");
        assert!(run(&[tosu(2, "Me", 0, 0), old]).is_empty());
        assert!(run(&[json!({ "error": "not_ready" }), json!(null)]).is_empty());
    }

    #[test]
    fn gosumemory_is_understood_too() {
        let state = |n: u32| {
            json!({
                "menu": { "state": n, "bm": { "metadata": { "title": "Song" } } },
                "gameplay": {
                    "name": "Me", "accuracy": 100.0, "pp": { "current": 0 },
                    "hits": { "0": 0, "sliderBreaks": 0 }
                }
            })
        };
        let told = run(&[state(2), state(7)]);
        let play = Play {
            full_combo: true,
            points: None,
            accuracy: 10_000,
        };
        assert_eq!(told[0].what, Happened::Play(play));
    }
}
