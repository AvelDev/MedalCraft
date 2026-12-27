//! The small server to which Counter-Strike 2 and Dota 2 post. It answers only requests that a
//! game with our file could send: every program and every web page on this computer can knock.
use crate::{Reporter, files::Door, valve};
use medalcraft_core::events::EventGame;
use serde_json::Value;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

/// The first line and the headers, and what comes after them.
const HEAD: u64 = 8 << 10;
const BODY: usize = 512 << 10;
/// Two games with a connection or two each.
const GUESTS: usize = 8;
/// A little longer than between two posts of a game in which nothing happens.
const IDLE: Duration = Duration::from_secs(40);
const SLOW: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_secs(10);

/// One game with what it said before.
struct Listened {
    to: Reporter,
    tracker: Tracker,
}

enum Tracker {
    Cs2(valve::Cs2),
    Dota2(valve::Dota2),
}

struct Room {
    door: Door,
    games: Mutex<Vec<Listened>>,
}

pub(crate) async fn serve(door: Door, games: Vec<Reporter>) {
    let port = door.port;
    let games = games.into_iter().map(|to| Listened {
        tracker: match to.game {
            EventGame::Dota2 => Tracker::Dota2(valve::Dota2::new()),
            _ => Tracker::Cs2(valve::Cs2::new()),
        },
        to,
    });
    let room = Arc::new(Room {
        door,
        games: Mutex::new(games.collect()),
    });
    let listener = loop {
        match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => break listener,
            Err(e) => {
                tracing::warn!(kind = %e.kind(), "nobody can listen to the games yet");
                tokio::time::sleep(AGAIN).await;
            }
        }
    };
    // With this task they end too.
    let mut guests = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = guests.join_next() => {}
            guest = listener.accept(), if guests.len() < GUESTS => match guest {
                Ok((stream, _)) => {
                    guests.spawn(talk(stream, Arc::clone(&room)));
                }
                // Not again at once.
                Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
            },
        }
    }
}

/// Request after request, until something is wrong with one.
async fn talk(stream: TcpStream, room: Arc<Room>) {
    let mut stream = BufReader::new(stream);
    loop {
        let answer = match timeout(IDLE, read(&mut stream, room.door.port)).await {
            Ok(Some(Ok((path, body)))) => take(&room, &path, &body),
            Ok(Some(Err(status))) => status,
            Ok(None) | Err(_) => return,
        };
        let ends = answer != OK;
        let connection = if ends { "close" } else { "keep-alive" };
        let text =
            format!("HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: {connection}\r\n\r\n");
        let sent = timeout(SLOW, stream.get_mut().write_all(text.as_bytes())).await;
        if ends || !matches!(sent, Ok(Ok(()))) {
            return;
        }
    }
}

type Status = &'static str;
const OK: Status = "200 OK";
const FORBIDDEN: Status = "403 Forbidden";

/// The path and the body. `None`: the other side has gone.
async fn read(
    stream: &mut BufReader<TcpStream>,
    port: u16,
) -> Option<Result<(String, Vec<u8>), Status>> {
    let mut head = (&mut *stream).take(HEAD);
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        head.read_until(b'\n', &mut line).await.ok()?;
        if line.pop() != Some(b'\n') {
            // Too long, or the end.
            return (head.limit() == 0).then_some(Err("431 Request Header Fields Too Large"));
        }
        let text = String::from_utf8_lossy(&line).trim_end().to_owned();
        if text.is_empty() {
            break;
        }
        lines.push(text);
    }
    let (path, length) = match check(&lines, port) {
        Ok(good) => good,
        Err(status) => return Some(Err(status)),
    };
    let mut body = vec![0; length];
    match timeout(SLOW, stream.read_exact(&mut body)).await {
        Ok(read) => read.ok()?,
        Err(_) => return Some(Err("408 Request Timeout")),
    };
    Some(Ok((path, body)))
}

/// The path and the length of the body.
fn check(lines: &[String], port: u16) -> Result<(String, usize), Status> {
    let (first, headers) = lines.split_first().ok_or("400 Bad Request")?;
    let mut words = first.split(' ');
    if words.next() != Some("POST") {
        return Err("405 Method Not Allowed");
    }
    let path = words.next().unwrap_or_default().to_owned();
    let (mut length, mut host) = (None, None);
    for header in headers {
        let (name, value) = header.split_once(':').ok_or("400 Bad Request")?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            // Only browsers send it, for a page that has no business here.
            "origin" | "referer" => return Err(FORBIDDEN),
            // A name of a foreign server could lead here too.
            "host" => {
                if host.replace(value.to_ascii_lowercase()).is_some() {
                    return Err(FORBIDDEN);
                }
            }
            "content-length" => {
                let new = value.parse::<usize>().map_err(|_| "400 Bad Request")?;
                if length.replace(new).is_some() {
                    return Err("400 Bad Request");
                }
            }
            "transfer-encoding" => return Err("411 Length Required"),
            _ => {}
        }
    }
    let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|h| ours.contains(&h)) {
        return Err(FORBIDDEN);
    }
    match length.ok_or("411 Length Required")? {
        length if length > BODY => Err("413 Content Too Large"),
        length => Ok((path, length)),
    }
}

/// Takes the same time for every wrong token.
fn same(a: &str, b: &str) -> bool {
    let differs = a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b));
    a.len() == b.len() && differs == 0
}

fn take(room: &Room, path: &str, body: &[u8]) -> Status {
    let Ok(state) = serde_json::from_slice::<Value>(body) else {
        return "400 Bad Request";
    };
    let token = state["auth"]["token"].as_str().unwrap_or_default();
    if !same(token, &room.door.token) {
        return FORBIDDEN;
    }
    let mut games = room.games.lock().unwrap_or_else(PoisonError::into_inner);
    for Listened { to, tracker } in games.iter_mut() {
        let told = match tracker {
            Tracker::Cs2(cs2) if path == "/cs2" => cs2.told(&state),
            Tracker::Dota2(dota) if path == "/dota2" => dota.told(&state),
            _ => continue,
        };
        to.heard();
        to.tell(told);
    }
    OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::events::GameNews;
    use tokio::sync::mpsc;

    fn door() -> Door {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        Door {
            port: free.local_addr().unwrap().port(),
            token: "right".into(),
        }
    }

    /// The status of the answer.
    async fn ask(port: u16, request: &str) -> String {
        let mut stream = loop {
            match TcpStream::connect(("127.0.0.1", port)).await {
                Ok(s) => break s,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        };
        let _ = stream.write_all(request.as_bytes()).await;
        let mut answer = vec![0; 200];
        let n = stream.read(&mut answer).await.unwrap_or(0);
        let answer = String::from_utf8_lossy(&answer[..n]).into_owned();
        answer.split(' ').nth(1).unwrap_or_default().to_owned()
    }

    #[tokio::test]
    async fn only_a_game_with_our_file_is_let_in() {
        let door = door();
        let port = door.port;
        let (tx, mut news) = mpsc::channel(8);
        let task = tokio::spawn(serve(door, vec![Reporter::new(&tx, EventGame::Cs2)]));
        let body = |token: &str| format!("{{\"auth\":{{\"token\":\"{token}\"}}}}");
        let request = |headers: &str, body: &str| {
            let length = body.len();
            format!("POST /cs2 HTTP/1.1\r\n{headers}Content-Length: {length}\r\n\r\n{body}")
        };
        let host = format!("Host: 127.0.0.1:{port}\r\n");
        let good = body("right");
        let with = |header: &str| request(&format!("{host}{header}\r\n"), &good);
        let bare = |header: &str| format!("POST /cs2 HTTP/1.1\r\n{host}{header}\r\n");
        let refused = [
            (request(&host, &body("wrong")), "403"),
            (request(&host, &body("righ")), "403"),
            (request(&host, "{}"), "403"),
            (request(&host, "no json"), "400"),
            (request("", &good), "403"),
            (request("Host: example.com\r\n", &good), "403"),
            (request("Host: 127.0.0.1:1\r\n", &good), "403"),
            (request(&format!("{host}{host}"), &good), "403"),
            (with("Origin: https://a.example"), "403"),
            (with("Origin: null"), "403"),
            (request(&host, &good).replace("POST", "GET"), "405"),
            (request(&host, &good).replace("POST", "OPTIONS"), "405"),
            (bare("Content-Length: 600000\r\n"), "413"),
            (bare(""), "411"),
            (bare("Transfer-Encoding: chunked\r\n"), "411"),
        ];
        for (request, status) in refused {
            assert_eq!(ask(port, &request).await, status, "{request:.150}");
        }
        // The system may cut the answer off together with what was not read.
        let long = ask(port, &with(&format!("X: {}", "x".repeat(9000)))).await;
        assert!(["431", ""].contains(&long.as_str()), "{long}");
        assert!(news.try_recv().is_err(), "a refused request says nothing");
        assert_eq!(ask(port, &request(&host, &good)).await, "200");
        assert!(matches!(news.recv().await, Some(GameNews::Link(..))));

        // Two posts on one connection.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        for _ in 0..2 {
            let post = request(&host, &good);
            stream.write_all(post.as_bytes()).await.unwrap();
            let mut answer = [0; 200];
            let n = stream.read(&mut answer).await.unwrap();
            assert!(answer[..n].starts_with(b"HTTP/1.1 200 OK"));
        }
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }

    #[tokio::test]
    async fn a_full_queue_does_not_stop_the_game() {
        let door = door();
        let port = door.port;
        let (tx, news) = mpsc::channel(1);
        let task = tokio::spawn(serve(door, vec![Reporter::new(&tx, EventGame::Cs2)]));
        for kills in 0..5 {
            let body = valve::tests::cs2(kills, kills, 100).to_string();
            let body = body.replace("TOKEN", "right");
            let length = body.len();
            let post = format!(
                "POST /cs2 HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: {length}\r\n\r\n{body}"
            );
            assert_eq!(ask(port, &post).await, "200");
        }
        assert_eq!(news.len(), 1);
        task.abort();
    }
}
