//! Cloud upload port seen by the engine plus the provider-independent worker.
//! Providers implement `CloudUploader`; persistence implements `UploadQueue`.
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    cloud::{
        ChunkOutcome, CloudUploader, CredentialRef, JobState, ProgressCallback, UploadChunk,
        UploadJob, UploadQueue, UploadSession,
    },
    config::Settings,
    label,
    library::{ClipLibrary, ClipRecord},
};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadPhase {
    Queued,
    Uploading,
    Retrying { in_seconds: u64 },
    Done { remote_id: String },
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadStatus {
    pub job_id: String,
    pub clip_id: String,
    pub title: String,
    pub confirmed_bytes: u64,
    pub total_bytes: u64,
    pub phase: UploadPhase,
}

impl UploadStatus {
    /// Queued, running or waiting for a retry: the clip file must stay in place.
    pub fn is_active(&self) -> bool {
        matches!(
            self.phase,
            UploadPhase::Queued | UploadPhase::Uploading | UploadPhase::Retrying { .. }
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudState {
    pub available: bool,
    pub provider: String,
    pub signed_in: bool,
    pub signing_in: bool,
    pub uploads: Vec<UploadStatus>,
}

#[async_trait]
pub trait UploadSink: Send + Sync {
    /// Queue a clip; returns once the job is durable. Uploading waits for a sign-in.
    async fn upload(&self, clip: ClipRecord) -> Result<()>;
    /// Browser-based sign-in (PKCE); returns when finished, cancelled or timed out.
    async fn sign_in(&self) -> Result<()>;
    /// Revoke tokens and delete them from secure storage.
    async fn sign_out(&self) -> Result<()>;
    fn state(&self) -> CloudState;
    /// Drop every unfinished upload of a clip.
    async fn cancel(&self, _clip_id: &str) -> Result<()> {
        Err(Error::unsupported("cancelling uploads"))
    }
    /// Make an uploaded file viewable by anyone with the returned link.
    async fn share(&self, _remote_id: &str) -> Result<String> {
        Err(Error::unsupported("links from this provider"))
    }
    /// Stop the worker; an interrupted upload stays queued and resumes later.
    async fn shutdown(&self);
}

/// Opens the upload service for given settings; `None` when uploads are disabled.
/// The engine calls it at start and again whenever cloud settings change.
#[async_trait]
pub trait UploadSinkFactory: Send + Sync {
    async fn open(
        &self,
        settings: &Settings,
        library: Arc<dyn ClipLibrary>,
    ) -> Result<Option<Arc<dyn UploadSink>>>;
}

const LEASE: Duration = Duration::from_secs(120);
const LEASE_RENEWAL: Duration = Duration::from_secs(30);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// Consecutive chunk attempts without confirmed progress before backing off.
const MAX_STALLS: u32 = 2;
const MAX_ATTEMPTS: u32 = 8;
const IDLE_POLL: Duration = Duration::from_secs(15);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Exponential backoff with ±25 % jitter, capped at 10 minutes.
pub fn retry_delay(attempt: u32, jitter_seed: u64) -> Duration {
    let base = 5u64.saturating_mul(1 << attempt.min(7)).min(600);
    let spread = base / 4;
    let jitter = if spread == 0 {
        0
    } else {
        jitter_seed % (2 * spread + 1)
    };
    Duration::from_secs(base - spread + jitter)
}

pub struct UploadManager {
    uploader: Arc<dyn CloudUploader>,
    queue: Arc<dyn UploadQueue>,
    library: Arc<dyn ClipLibrary>,
    chunk_bytes: u64,
    credentials: Mutex<Option<CredentialRef>>,
    state: Arc<Mutex<CloudState>>,
    wake: Notify,
    cancel: CancellationToken,
    /// Running sign-in; a new one replaces it.
    sign_in: Mutex<CancellationToken>,
    /// Job in flight and the token that aborts it on the user's request.
    active: Mutex<Option<(String, CancellationToken)>>,
    worker: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl UploadManager {
    /// Create the manager, restore stored credentials and start the worker task.
    pub async fn start(
        uploader: Arc<dyn CloudUploader>,
        queue: Arc<dyn UploadQueue>,
        library: Arc<dyn ClipLibrary>,
        chunk_bytes: u64,
    ) -> Arc<Self> {
        let credentials = match uploader.restore().await {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(error = %e, "stored cloud credentials unavailable");
                None
            }
        };
        let manager = Arc::new(Self {
            state: Arc::new(Mutex::new(CloudState {
                available: true,
                provider: uploader.provider_id().to_owned(),
                signed_in: credentials.is_some(),
                ..CloudState::default()
            })),
            uploader,
            queue,
            library,
            chunk_bytes: chunk_bytes.max(256 * 1024),
            credentials: Mutex::new(credentials),
            wake: Notify::new(),
            cancel: CancellationToken::new(),
            sign_in: Mutex::new(CancellationToken::new()),
            active: Mutex::new(None),
            worker: Mutex::new(None),
        });
        manager.refresh_list().await;
        let worker = Arc::clone(&manager);
        let task = tokio::spawn(async move { worker.run().await });
        if let Ok(mut w) = manager.worker.lock() {
            *w = Some(task);
        }
        manager
    }

    fn update<F: FnOnce(&mut CloudState)>(&self, f: F) {
        if let Ok(mut s) = self.state.lock() {
            f(&mut s);
        }
    }

    fn set_job(&self, job: &UploadJob, confirmed: u64, phase: UploadPhase) {
        self.update(|s| {
            let status = UploadStatus {
                job_id: job.id.clone(),
                clip_id: job.clip_id.clone(),
                title: job.title.clone(),
                confirmed_bytes: confirmed,
                total_bytes: job.size,
                phase,
            };
            match s.uploads.iter_mut().find(|u| u.job_id == job.id) {
                Some(u) => *u = status,
                None => s.uploads.push(status),
            }
        });
    }

    async fn refresh_list(&self) {
        let Ok(records) = self.queue.list().await else {
            return;
        };
        let now = now_ms();
        let uploads = records
            .into_iter()
            .map(|r| UploadStatus {
                phase: match r.state {
                    JobState::Pending => UploadPhase::Queued,
                    JobState::Uploading => UploadPhase::Uploading,
                    JobState::RetryAt(t) => UploadPhase::Retrying {
                        in_seconds: t.saturating_sub(now) / 1000,
                    },
                    JobState::Completed(id) => UploadPhase::Done { remote_id: id },
                    JobState::Cancelled => UploadPhase::Cancelled,
                    JobState::Failed(e) => UploadPhase::Failed(e),
                },
                job_id: r.job.id,
                clip_id: r.job.clip_id,
                title: r.job.title,
                confirmed_bytes: r.confirmed_offset,
                total_bytes: r.job.size,
            })
            .collect();
        self.update(|s| s.uploads = uploads);
    }

    fn credentials(&self) -> Option<CredentialRef> {
        self.credentials.lock().ok().and_then(|c| c.clone())
    }

    async fn run(self: Arc<Self>) {
        let worker = format!("worker-{}", std::process::id());
        loop {
            if self.cancel.is_cancelled() {
                return;
            }
            let next = match self.credentials() {
                Some(_) => {
                    self.queue
                        .claim_next(&worker, now_ms() + LEASE.as_millis() as u64)
                        .await
                }
                None => Ok(None),
            };
            match next {
                Ok(Some(job)) => self.process(job, &worker).await,
                Ok(None) => {
                    tokio::select! {
                        _ = self.cancel.cancelled() => return,
                        _ = self.wake.notified() => {}
                        _ = tokio::time::sleep(IDLE_POLL) => {}
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "upload queue unavailable");
                    tokio::select! {
                        _ = self.cancel.cancelled() => return,
                        _ = tokio::time::sleep(IDLE_POLL) => {}
                    }
                }
            }
            self.refresh_list().await;
        }
    }

    /// Keep the lease while a slow chunk is in flight. Never finishes on its own.
    async fn hold_lease(&self, job: &str, worker: &str) {
        loop {
            tokio::time::sleep(LEASE_RENEWAL).await;
            let until = now_ms() + LEASE.as_millis() as u64;
            if let Err(e) = self.queue.renew_lease(job, worker, until).await {
                tracing::warn!(error = %e, "upload lease not renewed");
            }
        }
    }

    async fn process(&self, job: UploadJob, worker: &str) {
        let aborted = CancellationToken::new();
        if let Ok(mut a) = self.active.lock() {
            *a = Some((job.id.clone(), aborted.clone()));
        }
        tokio::select! {
            () = self.transfer(&job, worker) => {}
            () = aborted.cancelled() => {
                if let Ok(Some(session)) = self.queue.session(&job.id).await
                    && !session.id.is_empty()
                {
                    let _ = self.uploader.discard_session(&session).await;
                }
                tracing::info!(clip = %label::clip(&job.clip_id), "upload cancelled");
            }
        }
        if let Ok(mut a) = self.active.lock() {
            *a = None;
        }
    }

    async fn transfer(&self, job: &UploadJob, worker: &str) {
        let attempts = self
            .queue
            .list()
            .await
            .ok()
            .and_then(|l| {
                l.into_iter()
                    .find(|r| r.job.id == job.id)
                    .map(|r| r.attempts)
            })
            .unwrap_or(1);
        let previous = self.queue.session(&job.id).await.ok().flatten();
        let result = tokio::select! {
            r = self.upload(job, previous.clone(), attempts > 1) => r,
            () = self.hold_lease(&job.id, worker) => return,
        };
        match result {
            Ok((session, remote_id)) => {
                let _ = self
                    .queue
                    .checkpoint(&job.id, &session, JobState::Completed(remote_id.clone()))
                    .await;
                let _ = self.uploader.discard_session(&session).await;
                if let Err(e) = self.library.set_remote_id(&job.clip_id, &remote_id).await {
                    tracing::warn!(error = %e, "uploaded clip could not be marked");
                }
                self.set_job(job, job.size, UploadPhase::Done { remote_id });
                tracing::info!(clip = %label::clip(&job.clip_id), "upload completed");
            }
            Err((session, e)) => {
                // The provider dropped the session: forget it and start over.
                let expired = matches!(e, Error::Http(404 | 410, _)) && session.is_some();
                let session = if expired {
                    if let Some(s) = &session {
                        let _ = self.uploader.discard_session(s).await;
                    }
                    None
                } else {
                    session.or(previous)
                };
                let session = session.unwrap_or(UploadSession {
                    id: String::new(),
                    confirmed_offset: 0,
                });
                let state = if matches!(e, Error::Cancelled) {
                    JobState::Pending
                } else if (expired || e.is_transient())
                    && (attempts < MAX_ATTEMPTS
                        || matches!(e, Error::Network(_) | Error::RetryAfter(..)))
                {
                    // A lost network or a busy server is no reason to give up.
                    let mut delay = retry_delay(attempts, now_ms());
                    if let Error::RetryAfter(seconds, _) = e {
                        delay = delay.max(Duration::from_secs(seconds));
                    }
                    self.set_job(
                        job,
                        session.confirmed_offset,
                        UploadPhase::Retrying {
                            in_seconds: delay.as_secs(),
                        },
                    );
                    JobState::RetryAt(now_ms() + delay.as_millis() as u64)
                } else if matches!(e, Error::PermissionDenied(_)) {
                    // Signed out or revoked: keep the job, wait for a new sign-in.
                    if let Ok(mut c) = self.credentials.lock() {
                        *c = None;
                    }
                    self.update(|s| s.signed_in = false);
                    JobState::Pending
                } else {
                    self.set_job(
                        job,
                        session.confirmed_offset,
                        UploadPhase::Failed(e.to_string()),
                    );
                    JobState::Failed(e.to_string())
                };
                tracing::warn!(clip = %label::clip(&job.clip_id), error = %e, "upload interrupted");
                let _ = self.queue.checkpoint(&job.id, &session, state).await;
            }
        }
    }

    /// Upload one job, resuming `previous` when the provider still knows it.
    async fn upload(
        &self,
        job: &UploadJob,
        previous: Option<UploadSession>,
        again: bool,
    ) -> std::result::Result<(UploadSession, String), (Option<UploadSession>, Error)> {
        let fail = |s: Option<&UploadSession>, e: Error| (s.cloned(), e);
        let metadata = std::fs::metadata(&job.path).map_err(|e| {
            let e = match e.kind() {
                std::io::ErrorKind::NotFound => {
                    Error::Storage("clip was deleted after queuing".into())
                }
                _ => e.into(),
            };
            fail(None, e)
        })?;
        if metadata.len() != job.size {
            return Err(fail(
                None,
                Error::Storage("clip changed after queuing".into()),
            ));
        }
        let credentials = self
            .credentials()
            .ok_or_else(|| fail(None, Error::PermissionDenied("not signed in".into())))?;
        let mut offset = 0;
        let mut session = None;
        if let Some(prev) = previous.filter(|s| !s.id.is_empty()) {
            match self.uploader.query_status(&prev, job.size).await {
                Ok(ChunkOutcome::Complete { remote_id }) => return Ok((prev, remote_id)),
                Ok(ChunkOutcome::Incomplete { next_offset }) => {
                    offset = next_offset;
                    session = Some(prev);
                }
                Err(Error::Http(404 | 410, _)) => {
                    let _ = self.uploader.discard_session(&prev).await;
                }
                Err(e) => return Err(fail(Some(&prev), e)),
            }
        }
        if session.is_none() && again {
            match self.uploader.find_uploaded(&credentials, job).await {
                Ok(Some(remote_id)) => {
                    let done = UploadSession {
                        id: String::new(),
                        confirmed_offset: job.size,
                    };
                    return Ok((done, remote_id));
                }
                Ok(None) => {}
                Err(e) => return Err(fail(None, e)),
            }
        }
        let mut session = match session {
            Some(s) => s,
            None => self
                .uploader
                .begin_upload(&credentials, job)
                .await
                .map_err(|e| fail(None, e))?,
        };
        session.confirmed_offset = offset;
        let _ = self
            .queue
            .checkpoint(&job.id, &session, JobState::Uploading)
            .await;
        let progress: ProgressCallback = {
            let state = Arc::clone(&self.state);
            let job = job.clone();
            Arc::new(move |p| {
                if let Ok(mut s) = state.lock()
                    && let Some(u) = s.uploads.iter_mut().find(|u| u.job_id == job.id)
                {
                    u.confirmed_bytes = p.confirmed_bytes;
                    u.phase = UploadPhase::Uploading;
                }
            })
        };
        self.set_job(job, offset, UploadPhase::Uploading);
        let mut stalls = 0;
        loop {
            let len = self.chunk_bytes.min(job.size - offset);
            let bytes = read_chunk(&job.path, offset, len)
                .await
                .map_err(|e| fail(Some(&session), e))?;
            let chunk = UploadChunk {
                offset,
                bytes: bytes.into(),
                total_size: job.size,
            };
            let outcome = match self
                .uploader
                .upload_chunk(
                    &session,
                    chunk,
                    Arc::clone(&progress),
                    self.cancel.child_token(),
                )
                .await
            {
                Ok(o) => o,
                Err(e @ Error::RetryAfter(..)) => return Err(fail(Some(&session), e)),
                Err(e) if e.is_transient() => {
                    // Ambiguous failure: ask the provider what it actually stored.
                    match self.uploader.query_status(&session, job.size).await {
                        Ok(ChunkOutcome::Incomplete { next_offset })
                            if next_offset <= offset && stalls + 1 >= MAX_STALLS =>
                        {
                            return Err(fail(Some(&session), e));
                        }
                        Ok(o) => o,
                        Err(_) => return Err(fail(Some(&session), e)),
                    }
                }
                Err(e) => return Err(fail(Some(&session), e)),
            };
            match outcome {
                ChunkOutcome::Complete { remote_id } => {
                    session.confirmed_offset = job.size;
                    return Ok((session, remote_id));
                }
                ChunkOutcome::Incomplete { next_offset } => {
                    if next_offset > offset {
                        stalls = 0;
                    } else {
                        stalls += 1;
                        if stalls > MAX_STALLS {
                            return Err(fail(
                                Some(&session),
                                Error::Network("upload makes no progress".into()),
                            ));
                        }
                    }
                    offset = next_offset.min(job.size);
                    session.confirmed_offset = offset;
                    let _ = self
                        .queue
                        .checkpoint(&job.id, &session, JobState::Uploading)
                        .await;
                }
            }
        }
    }
}

async fn read_chunk(path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; len as usize];
        file.read_exact(&mut buf)?;
        Ok(buf)
    })
    .await
    .map_err(|e| Error::backend(e.to_string()))?
}

fn job_id() -> String {
    format!(
        "{:x}-{:x}",
        now_ms(),
        std::process::id() as u64 ^ now_ms().rotate_left(17)
    )
}

#[async_trait]
impl UploadSink for UploadManager {
    async fn upload(&self, clip: ClipRecord) -> Result<()> {
        let size = std::fs::metadata(&clip.path)?.len();
        let job = UploadJob {
            id: job_id(),
            clip_id: clip.id.clone(),
            title: clip.title.clone(),
            path: clip.path.clone(),
            size,
            provider: self.uploader.provider_id().to_owned(),
            mime_type: "video/mp4".into(),
        };
        self.queue.enqueue(job).await?;
        self.refresh_list().await;
        self.wake.notify_one();
        Ok(())
    }

    async fn sign_in(&self) -> Result<()> {
        let token = self.cancel.child_token();
        if let Ok(mut current) = self.sign_in.lock() {
            std::mem::replace(&mut *current, token.clone()).cancel();
        }
        self.update(|s| s.signing_in = true);
        let result = self.uploader.authenticate(token.clone()).await;
        if token.is_cancelled() {
            // Replaced by a newer sign-in, which now owns the `signing_in` flag.
            return Err(Error::Cancelled);
        }
        self.update(|s| s.signing_in = false);
        let credentials = result?;
        if let Ok(mut c) = self.credentials.lock() {
            *c = Some(credentials);
        }
        self.update(|s| s.signed_in = true);
        self.wake.notify_one();
        Ok(())
    }

    async fn sign_out(&self) -> Result<()> {
        let credentials = self.credentials.lock().ok().and_then(|mut c| c.take());
        self.update(|s| s.signed_in = false);
        match credentials {
            Some(c) => self.uploader.revoke(&c).await,
            None => Ok(()),
        }
    }

    async fn cancel(&self, clip_id: &str) -> Result<()> {
        for record in self.queue.list().await? {
            let finished = matches!(
                record.state,
                JobState::Completed(_) | JobState::Cancelled | JobState::Failed(_)
            );
            if record.job.clip_id != clip_id || finished {
                continue;
            }
            // Persist first: a worker that finishes meanwhile cannot revive the job.
            self.queue.cancel(&record.job.id).await?;
            if let Ok(a) = self.active.lock()
                && let Some((job, token)) = a.as_ref()
                && *job == record.job.id
            {
                token.cancel();
            }
        }
        self.refresh_list().await;
        Ok(())
    }

    async fn share(&self, remote_id: &str) -> Result<String> {
        let credentials = self
            .credentials()
            .ok_or_else(|| Error::PermissionDenied("not signed in".into()))?;
        self.uploader.share(&credentials, remote_id).await
    }

    async fn shutdown(&self) {
        self.cancel.cancel();
        let worker = self.worker.lock().ok().and_then(|mut w| w.take());
        if let Some(mut worker) = worker
            && tokio::time::timeout(SHUTDOWN_GRACE, &mut worker)
                .await
                .is_err()
        {
            // The lease expires and the next run resumes from the last checkpoint.
            worker.abort();
        }
    }

    fn state(&self) -> CloudState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_with_jitter_and_cap() {
        let d0 = retry_delay(0, 0).as_secs();
        let d3 = retry_delay(3, 0).as_secs();
        assert!((3..=7).contains(&d0), "{d0}");
        assert!(d3 > d0);
        for seed in 0..50 {
            assert!(retry_delay(30, seed) <= Duration::from_secs(750));
            assert!(retry_delay(30, seed) >= Duration::from_secs(450));
        }
    }
}
