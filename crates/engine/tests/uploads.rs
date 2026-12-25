//! Upload worker against a scripted provider and the real SQLite queue.
use async_trait::async_trait;
use medalcraft_capture::library::FsClipLibrary;
use medalcraft_cloud::queue::SqliteUploadQueue;
use medalcraft_core::{
    Error, Result,
    cloud::*,
    library::{ClipLibrary, ClipMetadata},
    media::{Clip, TrackId},
};
use medalcraft_engine::uploads::{UploadManager, UploadPhase, UploadSink};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const CHUNK: u64 = 256 * 1024;

#[derive(Default)]
struct Script {
    /// Offsets of every chunk PUT, in order.
    chunks: Vec<u64>,
    sessions_started: u32,
    fail_next_chunk: bool,
    always_busy: bool,
    /// The session disappears while a chunk is being sent.
    drop_session: bool,
    signed_out: bool,
    /// Provider-side confirmed bytes per session id.
    stored: std::collections::HashMap<String, u64>,
    expired: Vec<String>,
}

struct FakeProvider(Arc<Mutex<Script>>);

#[async_trait]
impl CloudUploader for FakeProvider {
    fn provider_id(&self) -> &'static str {
        "fake"
    }
    async fn authenticate(&self, _: CancellationToken) -> Result<CredentialRef> {
        Ok(CredentialRef("fake".into()))
    }
    async fn restore(&self) -> Result<Option<CredentialRef>> {
        let signed_out = self.0.lock().unwrap().signed_out;
        Ok((!signed_out).then(|| CredentialRef("fake".into())))
    }
    async fn begin_upload(&self, _: &CredentialRef, _: &UploadJob) -> Result<UploadSession> {
        let mut s = self.0.lock().unwrap();
        s.sessions_started += 1;
        let id = format!("s{}", s.sessions_started);
        s.stored.insert(id.clone(), 0);
        Ok(UploadSession {
            id,
            confirmed_offset: 0,
        })
    }
    async fn upload_chunk(
        &self,
        session: &UploadSession,
        chunk: UploadChunk,
        progress: ProgressCallback,
        _: CancellationToken,
    ) -> Result<ChunkOutcome> {
        let mut s = self.0.lock().unwrap();
        s.chunks.push(chunk.offset);
        if s.always_busy {
            return Err(Error::Http(503, "backend busy".into()));
        }
        if s.drop_session {
            return Err(Error::Http(404, "session gone".into()));
        }
        if s.fail_next_chunk {
            s.fail_next_chunk = false;
            return Err(Error::Http(503, "backend busy".into()));
        }
        let end = chunk.offset + chunk.bytes.len() as u64;
        s.stored.insert(session.id.clone(), end);
        progress(UploadProgress {
            job_id: session.id.clone(),
            confirmed_bytes: end,
            total_bytes: chunk.total_size,
        });
        Ok(if end == chunk.total_size {
            ChunkOutcome::Complete {
                remote_id: format!("remote-{}", session.id),
            }
        } else {
            ChunkOutcome::Incomplete { next_offset: end }
        })
    }
    async fn query_status(&self, session: &UploadSession, _: u64) -> Result<ChunkOutcome> {
        let s = self.0.lock().unwrap();
        if s.expired.contains(&session.id) {
            return Err(Error::Http(404, "expired".into()));
        }
        Ok(ChunkOutcome::Incomplete {
            next_offset: s.stored.get(&session.id).copied().unwrap_or(0),
        })
    }
    async fn discard_session(&self, _: &UploadSession) -> Result<()> {
        Ok(())
    }
    async fn revoke(&self, _: &CredentialRef) -> Result<()> {
        Ok(())
    }
}

async fn clip(lib: &FsClipLibrary, size: usize) -> medalcraft_core::library::ClipRecord {
    let meta = ClipMetadata {
        game: Some("Game".into()),
        created_unix_ms: 1,
        ..ClipMetadata::default()
    };
    let path = lib.allocate(&meta).unwrap();
    std::fs::write(&path, vec![5u8; size]).unwrap();
    lib.add(
        &Clip {
            path,
            duration: Duration::from_secs(3),
            tracks: vec![TrackId::VIDEO],
            ..Clip::default()
        },
        meta,
    )
    .await
    .unwrap()
}

async fn wait_done(manager: &UploadManager) -> String {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(UploadPhase::Done { remote_id }) =
                manager.state().uploads.first().map(|u| u.phase.clone())
            {
                return remote_id;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("upload finished")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_in_aligned_chunks_and_recovers_from_transient_errors() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(FsClipLibrary::new(dir.path(), None).unwrap());
    let record = clip(&lib, (3 * CHUNK + 100) as usize).await;
    let script = Arc::new(Mutex::new(Script {
        fail_next_chunk: true,
        ..Script::default()
    }));
    let queue = Arc::new(SqliteUploadQueue::in_memory().unwrap());
    let manager = UploadManager::start(
        Arc::new(FakeProvider(Arc::clone(&script))),
        queue.clone(),
        lib.clone(),
        CHUNK,
    )
    .await;
    assert!(manager.state().signed_in);
    manager.upload(record.clone()).await.unwrap();
    let remote = wait_done(&manager).await;
    assert_eq!(remote, "remote-s1");
    {
        let s = script.lock().unwrap();
        // First PUT failed with 503; status query said 0 bytes, so offset 0 was re-sent.
        assert_eq!(s.chunks, vec![0, 0, CHUNK, 2 * CHUNK, 3 * CHUNK]);
        assert_eq!(s.sessions_started, 1);
    }
    let listed = lib.list().await.unwrap();
    assert_eq!(listed[0].remote_id.as_deref(), Some("remote-s1"));
    let jobs = queue.list().await.unwrap();
    assert_eq!(jobs[0].state, JobState::Completed("remote-s1".into()));
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resumes_a_crashed_session_and_restarts_an_expired_one() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(FsClipLibrary::new(dir.path(), None).unwrap());
    let record = clip(&lib, (2 * CHUNK + 10) as usize).await;
    let queue = Arc::new(SqliteUploadQueue::in_memory().unwrap());
    // Simulate a previous run that uploaded one chunk and crashed (lease long expired).
    let job = UploadJob {
        id: "j1".into(),
        clip_id: record.id.clone(),
        title: record.title.clone(),
        path: record.path.clone(),
        size: record.size_bytes,
        provider: "fake".into(),
        mime_type: "video/mp4".into(),
    };
    queue.enqueue(job).await.unwrap();
    queue.claim_next("crashed", 1).await.unwrap().unwrap();
    let old = UploadSession {
        id: "old".into(),
        confirmed_offset: CHUNK,
    };
    queue
        .checkpoint("j1", &old, JobState::Uploading)
        .await
        .unwrap();
    let script = Arc::new(Mutex::new(Script::default()));
    script.lock().unwrap().stored.insert("old".into(), CHUNK);

    let manager = UploadManager::start(
        Arc::new(FakeProvider(Arc::clone(&script))),
        queue.clone(),
        lib.clone(),
        CHUNK,
    )
    .await;
    // Lease of the crashed worker is in the past, so the job is reclaimed on start.
    let remote = wait_done(&manager).await;
    assert_eq!(remote, "remote-old");
    assert_eq!(
        script.lock().unwrap().chunks,
        vec![CHUNK, 2 * CHUNK],
        "resumed after chunk 1"
    );
    manager.shutdown().await;

    // Expired session (404) starts over with a new session.
    let record = clip(&lib, (CHUNK + 1) as usize).await;
    let queue = Arc::new(SqliteUploadQueue::in_memory().unwrap());
    queue
        .enqueue(UploadJob {
            id: "j2".into(),
            clip_id: record.id.clone(),
            title: record.title.clone(),
            path: record.path.clone(),
            size: record.size_bytes,
            provider: "fake".into(),
            mime_type: "video/mp4".into(),
        })
        .await
        .unwrap();
    queue.claim_next("crashed", 1).await.unwrap().unwrap();
    queue
        .checkpoint(
            "j2",
            &UploadSession {
                id: "gone".into(),
                confirmed_offset: 0,
            },
            JobState::Uploading,
        )
        .await
        .unwrap();
    let script = Arc::new(Mutex::new(Script {
        expired: vec!["gone".into()],
        ..Script::default()
    }));
    let manager = UploadManager::start(
        Arc::new(FakeProvider(Arc::clone(&script))),
        queue,
        lib,
        CHUNK,
    )
    .await;
    assert_eq!(wait_done(&manager).await, "remote-s1");
    assert_eq!(script.lock().unwrap().sessions_started, 1);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_file_fails_without_uploading() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(FsClipLibrary::new(dir.path(), None).unwrap());
    let record = clip(&lib, 1000).await;
    let queue = Arc::new(SqliteUploadQueue::in_memory().unwrap());
    queue
        .enqueue(UploadJob {
            id: "j".into(),
            clip_id: record.id.clone(),
            title: record.title.clone(),
            path: record.path.clone(),
            size: record.size_bytes,
            provider: "fake".into(),
            mime_type: "video/mp4".into(),
        })
        .await
        .unwrap();
    // The clip is modified after it was queued: it must not be uploaded.
    std::fs::write(&record.path, b"tampered").unwrap();
    let script = Arc::new(Mutex::new(Script::default()));
    let manager = UploadManager::start(
        Arc::new(FakeProvider(Arc::clone(&script))),
        queue.clone(),
        lib,
        CHUNK,
    )
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if matches!(
                manager.state().uploads.first().map(|u| &u.phase),
                Some(UploadPhase::Failed(_))
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("job failed");
    assert!(script.lock().unwrap().chunks.is_empty());
    assert!(matches!(
        queue.list().await.unwrap()[0].state,
        JobState::Failed(_)
    ));
    manager.shutdown().await;
}

async fn start_with(
    script: Script,
) -> (
    tempfile::TempDir,
    Arc<Mutex<Script>>,
    Arc<UploadManager>,
    medalcraft_core::library::ClipRecord,
) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(FsClipLibrary::new(dir.path(), None).unwrap());
    let record = clip(&lib, (CHUNK + 5) as usize).await;
    let script = Arc::new(Mutex::new(script));
    let queue = Arc::new(SqliteUploadQueue::in_memory().unwrap());
    let provider = Arc::new(FakeProvider(Arc::clone(&script)));
    let manager = UploadManager::start(provider, queue, lib, CHUNK).await;
    (dir, script, manager, record)
}

async fn wait_retrying(manager: &UploadManager) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(
            manager.state().uploads.first().map(|u| &u.phase),
            Some(UploadPhase::Retrying { .. })
        ) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("job waits for a retry");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistent_server_errors_back_off_instead_of_spinning() {
    let (_dir, script, manager, record) = start_with(Script {
        always_busy: true,
        ..Script::default()
    })
    .await;
    manager.upload(record).await.unwrap();
    wait_retrying(&manager).await;
    assert_eq!(script.lock().unwrap().chunks, vec![0, 0]);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_lost_mid_upload_is_retried_not_failed() {
    let (_dir, script, manager, record) = start_with(Script {
        drop_session: true,
        ..Script::default()
    })
    .await;
    manager.upload(record).await.unwrap();
    wait_retrying(&manager).await;
    assert_eq!(script.lock().unwrap().chunks, vec![0]);
    manager.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_clip_waits_for_sign_in() {
    let (_dir, script, manager, record) = start_with(Script {
        signed_out: true,
        ..Script::default()
    })
    .await;
    manager.upload(record).await.unwrap();
    assert!(!manager.state().signed_in);
    assert_eq!(manager.state().uploads[0].phase, UploadPhase::Queued);
    assert!(script.lock().unwrap().chunks.is_empty());
    manager.sign_in().await.unwrap();
    assert_eq!(wait_done(&manager).await, "remote-s1");
    manager.shutdown().await;
}

#[tokio::test]
async fn cancelled_upload_stops_and_stays_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(FsClipLibrary::new(dir.path(), None).unwrap());
    let record = clip(&lib, CHUNK as usize * 2).await;
    let script = Arc::new(Mutex::new(Script {
        always_busy: true,
        ..Script::default()
    }));
    let queue = Arc::new(SqliteUploadQueue::open(&dir.path().join("q.sqlite")).unwrap());
    let provider = Arc::new(FakeProvider(Arc::clone(&script)));
    let manager = UploadManager::start(provider, queue, lib, CHUNK).await;
    manager.upload(record.clone()).await.unwrap();
    manager.cancel(&record.id).await.unwrap();
    script.lock().unwrap().always_busy = false;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let state = manager.state();
    assert_eq!(state.uploads.len(), 1);
    assert_eq!(state.uploads[0].phase, UploadPhase::Cancelled);
    assert!(!state.uploads[0].is_active());
    manager.shutdown().await;
}
