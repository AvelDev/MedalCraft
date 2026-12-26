//! Saving a clip with a spoken phrase: the port of the listener, and what of the text that was
//! recognised counts as a phrase. Neither the sound nor the text may get into logs or files.
use crate::{Result, memory::FAR};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::mpsc;

/// One phrase and how much it saves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrase {
    pub text: String,
    #[serde(default = "usual_length")]
    pub seconds: u32,
}

fn usual_length() -> u32 {
    Phrase::SECONDS
}

impl Phrase {
    pub const SECONDS: u32 = 30;
    /// Letters of one phrase, and phrases on the list.
    pub const LONGEST: usize = 80;
    pub const MOST: usize = 20;

    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            seconds: Self::SECONDS,
        }
    }
}

/// The words as the recogniser knows them: small letters, no punctuation.
pub fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|word| word.trim_matches('\''))
        .filter(|word| !word.is_empty())
        .map(Into::into)
        .collect()
}

/// What to listen to and for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// "default" or a device identifier, as in `AudioSource::Microphone`.
    pub microphone: String,
    pub phrases: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
    /// The microphone is open and somebody listens.
    Ready,
    /// Loudness of the last moment, 0..=1.
    Level(f32),
    /// Place of the phrase in `Wanted::phrases`.
    Heard(usize),
    /// It cannot listen at all. A microphone that is missing is not a reason: it may come back.
    Failed(String),
}

/// Listens in its own thread and never holds up the caller.
pub trait VoiceListener: Send {
    /// Takes the place of the one before.
    fn start(&mut self, wanted: Wanted, events: mpsc::Sender<VoiceEvent>) -> Result<()>;
    fn stop(&mut self);
}

/// A word that was recognised, and how sure that is, 0..=1.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub sure: f32,
}

/// Text that has the phrase for this long is not going to change.
const STEADY: Duration = Duration::from_millis(200);
/// The same when a longer phrase begins with this one.
const STEADY_IF_LONGER: Duration = Duration::from_millis(800);
/// After a phrase nothing is heard for a while: said twice in excitement it is one clip.
pub const COOLDOWN: Duration = Duration::from_secs(2);
/// Average over the words of the phrase.
const SURE: f32 = 0.6;

/// Finds the phrases in what the recogniser says. Times are those of the sound.
pub struct Spotter {
    phrases: Vec<(usize, Vec<String>)>,
    since: Option<Duration>,
    quiet_until: Duration,
}

impl Spotter {
    /// `phrases`: their places and words.
    pub fn new(phrases: Vec<(usize, Vec<String>)>) -> Self {
        Self {
            phrases,
            since: None,
            quiet_until: Duration::ZERO,
        }
    }

    /// The longest phrase in the words: its place on the list and where it begins.
    fn find(&self, words: &[&str]) -> Option<(&(usize, Vec<String>), usize)> {
        let found = self.phrases.iter().filter_map(|p| {
            let at = words.windows(p.1.len().max(1)).position(|w| w == p.1)?;
            Some((p, at))
        });
        // Of two equally long ones the first on the list.
        found.min_by_key(|(p, _)| std::cmp::Reverse(p.1.len()))
    }

    /// Text that may still change. True when it is time to ask for the final one.
    pub fn partial(&mut self, text: &str, now: Duration) -> bool {
        let words: Vec<&str> = text.split_whitespace().collect();
        let Some(((_, phrase), _)) = self.find(&words) else {
            self.since = None;
            return false;
        };
        let longer = |p: &(usize, Vec<String>)| p.1.len() > phrase.len() && p.1.starts_with(phrase);
        let steady = match self.phrases.iter().any(longer) {
            true => STEADY_IF_LONGER,
            false => STEADY,
        };
        now.saturating_sub(*self.since.get_or_insert(now)) >= steady
    }

    /// The end of what was said: the phrase to act on.
    pub fn whole(&mut self, said: &[Word], now: Duration) -> Option<usize> {
        self.since = None;
        let words: Vec<&str> = said.iter().map(|w| w.text.as_str()).collect();
        let ((place, phrase), at) = self.find(&words)?;
        let place = *place;
        let sure: f32 = said[at..at + phrase.len()].iter().map(|w| w.sure).sum();
        if sure / (phrase.len() as f32) < SURE || now < self.quiet_until {
            return None;
        }
        self.quiet_until = now + COOLDOWN;
        Some(place)
    }
}

/// Loudness for a meter: 0 at -60 dB and below, 1 at full scale.
pub fn loudness(samples: impl IntoIterator<Item = f32>) -> f32 {
    let (sum, count) = samples
        .into_iter()
        .fold((0.0, 0_u32), |(sum, n), s| (sum + s * s, n + 1));
    if sum <= 0.0 {
        return 0.0;
    }
    let decibels = 10.0 * (sum / count as f32).log10();
    (1.0 + decibels / 60.0).clamp(0.0, 1.0)
}

/// Bounds of the length in the file.
pub(crate) fn is_length(seconds: u32) -> bool {
    (1..=FAR).contains(&seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spotter(phrases: &[&str]) -> Spotter {
        Spotter::new(phrases.iter().map(|p| words(p)).enumerate().collect())
    }

    fn said(text: &str, sure: f32) -> Vec<Word> {
        let word = |w: &str| Word {
            text: w.into(),
            sure,
        };
        text.split_whitespace().map(word).collect()
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn phrases_become_words() {
        assert_eq!(words("  Medal, CLIP that! "), ["medal", "clip", "that"]);
        assert_eq!(words("Don\u{2019}t 'stop'"), ["don't", "stop"]);
        assert!(words(" ?! ' ").is_empty());
        assert_eq!(words("Zapisz-klip"), ["zapisz", "klip"]);
    }

    #[test]
    fn a_phrase_counts_once_it_stays() {
        let mut s = spotter(&["medal clip that", "medal clip it"]);
        assert!(!s.partial("medal clip", ms(0)));
        assert!(!s.partial("oh medal clip that", ms(100)));
        assert!(!s.partial("medal clip", ms(200)), "it changed its mind");
        assert!(!s.partial("medal clip it", ms(900)));
        // Another ending does not begin the time anew.
        assert!(!s.partial("medal clip that", ms(1000)));
        assert!(s.partial("medal clip that", ms(1100)));
        assert_eq!(s.whole(&said("medal clip that", 1.0), ms(1100)), Some(0));
    }

    #[test]
    fn a_longer_phrase_gets_its_time() {
        let mut s = spotter(&["clip it", "clip it now", "clip it"]);
        assert!(!s.partial("clip it", ms(0)));
        assert!(!s.partial("clip it", ms(500)));
        assert!(s.partial("clip it now", ms(600)));
        assert_eq!(s.whole(&said("clip it now", 1.0), ms(600)), Some(1));
        assert_eq!(s.whole(&said("clip it", 1.0), ms(5000)), Some(0));
    }

    #[test]
    fn one_clip_for_a_repeated_phrase_and_none_for_a_guess() {
        let mut s = spotter(&["medal clip that"]);
        let clear = said("[unk] medal clip that", 1.0);
        assert_eq!(s.whole(&said("medal clip that", 0.4), ms(0)), None);
        assert_eq!(s.whole(&clear, ms(500)), Some(0));
        assert_eq!(s.whole(&clear, ms(2400)), None);
        assert_eq!(s.whole(&clear, ms(2600)), Some(0));
        // The words have to follow each other.
        assert_eq!(s.whole(&said("medal clip on that", 1.0), ms(9000)), None);
        let mut nothing = spotter(&[]);
        assert_eq!(nothing.whole(&clear, ms(0)), None);
    }

    #[test]
    fn the_meter_goes_from_silence_to_full_scale() {
        assert_eq!(loudness([]), 0.0);
        assert_eq!(loudness([0.0; 100]), 0.0);
        assert_eq!(loudness([1.0; 100]), 1.0);
        let quiet = loudness([0.01; 100]);
        assert!((quiet - 1.0 / 3.0).abs() < 0.01, "{quiet}");
    }
}
