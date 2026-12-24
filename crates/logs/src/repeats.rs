//! Quiets an entry that comes again and again and counts it instead.
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use tracing::Level;

const WINDOW: Duration = Duration::from_secs(60);
/// Different entries watched at the same time.
const WATCHED: usize = 512;

struct Seen {
    since: Instant,
    count: u32,
    /// Left out so far in this window.
    quiet: u32,
    /// Beginning of the entry, for the summary.
    text: String,
}

#[derive(Default)]
pub(crate) struct Repeats {
    seen: HashMap<u64, Seen>,
}

/// Times and counters differ from entry to entry, so numbers do not matter.
fn key(level: Level, text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    level.hash(&mut hasher);
    let mut digit = false;
    for c in text.chars() {
        let was = std::mem::replace(&mut digit, c.is_ascii_digit());
        if !digit {
            c.hash(&mut hasher);
        } else if !was {
            '#'.hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn allowed(level: Level) -> u32 {
    if level <= Level::WARN { 5 } else { 30 }
}

impl Repeats {
    /// True when the entry should be written.
    pub fn passes(&mut self, level: Level, text: &str, now: Instant) -> bool {
        let key = key(level, text);
        if self.seen.len() >= WATCHED && !self.seen.contains_key(&key) {
            // Too many different ones: the limit for the size of the files is enough.
            return true;
        }
        let seen = self.seen.entry(key).or_insert_with(|| Seen {
            since: now,
            count: 0,
            quiet: 0,
            text: text.chars().take(120).collect(),
        });
        seen.count += 1;
        let passes = seen.count <= allowed(level);
        seen.quiet += u32::from(!passes);
        passes
    }

    /// Something is left out, so `finished` has to be asked soon.
    pub fn waiting(&self) -> bool {
        self.seen.values().any(|s| s.quiet > 0)
    }

    /// Summaries of the windows that ended; of all of them at the end of the run.
    pub fn finished(&mut self, now: Instant, all: bool) -> Vec<String> {
        let mut out = Vec::new();
        self.seen.retain(|_, s| {
            let over = all || now.saturating_duration_since(s.since) >= WINDOW;
            if over && s.quiet > 0 {
                let seconds = now.saturating_duration_since(s.since).as_secs();
                out.push(format!(
                    "repeated {} more times in {seconds} s: {}",
                    s.quiet, s.text
                ));
            }
            !over
        });
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_error_becomes_a_number() {
        let (mut r, now) = (Repeats::default(), Instant::now());
        let written = (0..1000)
            .filter(|n| r.passes(Level::ERROR, &format!("lost packet {n}"), now))
            .count();
        assert_eq!(written, 5);
        assert!(r.passes(Level::ERROR, "something else", now));
        assert!(r.waiting() && r.finished(now, false).is_empty());
        let later = now + WINDOW;
        assert_eq!(
            r.finished(later, false),
            ["repeated 995 more times in 60 s: lost packet 0"]
        );
        // The next window begins again.
        assert!(!r.waiting() && r.passes(Level::ERROR, "lost packet 7", later));
    }

    #[test]
    fn normal_work_is_not_quieted() {
        let (mut r, now) = (Repeats::default(), Instant::now());
        assert!((0..30).all(|n| r.passes(Level::INFO, &format!("clip #{n} saved"), now)));
        assert!(!r.passes(Level::INFO, "clip #31 saved", now));
    }

    #[test]
    fn many_different_entries_do_not_fill_the_memory() {
        let (mut r, now) = (Repeats::default(), Instant::now());
        for n in 0..5000 {
            let word: String = format!("{n:x}")
                .chars()
                .map(|c| {
                    if c.is_ascii_digit() {
                        (c as u8 + 60) as char
                    } else {
                        c
                    }
                })
                .collect();
            r.passes(Level::ERROR, &word, now);
        }
        assert!(r.seen.len() <= WATCHED);
    }
}
