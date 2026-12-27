//! What changed between two states posted by Counter-Strike 2 or Dota 2. The first state only
//! says where the counting begins.
use crate::{Fight, Told, first_row};
use medalcraft_core::{clock::SessionClock, events::Happened};
use serde_json::Value;
use std::time::Duration;

/// Dota 2 itself counts kills with shorter pauses as one row.
const DOTA_FIGHT: Duration = Duration::from_secs(18);

fn told(what: Happened, place: &Option<String>, row: u64) -> Told {
    Told {
        what,
        place: place.clone(),
        row,
        ago: Duration::ZERO,
    }
}

/// `some_words` as a name.
fn words(id: &str) -> String {
    let words = id.split('_').filter(|w| !w.is_empty()).map(|w| {
        let mut letters = w.chars();
        let first = letters.next().map(|c| c.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// "de_mirage" → "Mirage". A map from the workshop has its folder in front.
fn map_name(id: &str) -> Option<String> {
    let file = id.rsplit(['/', '\\']).next()?;
    let name = ["de_", "cs_", "ar_", "gg_", "dz_", "aim_", "fy_"]
        .iter()
        .find_map(|kind| file.strip_prefix(kind))
        .unwrap_or(file);
    match name {
        "" => None,
        "dust2" => Some("Dust II".into()),
        _ => Some(words(name)),
    }
}

/// What the player had in the last state.
#[derive(Clone, Copy)]
struct Counted {
    kills: u64,
    deaths: u64,
    round: u64,
    round_kills: u64,
    round_headshots: u64,
}

pub(crate) struct Cs2 {
    map: Option<String>,
    team: Option<String>,
    counted: Option<Counted>,
    alive: bool,
    /// Deaths seen before the game counted them.
    uncounted: u64,
    row: u64,
    round_over: bool,
    match_over: bool,
}

impl Cs2 {
    pub fn new() -> Self {
        Self {
            map: None,
            team: None,
            counted: None,
            alive: false,
            uncounted: 0,
            row: first_row(),
            round_over: false,
            match_over: false,
        }
    }

    fn die(&mut self, place: &Option<String>, all: &mut Vec<Told>) {
        self.alive = false;
        all.push(told(Happened::Death, place, self.row));
        self.row += 1;
    }

    pub fn told(&mut self, state: &Value) -> Vec<Told> {
        let mut all = Vec::new();
        let map = &state["map"];
        let id = map["name"].as_str();
        let phase = map["phase"].as_str().unwrap_or_default();
        // The menu, another match, or somebody who only watches: a spectator or a replay.
        let watches = state["allplayers"].is_object();
        let next = self.match_over && phase != "gameover";
        if id.is_none() || watches || next || self.map.as_deref() != id {
            *self = Self {
                map: id.filter(|_| !watches).map(Into::into),
                row: self.row + 1,
                ..Self::new()
            };
            if id.is_none() || watches {
                return all;
            }
        }
        let place = id.and_then(map_name);
        let warmup = phase == "warmup";
        let me = state["provider"]["steamid"].as_str();
        let player = &state["player"];
        let playing = player["activity"].as_str() != Some("menu");
        match player["steamid"].as_str() {
            Some(shown) if Some(shown) == me => {
                if let Some(team) = player["team"].as_str() {
                    self.team = Some(team.into());
                }
                self.count(state, warmup, &place, &mut all);
            }
            // The camera is with another player: this one has died.
            Some(_) if self.alive && playing && !warmup => {
                self.uncounted += 1;
                self.die(&place, &mut all);
            }
            _ => {}
        }
        // The team is known only when the player has played.
        let Some(team) = self.team.clone() else {
            return all;
        };
        let round = &state["round"];
        let over = round["phase"].as_str() == Some("over");
        if over && !self.round_over && !warmup {
            let won = round["win_team"].as_str().map(|w| w == team);
            all.push(told(Happened::RoundEnd { won }, &place, self.row));
        }
        self.round_over = over;
        if phase == "gameover" && !self.match_over {
            self.match_over = true;
            let score = |team: &str| map[team]["score"].as_u64();
            let won = match (score("team_ct"), score("team_t")) {
                (Some(ct), Some(t)) if ct != t => Some((ct > t) == (team == "CT")),
                (Some(_), Some(_)) => Some(false),
                _ => None,
            };
            all.push(told(Happened::MatchEnd { won }, &place, self.row));
        }
        all
    }

    /// The state of the one who plays here.
    fn count(&mut self, state: &Value, warmup: bool, place: &Option<String>, all: &mut Vec<Told>) {
        let (stats, now) = (&state["player"]["match_stats"], &state["player"]["state"]);
        let (Some(kills), Some(round_kills)) =
            (stats["kills"].as_u64(), now["round_kills"].as_u64())
        else {
            return;
        };
        let new = Counted {
            kills,
            deaths: stats["deaths"].as_u64().unwrap_or(0),
            round: state["map"]["round"].as_u64().unwrap_or(0),
            round_kills,
            round_headshots: now["round_killhs"].as_u64().unwrap_or(0),
        };
        let health = now["health"].as_u64().unwrap_or(0);
        let old = self.counted.replace(new);
        let Some(old) = old.filter(|_| !warmup) else {
            self.alive = health > 0;
            self.uncounted = 0;
            return;
        };
        if new.round != old.round {
            self.row += 1;
        }
        let died = new.deaths.saturating_sub(old.deaths);
        let known = died.min(self.uncounted);
        self.uncounted -= known;
        // Alive again before anybody was told, for example in a deathmatch.
        if died > known && health > 0 {
            self.die(place, all);
        }
        // Kills from after a death, seen in the next round, have no known time.
        let same_life = new.round == old.round && round_kills >= old.round_kills;
        let (before, headshots) = match same_life {
            true => (old.round_kills, old.round_headshots),
            false => (0, 0),
        };
        let fresh = kills
            .saturating_sub(old.kills)
            .min(round_kills.saturating_sub(before));
        let headshots = new.round_headshots.saturating_sub(headshots);
        for n in 0..fresh {
            let headshot = n < headshots;
            all.push(told(Happened::Kill { headshot }, place, self.row));
        }
        // Elsewhere the other team has more or fewer players than five.
        let mode = state["map"]["mode"].as_str();
        let fives = matches!(mode, Some("competitive" | "premier"));
        if fives && fresh > 0 && round_kills >= 5 && before < 5 {
            all.push(told(Happened::Ace, place, self.row));
        }
        if health > 0 {
            self.alive = true;
        } else if self.alive {
            self.uncounted += u64::from(died == known);
            self.die(place, all);
        }
    }
}

/// Heroes whose identifier is not their name.
#[rustfmt::skip]
const HEROES: [(&str, &str); 20] = [
    ("abyssal_underlord", "Underlord"), ("antimage", "Anti-Mage"),
    ("centaur", "Centaur Warrunner"), ("doom_bringer", "Doom"), ("furion", "Nature's Prophet"),
    ("keeper_of_the_light", "Keeper of the Light"), ("life_stealer", "Lifestealer"),
    ("magnataur", "Magnus"), ("necrolyte", "Necrophos"), ("nevermore", "Shadow Fiend"),
    ("obsidian_destroyer", "Outworld Destroyer"), ("queenofpain", "Queen of Pain"),
    ("rattletrap", "Clockwerk"), ("shredder", "Timbersaw"), ("skeleton_king", "Wraith King"),
    ("treant", "Treant Protector"), ("vengefulspirit", "Vengeful Spirit"),
    ("windrunner", "Windranger"), ("wisp", "Io"), ("zuus", "Zeus"),
];

fn hero_name(id: &str) -> Option<String> {
    let id = id.strip_prefix("npc_dota_hero_")?;
    let known = HEROES.iter().find(|h| h.0 == id);
    Some(known.map_or_else(|| words(id), |h| h.1.into()))
}

pub(crate) struct Dota2 {
    game: Option<String>,
    /// Kills and deaths.
    counted: Option<(u64, u64)>,
    fight: Fight,
    over: bool,
}

impl Dota2 {
    pub fn new() -> Self {
        Self {
            game: None,
            counted: None,
            fight: Fight::new(),
            over: false,
        }
    }

    pub fn told(&mut self, state: &Value) -> Vec<Told> {
        self.told_at(state, SessionClock::now())
    }

    fn told_at(&mut self, state: &Value, now: Duration) -> Vec<Told> {
        let mut all = Vec::new();
        let (map, player) = (&state["map"], &state["player"]);
        let game = map["matchid"].as_str();
        if self.game.as_deref() != game {
            self.game = game.map(Into::into);
            (self.counted, self.over) = (None, false);
            self.fight.end();
        }
        // Whoever watches gets teams with their players here instead of one player.
        let number = |key: &str| player[key].as_u64();
        let (Some(kills), Some(deaths)) = (number("kills"), number("deaths")) else {
            self.counted = None;
            return all;
        };
        let team = player["team_name"].as_str().unwrap_or_default();
        if game.is_none() || !["radiant", "dire"].contains(&team) {
            return all;
        }
        let place = state["hero"]["name"].as_str().and_then(hero_name);
        if let Some((old_kills, old_deaths)) = self.counted.replace((kills, deaths)) {
            // Hundreds at once are a mistake of a custom game.
            for _ in 0..kills.saturating_sub(old_kills).min(10) {
                let row = self.fight.kill(now, DOTA_FIGHT);
                all.push(told(Happened::Kill { headshot: false }, &place, row));
            }
            if deaths > old_deaths {
                all.push(told(Happened::Death, &place, self.fight.row));
                self.fight.end();
            }
        }
        let over = map["game_state"].as_str() == Some("DOTA_GAMERULES_STATE_POST_GAME");
        if over && !std::mem::replace(&mut self.over, over) {
            let winner = map["win_team"].as_str().filter(|w| *w != "none");
            let won = winner.map(|w| w == team);
            all.push(told(Happened::MatchEnd { won }, &place, self.fight.row));
        }
        all
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "76561190000000001";
    const OTHER: &str = "76561190000000002";
    const KILL: Happened = Happened::Kill { headshot: false };
    const HEADSHOT: Happened = Happened::Kill { headshot: true };

    /// The shape of what the game posts, with made-up players.
    pub(crate) fn cs2(kills: u32, round_kills: u32, health: u32) -> Value {
        json!({
            "provider": {
                "name": "Counter-Strike: Global Offensive", "appid": 730, "version": 14100,
                "steamid": ME, "timestamp": 1_790_000_000
            },
            "map": {
                "mode": "competitive", "name": "de_mirage", "phase": "live", "round": 3,
                "team_ct": { "score": 2, "consecutive_round_losses": 0, "timeouts_remaining": 1 },
                "team_t": { "score": 1, "consecutive_round_losses": 1, "timeouts_remaining": 1 },
                "num_matches_to_win_series": 0
            },
            "round": { "phase": "live" },
            "player": {
                "steamid": ME, "name": "Player", "observer_slot": 1, "team": "CT",
                "activity": "playing",
                "state": {
                    "health": health, "armor": 100, "helmet": true, "flashed": 0, "smoked": 0,
                    "burning": 0, "money": 3000, "round_kills": round_kills, "round_killhs": 0,
                    "equip_value": 4400
                },
                "match_stats": {
                    "kills": kills, "assists": 0, "deaths": 0, "mvps": 0, "score": kills * 2
                }
            },
            "auth": { "token": "TOKEN" }
        })
    }

    fn whats(told: &[Told]) -> Vec<Happened> {
        told.iter().map(|t| t.what).collect()
    }

    #[test]
    fn kills_of_the_player_are_counted_from_the_first_state() {
        let mut game = Cs2::new();
        assert!(game.told(&cs2(7, 2, 100)).is_empty());
        let mut two = cs2(9, 4, 50);
        two["player"]["state"]["round_killhs"] = json!(1);
        let told = game.told(&two);
        assert_eq!(whats(&told), [HEADSHOT, KILL]);
        assert_eq!(told[0].place.as_deref(), Some("Mirage"));
        assert!(game.told(&two).is_empty(), "nothing new");
        let mut five = cs2(10, 5, 50);
        five["player"]["state"]["round_killhs"] = json!(1);
        let last = game.told(&five);
        assert_eq!(whats(&last), [KILL, Happened::Ace]);
        assert_eq!(last[0].row, told[0].row);

        // The next round is another row.
        let mut next = cs2(11, 1, 100);
        next["map"]["round"] = json!(4);
        let next = game.told(&next);
        assert_eq!(whats(&next), [KILL]);
        assert_ne!(next[0].row, told[0].row);
    }

    #[test]
    fn five_kills_are_an_ace_only_against_a_team_of_five() {
        for (mode, ace) in [
            ("competitive", true),
            ("premier", true),
            ("casual", false),
            ("deathmatch", false),
            ("scrimcomp2v2", false),
        ] {
            let mut game = Cs2::new();
            let mut state = cs2(4, 4, 100);
            state["map"]["mode"] = json!(mode);
            game.told(&state);
            state["player"]["match_stats"]["kills"] = json!(5);
            state["player"]["state"]["round_kills"] = json!(5);
            let told = game.told(&state);
            assert_eq!(told.iter().any(|t| t.what == Happened::Ace), ace, "{mode}");
        }
    }

    #[test]
    fn a_death_is_told_once_and_the_kills_of_the_one_watched_do_not_count() {
        let mut game = Cs2::new();
        game.told(&cs2(1, 1, 100));
        // The last shot and the death in one state.
        let told = game.told(&cs2(2, 2, 0));
        assert_eq!(whats(&told), [KILL, Happened::Death]);
        let mut watched = cs2(20, 3, 100);
        watched["player"]["steamid"] = json!(OTHER);
        assert!(game.told(&watched).is_empty());
        watched["player"]["match_stats"]["kills"] = json!(21);
        assert!(game.told(&watched).is_empty());
        // Back in the next round, where the game has counted the death.
        let mut back = cs2(2, 0, 100);
        back["map"]["round"] = json!(4);
        back["player"]["match_stats"]["deaths"] = json!(1);
        assert!(game.told(&back).is_empty());
        // This time only the camera says it.
        assert_eq!(whats(&game.told(&watched)), [Happened::Death]);
        assert!(game.told(&watched).is_empty());
        back["map"]["round"] = json!(5);
        back["player"]["match_stats"]["deaths"] = json!(2);
        // A kill of the burning floor after the death, seen a round later.
        back["player"]["match_stats"]["kills"] = json!(3);
        assert!(game.told(&back).is_empty());
        // A deathmatch: alive again before the next state.
        back["player"]["match_stats"]["deaths"] = json!(3);
        assert_eq!(whats(&game.told(&back)), [Happened::Death]);
    }

    #[test]
    fn rounds_and_matches_end_once() {
        let mut game = Cs2::new();
        game.told(&cs2(1, 1, 100));
        let mut end = cs2(1, 1, 100);
        end["round"] = json!({ "phase": "over", "win_team": "CT", "bomb": "defused" });
        let won = Some(true);
        assert_eq!(whats(&game.told(&end)), [Happened::RoundEnd { won }]);
        assert!(game.told(&end).is_empty());
        end["map"]["phase"] = json!("gameover");
        assert_eq!(whats(&game.told(&end)), [Happened::MatchEnd { won }]);
        assert!(game.told(&end).is_empty());
        // The same map again, with the statistics from the beginning.
        assert!(game.told(&cs2(0, 0, 100)).is_empty());
        let mut lost = cs2(0, 0, 100);
        lost["player"]["team"] = json!("T");
        lost["map"]["phase"] = json!("gameover");
        let won = Some(false);
        assert_eq!(whats(&game.told(&lost)), [Happened::MatchEnd { won }]);
    }

    #[test]
    fn warmup_menu_spectators_and_replays_say_nothing() {
        let mut game = Cs2::new();
        let warm = |kills| {
            let mut state = cs2(kills, kills, 100);
            state["map"]["phase"] = json!("warmup");
            state
        };
        assert!(game.told(&warm(0)).is_empty() && game.told(&warm(3)).is_empty());
        assert!(game.told(&cs2(0, 0, 100)).is_empty());
        assert_eq!(whats(&game.told(&cs2(1, 1, 100))), [KILL]);
        let menu = json!({
            "provider": { "steamid": ME },
            "player": { "steamid": ME, "activity": "menu" }
        });
        assert!(game.told(&menu).is_empty());

        // Whoever watches, even a replay of an own match, gets the list of all players.
        for steamid in [OTHER, ME] {
            let mut game = Cs2::new();
            for kills in 0..6 {
                let mut state = cs2(kills, kills, 100);
                state["player"]["steamid"] = json!(steamid);
                state["allplayers"] = json!({ OTHER: { "name": "Other" } });
                state["map"]["phase"] = json!(if kills == 5 { "gameover" } else { "live" });
                assert!(game.told(&state).is_empty());
            }
        }
        // A camera without a match of one's own.
        let mut game = Cs2::new();
        for phase in ["live", "over"] {
            let mut state = cs2(1, 1, 100);
            state["player"]["steamid"] = json!(OTHER);
            state["round"]["phase"] = json!(phase);
            assert!(game.told(&state).is_empty());
        }
    }

    #[test]
    fn strange_states_do_no_harm() {
        let mut game = Cs2::new();
        let mut dota = Dota2::new();
        for state in [
            json!(null),
            json!([]),
            json!({ "map": 1, "player": "x" }),
            json!({ "map": { "name": 5 }, "player": { "steamid": null } }),
        ] {
            assert!(game.told(&state).is_empty() && dota.told(&state).is_empty());
        }
    }

    #[test]
    fn maps_and_heroes_have_names() {
        for (id, name) in [
            ("de_mirage", "Mirage"),
            ("de_dust2", "Dust II"),
            ("cs_office", "Office"),
            ("workshop/123456/de_new_map", "New Map"),
            ("ar_shoots", "Shoots"),
        ] {
            assert_eq!(map_name(id).as_deref(), Some(name));
        }
        for (id, name) in [
            ("npc_dota_hero_queenofpain", "Queen of Pain"),
            ("npc_dota_hero_crystal_maiden", "Crystal Maiden"),
        ] {
            assert_eq!(hero_name(id).as_deref(), Some(name));
        }
        assert_eq!(hero_name(""), None);
    }

    fn dota(kills: u32, deaths: u32) -> Value {
        json!({
            "provider": { "name": "Dota 2", "appid": 570, "version": 48, "timestamp": 1 },
            "map": {
                "name": "start", "matchid": "7000000001", "game_time": 600, "clock_time": 510,
                "daytime": true, "nightstalker_night": false, "paused": false,
                "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS", "win_team": "none",
                "customgamename": "", "ward_purchase_cooldown": 0
            },
            "player": {
                "steamid": ME, "accountid": "1", "name": "Player", "activity": "playing",
                "kills": kills, "deaths": deaths, "assists": 0, "last_hits": 40, "denies": 3,
                "kill_streak": kills, "commands_issued": 900, "kill_list": {},
                "team_name": "radiant", "gold": 700
            },
            "hero": { "id": 35, "name": "npc_dota_hero_sniper", "level": 9, "alive": true },
            "auth": { "token": "TOKEN" }
        })
    }

    #[test]
    fn dota_has_fights_deaths_and_an_end() {
        let mut game = Dota2::new();
        let at = Duration::from_secs;
        assert!(game.told_at(&dota(4, 1), at(100)).is_empty());
        let first = game.told_at(&dota(5, 1), at(110));
        assert_eq!(whats(&first), [KILL]);
        assert_eq!(first[0].place.as_deref(), Some("Sniper"));
        let same = game.told_at(&dota(6, 1), at(125));
        assert_eq!(same[0].row, first[0].row);
        let later = game.told_at(&dota(7, 2), at(200));
        assert_eq!(whats(&later), [KILL, Happened::Death]);
        assert_ne!(later[0].row, first[0].row);
        assert_ne!(game.told_at(&dota(8, 2), at(201))[0].row, later[0].row);

        let mut end = dota(8, 2);
        end["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
        end["map"]["win_team"] = json!("dire");
        let won = Some(false);
        assert_eq!(whats(&game.told(&end)), [Happened::MatchEnd { won }]);
        assert!(game.told(&end).is_empty());

        // Watching: teams instead of the player.
        let mut watched = dota(0, 0);
        watched["map"]["matchid"] = json!("7000000002");
        for kills in 0..3 {
            watched["player"] = json!({
                "team2": { "player0": { "kills": kills, "deaths": 0 } },
                "team3": { "player5": { "kills": 0, "deaths": kills } }
            });
            watched["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
            assert!(game.told(&watched).is_empty());
        }
    }
}
