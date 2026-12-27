//! Sound of chosen programs: PipeWire knows which program plays which stream, so only the
//! streams of the game are linked to ours. When none belongs to it for sure, nothing is
//! recorded and `problem` says so; the whole system is never taken instead. The conversation
//! and the system without it are recorded the same way, each with a stream of its own. For
//! every program on its own track one stream has a pair of channels for each of them, and
//! PipeWire adds up those that share one.
use super::sandbox;
use crate::programs::{Tracks, WIDTH};
use ::pipewire::{
    self as pw,
    link::Link,
    node::{Node, NodeChangeMask, NodeListener, NodeState},
    properties::properties,
    registry::GlobalObject,
    spa::{
        param::{
            ParamType,
            audio::{AudioFormat, AudioInfoRaw},
        },
        pod::{Object, Pod, Value},
        utils::{Direction, SpaTypes, dict::DictRef},
    },
    stream::StreamFlags,
    types::ObjectType,
};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    audio::{
        AudioCapabilities, AudioCapturer, AudioPacket, AudioSource, AudioStream, NO_GAME_SOUND,
        TrackRoute,
    },
    clock::SessionClock,
    config::{ProgramSounds, plain_name},
    label,
    media::TrackId,
    programs::TrackNames,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
/// A stream of a stranger is looked at again: its process may join the game later.
const SECOND_LOOK: Duration = Duration::from_secs(3);
/// A game that starts is silent for a while.
const GRACE: Duration = Duration::from_secs(15);

// ---------------------------------------------------------------------------------------
// Whose stream is it
// ---------------------------------------------------------------------------------------

/// Who says that it plays a stream.
#[derive(Clone, Debug, Default, PartialEq)]
struct Player {
    name: String,
    /// The process on the other end of the socket; PipeWire checked it.
    pid: Option<u32>,
    /// What a client of PulseAudio says about itself, in the numbers of its own container.
    claimed: Option<u32>,
    binary: Option<String>,
    /// Part of a filter or a loopback.
    repeats: bool,
}

#[derive(Clone, Copy, Debug)]
struct Family {
    pid: u32,
    children: bool,
}

/// `None` in a sandbox, whose table counts its own processes with the same numbers.
fn proc_file(pid: u32, name: &str) -> Option<Vec<u8>> {
    if sandbox::inside() {
        return None;
    }
    std::fs::read(format!("/proc/{pid}/{name}")).ok()
}

fn parent(pid: u32) -> Option<u32> {
    parent_in(&String::from_utf8_lossy(&proc_file(pid, "stat")?))
}

/// The name of the program is in brackets and may have brackets and spaces of its own.
fn parent_in(stat: &str) -> Option<u32> {
    let rest = stat.rsplit_once(')')?.1;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// The folder with the Windows of this process, for programs under Wine or Proton.
fn prefix(pid: u32) -> Option<Vec<u8>> {
    prefix_in(&proc_file(pid, "environ")?)
}

fn prefix_in(environ: &[u8]) -> Option<Vec<u8>> {
    let value = |name: &[u8]| {
        environ
            .split(|b| *b == 0)
            .find_map(|v| v.strip_prefix(name))
            .filter(|v| !v.is_empty())
            .map(<[u8]>::to_vec)
    };
    value(b"STEAM_COMPAT_DATA_PATH=").or_else(|| value(b"WINEPREFIX="))
}

/// The last number is the one inside the innermost container.
fn own_number(status: &str) -> Option<u32> {
    let line = status.lines().find_map(|l| l.strip_prefix("NSpid:"))?;
    line.split_whitespace().last()?.parse().ok()
}

/// Every process that may have said "I am `claimed`, running `binary`".
fn claimants(claimed: u32, binary: Option<&str>) -> Vec<u32> {
    if sandbox::inside() {
        // Nobody can check it. It is wrong only for a program in another sandbox.
        return vec![claimed];
    }
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .filter(|pid| {
            let status = proc_file(*pid, "status").unwrap_or_default();
            own_number(&String::from_utf8_lossy(&status)) == Some(claimed)
        })
        .filter(|pid| {
            let exe = std::fs::read_link(format!("/proc/{pid}/exe"));
            let exe = exe.as_deref().ok().and_then(Path::file_name);
            binary.is_none_or(|b| exe.is_some_and(|e| e == b))
        })
        .collect()
}

impl Family {
    fn has(&self, pid: u32) -> bool {
        if pid == self.pid {
            return true;
        }
        if !self.children {
            return false;
        }
        let mut ancestor = parent(pid);
        for _ in 0..32 {
            match ancestor {
                Some(p) if p == self.pid => return true,
                Some(p) if p > 1 => ancestor = parent(p),
                _ => break,
            }
        }
        // Programs under Wine start others without being their parent.
        prefix(self.pid).is_some_and(|own| prefix(pid) == Some(own))
    }

    /// Only when no other reading of it is possible.
    fn plays(&self, player: &Player) -> bool {
        if let Some(pid) = player.pid {
            return self.has(pid);
        }
        let Some(claimed) = player.claimed else {
            return false;
        };
        let pids = claimants(claimed, player.binary.as_deref());
        !pids.is_empty() && pids.iter().all(|p| self.has(*p))
    }
}

/// What one of our streams records.
#[derive(Clone, Debug)]
enum Wanted {
    Game(Family),
    /// Plain names of the programs for talking.
    Voice(Vec<String>),
    /// Everything but them.
    Rest(Vec<String>),
    /// Every program on its own track.
    Each(ProgramSounds),
}

/// Running games as (file name, name).
type Games = Arc<Mutex<Vec<(String, String)>>>;

impl Wanted {
    fn from_source(source: &AudioSource) -> Option<Self> {
        let plain = |names: &[String]| names.iter().map(|n| plain_name(n)).collect();
        match source {
            AudioSource::Application {
                process,
                include_children,
            } => Some(Self::Game(Family {
                pid: process.pid,
                children: *include_children,
            })),
            AudioSource::Programs(names) => Some(Self::Voice(plain(names))),
            AudioSource::SystemWithout(names) => Some(Self::Rest(plain(names))),
            AudioSource::EveryProgram(sounds) => Some(Self::Each(sounds.clone())),
            _ => None,
        }
    }

    fn node_name(&self) -> &'static str {
        match self {
            Self::Voice(_) => "medalcraft-voice",
            Self::Each(_) => "medalcraft-programs",
            _ => "medalcraft-game",
        }
    }

    fn channels(&self) -> u16 {
        match self {
            Self::Each(_) => WIDTH as u16,
            _ => CHANNELS,
        }
    }

    fn plays(&self, player: &Player) -> bool {
        match self {
            Self::Game(family) => family.plays(player),
            Self::Voice(names) => talks(names, player),
            // The second end of a filter or a loopback plays what others have played, also
            // the conversation. Before the news about a stream nothing is known.
            Self::Rest(names) => {
                *player != Player::default() && !player.repeats && !talks(names, player)
            }
            Self::Each(_) => !player.repeats && file_of(player).is_some(),
        }
    }
}

/// The program file behind a checked number.
fn program(pid: u32) -> Option<PathBuf> {
    if sandbox::inside() {
        return None;
    }
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

fn talks(names: &[String], player: &Player) -> bool {
    let named = |file: &str| names.contains(&plain_name(file));
    player.binary.as_deref().is_some_and(named)
        || player.pid.and_then(program).is_some_and(|path| {
            let file = path.file_name();
            file.is_some_and(|f| named(&f.to_string_lossy()))
        })
}

/// File name of the program that plays. Wine runs every program with the same loader, but
/// tells PulseAudio which one it is.
fn file_of(player: &Player) -> Option<String> {
    let checked = || {
        let path = player.pid.and_then(program)?;
        Some(path.file_name()?.to_string_lossy().into_owned())
    };
    let file = player.binary.clone().or_else(checked);
    let loader = |f: &String| f.starts_with("wine") || f.ends_with("-preloader");
    let file = match file {
        Some(f) if loader(&f) && player.name.to_lowercase().ends_with(".exe") => None,
        file => file,
    };
    file.or_else(|| Some(player.name.clone()))
        .filter(|f| !f.is_empty())
}

// ---------------------------------------------------------------------------------------
// Links
// ---------------------------------------------------------------------------------------

const LEFT: usize = 0;
const RIGHT: usize = 1;

/// Which of our two channels an output of a program belongs to.
fn sides(channel: &str) -> &'static [usize] {
    if let Some(n) = channel.strip_prefix("AUX") {
        let odd = n.parse::<u32>().is_ok_and(|n| n % 2 == 1);
        return if odd { &[RIGHT] } else { &[LEFT] };
    }
    match channel {
        c if c.starts_with("LFE") => &[],
        "FLC" | "RLC" => &[LEFT],
        "FRC" | "RRC" => &[RIGHT],
        c if c.ends_with('L') => &[LEFT],
        c if c.ends_with('R') => &[RIGHT],
        // Mono, the centre and those without a name.
        _ => &[LEFT, RIGHT],
    }
}

#[derive(Default)]
struct Playing {
    player: Player,
    ours: bool,
    /// Our first input for it.
    place: usize,
    /// It has played since it is known.
    running: bool,
    looked: Option<Instant>,
    /// Its outputs, with the names of the channels.
    ports: BTreeMap<u32, String>,
    links: BTreeMap<(u32, usize), Link>,
    /// Keeps the news about the process coming. The listener goes first.
    news: Option<(NodeListener, Node)>,
}

struct Graph {
    wanted: Wanted,
    /// Who gets which track, for `Wanted::Each`.
    tracks: Option<(Tracks, Games)>,
    playing: BTreeMap<u32, Playing>,
    /// Checked numbers of the processes behind the clients.
    clients: BTreeMap<u32, u32>,
    /// Our inputs, left and right of every track.
    inputs: Vec<Option<u32>>,
    /// Inputs can be announced before we know our own number: node, port, channel.
    unknown: Vec<(u32, u32, String)>,
    since: Instant,
    heard: bool,
}

fn number(props: &DictRef, key: &str) -> Option<u32> {
    props.get(key)?.trim().parse().ok()
}

fn player(props: &DictRef, clients: &BTreeMap<u32, u32>) -> Player {
    // Clients of PulseAudio all come through one process of PipeWire.
    let through_pulse = props.get("client.api") == Some("pipewire-pulse");
    let names = ["application.name", "node.description", "node.name"];
    let checked = number(props, "client.id").and_then(|c| clients.get(&c).copied());
    Player {
        name: names
            .iter()
            .find_map(|k| props.get(k))
            .unwrap_or_default()
            .into(),
        pid: checked.filter(|_| !through_pulse),
        claimed: number(props, "application.process.id"),
        binary: props.get("application.process.binary").map(str::to_owned),
        repeats: props.get("node.link-group").is_some(),
    }
}

impl Graph {
    fn new(wanted: Wanted) -> Self {
        Self {
            inputs: vec![None; wanted.channels().into()],
            wanted,
            tracks: None,
            playing: BTreeMap::new(),
            clients: BTreeMap::new(),
            unknown: Vec::new(),
            since: Instant::now(),
            heard: false,
        }
    }

    /// The wanted outputs that are not linked yet: node, port, input of ours.
    fn missing(&mut self, me: u32) -> Vec<(u32, u32, usize)> {
        for (node, port, channel) in std::mem::take(&mut self.unknown) {
            if node != me {
                continue;
            }
            if let Wanted::Each(_) = self.wanted {
                let number = channel.strip_prefix("AUX").and_then(|n| n.parse().ok());
                if let Some(input) = number.and_then(|n: usize| self.inputs.get_mut(n)) {
                    *input = Some(port);
                }
                continue;
            }
            for side in sides(&channel) {
                self.inputs[*side].get_or_insert(port);
            }
        }
        if let Some((tracks, games)) = &mut self.tracks {
            tracks.set_games(games.lock().unwrap_or_else(PoisonError::into_inner).clone());
        }
        let mut missing = Vec::new();
        for (id, p) in &mut self.playing {
            let again = |t: Instant| !p.ours && t.elapsed() > SECOND_LOOK;
            if p.looked.is_none_or(again) {
                p.looked = Some(Instant::now());
                let mut ours = self.wanted.plays(&p.player);
                if let Some((tracks, _)) = self.tracks.as_mut().filter(|_| ours) {
                    // Only a program that is heard gets a track.
                    let file = file_of(&p.player).filter(|_| p.running || p.ours);
                    let path = p.player.pid.and_then(program);
                    let track = file.and_then(|f| tracks.track_of(&f, None, path));
                    let place = track.map_or(p.place, |t| usize::from(t) * 2);
                    if place != p.place {
                        p.links.clear();
                        p.place = place;
                    }
                    ours = track.is_some();
                }
                if ours && !p.ours {
                    let track = self.wanted.node_name();
                    let program = label::program(&p.player.name);
                    tracing::info!(track, %program, node = id, "recording a program");
                } else if !ours {
                    p.links.clear();
                }
                p.ours = ours;
            }
            if !p.ours {
                continue;
            }
            self.heard = true;
            for (port, channel) in &p.ports {
                for side in sides(channel) {
                    let input = p.place + side;
                    if !p.links.contains_key(&(*port, input)) {
                        missing.push((*id, *port, input));
                    }
                }
            }
        }
        missing
    }

    fn problem(&self) -> Option<String> {
        // Silence of the others is nothing to complain about.
        if !matches!(self.wanted, Wanted::Game(_)) || self.heard || self.since.elapsed() < GRACE {
            return None;
        }
        let names = self.playing.values().map(|p| p.player.name.as_str());
        let names: BTreeSet<&str> = names.filter(|n| !n.is_empty()).collect();
        let names: Vec<&str> = names.into_iter().collect();
        Some(format!("{NO_GAME_SOUND}\"{}\"", names.join(", ")))
    }
}

fn link(core: &pw::core::CoreRc, me: u32, node: u32, port: u32, input: u32) -> Option<Link> {
    let props = properties! {
        "link.output.node" => node.to_string(),
        "link.output.port" => port.to_string(),
        "link.input.node" => me.to_string(),
        "link.input.port" => input.to_string(),
        // Recording must not keep a paused game or its device awake.
        "link.passive" => "true",
    };
    core.create_object::<Link>("link-factory", &props)
        .inspect_err(|e| tracing::warn!(error = %e, "cannot link the sound of a program"))
        .ok()
}

// ---------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------

type Problem = Arc<Mutex<Option<String>>>;

fn tell(problem: &Problem, text: Option<String>) {
    *problem.lock().unwrap_or_else(PoisonError::into_inner) = text;
}

fn broken(e: pw::Error) -> Error {
    Error::backend(format!("PipeWire: {e}"))
}

fn format(channels: u16) -> Result<Vec<u8>> {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels.into());
    let mut positions = [0; 64];
    if channels == CHANNELS {
        positions[LEFT] = pw::spa::sys::SPA_AUDIO_CHANNEL_FL;
        positions[RIGHT] = pw::spa::sys::SPA_AUDIO_CHANNEL_FR;
    } else {
        for (i, p) in (0..).zip(&mut positions[..channels.into()]) {
            *p = pw::spa::sys::SPA_AUDIO_CHANNEL_AUX0 + i;
        }
    }
    info.set_position(positions);
    let object = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    let written = std::io::Cursor::new(Vec::new());
    pw::spa::pod::serialize::PodSerializer::serialize(written, &Value::Object(object))
        .map(|(c, _)| c.into_inner())
        .map_err(|e| Error::backend(format!("PipeWire parameter: {e:?}")))
}

fn duration(samples: usize, channels: u16) -> Duration {
    let frames = (samples / usize::from(channels)) as u64;
    Duration::from_nanos(frames * 1_000_000_000 / u64::from(RATE))
}

/// The start of the current cycle on the session axis; the clock of PipeWire is the one
/// behind `Instant`.
fn cycle(stream: &pw::stream::Stream) -> Duration {
    let now = SessionClock::now();
    let Some(then) = stream.time().ok().map(|t| t.now()).filter(|t| *t > 0) else {
        return now;
    };
    let clock = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let clock = clock.tv_sec * 1_000_000_000 + clock.tv_nsec;
    let ago = u64::try_from(clock - then).unwrap_or(0);
    now.saturating_sub(Duration::from_nanos(ago))
}

/// Buffers that waited for us end where the newest one ends.
fn take(
    stream: &pw::stream::Stream,
    track: TrackId,
    channels: u16,
    tx: &mpsc::Sender<AudioPacket>,
) {
    let mut waiting = Vec::new();
    while let Some(mut buffer) = stream.dequeue_buffer() {
        let Some(data) = buffer.datas_mut().first_mut() else {
            continue;
        };
        let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
        let Some(bytes) = data.data().and_then(|d| d.get(offset..offset + size)) else {
            continue;
        };
        let samples = bytes.as_chunks::<4>().0.iter();
        waiting.push(samples.map(|b| f32::from_le_bytes(*b)).collect::<Vec<_>>());
    }
    let Some(last) = waiting.last() else {
        return;
    };
    let all: Duration = waiting.iter().map(|s| duration(s.len(), channels)).sum();
    let mut pts = (cycle(stream) + duration(last.len(), channels)).saturating_sub(all);
    for samples in waiting {
        let length = duration(samples.len(), channels);
        let packet = AudioPacket {
            track,
            pts,
            sample_rate: RATE,
            channels,
            samples: Arc::from(samples),
        };
        pts += length;
        // A full queue means a computer that cannot keep up; the encoder fills the gap.
        let _ = tx.try_send(packet);
    }
}

fn on_global(
    graph: &Rc<RefCell<Graph>>,
    registry: &pw::registry::RegistryRc,
    global: &GlobalObject<&DictRef>,
) {
    let (id, Some(props)) = (global.id, global.props) else {
        return;
    };
    match global.type_ {
        ObjectType::Client => {
            if let Some(pid) = number(props, "pipewire.sec.pid") {
                graph.borrow_mut().clients.insert(id, pid);
            }
        }
        ObjectType::Port => {
            let Some(node) = number(props, "node.id") else {
                return;
            };
            let channel = props.get("audio.channel").unwrap_or_default().to_owned();
            let mut graph = graph.borrow_mut();
            match (props.get("port.direction"), graph.playing.get_mut(&node)) {
                (Some("out"), Some(p)) => {
                    p.ports.insert(id, channel);
                }
                (Some("in"), None) => graph.unknown.push((node, id, channel)),
                _ => {}
            }
        }
        ObjectType::Node if props.get("media.class") == Some("Stream/Output/Audio") => {
            graph.borrow_mut().playing.insert(id, Playing::default());
            // The list has no process numbers; the node itself does.
            let Ok(node) = registry.bind::<Node, _>(global) else {
                return;
            };
            let known = Rc::clone(graph);
            let listener = node
                .add_listener_local()
                .info(move |info| {
                    if matches!(info.state(), NodeState::Running) {
                        let mut graph = known.borrow_mut();
                        if let Some(p) = graph.playing.get_mut(&id).filter(|p| !p.running) {
                            (p.running, p.looked) = (true, None);
                        }
                    }
                    // Other news come with an empty list.
                    if !info.change_mask().contains(NodeChangeMask::PROPS) {
                        return;
                    }
                    let mut graph = known.borrow_mut();
                    let graph = &mut *graph;
                    if let (Some(p), Some(props)) = (graph.playing.get_mut(&id), info.props()) {
                        let new = player(props, &graph.clients);
                        if p.player != new {
                            let program = label::program(&new.name);
                            tracing::debug!(node = id, %program, "a program plays sound");
                            p.player = new;
                            p.looked = None;
                        }
                    }
                })
                .register();
            if let Some(p) = graph.borrow_mut().playing.get_mut(&id) {
                p.news = Some((listener, node));
            }
        }
        _ => {}
    }
}

fn on_remove(graph: &RefCell<Graph>, id: u32) {
    let gone = {
        let mut graph = graph.borrow_mut();
        graph.clients.remove(&id);
        for p in graph.playing.values_mut() {
            if p.ports.remove(&id).is_some() {
                p.links.retain(|(port, _), _| *port != id);
            }
        }
        graph.playing.remove(&id)
    };
    // Its listener holds the graph, so not while the graph is borrowed.
    drop(gone);
}

/// Runs until `stop`, or until PipeWire goes away.
fn record(
    wanted: &Wanted,
    tracks: Option<(Tracks, Games)>,
    track: TrackId,
    tx: &mpsc::Sender<AudioPacket>,
    problem: &Problem,
    stop: &CancellationToken,
) -> Result<()> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(broken)?;
    let context = pw::context::ContextRc::new(&main, None).map_err(broken)?;
    let core = context.connect_rc(None).map_err(broken)?;
    let _core_listener = core
        .add_listener_local()
        .error({
            let main = main.clone();
            move |id, _, code, message| {
                tracing::debug!(id, code, message, "PipeWire");
                // Errors of single objects, such as a link that lost its port, are normal.
                if id == pw::core::PW_ID_CORE && code == BROKEN_PIPE {
                    main.quit();
                }
            }
        })
        .register();
    let stream = pw::stream::StreamRc::new(
        core.clone(),
        "MedalCraft",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Production",
            *pw::keys::NODE_NAME => wanted.node_name(),
            // Nobody else may link it: that would be the microphone.
            "node.autoconnect" => "false",
            "node.dont-reconnect" => "true",
            // No volume from the last time.
            "state.restore-props" => "false",
            "state.restore-target" => "false",
        },
    )
    .map_err(broken)?;
    let _stream_listener = stream
        .add_local_listener::<()>()
        .state_changed(|_, (), old, new| tracing::debug!(?old, ?new, "stream of sound"))
        .process({
            let (tx, channels) = (tx.clone(), wanted.channels());
            move |stream, ()| take(stream, track, channels, &tx)
        })
        .register()
        .map_err(broken)?;
    let format = format(wanted.channels())?;
    let mut params: Vec<&Pod> = Pod::from_bytes(&format).into_iter().collect();
    // Not in the realtime thread: a hiccup of ours must not be heard in the game.
    let flags = StreamFlags::MAP_BUFFERS;
    stream
        .connect(Direction::Input, None, flags, &mut params)
        .map_err(broken)?;

    let mut graph = Graph::new(wanted.clone());
    graph.tracks = tracks;
    let graph = Rc::new(RefCell::new(graph));
    let registry = core.get_registry_rc().map_err(broken)?;
    let _registry_listener = registry
        .add_listener_local()
        .global({
            let (graph, registry) = (Rc::clone(&graph), registry.clone());
            move |global| on_global(&graph, &registry, global)
        })
        .global_remove({
            let graph = Rc::clone(&graph);
            move |id| on_remove(&graph, id)
        })
        .register();
    let timer = main.loop_().add_timer({
        let (graph, main, stop) = (Rc::clone(&graph), main.clone(), stop.clone());
        let (core, stream, tx) = (core.clone(), stream.clone(), tx.clone());
        let problem = Arc::clone(problem);
        move |_| {
            if stop.is_cancelled() || tx.is_closed() {
                main.quit();
                return;
            }
            let me = stream.node_id();
            let missing = graph.borrow_mut().missing(me);
            for (node, port, side) in missing {
                let Some(input) = graph.borrow().inputs[side] else {
                    continue;
                };
                let made = link(&core, me, node, port, input);
                let mut graph = graph.borrow_mut();
                if let (Some(p), Some(made)) = (graph.playing.get_mut(&node), made) {
                    p.links.insert((port, side), made);
                }
            }
            tell(&problem, graph.borrow().problem());
        }
    });
    let often = Duration::from_millis(50);
    let _ = timer.update_timer(Some(often), Some(often));
    main.run();
    // The listeners of the nodes hold the graph, which holds them.
    let playing = std::mem::take(&mut graph.borrow_mut().playing);
    drop(playing);
    Ok(())
}

/// The user interface knows this text too.
const NO_SERVER: &str = "PipeWire does not answer";

/// `-EPIPE`: PipeWire closed the connection.
const BROKEN_PIPE: i32 = -32;

/// Takes the sound of programs itself and leaves the other sources to `rest`.
pub struct GameAudioCapturer {
    rest: Box<dyn AudioCapturer>,
    own: Vec<(Wanted, TrackId, Problem)>,
    others: bool,
    running: Vec<(CancellationToken, JoinHandle<()>)>,
    names: TrackNames,
    games: Games,
}

impl GameAudioCapturer {
    pub fn new(rest: Box<dyn AudioCapturer>) -> Self {
        Self {
            rest,
            own: Vec::new(),
            others: false,
            running: Vec::new(),
            names: TrackNames::default(),
            games: Games::default(),
        }
    }
}

impl Drop for GameAudioCapturer {
    fn drop(&mut self) {
        for (stop, _) in &self.running {
            stop.cancel();
        }
    }
}

#[async_trait]
impl AudioCapturer for GameAudioCapturer {
    fn capabilities(&self) -> Result<AudioCapabilities> {
        let mut capabilities = self.rest.capabilities()?;
        // PulseAudio can play the sound while PipeWire only serves the pictures.
        let plays = devices().is_some_and(|d| d.iter().any(|d| d.output));
        capabilities.per_application = plays;
        capabilities.process_tree = plays;
        capabilities.system_without = plays;
        capabilities.every_program = plays;
        Ok(capabilities)
    }

    async fn list_streams(&self) -> Result<Vec<AudioStream>> {
        self.rest.list_streams().await
    }

    fn separate_tracks(&mut self, mut routes: Vec<TrackRoute>) -> Result<()> {
        self.own.clear();
        routes.retain(|r| {
            let own = Wanted::from_source(&r.source);
            let rest = own.is_none();
            self.own
                .extend(own.map(|w| (w, r.track, Problem::default())));
            rest
        });
        let mut tracks = BTreeSet::new();
        let own = self.own.iter().map(|(_, track, _)| *track);
        if !own
            .chain(routes.iter().map(|r| r.track))
            .all(|t| tracks.insert(t))
        {
            return Err(Error::config("an audio track has more than one source"));
        }
        self.others = !routes.is_empty();
        self.rest.separate_tracks(routes)
    }

    async fn capture_app_audio(
        &mut self,
        packets: mpsc::Sender<AudioPacket>,
        cancel: CancellationToken,
    ) -> Result<()> {
        if self.others {
            let (packets, cancel) = (packets.clone(), cancel.clone());
            self.rest.capture_app_audio(packets, cancel).await?;
        }
        for (wanted, track, problem) in self.own.iter().cloned() {
            let stop = cancel.child_token();
            let (stopped, packets) = (stop.clone(), packets.clone());
            let (names, games) = (self.names.clone(), Arc::clone(&self.games));
            let thread = std::thread::Builder::new()
                .name(wanted.node_name().into())
                .spawn(move || {
                    let channels = wanted.channels();
                    // The track begins with the recording, also when nobody plays yet.
                    let _ = packets.try_send(AudioPacket {
                        track,
                        pts: SessionClock::now(),
                        sample_rate: RATE,
                        channels,
                        samples: Arc::from(vec![0.0; 480 * usize::from(channels)]),
                    });
                    while !stopped.is_cancelled() && !packets.is_closed() {
                        let tracks = match &wanted {
                            Wanted::Each(sounds) => {
                                let tracks = Tracks::new(sounds.clone(), names.clone());
                                Some((tracks, Arc::clone(&games)))
                            }
                            _ => None,
                        };
                        let done = record(&wanted, tracks, track, &packets, &problem, &stopped);
                        if let Err(e) = done {
                            tracing::warn!(error = %e, "no sound of the programs");
                            tell(&problem, Some(NO_SERVER.into()));
                        }
                        // PipeWire is starting again.
                        let since = Instant::now();
                        while !stopped.is_cancelled() && since.elapsed() < Duration::from_secs(1) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                })?;
            self.running.push((stop, thread));
        }
        Ok(())
    }

    fn problem(&self) -> Option<String> {
        self.own.iter().find_map(|(_, _, problem)| {
            let problem = problem.lock();
            problem.unwrap_or_else(PoisonError::into_inner).clone()
        })
    }

    fn programs(&self) -> TrackNames {
        self.names.clone()
    }

    fn forget_programs(&mut self) {
        self.names = TrackNames::default();
    }

    fn games(&self, games: Vec<(String, String)>) {
        *self.games.lock().unwrap_or_else(PoisonError::into_inner) = games;
    }

    async fn stop(&mut self) -> Result<()> {
        for (stop, _) in &self.running {
            stop.cancel();
        }
        for (_, thread) in std::mem::take(&mut self.running) {
            let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        }
        for (_, _, problem) in &self.own {
            tell(problem, None);
        }
        self.rest.stop().await
    }
}

// ---------------------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------------------

struct Device {
    /// The same name in PulseAudio.
    name: String,
    description: String,
    output: bool,
}

/// Everything that plays or records; `None` without PipeWire.
fn devices() -> Option<Vec<Device>> {
    ask()
        .inspect_err(|e| tracing::debug!(error = %e, "no list of audio devices"))
        .ok()
}

fn ask() -> Result<Vec<Device>> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(broken)?;
    let context = pw::context::ContextRc::new(&main, None).map_err(broken)?;
    let core = context.connect_rc(None).map_err(broken)?;
    let registry = core.get_registry_rc().map_err(broken)?;
    let devices = Rc::new(RefCell::new(Vec::new()));
    let _registry_listener = registry
        .add_listener_local()
        .global({
            let devices = Rc::clone(&devices);
            move |global| {
                let Some(props) = global.props.filter(|_| global.type_ == ObjectType::Node) else {
                    return;
                };
                let output = match props.get("media.class") {
                    Some("Audio/Sink" | "Audio/Duplex") => true,
                    Some("Audio/Source" | "Audio/Source/Virtual") => false,
                    _ => return,
                };
                let name = props.get("node.name").unwrap_or_default();
                devices.borrow_mut().push(Device {
                    name: name.into(),
                    description: props.get("node.description").unwrap_or(name).into(),
                    output,
                });
            }
        })
        .register();
    let pending = core.sync(0).map_err(broken)?;
    let _core_listener = core
        .add_listener_local()
        .done({
            let main = main.clone();
            move |_, seq| {
                if seq == pending {
                    main.quit();
                }
            }
        })
        .error({
            let main = main.clone();
            move |_, _, _, _| main.quit()
        })
        .register();
    let timer = main.loop_().add_timer({
        let main = main.clone();
        move |_| main.quit()
    });
    let _ = timer.update_timer(Some(Duration::from_secs(2)), None);
    main.run();
    let found = std::mem::take(&mut *devices.borrow_mut());
    Ok(found)
}

/// Devices that play and that record.
pub fn count_devices() -> Option<(usize, usize)> {
    let devices = devices()?;
    let outputs = devices.iter().filter(|d| d.output).count();
    Some((outputs, devices.len() - outputs))
}

/// Name for the settings file and name for the user.
pub fn microphones() -> Vec<(String, String)> {
    let devices = devices().unwrap_or_default().into_iter();
    devices
        .filter(|d| !d.output && !d.name.is_empty())
        .map(|d| (d.name, d.description))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(player: Player, channels: &[&str]) -> Playing {
        Playing {
            player,
            ports: (100..).zip(channels.iter().map(|c| (*c).into())).collect(),
            ..Playing::default()
        }
    }

    #[test]
    fn channels_go_to_the_right_side() {
        for left in ["FL", "RL", "SL", "FLC", "TFL", "AUX0"] {
            assert_eq!(sides(left), [LEFT], "{left}");
        }
        for right in ["FR", "RR", "SR", "FRC", "TRR", "AUX1"] {
            assert_eq!(sides(right), [RIGHT], "{right}");
        }
        for both in ["MONO", "FC", ""] {
            assert_eq!(sides(both), [LEFT, RIGHT], "{both}");
        }
        assert!(sides("LFE").is_empty());
    }

    #[test]
    fn reads_the_process_table() {
        assert_eq!(parent_in("12 (a (b) c) S 7 12 12 0"), Some(7));
        assert_eq!(own_number("Name:\tx\nNSpid:\t900\t31\n"), Some(31));
        assert_eq!(own_number("Name:\tx\nNSpid:\t900\n"), Some(900));
        let steam = b"A=1\0WINEPREFIX=/a/pfx\0STEAM_COMPAT_DATA_PATH=/a\0";
        assert_eq!(prefix_in(steam).unwrap(), b"/a");
        assert_eq!(prefix_in(b"WINEPREFIX=/w\0").unwrap(), b"/w");
        assert_eq!(prefix_in(b"WINEPREFIX=\0B=2"), None);
    }

    struct Child(std::process::Child);

    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn sleeper(prefix: &str) -> Child {
        let child = std::process::Command::new("sleep")
            .arg("60")
            .env("WINEPREFIX", prefix)
            .spawn()
            .unwrap();
        // The new environment is there only after exec.
        while super::prefix(child.id()).as_deref() != Some(prefix.as_bytes()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Child(child)
    }

    #[test]
    fn a_family_is_the_tree_and_the_same_windows() {
        let (game, helper, other) = (sleeper("/a"), sleeper("/a"), sleeper("/b"));
        let family = |pid, children| Family { pid, children };
        let tree = family(std::process::id(), true);
        assert!(tree.has(std::process::id()) && tree.has(game.0.id()));
        assert!(!family(std::process::id(), false).has(game.0.id()));
        let windows = family(game.0.id(), true);
        assert!(windows.has(helper.0.id()));
        assert!(!windows.has(other.0.id()) && !windows.has(std::process::id()));
        assert!(!family(game.0.id(), false).has(helper.0.id()));

        let claims = |binary: &str| Player {
            claimed: Some(helper.0.id()),
            binary: Some(binary.into()),
            ..Player::default()
        };
        let sleep = std::fs::read_link(format!("/proc/{}/exe", helper.0.id())).unwrap();
        let sleep = sleep.file_name().unwrap().to_str().unwrap();
        assert!(windows.plays(&claims(sleep)));
        assert!(!windows.plays(&claims("discord")), "somebody else");
        assert!(!windows.plays(&Player::default()), "nobody knows");
        // What PipeWire checked counts more than what the program says.
        let lie = Player {
            pid: Some(other.0.id()),
            ..claims(sleep)
        };
        assert!(!windows.plays(&lie));
    }

    #[test]
    fn links_only_the_game_and_says_when_it_is_not_there() {
        let mut graph = Graph::new(Wanted::Game(Family {
            pid: std::process::id(),
            children: false,
        }));
        let input = |node, port, channel: &str| (node, port, channel.to_owned());
        graph.unknown = vec![input(9, 1, "FL"), input(9, 2, "FR"), input(8, 3, "FL")];
        let discord = Player {
            name: "Discord".into(),
            pid: Some(1),
            ..Player::default()
        };
        graph.playing.insert(20, playing(discord, &["FL", "FR"]));
        assert!(graph.missing(9).is_empty());
        assert_eq!(graph.inputs, [Some(1), Some(2)]);
        assert_eq!(graph.problem(), None, "too early");
        let Some(long_ago) = Instant::now().checked_sub(GRACE) else {
            return;
        };
        graph.since = long_ago;
        assert_eq!(
            graph.problem().unwrap(),
            format!("{NO_GAME_SOUND}\"Discord\"")
        );

        let game = Player {
            pid: Some(std::process::id()),
            ..Player::default()
        };
        let channels = ["FL", "FR", "LFE"];
        graph.playing.insert(21, playing(game, &channels));
        assert_eq!(graph.missing(9), [(21, 100, LEFT), (21, 101, RIGHT)]);
        assert_eq!(graph.problem(), None);
    }
    #[test]
    fn the_conversation_and_the_rest_never_share_a_stream() {
        let names = vec!["Discord.exe".to_owned()];
        let voice = Wanted::from_source(&AudioSource::Programs(names.clone())).unwrap();
        let rest = Wanted::from_source(&AudioSource::SystemWithout(names)).unwrap();
        let program = |binary: &str| Player {
            name: binary.into(),
            binary: Some(binary.into()),
            ..Player::default()
        };
        let filter = Player {
            repeats: true,
            ..program("pipewire")
        };
        for (player, talks, plays) in [
            (program("Discord"), true, false),
            (program("firefox"), false, true),
            (filter, false, false),
            (Player::default(), false, false),
        ] {
            assert_eq!(voice.plays(&player), talks, "{player:?}");
            assert_eq!(rest.plays(&player), plays, "{player:?}");
        }
        // A stream whose owner turns out to be the conversation leaves the track.
        let mut graph = Graph::new(rest);
        graph.unknown = vec![(9, 1, "FL".into())];
        graph
            .playing
            .insert(20, playing(program("firefox"), &["FL"]));
        assert_eq!(graph.missing(9), [(20, 100, LEFT)]);
        let p = graph.playing.get_mut(&20).unwrap();
        (p.player, p.looked) = (program("Discord"), None);
        assert!(graph.missing(9).is_empty());
        assert_eq!(graph.problem(), None);
    }

    #[test]
    fn every_program_has_its_own_pair_of_inputs() {
        let names = TrackNames::default();
        let sounds = ProgramSounds::default();
        let mut graph = Graph::new(Wanted::Each(sounds.clone()));
        graph.tracks = Some((Tracks::new(sounds, names.clone()), Games::default()));
        graph.unknown = (0..WIDTH as u32)
            .map(|n| (9, n, format!("AUX{n}")))
            .collect();
        let program = |binary: &str, name: &str| Player {
            name: name.into(),
            binary: Some(binary.into()),
            ..Player::default()
        };
        let quiet = playing(program("quiet", "Quiet"), &["FL"]);
        graph.playing.insert(20, quiet);
        for (id, player) in [
            (21, program("firefox", "Firefox")),
            (22, program("wine64-preloader", "Game.exe")),
            (23, program("firefox", "Firefox")),
        ] {
            let mut p = playing(player, &["FL", "FR"]);
            p.running = true;
            graph.playing.insert(id, p);
        }
        assert_eq!(
            graph.missing(9),
            [
                (21, 100, 0),
                (21, 101, 1),
                (22, 100, 2),
                (22, 101, 3),
                (23, 100, 0),
                (23, 101, 1),
            ]
        );
        assert_eq!(graph.inputs[WIDTH - 1], Some(WIDTH as u32 - 1));
        let files = names.slots().into_values().map(|p| p.file);
        assert_eq!(files.collect::<Vec<_>>(), ["firefox", "Game.exe"]);
        // It begins to play.
        let p = graph.playing.get_mut(&20).unwrap();
        (p.running, p.looked) = (true, None);
        assert!(graph.missing(9).contains(&(20, 100, 4)));
    }
}
