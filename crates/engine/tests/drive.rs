//! The upload worker, the SQLite queue and the Google Drive provider against a small
//! stand-in for the Drive server that can lose its answers and its network.
use medalcraft_capture::library::FsClipLibrary;
use medalcraft_cloud::{
    credentials::{CredentialStore, MemoryCredentialStore},
    google_drive::{GoogleDriveConfig, GoogleDriveUploader, TOKEN_KEY},
    queue::SqliteUploadQueue,
};
use medalcraft_core::{
    library::{ClipLibrary, ClipMetadata, ClipRecord},
    media::{Clip, TrackId},
};
use medalcraft_engine::uploads::{UploadManager, UploadPhase, UploadSink, UploadStatus};
use serde_json::json;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::watch};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::any};

const CHUNK: u64 = 256 * 1024;
const SIZE: u64 = 4 * CHUNK + 77;

#[derive(Default)]
struct Session {
    job: String,
    total: u64,
    data: Vec<u8>,
}

#[derive(Default)]
struct Drive {
    base: String,
    started: usize,
    sessions: HashMap<String, Session>,
    /// Job id and content of every finished file; `file-<index>` is its id.
    files: Vec<(String, Vec<u8>)>,
    /// First byte of every received chunk.
    offsets: Vec<u64>,
    shared: Vec<String>,
    /// Store the finished file, then fail and forget the session.
    lose_last_answer: bool,
    throttle: Option<&'static str>,
}

struct Server(Arc<Mutex<Drive>>);

impl Respond for Server {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut d = self.0.lock().unwrap();
        let (path, method) = (request.url.path().to_owned(), request.method.as_str());
        let answer = |code: u16, body| ResponseTemplate::new(code).set_body_json(body);
        let range = request
            .headers
            .get("content-range")
            .map(|v| v.to_str().unwrap().trim_start_matches("bytes ").to_owned());
        match (method, path.as_str()) {
            ("GET", "/drive/v3/files") => {
                let query = request.url.query_pairs().find(|(k, _)| k == "q").unwrap().1;
                let files: Vec<_> = if query.contains("appProperties") {
                    d.files
                        .iter()
                        .enumerate()
                        .filter(|(_, (job, _))| query.contains(&format!("value='{job}'")))
                        .map(|(i, (_, data))| {
                            json!({ "id": format!("file-{i}"), "size": data.len().to_string() })
                        })
                        .collect()
                } else {
                    vec![json!({ "id": "folder" })]
                };
                answer(200, json!({ "files": files }))
            }
            ("POST", "/upload/drive/v3/files") => {
                let body: serde_json::Value = request.body_json().unwrap();
                let total = request.headers["x-upload-content-length"].to_str().unwrap();
                d.started += 1;
                let id = format!("/session/{}", d.started);
                let session = Session {
                    job: body["appProperties"]["medalcraftJob"]
                        .as_str()
                        .unwrap()
                        .into(),
                    total: total.parse().unwrap(),
                    data: Vec::new(),
                };
                let location = format!("{}{id}", d.base);
                d.sessions.insert(id, session);
                ResponseTemplate::new(200).insert_header("location", location)
            }
            ("PUT", _) => {
                let range = range.unwrap();
                if !d.sessions.contains_key(&path) {
                    return ResponseTemplate::new(404);
                }
                if !range.starts_with('*') {
                    let offset = range.split('-').next().unwrap().parse().unwrap();
                    d.offsets.push(offset);
                    if let Some(wait) = d.throttle {
                        return ResponseTemplate::new(429).insert_header("retry-after", wait);
                    }
                    let session = d.sessions.get_mut(&path).unwrap();
                    assert_eq!(session.data.len() as u64, offset);
                    session.data.extend_from_slice(&request.body);
                }
                let session = &d.sessions[&path];
                let stored = session.data.len();
                if stored as u64 == session.total {
                    let session = d.sessions.remove(&path).unwrap();
                    d.files.push((session.job, session.data));
                    if d.lose_last_answer {
                        return ResponseTemplate::new(503);
                    }
                    let id = format!("file-{}", d.files.len() - 1);
                    return answer(200, json!({ "id": id }));
                }
                let more = ResponseTemplate::new(308).set_delay(Duration::from_millis(100));
                if stored == 0 {
                    more
                } else {
                    more.insert_header("range", format!("bytes=0-{}", stored - 1))
                }
            }
            ("POST", p) if p.ends_with("/permissions") => {
                let body: serde_json::Value = request.body_json().unwrap();
                assert_eq!(body, json!({ "role": "reader", "type": "anyone" }));
                d.shared.push(p.to_owned());
                answer(200, json!({ "id": "anyone" }))
            }
            ("GET", _) => answer(200, json!({ "webViewLink": "https://drive.example/file" })),
            _ => ResponseTemplate::new(400),
        }
    }
}

/// TCP relay in front of the server: closing it cuts every connection.
async fn relay(target: std::net::SocketAddr) -> (String, watch::Sender<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (open, state) = watch::channel(true);
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let mut state = state.clone();
            tokio::spawn(async move {
                if !*state.borrow_and_update() {
                    return;
                }
                let mut server = tokio::net::TcpStream::connect(target).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                    _ = state.changed() => {}
                }
            });
        }
    });
    (base, open)
}

struct World {
    dir: tempfile::TempDir,
    drive: Arc<Mutex<Drive>>,
    network: watch::Sender<bool>,
    base: String,
    store: Arc<MemoryCredentialStore>,
    library: Arc<FsClipLibrary>,
    clip: ClipRecord,
    _server: MockServer,
}

impl World {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let (base, network) = relay(*server.address()).await;
        let drive = Arc::new(Mutex::new(Drive {
            base: base.clone(),
            ..Drive::default()
        }));
        Mock::given(any())
            .respond_with(Server(Arc::clone(&drive)))
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let tokens = json!({
            "access_token": "a", "refresh_token": "r", "expires_at_unix": 99_999_999_999u64
        });
        store.set(TOKEN_KEY, &tokens.to_string()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let library = Arc::new(FsClipLibrary::new(dir.path().join("clips"), None).unwrap());
        let meta = ClipMetadata::default();
        let path = library.allocate(&meta).unwrap();
        std::fs::write(&path, content()).unwrap();
        let clip = Clip {
            path,
            duration: Duration::from_secs(3),
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        };
        let clip = library.add(&clip, meta).await.unwrap();
        Self {
            dir,
            drive,
            network,
            base,
            store,
            library,
            clip,
            _server: server,
        }
    }

    /// What starting the application does: everything but the disk is new.
    async fn start(&self) -> Arc<UploadManager> {
        let mut config = GoogleDriveConfig::new("client", "MedalCraft");
        config.api_base = self.base.clone();
        config.upload_base = self.base.clone();
        config.token_url = format!("{}/token", self.base);
        let store = Arc::clone(&self.store);
        let uploader = GoogleDriveUploader::new(config, store).unwrap();
        let queue = SqliteUploadQueue::open(&Path::new(self.dir.path()).join("q.sqlite")).unwrap();
        let library = Arc::clone(&self.library);
        UploadManager::start(Arc::new(uploader), Arc::new(queue), library, CHUNK).await
    }

    /// The complete clip is on Drive exactly once and nobody else can see it.
    fn assert_one_private_file(&self) {
        let d = self.drive.lock().unwrap();
        assert_eq!(d.files.len(), 1);
        assert!(d.files[0].1 == content());
        assert!(d.shared.is_empty());
    }
}

fn content() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

async fn wait_for(m: &UploadManager, what: &str, f: impl Fn(&UploadStatus) -> bool) {
    let found = async {
        while !m.state().uploads.first().is_some_and(&f) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(40), found)
        .await
        .is_err()
    {
        panic!("{what}: {:?}", m.state());
    }
}

fn done(u: &UploadStatus) -> bool {
    matches!(u.phase, UploadPhase::Done { .. })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_resumes_the_same_file_and_sharing_needs_a_command() {
    let world = World::new().await;
    let first = world.start().await;
    first.upload(world.clip.clone()).await.unwrap();
    wait_for(&first, "started", |u| u.confirmed_bytes >= CHUNK).await;
    first.shutdown().await;
    drop(first);
    let sent = world.drive.lock().unwrap().offsets.len();
    assert!(world.drive.lock().unwrap().files.is_empty() && sent < 5);

    let second = world.start().await;
    wait_for(&second, "finished", done).await;
    world.assert_one_private_file();
    {
        let d = world.drive.lock().unwrap();
        assert_eq!(d.started, 1, "the old session continues");
        assert_eq!(d.offsets, [0, 1, 2, 3, 4].map(|n| n * CHUNK));
    }
    let clip = world.library.list().await.unwrap().remove(0);
    let remote = clip.remote_id.unwrap();
    // One more start finds nothing to do.
    second.shutdown().await;
    let third = world.start().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    world.assert_one_private_file();
    let link = third.share(&remote).await.unwrap();
    assert_eq!(link, "https://drive.example/file");
    let shared = format!("/drive/v3/files/{remote}/permissions");
    assert_eq!(world.drive.lock().unwrap().shared, [shared]);
    third.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_final_answer_does_not_upload_twice() {
    let world = World::new().await;
    world.drive.lock().unwrap().lose_last_answer = true;
    let manager = world.start().await;
    manager.upload(world.clip.clone()).await.unwrap();
    wait_for(&manager, "finished", done).await;
    world.assert_one_private_file();
    assert_eq!(world.drive.lock().unwrap().started, 1);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_network_pauses_the_upload() {
    let world = World::new().await;
    let manager = world.start().await;
    manager.upload(world.clip.clone()).await.unwrap();
    wait_for(&manager, "started", |u| u.confirmed_bytes >= CHUNK).await;
    world.network.send(false).unwrap();
    wait_for(&manager, "waiting", |u| {
        matches!(u.phase, UploadPhase::Retrying { .. })
    })
    .await;
    assert!(world.drive.lock().unwrap().files.is_empty());
    world.network.send(true).unwrap();
    wait_for(&manager, "finished", done).await;
    world.assert_one_private_file();
    assert_eq!(world.drive.lock().unwrap().started, 1);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retry_after_is_respected_and_cancelling_leaves_no_file() {
    let world = World::new().await;
    world.drive.lock().unwrap().throttle = Some("90");
    let manager = world.start().await;
    manager.upload(world.clip.clone()).await.unwrap();
    wait_for(
        &manager,
        "waiting",
        |u| matches!(u.phase, UploadPhase::Retrying { in_seconds } if in_seconds >= 85),
    )
    .await;
    assert_eq!(world.drive.lock().unwrap().offsets, [0], "asked only once");
    manager.cancel(&world.clip.id).await.unwrap();
    world.drive.lock().unwrap().throttle = None;
    manager.shutdown().await;
    let again = world.start().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(again.state().uploads[0].phase, UploadPhase::Cancelled);
    assert!(world.drive.lock().unwrap().files.is_empty());
    again.shutdown().await;
}
