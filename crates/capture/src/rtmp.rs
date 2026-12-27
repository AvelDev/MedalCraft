//! A small client that publishes over RTMP and RTMPS, as in Adobe's "Real-Time Messaging
//! Protocol" 1.0. Our own, because the key of the stream would be an argument of FFmpeg, and
//! those can be read by every program of the user.
use medalcraft_core::{
    Error, Result,
    live::{LiveAddress, LiveScheme},
};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, crypto::ring};
use std::{
    collections::HashMap,
    hash::{BuildHasher, Hasher, RandomState},
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};

/// Longest wait for a server that should answer or take something.
const PATIENCE: Duration = Duration::from_secs(10);
/// The default of 128 bytes would double the work.
const CHUNK: usize = 4096;
/// More than any answer needs; what is longer is no RTMP.
const LONGEST: usize = 1 << 20;
const HELLO: usize = 1536;

mod kind {
    pub const CHUNK_SIZE: u8 = 1;
    pub const ABORT: u8 = 2;
    pub const USER_CONTROL: u8 = 4;
    pub const AUDIO: u8 = 8;
    pub const VIDEO: u8 = 9;
    pub const DATA: u8 = 18;
    pub const COMMAND: u8 = 20;
}

fn network(why: impl std::fmt::Display) -> Error {
    Error::Network(why.to_string())
}

/// The certificates that browsers trust.
pub(crate) fn trust() -> Arc<ClientConfig> {
    trust_in(RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    })
}

fn trust_in(roots: RootCertStore) -> Arc<ClientConfig> {
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring has the usual versions of TLS")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

trait Both: Read + Write {}
impl<T: Read + Write> Both for T {}

enum Wire {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Wire {
    fn open(address: &LiveAddress, trust: &Arc<ClientConfig>) -> Result<Self> {
        let places = (address.host.as_str(), address.port).to_socket_addrs();
        let places = places.map_err(|_| network("the server was not found"))?;
        let mut last = network("the server was not found");
        for place in places {
            let socket = match TcpStream::connect_timeout(&place, PATIENCE / 2) {
                Ok(socket) => socket,
                Err(e) => {
                    last = network(told(&e));
                    continue;
                }
            };
            socket.set_nodelay(true)?;
            socket.set_read_timeout(Some(PATIENCE))?;
            socket.set_write_timeout(Some(PATIENCE))?;
            if address.scheme != LiveScheme::Rtmps {
                return Ok(Self::Plain(socket));
            }
            let name = address.host.clone().try_into();
            let name = name.map_err(|_| network("the address has no name for a certificate"))?;
            let tls = ClientConnection::new(Arc::clone(trust), name).map_err(network)?;
            return Ok(Self::Tls(Box::new(StreamOwned::new(tls, socket))));
        }
        Err(last)
    }

    fn socket(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &s.sock,
        }
    }

    fn both(&mut self) -> &mut dyn Both {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => s.as_mut(),
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let wire = self.both();
        let done = wire.write_all(bytes).and_then(|()| wire.flush());
        done.map_err(|e| network(told(&e)))
    }

    /// Waits for something; an end is an error.
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        match self.both().read(into) {
            Ok(0) => Err(network("the server closed the connection")),
            Ok(n) => Ok(n),
            Err(e) => Err(network(told(&e))),
        }
    }

    /// What is there already.
    fn glance(&mut self, into: &mut [u8]) -> Result<usize> {
        self.socket().set_nonblocking(true)?;
        let read = self.both().read(into);
        self.socket().set_nonblocking(false)?;
        match read {
            Ok(0) => Err(network("the server closed the connection")),
            Ok(n) => Ok(n),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(0),
            Err(e) => Err(network(told(&e))),
        }
    }
}

/// Short, and the same on every system and in every language of it.
fn told(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "the server refused the connection".into(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "the server does not answer".into(),
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::UnexpectedEof => "the server closed the connection".into(),
        ErrorKind::InvalidData => format!("the connection is not safe: {e}"),
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => "no network".into(),
        kind => kind.to_string(),
    }
}

/// Values of AMF 0.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Number(f64),
    Flag(bool),
    Text(String),
    Object(Vec<(String, Value)>),
    /// Also everything that no answer needs.
    Null,
}

fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

/// The next `n` bytes, which are gone from `data` then.
fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (part, rest) = data.split_at_checked(n)?;
    *data = rest;
    Some(part)
}

fn read_name(data: &mut &[u8]) -> Option<String> {
    let length = u16::from_be_bytes(take(data, 2)?.try_into().ok()?);
    let name = take(data, length.into())?;
    Some(String::from_utf8_lossy(name).into_owned())
}

fn write_name(name: &str, out: &mut Vec<u8>) {
    // Nothing that we send is longer.
    let name = &name.as_bytes()[..name.len().min(u16::MAX.into())];
    out.extend((name.len() as u16).to_be_bytes());
    out.extend(name);
}

impl Value {
    fn field(&self, name: &str) -> Option<&str> {
        let Self::Object(fields) = self else {
            return None;
        };
        fields.iter().find_map(|(n, v)| match v {
            Self::Text(t) if n == name => Some(t.as_str()),
            _ => None,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Self::Number(n) => {
                out.push(0);
                out.extend(n.to_be_bytes());
            }
            Self::Flag(on) => out.extend([1, u8::from(*on)]),
            Self::Text(text) => {
                out.push(2);
                write_name(text, out);
            }
            Self::Object(fields) => {
                out.push(3);
                for (name, value) in fields {
                    write_name(name, out);
                    value.write(out);
                }
                out.extend([0, 0, 9]);
            }
            Self::Null => out.push(5),
        }
    }

    fn read_all(mut data: &[u8]) -> Vec<Self> {
        let mut all = Vec::new();
        while let Some(value) = Self::read(&mut data, 0) {
            all.push(value);
        }
        all
    }

    fn read(data: &mut &[u8], depth: u8) -> Option<Self> {
        let marker = take(data, 1)?[0];
        Some(match marker {
            0 => Self::Number(f64::from_be_bytes(take(data, 8)?.try_into().ok()?)),
            1 => Self::Flag(take(data, 1)?[0] != 0),
            2 => Self::Text(read_name(data)?),
            3 | 8 if depth < 8 => {
                if marker == 8 {
                    take(data, 4)?;
                }
                let mut fields = Vec::new();
                while !data.starts_with(&[0, 0, 9]) {
                    let name = read_name(data)?;
                    fields.push((name, Self::read(data, depth + 1)?));
                }
                take(data, 3)?;
                Self::Object(fields)
            }
            5 | 6 => Self::Null,
            _ => return None,
        })
    }
}

/// One message in chunks. A full header every time costs nothing next to a picture.
fn chunks(out: &mut Vec<u8>, channel: u8, kind: u8, stream: u32, ms: u32, body: &[u8]) {
    const EXTENDED: u32 = 0xFF_FFFF;
    let short = ms.min(EXTENDED);
    out.push(channel);
    out.extend(&short.to_be_bytes()[1..]);
    out.extend(&(body.len() as u32).to_be_bytes()[1..]);
    out.push(kind);
    out.extend(stream.to_le_bytes());
    for (i, part) in body.chunks(CHUNK).enumerate() {
        if i > 0 {
            out.push(0xC0 | channel);
        }
        if short == EXTENDED {
            out.extend(ms.to_be_bytes());
        }
        out.extend(part);
    }
}

struct Message {
    kind: u8,
    body: Vec<u8>,
}

/// What a channel of the server is in the middle of.
#[derive(Clone, Default)]
struct Channel {
    kind: u8,
    length: usize,
    extended: bool,
    body: Vec<u8>,
}

/// Puts the messages of the server together.
struct Inbox {
    raw: Vec<u8>,
    chunk: usize,
    channels: HashMap<u32, Channel>,
}

impl Inbox {
    fn new() -> Self {
        Self {
            raw: Vec::new(),
            chunk: 128,
            channels: HashMap::new(),
        }
    }

    /// `None` until enough has come.
    fn next(&mut self) -> Result<Option<Message>> {
        while let Some((used, channel)) = self.read_chunk()? {
            self.raw.drain(..used);
            let Some(c) = self.channels.get_mut(&channel) else {
                continue;
            };
            if c.body.len() < c.length {
                continue;
            }
            let message = Message {
                kind: c.kind,
                body: std::mem::take(&mut c.body),
            };
            let first = message.body.first_chunk::<4>();
            let number = first.map_or(0, |b| u32::from_be_bytes(*b));
            match message.kind {
                kind::CHUNK_SIZE => self.chunk = (number as usize).clamp(1, LONGEST),
                kind::ABORT => {
                    if let Some(c) = self.channels.get_mut(&number) {
                        c.body.clear();
                    }
                }
                _ => return Ok(Some(message)),
            }
        }
        Ok(None)
    }

    /// How long the first chunk is and whose; its part of the message is kept.
    fn read_chunk(&mut self) -> Result<Option<(usize, u32)>> {
        let byte = |i: usize| self.raw.get(i).copied().map(u32::from);
        let Some(first) = byte(0) else {
            return Ok(None);
        };
        let (channel, mut at) = match first & 0x3F {
            0 => (byte(1).map(|b| b + 64), 2),
            1 => (byte(1).zip(byte(2)).map(|(a, b)| a + b * 256 + 64), 3),
            n => (Some(n), 1),
        };
        let Some(channel) = channel else {
            return Ok(None);
        };
        let format = first >> 6;
        let header = [11, 7, 3, 0][format as usize];
        let Some(head) = self.raw.get(at..at + header) else {
            return Ok(None);
        };
        let mut c = self.channels.get(&channel).cloned().unwrap_or_default();
        if format < 3 {
            c.extended = head[..3] == [0xFF; 3];
            c.body.clear();
        }
        if format < 2 {
            c.length = u32::from_be_bytes([0, head[3], head[4], head[5]]) as usize;
            c.kind = head[6];
        }
        if c.length > LONGEST || self.channels.len() > 64 {
            return Err(network("the server does not speak RTMP"));
        }
        at += header + if c.extended { 4 } else { 0 };
        let part = c.length.saturating_sub(c.body.len()).min(self.chunk);
        let Some(data) = self.raw.get(at..at + part) else {
            return Ok(None);
        };
        c.body.extend_from_slice(data);
        self.channels.insert(channel, c);
        Ok(Some((at + part, channel)))
    }
}

/// A connection on which the stream goes out.
pub(crate) struct Publisher {
    wire: Wire,
    inbox: Inbox,
    stream: u32,
    key: String,
    out: Vec<u8>,
}

impl Publisher {
    pub fn connect(address: &LiveAddress, key: &str, trust: &Arc<ClientConfig>) -> Result<Self> {
        let mut this = Self {
            wire: Wire::open(address, trust)?,
            inbox: Inbox::new(),
            stream: 0,
            key: key.to_owned(),
            out: Vec::new(),
        };
        this.shake_hands()?;
        this.publish(address)
            .map_err(|e| network(without(&e, key)))?;
        Ok(this)
    }

    /// Closing it from outside ends a write that waits.
    pub fn socket(&self) -> Option<TcpStream> {
        self.wire.socket().try_clone().ok()
    }

    fn shake_hands(&mut self) -> Result<()> {
        let mut hello = vec![0; 1 + HELLO];
        hello[0] = 3;
        // After the time and four zeros.
        for part in hello[9..].chunks_mut(8) {
            let random = RandomState::new().build_hasher().finish().to_be_bytes();
            part.copy_from_slice(&random[..part.len()]);
        }
        self.wire.write(&hello)?;
        let mut answer = vec![0; 1 + 2 * HELLO];
        let mut got = 0;
        while got < answer.len() {
            got += self.wire.read(&mut answer[got..])?;
            if answer[0] != 3 {
                return Err(network("the server does not speak RTMP"));
            }
        }
        self.wire.write(&answer[1..=HELLO])
    }

    fn publish(&mut self, address: &LiveAddress) -> Result<()> {
        let (scheme, usual) = match address.scheme {
            LiveScheme::Rtmps => ("rtmps", ":443"),
            _ => ("rtmp", ":1935"),
        };
        let place = address.place();
        let place = place.strip_suffix(usual).unwrap_or(&place);
        let size = (CHUNK as u32).to_be_bytes();
        chunks(&mut self.out, 2, kind::CHUNK_SIZE, 0, 0, &size);
        let about = vec![
            ("app".into(), text(&address.app)),
            ("type".into(), text("nonprivate")),
            // The name that servers know, and ours.
            ("flashVer".into(), text("FMLE/3.0 (compatible; MedalCraft)")),
            (
                "tcUrl".into(),
                Value::Text(format!("{scheme}://{place}/{}", address.app)),
            ),
        ];
        self.command("connect", 1, &[Value::Object(about)])?;
        self.answer(1)?;
        let key = text(&self.key);
        // Servers without these two answer with an error, and that is all right.
        self.command("releaseStream", 2, &[Value::Null, key.clone()])?;
        self.command("FCPublish", 3, &[Value::Null, key.clone()])?;
        self.command("createStream", 4, &[Value::Null])?;
        self.stream = match self.answer(4)?.get(3) {
            Some(Value::Number(n)) => *n as u32,
            _ => return Err(network("the server gave no stream")),
        };
        self.command("publish", 5, &[Value::Null, key, text("live")])?;
        let end = Instant::now() + PATIENCE;
        loop {
            let message = self.wait(end)?;
            if self.status(&message)? {
                return Ok(());
            }
        }
    }

    fn command(&mut self, name: &str, id: u32, more: &[Value]) -> Result<()> {
        let mut body = Vec::new();
        text(name).write(&mut body);
        Value::Number(id.into()).write(&mut body);
        for value in more {
            value.write(&mut body);
        }
        // The others belong to the connection.
        let stream = if name == "publish" { self.stream } else { 0 };
        chunks(&mut self.out, 3, kind::COMMAND, stream, 0, &body);
        self.flush()
    }

    fn flush(&mut self) -> Result<()> {
        let done = self.wire.write(&self.out);
        self.out.clear();
        done
    }

    /// The answer to a command, with its name first.
    fn answer(&mut self, id: u32) -> Result<Vec<Value>> {
        let end = Instant::now() + PATIENCE;
        loop {
            let message = self.wait(end)?;
            let values = match message.kind {
                kind::COMMAND => Value::read_all(&message.body),
                _ => Vec::new(),
            };
            if values.get(1) != Some(&Value::Number(id.into())) {
                self.status(&message)?;
                continue;
            }
            return match values.first() {
                Some(Value::Text(name)) if name == "_result" => Ok(values),
                _ => Err(refused(&values)),
            };
        }
    }

    fn wait(&mut self, end: Instant) -> Result<Message> {
        let mut part = [0; 4096];
        loop {
            if let Some(message) = self.inbox.next()? {
                return Ok(message);
            }
            if Instant::now() > end {
                return Err(network("the server does not answer"));
            }
            let n = self.wire.read(&mut part)?;
            self.inbox.raw.extend_from_slice(&part[..n]);
        }
    }

    /// True when the server says that the stream goes out.
    fn status(&mut self, message: &Message) -> Result<bool> {
        // A ping has to come back.
        if message.kind == kind::USER_CONTROL && message.body.starts_with(&[0, 6]) {
            let mut pong = message.body.clone();
            pong[1] = 7;
            chunks(&mut self.out, 2, kind::USER_CONTROL, 0, 0, &pong);
            self.flush()?;
        }
        if message.kind != kind::COMMAND {
            return Ok(false);
        }
        let values = Value::read_all(&message.body);
        match values.first() {
            Some(Value::Text(name)) if name == "onStatus" => {}
            Some(Value::Text(name)) if name == "close" => return Err(refused(&values)),
            _ => return Ok(false),
        }
        let told = values.last();
        let field = |name| told.and_then(|v| v.field(name));
        let code = field("code").unwrap_or_default();
        if field("level") == Some("error") || code == "NetStream.Unpublish.Success" {
            return Err(refused(&values));
        }
        Ok(code == "NetStream.Publish.Start")
    }

    pub fn video(&mut self, ms: u32, body: &[u8]) -> Result<()> {
        chunks(&mut self.out, 6, kind::VIDEO, self.stream, ms, body);
        self.flush()
    }

    pub fn audio(&mut self, ms: u32, body: &[u8]) -> Result<()> {
        chunks(&mut self.out, 4, kind::AUDIO, self.stream, ms, body);
        self.flush()
    }

    pub fn metadata(&mut self, fields: Vec<(String, Value)>) -> Result<()> {
        let mut body = Vec::new();
        text("@setDataFrame").write(&mut body);
        text("onMetaData").write(&mut body);
        Value::Object(fields).write(&mut body);
        chunks(&mut self.out, 4, kind::DATA, self.stream, 0, &body);
        self.flush()
    }

    /// Reads what the server says in the meantime. An error when it has enough of us.
    pub fn listen(&mut self) -> Result<()> {
        let mut part = [0; 4096];
        loop {
            let n = self.wire.glance(&mut part)?;
            self.inbox.raw.extend_from_slice(&part[..n]);
            while let Some(message) = self.inbox.next()? {
                self.status(&message)
                    .map_err(|e| network(without(&e, &self.key)))?;
            }
            if n < part.len() {
                return Ok(());
            }
        }
    }

    /// Without this a service waits for us to come back.
    pub fn finish(mut self) {
        let key = text(&self.key);
        let stream = Value::Number(self.stream.into());
        let _ = self.command("FCUnpublish", 6, &[Value::Null, key]);
        let _ = self.command("deleteStream", 7, &[Value::Null, stream]);
        if let Wire::Tls(tls) = &mut self.wire {
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
        let _ = self.wire.socket().shutdown(Shutdown::Write);
    }
}

fn refused(values: &[Value]) -> Error {
    let told = values.iter().rev().find(|v| matches!(v, Value::Object(_)));
    let field = |name| told.and_then(|v| v.field(name)).filter(|t| !t.is_empty());
    let why = field("description").or(field("code")).unwrap_or_default();
    let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
    match why.is_empty() {
        true => network("the server refused the stream"),
        false => network(format!("the server refused the stream: {why}")),
    }
}

/// An error as text. A server may repeat the key in its answer.
pub(crate) fn without(error: &Error, key: &str) -> String {
    let mut text = match error {
        Error::Network(why) | Error::Backend(why) => why.clone(),
        other => other.to_string(),
    };
    let plain = key.split('?').next().unwrap_or(key);
    for secret in [key, plain] {
        if !secret.is_empty() {
            text = text.replace(secret, "…");
        }
    }
    text
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};
    use std::net::TcpListener;

    #[test]
    fn values_come_back() {
        let all = [
            text("onStatus"),
            Value::Number(4.0),
            Value::Null,
            Value::Object(vec![
                ("level".into(), text("error")),
                ("inside".into(), Value::Object(vec![])),
                ("on".into(), Value::Flag(true)),
            ]),
        ];
        let mut body = Vec::new();
        for value in &all {
            value.write(&mut body);
        }
        assert_eq!(Value::read_all(&body), all);
        // Cut anywhere it gives less, but never fails.
        for end in 0..body.len() {
            assert!(Value::read_all(&body[..end]).len() < all.len());
        }
        let deep = [vec![3, 0, 1, b'a'].repeat(5000), vec![5]].concat();
        assert!(Value::read_all(&deep).is_empty());
    }

    #[test]
    fn messages_are_put_together_from_any_pieces() {
        let long: Vec<u8> = (0..10_000u32).map(|n| n as u8).collect();
        let mut wire = Vec::new();
        chunks(&mut wire, 2, kind::CHUNK_SIZE, 0, 0, &4096u32.to_be_bytes());
        chunks(&mut wire, 6, kind::VIDEO, 1, 5, &long);
        // Past the time that fits in the short header.
        chunks(&mut wire, 4, kind::AUDIO, 1, 0x0100_0000, &long[..5000]);
        for step in [1, 7, 4096, wire.len()] {
            let mut inbox = Inbox::new();
            let mut got = Vec::new();
            for part in wire.chunks(step) {
                inbox.raw.extend(part);
                while let Some(m) = inbox.next().unwrap() {
                    got.push((m.kind, m.body));
                }
            }
            assert_eq!(got.len(), 2, "{step}");
            assert!(got[0] == (kind::VIDEO, long.clone()));
            assert!(got[1] == (kind::AUDIO, long[..5000].to_vec()));
        }
        let mut inbox = Inbox::new();
        inbox.raw = vec![3, 0, 0, 0, 0xFF, 0xFF, 0xFF, 20, 0, 0, 0, 0];
        assert!(inbox.next().is_err(), "too long");
    }

    #[test]
    fn a_key_is_never_told() {
        let key = "live_123?bandwidthtest=true";
        let e = network("Stream live_123 (live_123?bandwidthtest=true) bad");
        assert_eq!(without(&e, key), "Stream … (…) bad");
        assert_eq!(without(&network("fine"), ""), "fine");
    }

    pub type Handle = std::thread::JoinHandle<Vec<(u8, Vec<u8>)>>;

    /// A server that agrees to everything and gives what it got. It may refuse the stream, or
    /// be stuck after its start.
    pub fn server(tls: Option<Arc<ServerConfig>>, refuse: bool, stuck: bool) -> (u16, Handle) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(PATIENCE)).unwrap();
            match tls {
                Some(config) => {
                    let tls = ServerConnection::new(config).unwrap();
                    talk(StreamOwned::new(tls, socket), refuse, stuck)
                }
                None => talk(socket, refuse, stuck),
            }
        });
        (port, thread)
    }

    fn talk(mut wire: impl Read + Write, refuse: bool, stuck: bool) -> Vec<(u8, Vec<u8>)> {
        let mut hello = vec![0; 1 + HELLO];
        if wire.read_exact(&mut hello).is_err() {
            return Vec::new();
        }
        wire.write_all(&[&hello[..], &hello[1..]].concat()).unwrap();
        wire.flush().unwrap();
        let mut back = vec![0; HELLO];
        wire.read_exact(&mut back).unwrap();
        assert!(back == hello[1..]);
        let (mut inbox, mut got, mut part) = (Inbox::new(), Vec::new(), [0; 4096]);
        while let Ok(n @ 1..) = wire.read(&mut part) {
            inbox.raw.extend(&part[..n]);
            while let Some(m) = inbox.next().unwrap() {
                let values = match m.kind {
                    kind::COMMAND => Value::read_all(&m.body),
                    _ => Vec::new(),
                };
                let name = match values.first() {
                    Some(Value::Text(name)) => name.as_str(),
                    _ => "",
                };
                let reply = match name {
                    "connect" | "createStream" => vec![
                        text("_result"),
                        values[1].clone(),
                        Value::Null,
                        Value::Number(1.0),
                    ],
                    "releaseStream" => vec![text("_error"), values[1].clone()],
                    "publish" => {
                        let Value::Text(key) = &values[3] else {
                            panic!("no key")
                        };
                        let (level, code) = match refuse {
                            true => ("error", "NetStream.Publish.BadName"),
                            false => ("status", "NetStream.Publish.Start"),
                        };
                        let told = vec![
                            ("level".into(), text(level)),
                            ("code".into(), text(code)),
                            ("description".into(), Value::Text(format!("{key} it is"))),
                        ];
                        let zero = Value::Number(0.0);
                        vec![text("onStatus"), zero, Value::Null, Value::Object(told)]
                    }
                    _ => Vec::new(),
                };
                if !reply.is_empty() {
                    let (mut body, mut out) = (Vec::new(), Vec::new());
                    reply.iter().for_each(|v| v.write(&mut body));
                    chunks(&mut out, 2, kind::CHUNK_SIZE, 0, 0, &4096u32.to_be_bytes());
                    chunks(&mut out, 2, kind::USER_CONTROL, 0, 0, &[0, 6, 1, 2, 3, 4]);
                    chunks(&mut out, 3, kind::COMMAND, 0, 0, &body);
                    wire.write_all(&out).unwrap();
                    wire.flush().unwrap();
                }
                if stuck && name == "publish" {
                    std::thread::sleep(Duration::from_secs(20));
                }
                got.push((m.kind, m.body));
            }
        }
        got
    }

    fn address(scheme: &str, port: u16) -> LiveAddress {
        LiveAddress::parse(&format!("{scheme}://localhost:{port}/live")).unwrap()
    }

    #[test]
    fn a_stream_goes_to_a_server() {
        let (port, server) = server(None, false, false);
        let picture: Vec<u8> = (0..200_000u32).map(|n| (n / 7) as u8).collect();
        let mut to = Publisher::connect(&address("rtmp", port), "a-key", &trust()).unwrap();
        to.video(0, &picture).unwrap();
        to.audio(21, &[0xAF, 1, 2]).unwrap();
        to.listen().unwrap();
        to.finish();
        let got = server.join().unwrap();
        assert!(got.contains(&(kind::VIDEO, picture)));
        assert!(got.contains(&(kind::AUDIO, vec![0xAF, 1, 2])));
        let pongs = got.iter().filter(|m| m.0 == kind::USER_CONTROL);
        assert!(pongs.clone().all(|m| m.1 == [0, 7, 1, 2, 3, 4]) && pongs.count() > 2);
        let last = Value::read_all(&got.last().unwrap().1);
        assert_eq!(last[0], text("deleteStream"));
    }

    #[test]
    fn a_refusal_does_not_repeat_the_key() {
        let (port, _server) = server(None, true, false);
        let to = Publisher::connect(&address("rtmp", port), "a-key", &trust());
        let why = to.err().unwrap().to_string();
        assert!(why.contains("refused the stream: … it is"), "{why}");
    }

    #[test]
    fn a_safe_connection_needs_a_certificate_that_is_trusted() {
        let own = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let provider = Arc::new(ring::default_provider());
        let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.cert.der().clone()], key.into())
            .unwrap();
        let config = Arc::new(config);
        let (port, thread) = server(Some(Arc::clone(&config)), false, false);
        let why = Publisher::connect(&address("rtmps", port), "a-key", &trust());
        let why = why.err().unwrap().to_string();
        assert!(why.contains("not safe"), "{why}");
        assert!(thread.join().unwrap().is_empty(), "nothing was sent");

        let mut roots = RootCertStore::empty();
        roots.add(own.cert.der().clone()).unwrap();
        let (port, thread) = server(Some(config), false, false);
        let to = Publisher::connect(&address("rtmps", port), "a-key", &trust_in(roots));
        let mut to = to.unwrap();
        to.listen().unwrap();
        to.video(0, &[7; 100_000]).unwrap();
        to.listen().unwrap();
        to.finish();
        let got = thread.join().unwrap();
        assert!(got.contains(&(kind::VIDEO, vec![7; 100_000])));
    }

    #[test]
    fn a_server_that_is_not_there_is_told_shortly() {
        let port = {
            let gone = TcpListener::bind("127.0.0.1:0").unwrap();
            gone.local_addr().unwrap().port()
        };
        let to = Publisher::connect(&address("rtmp", port), "a-key", &trust());
        let why = to.err().unwrap().to_string();
        assert!(why.contains("refused") || why.contains("answer"), "{why}");
    }
}
