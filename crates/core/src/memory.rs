//! Memory for the last moments of the recording: how much they need for the chosen length and
//! how much of it they may get on this computer. Pure numbers, so the settings screen shows
//! the same that the engine does.
use crate::{
    config::{GameAudio, ReplaySettings, SecondSettings, Settings},
    programs::PROGRAM_TRACKS,
};

/// Lengths of a clip, in seconds; see `length`. A longer moment is a job for a long recording:
/// it goes straight to the disk and takes no memory.
pub const SHORTEST_CLIP: u32 = 1;
pub const LONGEST_CLIP: u32 = FAR;
/// The memory never reaches less far than this.
pub const LEAST: u32 = 5;
/// How far back the memory may ever reach.
pub const FAR: u32 = 3600;
/// The second picture is kept longer, for clips that wait for their sound.
pub const SECOND_SPARE: u32 = 15;

/// Encoders may use half more than they were told while the picture is hard, and this many
/// seconds of the bitrate at once.
const PEAK: (u64, u64) = (3, 2);
const BURST: u64 = 2;
/// What is kept about each packet next to its data.
const PACKET: u64 = 160;
const SOUND_PACKETS: u64 = 48;
/// When the system does not tell.
const UNKNOWN: u64 = 8 << 30;

/// Bytes of the packets that a buffer has to have room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Need {
    game: u64,
    /// 0 without a second picture.
    second: u64,
    /// 0 without a camera.
    camera: u64,
}

impl Need {
    fn all(self) -> u64 {
        self.game + self.second + self.camera
    }
}

/// Why the memory reaches less far than it was asked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Short {
    /// `max_bytes` was written into the file by hand.
    OwnLimit,
    /// The computer has too little of it.
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// The most bytes in the buffer of the game and of the second picture.
    pub game: u64,
    pub second: u64,
    pub camera: u64,
    /// What they take together once they are full.
    pub usual: u64,
    /// How far back they usually reach.
    pub seconds: u32,
    pub short: Option<Short>,
}

fn tracks(s: &Settings) -> u64 {
    let a = &s.audio;
    let microphone = u64::from(a.microphone_enabled());
    if a.programs_apart() {
        return u64::from(PROGRAM_TRACKS) + microphone;
    }
    u64::from(a.game_audio != GameAudio::Off) + u64::from(a.voice_enabled()) + microphone
}

/// Bytes in a second of the packets of the game with its sound, of the second picture and of
/// the camera.
fn rates(s: &Settings) -> (u64, u64, u64) {
    let game = u64::from(s.capture.bitrate) + tracks(s) * u64::from(s.audio.bitrate);
    let second = if s.second.is_used() {
        u64::from(s.second.bitrate)
    } else {
        0
    };
    let camera = &s.layers.camera;
    let camera = if camera.enabled {
        u64::from(camera.bitrate)
    } else {
        0
    };
    (game / 8, second / 8, camera / 8)
}

fn need(s: &Settings, reach: u32) -> Need {
    // Whole parts between two keyframes are kept.
    let seconds = u64::from(reach) + u64::from(s.capture.keyframe_interval_seconds) + 1;
    let most = |rate: u64, seconds: u64| rate * seconds * PEAK.0 / PEAK.1 + rate * BURST;
    let (game, second, camera) = rates(s);
    Need {
        game: most(game, seconds),
        second: most(second, seconds + u64::from(SECOND_SPARE)),
        camera: most(camera, seconds + u64::from(SECOND_SPARE)),
    }
}

/// The part of the memory that the last moments may take: the game needs the rest, and a clip
/// that is being written keeps its moments a little longer.
fn safe(memory: Option<u64>) -> u64 {
    memory.unwrap_or(UNKNOWN) / 3
}

/// `memory`: of the whole computer.
pub fn budget(s: &Settings, memory: Option<u64>) -> Budget {
    let reach = s.reach_seconds();
    let need = need(s, reach);
    let most = safe(memory).min(need.all());
    let share = |part: u64| (u128::from(most) * u128::from(part) / u128::from(need.all())) as u64;
    // A limit written by hand is kept, unless it could take everything.
    let own =
        |limit: u64, usual: u64| (limit != usual).then(|| limit.min(memory.unwrap_or(UNKNOWN) / 2));
    let own_game = own(s.replay.max_bytes, ReplaySettings::AUTO_BYTES);
    let own_second =
        own(s.second.max_bytes, SecondSettings::AUTO_BYTES).filter(|_| need.second > 0);
    let game = own_game.unwrap_or(share(need.game));
    let second = own_second.unwrap_or(share(need.second));
    let camera = share(need.camera);

    let rates = rates(s);
    let far = u64::from(reach);
    let reached = |bytes: u64, rate: u64, spare: u32| {
        let seconds = bytes.checked_div(rate);
        seconds.map_or(far, |s| s.saturating_sub(spare.into()).min(far))
    };
    let of_game = reached(game, rates.0, 0);
    let of_second = reached(second, rates.1, SECOND_SPARE);
    // A camera that reaches less far shortens no clip.
    let seconds = of_game.min(of_second);
    let limited = if of_game <= of_second {
        own_game
    } else {
        own_second
    };
    let short = (seconds < far).then_some(match limited {
        Some(_) => Short::OwnLimit,
        None => Short::Memory,
    });

    let mut packets = u64::from(s.capture.fps) + tracks(s) * SOUND_PACKETS;
    if need.second > 0 {
        packets += u64::from(s.second.fps);
    }
    if need.camera > 0 {
        packets += u64::from(s.layers.camera.fps);
    }
    let usual = (rates.0 * far).min(game)
        + (rates.1 * (far + u64::from(SECOND_SPARE))).min(second)
        + (rates.2 * (far + u64::from(SECOND_SPARE))).min(camera)
        + packets * PACKET * seconds;
    Budget {
        game,
        second,
        camera,
        usual,
        seconds: u32::try_from(seconds).unwrap_or(reach),
        short,
    }
}

/// Worth a warning: the game may miss this memory.
pub fn is_much(usual: u64, memory: Option<u64>) -> bool {
    usual > memory.unwrap_or(UNKNOWN) / 8
}

/// Whether the change asks for more than this computer can give. What was set before may stay.
pub fn is_too_much(new: &Settings, old: &Settings, memory: Option<u64>) -> bool {
    let all = |s: &Settings| need(s, s.reach_seconds()).all();
    all(new) > safe(memory) && all(new) > all(old)
}

/// The longest clip that is safe with the other settings.
pub fn longest(s: &Settings, memory: Option<u64>) -> u32 {
    let fits = |seconds: &u32| need(s, *seconds).all() <= safe(memory);
    (1..=FAR).rev().find(fits).unwrap_or(0)
}

/// A limit written by hand gives way when the user asks for more than fits in it.
pub fn make_room(new: &mut Settings, old: &Settings) {
    let (now, before) = (
        need(new, new.reach_seconds()),
        need(old, old.reach_seconds()),
    );
    if now.game > before.game && new.replay.max_bytes < now.game {
        new.replay.max_bytes = ReplaySettings::AUTO_BYTES;
    }
    if now.second > before.second && new.second.max_bytes < now.second {
        new.second.max_bytes = SecondSettings::AUTO_BYTES;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SecondChoice, SecondSource};

    const GB: u64 = 1 << 30;

    fn clip(seconds: u32) -> Settings {
        let mut s = Settings::default();
        s.clips.clip_seconds = seconds;
        s
    }

    fn with_second(mut s: Settings) -> Settings {
        s.second.choice = SecondChoice {
            source: SecondSource::Monitor,
            monitor: "m".into(),
            ..SecondChoice::default()
        };
        s
    }

    #[test]
    fn the_limit_has_room_for_the_whole_length_also_at_the_peak() {
        // 16 Mbps and 12 tracks of 160 kbps: the old 256 MiB ended after 2 minutes.
        let mut s = clip(300);
        s.audio.microphone = "default".into();
        let b = budget(&s, Some(32 * GB));
        let rate = (16_000_000 + 13 * 160_000) / 8;
        assert!(b.game >= rate * 302 * 3 / 2, "{b:?}");
        assert_eq!((b.seconds, b.short, b.second), (300, None, 0));
        let packets = b.usual - rate * 300;
        assert!(packets < b.usual / 10, "{b:?}");
        // The default settings, too.
        let b = budget(&Settings::default(), Some(16 * GB));
        assert!(b.game > 256 << 20 && b.seconds == 120, "{b:?}");
        assert!(!is_much(b.usual, Some(8 * GB)));
    }

    #[test]
    fn the_second_picture_has_its_own_room() {
        let s = with_second(clip(300));
        let b = budget(&s, Some(32 * GB));
        assert!(b.second >= 6_000_000 / 8 * (302 + 15) * 3 / 2, "{b:?}");
        assert_eq!(b.short, None);
        let alone = budget(&clip(300), Some(32 * GB));
        assert!(b.game == alone.game && b.usual > alone.usual + 6_000_000 / 8 * 300);
    }

    #[test]
    fn never_takes_more_than_a_part_of_the_memory() {
        let mut s = with_second(clip(3600));
        s.capture.bitrate = 80_000_000;
        for memory in [Some(4 * GB), Some(16 * GB), None] {
            let b = budget(&s, memory);
            assert!(b.game + b.second <= memory.unwrap_or(8 * GB) / 3, "{b:?}");
            assert_eq!(b.short, Some(Short::Memory));
            assert!(b.seconds > 10 && b.seconds < 3600, "{b:?}");
            assert!(is_much(b.usual, memory));
        }
        // A limit in the file is no way around it.
        s.replay.max_bytes = 1000 * GB;
        assert!(budget(&s, Some(16 * GB)).game <= 8 * GB);
    }

    #[test]
    fn a_limit_written_by_hand_is_kept_until_more_is_asked_for() {
        let mut old = clip(30);
        old.replay.duration_seconds = 60;
        old.replay.max_bytes = 64 << 20;
        let b = budget(&old, Some(16 * GB));
        assert_eq!((b.game, b.short), (64 << 20, Some(Short::OwnLimit)));
        assert!((25..60).contains(&b.seconds), "{b:?}");

        let mut shorter = old.clone();
        shorter.replay.duration_seconds = 45;
        make_room(&mut shorter, &old);
        assert_eq!(shorter.replay.max_bytes, 64 << 20);
        let mut longer = old.clone();
        longer.clips.clip_seconds = 90;
        make_room(&mut longer, &old);
        assert_eq!(longer.replay.max_bytes, ReplaySettings::AUTO_BYTES);
        assert_eq!(budget(&longer, Some(16 * GB)).short, None);
        // Large enough already.
        let mut large = old.clone();
        large.replay.max_bytes = 4 * GB;
        let mut longer = large.clone();
        longer.clips.clip_seconds = 90;
        make_room(&mut longer, &large);
        assert_eq!(longer.replay.max_bytes, 4 * GB);
    }

    #[test]
    fn a_length_the_computer_cannot_keep_is_refused() {
        let (small, old) = (Some(4 * GB), clip(30));
        let longest = longest(&old, small);
        assert!((120..1200).contains(&longest), "{longest}");
        assert!(!is_too_much(&clip(longest), &old, small));
        assert!(is_too_much(&clip(longest + 1), &old, small));
        // Whoever has it from an older version can still change other things and shorten it.
        assert!(!is_too_much(&clip(1200), &clip(1200), small));
        assert!(!is_too_much(&clip(1000), &clip(1200), small));
        // A better picture takes memory, too.
        let mut better = clip(longest);
        better.capture.bitrate *= 2;
        assert!(is_too_much(&better, &clip(longest), small));
        assert!(!is_too_much(&clip(1200), &old, Some(32 * GB)));
    }
}
