//! What games say about the player: names and marks of clips, marks in recordings, and clips
//! saved by themselves. Games are listened to only while something is recorded.
use crate::{Engine, now_unix_ms, storage};
use medalcraft_core::{
    clock::SessionClock,
    config::EventSettings,
    events::{
        EventGame, Followed, GameEvents, GameNews, Happened, Happening, Link, MarkKind,
        kills_so_far, title,
    },
    library::{ClipMetadata, SCREEN, split_kinds},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::mpsc;

const QUEUE: usize = 256;
/// Many times more than the longest clip can have.
const KEPT: usize = 2000;
/// Games say it a moment late, and the clip ends with the key.
const LATE: Duration = Duration::from_millis(500);

/// A clip saved by itself waits for what comes next.
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 400 } else { 5000 });
/// It shows also what was before the first event.
const LEAD: Duration = Duration::from_secs(10);
const SHORTEST: Duration = Duration::from_secs(20);
const LONGEST: Duration = Duration::from_secs(120);
/// Older news come from a game that answered late.
const STALE: Duration = Duration::from_secs(30);

pub(crate) const FULL: &str = "clips are not saved by themselves until tomorrow: ";
pub(crate) const NO_ROOM: &str = "clips are not saved by themselves: there is little free space";

/// Shared with the tasks that write clips: an event can come while the file is being written.
#[derive(Clone, Default)]
pub(crate) struct Recent(Arc<Mutex<VecDeque<Happening>>>);

impl Recent {
    fn all(&self) -> MutexGuard<'_, VecDeque<Happening>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, event: Happening) {
        let mut all = self.all();
        if all.len() >= KEPT {
            all.pop_front();
        }
        all.push_back(event);
    }

    /// Gives a clip from this time its name and its marks.
    pub fn describe(&self, metadata: &mut ClipMetadata, start: Duration, end: Duration) {
        if metadata.game.as_deref() == Some(SCREEN) {
            return;
        }
        let all = self.all();
        let within = |e: &&Happening| (start..=end + LATE).contains(&e.at);
        let mut inside: Vec<&Happening> = all.iter().filter(within).collect();
        inside.sort_by_key(|e| e.at);
        metadata.title = title(&inside);
        let marks = inside.iter().filter_map(|e| {
            let at = (e.at - start).as_millis() as u64;
            Some((at, e.what.mark()?))
        });
        (metadata.marks, metadata.mark_kinds) = split_kinds(marks);
    }
}

/// A clip that is going to be saved by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Planned {
    from: Duration,
    due: Duration,
}

pub(crate) struct Events {
    listener: Option<Box<dyn GameEvents>>,
    tx: mpsc::Sender<GameNews>,
    rx: mpsc::Receiver<GameNews>,
    followed: Option<Followed>,
    pub recent: Recent,
    planned: Option<Planned>,
    /// When clips were saved by themselves since the start, also those deleted already.
    saved: VecDeque<u64>,
    /// The user knows why no more are saved.
    warned: bool,
}

impl Events {
    pub fn new(listener: Option<Box<dyn GameEvents>>) -> Self {
        let (tx, rx) = mpsc::channel(QUEUE);
        Self {
            listener,
            tx,
            rx,
            followed: None,
            recent: Recent::default(),
            planned: None,
            saved: VecDeque::new(),
            warned: false,
        }
    }

    pub async fn next(&mut self) -> GameNews {
        match self.rx.recv().await {
            Some(news) => news,
            // The sender is here, so this does not happen.
            None => std::future::pending().await,
        }
    }

    pub fn stop(&mut self) {
        self.listener = None;
    }
}

/// The clip to save after this event, with the one that waits already.
fn plan(
    settings: &EventSettings,
    before: Option<Planned>,
    recent: &VecDeque<Happening>,
    event: &Happening,
    now: Duration,
) -> Option<Planned> {
    if now.saturating_sub(event.at) > STALE {
        return before;
    }
    let all: Vec<&Happening> = recent.iter().collect();
    let kills = kills_so_far(&all, event);
    let mut wanted = settings.of(event.game).clips.iter();
    if !wanted.any(|clip| clip.fits(&event.what, kills)) {
        let near = |p: Planned| Planned {
            due: match event.what.is_action() && event.at < p.from + LONGEST - LEAD - WAIT {
                true => now + WAIT,
                false => p.due,
            },
            ..p
        };
        return before.map(near);
    }
    // From the first kill of the row.
    let is_kill = matches!(
        event.what,
        Happened::Kill { .. } | Happened::Row(_) | Happened::Ace
    );
    let same = |e: &&&Happening| e.game == event.game && e.row == event.row;
    let kill = |e: &&&Happening| matches!(e.what, Happened::Kill { .. });
    let first = all.iter().filter(same).filter(kill).map(|e| e.at).min();
    let from = first.filter(|_| is_kill).unwrap_or(event.at).min(event.at);
    Some(Planned {
        from: before.map_or(from, |b| b.from.min(from)),
        due: now + WAIT,
    })
}

impl Planned {
    fn length(self, now: Duration) -> u32 {
        let length = now.saturating_sub(self.from) + LEAD;
        length.clamp(SHORTEST, LONGEST).as_secs() as u32
    }
}

impl Engine {
    /// After a change of the recording, the games or the settings.
    pub(crate) fn follow_events(&mut self) {
        let on: Vec<EventGame> = self.settings.events.on().collect();
        let recorded = self.session.is_some();
        let running = |g: &EventGame| {
            self.games
                .iter()
                .any(|r| EventGame::of(&r.file) == Some(*g))
        };
        let playing = on.iter().filter(|g| recorded && running(g)).copied();
        let wanted = Followed {
            playing: playing.collect(),
            on,
        };
        if self.events.followed.as_ref() == Some(&wanted) {
            return;
        }
        let Some(listener) = &mut self.events.listener else {
            return;
        };
        self.status.links.retain(|g, _| wanted.on.contains(g));
        tracing::info!(
            on = wanted.on.len(),
            playing = wanted.playing.len(),
            "games to listen to"
        );
        listener.follow(wanted.clone(), &self.events.tx);
        self.events.followed = Some(wanted);
    }

    pub(crate) fn on_game_news(&mut self, news: GameNews) {
        let is_on = |game| self.settings.events.of(game).enabled;
        match news {
            GameNews::Link(game, link) => {
                if is_on(game) {
                    if link == Link::Failed {
                        tracing::warn!(game = game.name(), "a game cannot be listened to");
                    }
                    self.status.links.insert(game, link);
                    self.publish();
                }
            }
            GameNews::Happened(event) => {
                if !is_on(event.game) || self.only_screen.is_some() {
                    return;
                }
                if let Some(kind) = event.what.mark() {
                    self.mark_event(event.at, kind);
                }
                self.events.recent.push(event.clone());
                let planned = plan(
                    &self.settings.events,
                    self.events.planned,
                    &self.events.recent.all(),
                    &event,
                    SessionClock::now(),
                );
                self.events.planned = planned;
            }
        }
    }

    /// Saves the clip that has waited long enough.
    pub(crate) fn watch_events(&mut self) {
        self.follow_events();
        let now = SessionClock::now();
        let Some(planned) = self.events.planned.take_if(|p| now >= p.due) else {
            return;
        };
        if let Some(why) = self.cannot_save_more() {
            tracing::info!("a clip was not saved by itself");
            if !std::mem::replace(&mut self.events.warned, true) {
                self.warn(why);
                self.publish();
            }
            return;
        }
        self.events.warned = false;
        self.events.saved.push_back(now_unix_ms());
        tracing::info!("a clip is saved after an event of the game");
        self.save_after_event(planned.length(now));
        self.refresh_state();
        self.publish();
    }

    fn cannot_save_more(&mut self) -> Option<String> {
        let day_ago = now_unix_ms().saturating_sub(storage::DAY_MS);
        let saved = &mut self.events.saved;
        while saved.front().is_some_and(|t| *t < day_ago) {
            saved.pop_front();
        }
        // The library remembers those from before a restart.
        let recent = |c: &&_| {
            let c: &medalcraft_core::library::ClipRecord = c;
            c.automatic && c.created_unix_ms >= day_ago
        };
        let listed = self.status.clips.iter().filter(recent).count();
        let limit = self.settings.events.daily_limit;
        if saved.len().max(listed) >= limit as usize {
            return Some(format!("{FULL}{limit}"));
        }
        let free = self.library.space().map_or(u64::MAX, |s| s.free);
        let over = storage::limit_bytes(&self.settings.storage)
            .is_some_and(|limit| self.status.usage.clips > limit);
        (over || free < storage::LOW_SPACE).then(|| NO_ROOM.into())
    }

    /// A moment of the recording, if there is one, marked by the game.
    fn mark_event(&mut self, at: Duration, kind: MarkKind) {
        if self.push_mark(at, kind) {
            self.keep_note();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::events::AutoClip;

    const KILL: Happened = Happened::Kill { headshot: false };

    fn event(second: u64, what: Happened, row: u64) -> Happening {
        Happening {
            game: EventGame::Cs2,
            at: Duration::from_secs(second),
            what,
            place: Some("Mirage".into()),
            row,
        }
    }

    /// The clip that waits after these events, and its length when it is saved.
    fn planned(clips: &[AutoClip], events: &[Happening]) -> Option<(u64, u32)> {
        let mut settings = EventSettings::default();
        settings.cs2.clips = clips.to_vec();
        let mut recent = VecDeque::new();
        let mut waits = None;
        for e in events {
            recent.push_back(e.clone());
            waits = plan(&settings, waits, &recent, e, e.at);
        }
        waits.map(|p: Planned| (p.from.as_secs(), p.length(p.due)))
    }

    #[test]
    fn a_clip_waits_and_has_the_whole_row() {
        let kill = |second| event(second, KILL, 1);
        let four = [kill(100), kill(110), kill(118), kill(125)];
        assert_eq!(planned(&[], &four), None);
        assert_eq!(planned(&[AutoClip::Ace], &four), None);
        assert_eq!(planned(&[AutoClip::FourKills], &four[..3]), None);
        let whole = Some((100, 35));
        assert_eq!(planned(&[AutoClip::FourKills], &four), whole);
        // Other rows do not count, and a short clip still shows something.
        let other = [kill(1), kill(2), event(5, KILL, 2), event(6, KILL, 2)];
        assert_eq!(planned(&[AutoClip::ThreeKills], &other), None);
        let win = event(300, Happened::MatchEnd { won: Some(true) }, 1);
        let mut all = four.to_vec();
        all.push(win);
        assert_eq!(planned(&[AutoClip::Win], &all), Some((300, 20)));
        // Together they are one clip, which has an end.
        let both = [AutoClip::Win, AutoClip::FourKills];
        assert_eq!(planned(&both, &all), Some((100, 120)));
    }

    #[test]
    fn late_news_save_nothing() {
        let mut settings = EventSettings::default();
        settings.cs2.clips = vec![AutoClip::Ace];
        let ace = event(100, Happened::Ace, 1);
        let recent = VecDeque::from([ace.clone()]);
        let at = |second| plan(&settings, None, &recent, &ace, Duration::from_secs(second));
        assert!(at(110).is_some() && at(140).is_none());
    }

    #[test]
    fn a_clip_is_described_by_what_is_inside() {
        let recent = Recent::default();
        for e in [
            event(5, KILL, 1),
            event(12, KILL, 2),
            event(14, KILL, 2),
            event(14, Happened::Row(2), 2),
            event(15, Happened::Death, 2),
            event(40, KILL, 3),
        ] {
            recent.push(e);
        }
        let mut metadata = ClipMetadata::default();
        let seconds = Duration::from_secs;
        recent.describe(&mut metadata, seconds(10), seconds(20));
        assert_eq!(metadata.title.as_deref(), Some("2 kills on Mirage"));
        assert_eq!(metadata.marks, [2000, 4000, 5000]);
        use MarkKind::*;
        assert_eq!(metadata.mark_kinds, [Kill, Kill, Death]);
        recent.describe(&mut metadata, seconds(20), seconds(30));
        assert_eq!((metadata.title.as_ref(), metadata.marks.len()), (None, 0));
        let mut screen = ClipMetadata {
            game: Some(SCREEN.into()),
            ..ClipMetadata::default()
        };
        recent.describe(&mut screen, seconds(10), seconds(20));
        assert_eq!(screen.title, None);
    }
}
