//! Live streaming: where it goes, how it looks and what it tells about itself. The keys of the
//! stream are never in these types; only the adapter reads them, from the keyring.
use crate::{
    Error, Result,
    media::{EncodedPacket, TrackId},
    programs::{Category, TrackNames},
    video::{EncoderBackend, VideoConfig},
};
use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};

/// Every service asks for a key frame at least this often.
pub const KEYFRAMES: Duration = Duration::from_secs(2);
/// Of the sound that goes out.
pub const SOUND_BITRATE: u32 = 160_000;
/// Offered sizes, frame rates and bitrates of the stream.
pub const LIVE_SIZES: [(u32, u32); 4] = [(1280, 720), (1600, 900), (1920, 1080), (2560, 1440)];
pub const LIVE_RATES: [u32; 2] = [30, 60];
pub const LIVE_BITRATES: [u32; 7] = [
    3_000_000, 4_500_000, 6_000_000, 8_000_000, 12_000_000, 17_000_000, 30_000_000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LiveService {
    Twitch,
    Youtube,
    Kick,
    /// A server of the user.
    Server,
}

impl LiveService {
    pub const ALL: [Self; 4] = [Self::Twitch, Self::Youtube, Self::Kick, Self::Server];

    /// In the settings, in the keyring and in the console.
    pub fn id(self) -> &'static str {
        match self {
            Self::Twitch => "twitch",
            Self::Youtube => "youtube",
            Self::Kick => "kick",
            Self::Server => "server",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    /// The brand; the own server has none.
    pub fn name(self) -> &'static str {
        match self {
            Self::Twitch => "Twitch",
            Self::Youtube => "YouTube",
            Self::Kick => "Kick",
            Self::Server => "Own server",
        }
    }

    /// Where the service takes streams, as its documentation says; see docs/architecture.md.
    pub fn usual_address(self) -> &'static str {
        match self {
            Self::Twitch => "rtmps://ingest.global-contribute.live-video.net/app",
            Self::Youtube => "rtmps://a.rtmps.youtube.com/live2",
            Self::Kick => "rtmps://fa723fc1b171.global-contribute.live-video.net:443/app",
            Self::Server => "",
        }
    }

    /// The most that it takes, in bits per second, where it says so.
    pub fn most(self) -> Option<u32> {
        match self {
            Self::Twitch => Some(6_000_000),
            Self::Kick => Some(8_000_000),
            Self::Youtube | Self::Server => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveScheme {
    Rtmp,
    Rtmps,
    Srt,
}

/// The address of a server, taken apart. It never has a key or a password in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAddress {
    pub scheme: LiveScheme,
    /// An address of IPv6 without its brackets.
    pub host: String,
    pub port: u16,
    /// The application of RTMP: the path without the first slash.
    pub app: String,
    /// The name of the stream for SRT.
    pub stream: String,
}

impl LiveAddress {
    pub fn parse(text: &str) -> Result<Self> {
        let bad = |why: &str| Error::config(format!("the address of the stream {why}"));
        let text = text.trim();
        let (scheme, rest) = text
            .split_once("://")
            .ok_or_else(|| bad("needs rtmp://, rtmps:// or srt://"))?;
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "rtmp" => LiveScheme::Rtmp,
            "rtmps" => LiveScheme::Rtmps,
            "srt" => LiveScheme::Srt,
            _ => return Err(bad("needs rtmp://, rtmps:// or srt://")),
        };
        // It is kept in a file that everybody can read.
        if rest.contains('@') {
            return Err(bad("must not have a password in it"));
        }
        if rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad("must not have spaces in it"));
        }
        let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = match place.strip_prefix('[') {
            Some(v6) => {
                let (host, port) = v6.split_once(']').ok_or_else(|| bad("has no server"))?;
                (host, port.strip_prefix(':'))
            }
            None => match place.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (place, None),
            },
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:".contains(c);
        if host.is_empty() || !host.chars().all(plain) {
            return Err(bad("has no server"));
        }
        let port = match (port, scheme) {
            (Some(port), _) => port.parse().ok().filter(|p| *p != 0),
            (None, LiveScheme::Rtmp) => Some(1935),
            (None, LiveScheme::Rtmps) => Some(443),
            (None, LiveScheme::Srt) => None,
        };
        let port = port.ok_or_else(|| bad("needs a port"))?;
        let app = path.trim_matches('/').to_owned();
        let mut stream = String::new();
        match scheme {
            LiveScheme::Srt => {
                for (name, value) in query.split('&').filter_map(|p| p.split_once('=')) {
                    // "publish:name:user:password" is what some servers take.
                    if name != "streamid" || value.matches(':').count() > 1 {
                        return Err(bad("may only have a stream name, without a password"));
                    }
                    let known = |c: char| c.is_ascii_alphanumeric() || "._-:/#!=,".contains(c);
                    if !value.chars().all(known) {
                        return Err(bad("has a stream name with other letters"));
                    }
                    stream = value.to_owned();
                }
            }
            _ if !query.is_empty() => return Err(bad("must not have a key in it")),
            _ if app.is_empty() => return Err(bad("needs a path, such as /live")),
            _ => {}
        }
        Ok(Self {
            scheme,
            host: host.to_owned(),
            port,
            app,
            stream,
        })
    }

    /// FFmpeg sends over SRT and its arguments can be read by other programs, so nothing
    /// secret goes there.
    pub fn takes_a_key(&self) -> bool {
        self.scheme != LiveScheme::Srt
    }

    /// With brackets around an address of IPv6.
    pub fn place(&self) -> String {
        match self.host.contains(':') {
            true => format!("[{}]:{}", self.host, self.port),
            false => format!("{}:{}", self.host, self.port),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LiveDestination {
    pub enabled: bool,
    /// Empty = the usual one of the service.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
}

/// Which sound goes out. It can change during the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LiveSounds {
    /// Also the whole computer, when its sound is recorded as one track.
    pub game: bool,
    /// Programs for talking.
    pub voice: bool,
    pub microphone: bool,
    pub music: bool,
    pub browsers: bool,
    pub others: bool,
}

impl Default for LiveSounds {
    /// Friends in a conversation did not agree to be heard by everybody, and music has owners.
    fn default() -> Self {
        Self {
            game: true,
            voice: false,
            microphone: true,
            music: false,
            browsers: false,
            others: false,
        }
    }
}

impl LiveSounds {
    pub fn lets(&self, track: TrackId, programs: &TrackNames) -> bool {
        match track {
            TrackId::GAME_AUDIO => self.game,
            TrackId::VOICE => self.voice,
            TrackId::MICROPHONE => self.microphone,
            _ => match programs.program(track).map(|p| p.category) {
                Some(Category::Game) => self.game,
                Some(Category::Voice) => self.voice,
                Some(Category::Music) => self.music,
                Some(Category::Browser) => self.browsers,
                // Nobody knows yet what an unknown one is.
                Some(Category::Other) | None => self.others,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LiveSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bits per second of the picture.
    pub bitrate: u32,
    /// The user has once agreed to go live from here.
    pub confirmed: bool,
    pub sounds: LiveSounds,
    pub twitch: LiveDestination,
    pub youtube: LiveDestination,
    pub kick: LiveDestination,
    pub server: LiveDestination,
}

impl Default for LiveSettings {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate: 6_000_000,
            confirmed: false,
            sounds: LiveSounds::default(),
            twitch: LiveDestination::default(),
            youtube: LiveDestination::default(),
            kick: LiveDestination::default(),
            server: LiveDestination::default(),
        }
    }
}

impl LiveSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn destination(&self, service: LiveService) -> &LiveDestination {
        match service {
            LiveService::Twitch => &self.twitch,
            LiveService::Youtube => &self.youtube,
            LiveService::Kick => &self.kick,
            LiveService::Server => &self.server,
        }
    }

    pub fn destination_mut(&mut self, service: LiveService) -> &mut LiveDestination {
        match service {
            LiveService::Twitch => &mut self.twitch,
            LiveService::Youtube => &mut self.youtube,
            LiveService::Kick => &mut self.kick,
            LiveService::Server => &mut self.server,
        }
    }

    /// Of a destination, chosen or usual.
    pub fn address(&self, service: LiveService) -> Result<LiveAddress> {
        let own = self.destination(service).server.trim();
        LiveAddress::parse(match own {
            "" => service.usual_address(),
            own => own,
        })
    }

    pub fn enabled(&self) -> Vec<LiveService> {
        let all = LiveService::ALL.into_iter();
        all.filter(|s| self.destination(*s).enabled).collect()
    }

    /// The least that one of the chosen services takes, when this is more.
    pub fn too_much_for(&self) -> Option<(LiveService, u32)> {
        let limits = self.enabled().into_iter();
        let limits = limits.filter_map(|s| Some((s, s.most()?)));
        limits
            .filter(|(_, most)| self.bitrate > *most)
            .min_by_key(|(_, most)| *most)
    }

    pub fn validate(&self) -> Result<()> {
        for (name, v) in [("width", self.width), ("height", self.height)] {
            if !(128..=4096).contains(&v) || !v.is_multiple_of(2) {
                return Err(Error::config(format!(
                    "live.{name} must be an even value in 128..=4096"
                )));
            }
        }
        if !(10..=120).contains(&self.fps) {
            return Err(Error::config("live.fps must be in 10..=120"));
        }
        if !(500_000..=50_000_000).contains(&self.bitrate) {
            return Err(Error::config("live.bitrate must be in 0.5..=50 Mbit/s"));
        }
        for service in LiveService::ALL {
            let own = &self.destination(service).server;
            if own.trim().is_empty() {
                continue;
            }
            LiveAddress::parse(own).map_err(|e| match e {
                Error::InvalidConfig(m) => Error::config(format!("live.{}: {m}", service.id())),
                e => e,
            })?;
        }
        Ok(())
    }
}

/// What the stream is made of. A new one follows when the capture starts again.
#[derive(Clone, Debug)]
pub struct LiveSource {
    /// As the pictures are recorded.
    pub video: VideoConfig,
    /// Tracks of sound that will come.
    pub tracks: Vec<TrackId>,
    pub programs: TrackNames,
    /// The encoder for a stream that is not like the recording.
    pub encoder: EncoderBackend,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LiveLink {
    /// There is nothing to send yet.
    #[default]
    Ready,
    Connecting,
    Live,
    /// The connection ended; the next try is in this many seconds.
    Waiting(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveLinkStatus {
    pub service: LiveService,
    pub link: LiveLink,
    /// Pictures that the network did not take.
    pub dropped: u64,
    pub kbps: u32,
    /// Why it is not live. Without the key and without the address.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveStatus {
    /// Since the start asked for by the user.
    pub seconds: u64,
    /// No picture may go out now: there is no game, or the capture starts again.
    pub waiting: bool,
    /// The recorded picture goes out as it is, without a second encoder.
    pub as_recorded: bool,
    /// Pictures left out before the destinations, because the encoder does not keep up.
    pub dropped: u64,
    /// Why there is no picture for anybody.
    pub problem: Option<String>,
    pub links: Vec<LiveLinkStatus>,
}

impl LiveStatus {
    pub fn is_on_air(&self) -> bool {
        self.links.iter().any(|l| l.link == LiveLink::Live)
    }

    pub fn kbps(&self) -> u32 {
        self.links.iter().map(|l| l.kbps).max().unwrap_or(0)
    }

    /// The most that anybody misses.
    pub fn all_dropped(&self) -> u64 {
        self.dropped + self.links.iter().map(|l| l.dropped).max().unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveEnd {
    User,
    /// There was no picture for a long time.
    NoPicture,
}

/// Starts a stream. It may wait for the keyring, so not on the task that gets the packets.
pub trait LiveStreamer: Send + Sync {
    /// Fails when no chosen destination has a key. Nothing connects before the first picture.
    fn start(&self, settings: &LiveSettings) -> Result<Box<dyn LiveStream>>;
}

/// A running stream. Nothing here waits, except `stop`.
pub trait LiveStream: Send {
    fn source(&mut self, source: LiveSource);
    /// Never waits: what does not fit is left out up to the next key frame.
    fn push(&mut self, packet: &EncodedPacket);
    fn sounds(&mut self, sounds: LiveSounds);
    /// `seconds` and `waiting` are filled in by the engine.
    fn status(&self) -> LiveStatus;
    /// Says goodbye to the servers and ends the processes. A few seconds at most.
    fn stop(self: Box<Self>);
}

impl fmt::Display for LiveService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::{Heard, Program};

    #[test]
    fn an_address_is_taken_apart() {
        for service in LiveService::ALL {
            assert_eq!(LiveService::from_id(service.id()), Some(service));
            if service != LiveService::Server {
                let usual = LiveAddress::parse(service.usual_address()).unwrap();
                assert_eq!((usual.scheme, usual.port), (LiveScheme::Rtmps, 443));
            }
        }
        let own = LiveAddress::parse(" RTMP://192.168.1.5/live/ ").unwrap();
        assert_eq!((own.port, own.app.as_str()), (1935, "live"));
        assert_eq!(own.place(), "192.168.1.5:1935");
        let v6 = LiveAddress::parse("rtmp://[::1]:1936/a/b").unwrap();
        assert_eq!((v6.host.as_str(), v6.app.as_str()), ("::1", "a/b"));
        assert_eq!(v6.place(), "[::1]:1936");
        let srt = LiveAddress::parse("srt://localhost:8890?streamid=publish:game").unwrap();
        assert_eq!(srt.stream, "publish:game");
        assert!(!srt.takes_a_key() && own.takes_a_key());
    }

    #[test]
    fn an_address_has_no_secrets() {
        for bad in [
            "",
            "https://example.com/live",
            "rtmp:///live",
            "rtmp://example.com",
            "rtmp://example.com:0/live",
            "rtmp://example.com:x/live",
            "rtmp://user:pass@example.com/live",
            "rtmp://example.com/live?key=1",
            "rtmp://exa mple.com/live",
            "srt://example.com",
            "srt://example.com:9000?passphrase=secret-secret",
            "srt://example.com:9000?streamid=publish:game:user:pass",
            "srt://example.com:9000?streamid=a%20b",
        ] {
            let e = LiveAddress::parse(bad).unwrap_err().to_string();
            assert!(!e.contains("secret") && !e.contains("pass@"), "{e}");
        }
    }

    #[test]
    fn unknown_programs_stay_out_until_they_are_known() {
        let programs = TrackNames::default();
        let mut sounds = LiveSounds::default();
        let track = TrackId::program(3);
        assert!(!sounds.lets(track, &programs));
        let known = |category| Heard {
            program: Program::new(category, "x", "x.exe"),
            path: None,
        };
        programs.set(3, known(Category::Game));
        assert!(sounds.lets(track, &programs));
        programs.set(3, known(Category::Voice));
        assert!(!sounds.lets(track, &programs));
        sounds.voice = true;
        assert!(sounds.lets(track, &programs));
        assert!(sounds.lets(TrackId::GAME_AUDIO, &programs));
    }

    #[test]
    fn a_service_with_a_limit_is_told() {
        let mut live = LiveSettings {
            bitrate: 9_000_000,
            ..LiveSettings::default()
        };
        assert_eq!(live.too_much_for(), None);
        live.kick.enabled = true;
        live.youtube.enabled = true;
        assert_eq!(live.too_much_for(), Some((LiveService::Kick, 8_000_000)));
        live.twitch.enabled = true;
        assert_eq!(live.too_much_for(), Some((LiveService::Twitch, 6_000_000)));
        live.validate().unwrap();
        live.server.server = "rtmp://example.com/live?key=abc".into();
        assert!(!live.validate().unwrap_err().to_string().contains("abc"));
    }
}
