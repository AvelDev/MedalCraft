//! Library view model: filtering, sorting and packing day groups into rows. Pure code.
use super::{lang::tr, text};
use chrono::{DateTime, Local, NaiveDate};
use medalcraft_core::library::{ClipKind, ClipRecord, SCREEN};
use std::collections::HashMap;

/// Label of clips recorded without a detected game.
/// The user changed something in it, apart from what it was recorded with.
pub fn is_edited(c: &ClipRecord) -> bool {
    let edit = c.edit.as_ref();
    edit.is_some_and(|e| !e.has_only_layers(c.duration_ms))
}

pub fn no_game() -> &'static str {
    tr!("Desktop")
}

/// Label of recordings of the screen alone.
pub fn screen() -> &'static str {
    tr!("Screen")
}

pub fn game(c: &ClipRecord) -> &str {
    match c.game.as_deref() {
        Some(SCREEN) => screen(),
        Some(game) => game,
        None => no_game(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Longest,
    Largest,
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// all | recordings | screenshots | drafts | trash | favorites | uploaded | album:<name>
    pub section: String,
    pub text: String,
    pub game: Option<String>,
    /// Newest N days, counted in calendar days.
    pub days: Option<i64>,
    /// disk | cloud | edited
    pub status: Option<String>,
    pub sort: Sort,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            section: "all".into(),
            text: String::new(),
            game: None,
            days: None,
            status: None,
            sort: Sort::Newest,
        }
    }
}

impl Query {
    pub fn filtered(&self) -> bool {
        self.game.is_some() || self.days.is_some() || self.status.is_some()
    }
    pub fn clear(&mut self) {
        (self.game, self.days, self.status) = (None, None, None);
        self.text.clear();
    }
    pub fn album(&self) -> Option<&str> {
        self.section.strip_prefix("album:")
    }
}

/// Lowercase without Polish diacritics, so "lodka" finds "Łódka".
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            c => c,
        })
        .collect()
}

pub fn select(
    clips: &[ClipRecord],
    trash: &[ClipRecord],
    q: &Query,
    today: NaiveDate,
) -> Vec<ClipRecord> {
    let words: Vec<String> = fold(&q.text).split_whitespace().map(Into::into).collect();
    let in_trash = q.section == "trash";
    let mut found: Vec<ClipRecord> = if in_trash { trash } else { clips }
        .iter()
        .filter(|c| match q.section.as_str() {
            "recordings" => c.kind == ClipKind::Recording,
            "screenshots" => c.kind == ClipKind::Screenshot,
            "drafts" => c.files().any(|f| f.draft.is_some()),
            "favorites" => c.favorite,
            "uploaded" => c.files().any(|f| f.remote_id.is_some()),
            _ => q
                .album()
                .is_none_or(|name| c.albums.iter().any(|a| a == name)),
        })
        .filter(|c| {
            let hay = fold(&format!("{} {}", c.title, game(c)));
            words.iter().all(|w| hay.contains(w))
        })
        .filter(|c| in_trash || q.game.as_deref().is_none_or(|g| g == game(c)))
        .filter(|c| {
            in_trash
                || q.days.is_none_or(|n| {
                    text::local(c.created_unix_ms)
                        .is_some_and(|t| (today - t.date_naive()).num_days() < n)
                })
        })
        .filter(|c| {
            in_trash
                || match q.status.as_deref() {
                    Some("disk") => c.files().all(|f| f.remote_id.is_none()),
                    Some("cloud") => c.files().any(|f| f.remote_id.is_some()),
                    Some("edited") => c.files().any(is_edited),
                    _ => true,
                }
        })
        .cloned()
        .collect();
    if in_trash {
        return found; // newest deletion first
    }
    match q.sort {
        Sort::Newest => found.sort_by_key(|c| std::cmp::Reverse(c.created_unix_ms)),
        Sort::Oldest => found.sort_by_key(|c| c.created_unix_ms),
        Sort::Longest => found.sort_by_key(|c| std::cmp::Reverse(c.duration_ms)),
        Sort::Largest => found.sort_by_key(|c| std::cmp::Reverse(c.bytes())),
        Sort::Name => found.sort_by_key(|c| fold(&c.title)),
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub index: usize,
    /// (day, game), on the first clip of a group.
    pub heading: Option<(String, String)>,
}

/// Rows of clip indices. Groups that fit completely share a row.
pub fn rows(
    clips: &[ClipRecord],
    columns: usize,
    grouped: bool,
    now: DateTime<Local>,
) -> Vec<Vec<Cell>> {
    let columns = columns.max(1);
    let plain = |index| Cell {
        index,
        heading: None,
    };
    if !grouped {
        let all: Vec<Cell> = (0..clips.len()).map(plain).collect();
        return all.chunks(columns).map(<[Cell]>::to_vec).collect();
    }
    let key = |c: &ClipRecord| {
        let date = text::local(c.created_unix_ms).map(|t| t.date_naive());
        (date, game(c).to_owned())
    };
    let today = now.date_naive();
    let mut out: Vec<Vec<Cell>> = Vec::new();
    // The last row holds only complete groups, so another one may join it.
    let mut open = false;
    let mut start = 0;
    while start < clips.len() {
        let group = key(&clips[start]);
        let len = clips[start..]
            .iter()
            .take_while(|c| key(c) == group)
            .count();
        let mut cells: Vec<Cell> = (start..start + len).map(plain).collect();
        let day = group.0.map_or_else(String::new, |d| text::day(d, today));
        cells[0].heading = Some((day, group.1));
        match out.last_mut() {
            Some(row) if open && row.len() + len <= columns => row.extend(cells),
            _ => {
                open = len <= columns;
                out.extend(cells.chunks(columns).map(<[Cell]>::to_vec));
            }
        }
        start += len;
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

/// Next (row, column) for a key; `rows` holds the number of clips in each row.
pub fn step(rows: &[usize], (row, column): (usize, usize), step: Step) -> Option<(usize, usize)> {
    const PAGE: usize = 3;
    let last = rows.len().checked_sub(1)?;
    let end = |row: usize| rows[row].saturating_sub(1);
    let row = row.min(last);
    let column = column.min(end(row));
    let below = |row: usize| (row, column.min(end(row)));
    Some(match step {
        Step::Left if column > 0 => (row, column - 1),
        Step::Left if row > 0 => (row - 1, end(row - 1)),
        Step::Right if column < end(row) => (row, column + 1),
        Step::Right if row < last => (row + 1, 0),
        Step::Left | Step::Right => (row, column),
        Step::Up => below(row.saturating_sub(1)),
        Step::Down => below((row + 1).min(last)),
        Step::PageUp => below(row.saturating_sub(PAGE)),
        Step::PageDown => below((row + PAGE).min(last)),
        Step::First => (0, 0),
        Step::Last => (last, end(last)),
    })
}

/// The biggest files first.
pub fn largest(clips: &[ClipRecord], count: usize) -> Vec<&ClipRecord> {
    let mut all: Vec<&ClipRecord> = clips.iter().collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.bytes()));
    all.truncate(count);
    all
}

/// Games that take the most space, with the bytes.
pub fn by_game(clips: &[ClipRecord], count: usize) -> Vec<(&str, u64)> {
    let mut games: HashMap<&str, u64> = HashMap::new();
    for c in clips {
        *games.entry(game(c)).or_default() += c.bytes();
    }
    let mut games: Vec<_> = games.into_iter().collect();
    games.sort_by_key(|(name, bytes)| (std::cmp::Reverse(*bytes), *name));
    games.truncate(count);
    games
}

/// The clip that a key is about: the one with the focus, or the only selected one.
pub fn one_clip(focused: &str, selected: &std::collections::HashSet<String>) -> Option<String> {
    let only = || selected.iter().next().filter(|_| selected.len() == 1);
    let focused = Some(focused).filter(|f| !f.is_empty()).map(Into::into);
    focused.or_else(|| only().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;

    fn clip(id: &str, game: Option<&str>, at: u64) -> ClipRecord {
        ClipRecord {
            id: id.into(),
            title: id.into(),
            game: game.map(Into::into),
            created_unix_ms: at,
            ..ClipRecord::default()
        }
    }

    fn now() -> DateTime<Local> {
        text::local(1_780_000_000_000).unwrap()
    }

    fn at() -> u64 {
        // Noon of the same local day keeps every clip on the intended date.
        let noon = now().date_naive().and_hms_opt(12, 0, 0).unwrap();
        noon.and_local_timezone(Local).unwrap().timestamp_millis() as u64
    }

    #[test]
    fn finds_what_takes_the_space() {
        let of = |id, game, size_bytes| ClipRecord {
            size_bytes,
            ..clip(id, game, 0)
        };
        let clips = [
            of("a", Some("X"), 5),
            of("b", Some("Y"), 7),
            of("c", Some("X"), 4),
            of("d", None, 1),
        ];
        let ids: Vec<&str> = largest(&clips, 2).iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert_eq!(by_game(&clips, 9), [("X", 9), ("Y", 7), (no_game(), 1)]);
        assert_eq!(by_game(&clips, 1).len(), 1);
    }

    #[test]
    fn small_groups_share_a_row_and_large_ones_do_not() {
        let t = at();
        let clips = [
            clip("a", Some("X"), t),
            clip("b", Some("Y"), t - 1),
            clip("c", Some("Y"), t - 2),
            clip("d", None, t - DAY),
            clip("e", None, t - DAY - 1),
            clip("f", None, t - DAY - 2),
            clip("g", None, t - DAY - 3),
            clip("h", Some("X"), t - 2 * DAY),
        ];
        let r = rows(&clips, 3, true, now());
        let shape: Vec<usize> = r.iter().map(Vec::len).collect();
        assert_eq!(shape, [3, 3, 1, 1]);
        assert_eq!(r[0][1].heading, Some(("Today".into(), "Y".into())));
        assert_eq!(
            r[1][0].heading,
            Some(("Yesterday".into(), no_game().into()))
        );
        assert_eq!(r[2][0].heading, None);
        assert_eq!(rows(&clips, 3, false, now()).len(), 3);
    }

    #[test]
    fn arrows_walk_through_uneven_rows() {
        let rows = [3, 1, 3, 2];
        let go = |from, s| step(&rows, from, s).unwrap();
        assert_eq!(go((0, 2), Step::Right), (1, 0));
        assert_eq!(go((1, 0), Step::Left), (0, 2));
        assert_eq!(go((0, 2), Step::Down), (1, 0));
        assert_eq!(go((2, 2), Step::Down), (3, 1));
        assert_eq!(go((3, 1), Step::Down), (3, 1));
        assert_eq!(go((3, 1), Step::Right), (3, 1));
        assert_eq!(go((0, 0), Step::Left), (0, 0));
        assert_eq!(go((0, 1), Step::PageDown), (3, 1));
        assert_eq!(go((3, 1), Step::First), (0, 0));
        assert_eq!(go((0, 0), Step::Last), (3, 1));
        assert_eq!(go((9, 9), Step::Up), (2, 1), "a place that is gone");
        assert_eq!(step(&[], (0, 0), Step::Down), None);
    }

    #[test]
    fn filters_combine() {
        let t = at();
        let mut clips = vec![
            clip("Łódka nocą", Some("Żagle"), t),
            clip("Old", Some("Żagle"), t - 40 * DAY),
            clip("Other", None, t),
        ];
        clips[2].favorite = true;
        clips[2].kind = ClipKind::Recording;
        clips[1].albums = vec!["Summer".into()];
        let ids = |q: &Query| -> Vec<String> {
            select(&clips, &[], q, now().date_naive())
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        let mut q = Query {
            text: "lodka zagle".into(),
            ..Query::default()
        };
        assert_eq!(ids(&q), ["Łódka nocą"]);
        q.clear();
        q.game = Some("Żagle".into());
        q.days = Some(7);
        assert_eq!(ids(&q), ["Łódka nocą"]);
        let section = |s: &str| Query {
            section: s.into(),
            ..Query::default()
        };
        assert_eq!(ids(&section("favorites")), ["Other"]);
        assert_eq!(ids(&section("recordings")), ["Other"]);
        assert_eq!(ids(&section("album:Summer")), ["Old"]);
        assert!(ids(&section("trash")).is_empty());
    }

    #[test]
    fn a_key_is_about_one_clip() {
        let of = |focused: &str, selected: &[&str]| {
            one_clip(focused, &selected.iter().map(|s| (*s).to_owned()).collect())
        };
        assert_eq!(of("a", &["b", "c"]).as_deref(), Some("a"));
        assert_eq!(of("", &["b"]).as_deref(), Some("b"));
        assert_eq!(of("", &["b", "c"]), None);
        assert_eq!(of("", &[]), None);
    }
}
