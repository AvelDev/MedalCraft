//! Rocket League: the Stats API of the game, a stream of JSON on this computer. The player has
//! to turn it on in a file of the game: <https://www.rocketleague.com/en/developer/stats-api>.
use crate::{Reporter, Told, first_row};
use medalcraft_core::events::Happened;
use serde_json::Value;
use std::time::Duration;
use tokio::{io::AsyncReadExt, net::TcpStream};

const AGAIN: Duration = Duration::from_secs(5);
/// One message is a few thousand bytes.
const LONGEST: usize = 1 << 20;

pub(crate) async fn follow(address: (&'static str, u16), to: Reporter) {
    loop {
        if let Ok(mut stream) = TcpStream::connect(address).await {
            let mut game = Match::new();
            let mut text = Vec::new();
            let mut part = vec![0; 16 << 10];
            while let Ok(n @ 1..) = stream.read(&mut part).await {
                text.extend_from_slice(&part[..n]);
                let Some(messages) = cut(&mut text) else {
                    // Not what the game would say.
                    break;
                };
                for message in messages {
                    to.heard();
                    to.tell(game.told(&message));
                }
            }
        }
        tokio::time::sleep(AGAIN).await;
    }
}

/// Takes whole messages from the beginning of the text. `None`: this is not JSON.
fn cut(text: &mut Vec<u8>) -> Option<Vec<Value>> {
    let mut all = Vec::new();
    let mut messages = serde_json::Deserializer::from_slice(text).into_iter::<Value>();
    let mut end = 0;
    let good = loop {
        match messages.next() {
            Some(Ok(message)) => {
                end = messages.byte_offset();
                all.push(message);
            }
            None => break true,
            Some(Err(e)) => break e.is_eof(),
        }
    };
    text.drain(..end);
    (good && text.len() < LONGEST).then_some(all)
}

struct Match {
    /// The one who had the camera at the beginning: the name and the team.
    me: Option<(String, u64)>,
    /// Somebody who watches the match or a replay.
    watches: bool,
    /// The replay after a goal, in which the goal is told once more.
    replay: bool,
    over: bool,
    row: u64,
}

impl Match {
    fn new() -> Self {
        Self {
            me: None,
            watches: false,
            replay: false,
            over: false,
            row: first_row(),
        }
    }

    fn told(&mut self, message: &Value) -> Option<Told> {
        // The data may be a text with JSON in it.
        let inner = message["Data"].as_str();
        let inner = inner.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let data = inner.as_ref().unwrap_or(&message["Data"]);
        let what = match message["Event"].as_str()? {
            "MatchCreated" | "MatchDestroyed" => {
                *self = Self::new();
                return None;
            }
            "ReplayCreated" => {
                *self = Self::new();
                self.watches = true;
                return None;
            }
            "GoalReplayStart" => {
                self.replay = true;
                return None;
            }
            "GoalReplayEnd" | "CountdownBegin" | "RoundStarted" => {
                self.replay = false;
                return None;
            }
            "UpdateState" => {
                self.look(data);
                return None;
            }
            "GoalScored" if self.is_me(&data["Scorer"]) => Happened::Goal,
            "StatfeedEvent" if self.is_me(&data["MainTarget"]) => {
                if !["Save", "EpicSave"].contains(&data["EventName"].as_str()?) {
                    return None;
                }
                Happened::Save
            }
            "MatchEnded" if !self.watches && !self.over => {
                let team = self.me.as_ref()?.1;
                self.over = true;
                // Below zero nobody has won.
                let won = data["WinnerTeamNum"].as_u64().map(|w| w == team);
                Happened::MatchEnd { won }
            }
            _ => return None,
        };
        Some(Told {
            what,
            place: None,
            row: self.row,
            ago: Duration::ZERO,
        })
    }

    fn is_me(&self, player: &Value) -> bool {
        let me = self.me.as_ref().filter(|_| !self.watches && !self.replay);
        me.is_some_and(|(name, team)| {
            player["Name"].as_str() == Some(name) && player["TeamNum"].as_u64() == Some(*team)
        })
    }

    /// The game does not say who plays on this computer. Whoever plays sees the boost of one
    /// team only and has the own car in the camera.
    fn look(&mut self, data: &Value) {
        let game = &data["Game"];
        if self.me.is_some() || self.watches || self.replay || game["bReplay"] == true {
            return;
        }
        let players = data["Players"].as_array().map_or(&[][..], Vec::as_slice);
        let sees = |team: u64| {
            let mut of = players
                .iter()
                .filter(|p| p["TeamNum"].as_u64() == Some(team));
            of.any(|p| !p["Boost"].is_null())
        };
        if sees(0) && sees(1) {
            self.watches = true;
            return;
        }
        let target = &game["Target"];
        if game["bHasTarget"] == true
            && let (Some(name), Some(team)) = (target["Name"].as_str(), target["TeamNum"].as_u64())
            && !name.is_empty()
            && sees(team)
        {
            self.me = Some((name.into(), team));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// After the sample of the documentation.
    fn state(both: bool, replay: bool) -> Value {
        let mut other = json!({ "Name": "PlayerB", "Shortcut": 2, "TeamNum": 1, "Goals": 0 });
        if both {
            other["Boost"] = json!(20);
        }
        json!({
            "Event": "UpdateState",
            "Data": {
                "MatchGuid": "A1B2",
                "Players": [
                    {
                        "Name": "PlayerA", "PrimaryId": "Steam|123|0", "Shortcut": 1,
                        "TeamNum": 0, "Score": 125, "Goals": 1, "Boost": 45, "bHasCar": true
                    },
                    other
                ],
                "Game": {
                    "TimeSeconds": 180, "bReplay": replay, "Arena": "Stadium_P",
                    "bHasTarget": true,
                    "Target": { "Name": "PlayerA", "Shortcut": 1, "TeamNum": 0 }
                }
            }
        })
    }

    fn goal(name: &str) -> Value {
        let team = u8::from(name != "PlayerA");
        json!({
            "Event": "GoalScored",
            "Data": {
                "GoalSpeed": 87.3, "GoalTime": 127.5,
                "Scorer": { "Name": name, "Shortcut": 1, "TeamNum": team }
            }
        })
    }

    fn event(name: &str) -> Value {
        json!({ "Event": name, "Data": { "MatchGuid": "A1B2" } })
    }

    fn save() -> Value {
        json!({
            "Event": "StatfeedEvent",
            "Data": {
                "EventName": "EpicSave", "Type": "Epic Save",
                "MainTarget": { "Name": "PlayerA", "Shortcut": 1, "TeamNum": 0 }
            }
        })
    }

    fn end(winner: i32) -> Value {
        json!({ "Event": "MatchEnded", "Data": { "WinnerTeamNum": winner } })
    }

    fn run(messages: &[Value]) -> Vec<Happened> {
        let mut game = Match::new();
        let told = messages.iter().filter_map(|m| game.told(m));
        told.map(|t| t.what).collect()
    }

    #[test]
    fn goals_saves_and_the_end_belong_to_the_player() {
        // The data as a text.
        let text = json!({ "Event": "GoalScored", "Data": goal("PlayerA")["Data"].to_string() });
        let told = run(&[
            state(false, false),
            goal("PlayerB"),
            goal("PlayerA"),
            event("GoalReplayStart"),
            goal("PlayerA"),
            event("GoalReplayEnd"),
            save(),
            text,
            end(0),
            end(0),
        ]);
        let won = Happened::MatchEnd { won: Some(true) };
        assert_eq!(told, [Happened::Goal, Happened::Save, Happened::Goal, won]);
        let told = run(&[state(false, false), end(-1)]);
        assert_eq!(told, [Happened::MatchEnd { won: None }]);
    }

    #[test]
    fn whoever_watches_has_no_events() {
        assert!(run(&[state(true, false), goal("PlayerA"), save(), end(0)]).is_empty());
        let replay = event("ReplayCreated");
        assert!(run(&[replay, state(false, false), goal("PlayerA"), end(0)]).is_empty());
        assert!(run(&[state(false, true), goal("PlayerA")]).is_empty());
    }

    #[test]
    fn messages_come_in_any_parts() {
        let whole = format!("{}{}\n{}", goal("a"), event("b"), save());
        let (mut text, mut all) = (Vec::new(), Vec::new());
        for byte in whole.bytes() {
            text.push(byte);
            all.extend(cut(&mut text).unwrap());
        }
        assert_eq!(all, [goal("a"), event("b"), save()]);
        assert!(cut(&mut b"HTTP/1.1 400".to_vec()).is_none());
    }
}
