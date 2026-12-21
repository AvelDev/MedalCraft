//! Durable upload queue in SQLite (WAL). Claims are leases taken inside an IMMEDIATE
//! transaction, so a crashed worker's job becomes claimable again once its lease expires.
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    cloud::{JobRecord, JobState, UploadJob, UploadQueue, UploadSession},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const MIGRATIONS: &[&str] = &[include_str!("../migrations/0001_queue.sql")];

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn db_err(e: rusqlite::Error) -> Error {
    Error::Storage(format!("upload queue: {e}"))
}

#[derive(Clone)]
pub struct SqliteUploadQueue {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteUploadQueue {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::init(Connection::open(path).map_err(db_err)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(db_err)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(db_err)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(db_err)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(db_err)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_err)?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
            conn.execute_batch(sql).map_err(db_err)?;
            conn.pragma_update(None, "user_version", (i + 1) as i64)
                .map_err(db_err)?;
        }
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn
                .lock()
                .map_err(|_| Error::InvalidState("upload queue poisoned"))?;
            f(&mut guard)
        })
        .await
        .map_err(|e| Error::backend(format!("queue task: {e}")))?
    }
}

fn row_job(r: &rusqlite::Row<'_>) -> rusqlite::Result<UploadJob> {
    Ok(UploadJob {
        id: r.get("id")?,
        clip_id: r.get("clip_id")?,
        title: r.get("title")?,
        path: PathBuf::from(r.get::<_, String>("path")?),
        size: r.get::<_, i64>("size")? as u64,
        provider: r.get("provider")?,
        mime_type: r.get("mime_type")?,
    })
}

fn row_state(r: &rusqlite::Row<'_>) -> rusqlite::Result<JobState> {
    let state: String = r.get("state")?;
    Ok(match state.as_str() {
        "uploading" => JobState::Uploading,
        "retry" => {
            JobState::RetryAt(r.get::<_, Option<i64>>("retry_at_unix_ms")?.unwrap_or(0) as u64)
        }
        "completed" => {
            JobState::Completed(r.get::<_, Option<String>>("remote_id")?.unwrap_or_default())
        }
        "cancelled" => JobState::Cancelled,
        "failed" => JobState::Failed(
            r.get::<_, Option<String>>("last_error")?
                .unwrap_or_default(),
        ),
        _ => JobState::Pending,
    })
}

#[async_trait]
impl UploadQueue for SqliteUploadQueue {
    async fn enqueue(&self, job: UploadJob) -> Result<()> {
        self.with(move |c| {
            // One active job per clip file: re-queuing an active clip is a no-op.
            let active: Option<String> = c
                .query_row(
                    "SELECT id FROM upload_jobs WHERE path = ?1 AND state IN ('pending','uploading','retry')",
                    params![job.path.to_string_lossy()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db_err)?;
            if active.is_some() {
                return Ok(());
            }
            c.execute(
                "INSERT INTO upload_jobs (id, clip_id, title, provider, path, mime_type, size, created_unix_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    job.id,
                    job.clip_id,
                    job.title,
                    job.provider,
                    job.path.to_string_lossy(),
                    job.mime_type,
                    job.size as i64,
                    now_ms() as i64
                ],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    async fn claim_next(
        &self,
        worker: &str,
        lease_until_unix_ms: u64,
    ) -> Result<Option<UploadJob>> {
        let worker = worker.to_owned();
        self.with(move |c| {
            let now = now_ms() as i64;
            let tx = c
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(db_err)?;
            let job = tx
                .query_row(
                    "SELECT * FROM upload_jobs
                     WHERE state = 'pending'
                        OR (state = 'retry' AND COALESCE(retry_at_unix_ms, 0) <= ?1)
                        OR (state = 'uploading' AND COALESCE(lease_until_unix_ms, 0) < ?1)
                     ORDER BY created_unix_ms, rowid LIMIT 1",
                    params![now],
                    row_job,
                )
                .optional()
                .map_err(db_err)?;
            if let Some(job) = &job {
                tx.execute(
                    "UPDATE upload_jobs SET state = 'uploading', worker = ?2,
                     lease_until_unix_ms = ?3, attempts = attempts + 1 WHERE id = ?1",
                    params![job.id, worker, lease_until_unix_ms as i64],
                )
                .map_err(db_err)?;
            }
            tx.commit().map_err(db_err)?;
            Ok(job)
        })
        .await
    }

    async fn checkpoint(&self, job: &str, session: &UploadSession, state: JobState) -> Result<()> {
        let (job, session) = (job.to_owned(), session.clone());
        self.with(move |c| {
            let (name, retry_at, remote, error): (
                &str,
                Option<i64>,
                Option<String>,
                Option<String>,
            ) = match state {
                JobState::Pending => ("pending", None, None, None),
                JobState::Uploading => ("uploading", None, None, None),
                JobState::RetryAt(t) => ("retry", Some(t as i64), None, None),
                JobState::Completed(id) => ("completed", None, Some(id), None),
                JobState::Cancelled => ("cancelled", None, None, None),
                JobState::Failed(e) => ("failed", None, None, Some(e)),
            };
            let session_ref = (!session.id.is_empty()).then_some(session.id);
            let changed = c
                .execute(
                    "UPDATE upload_jobs SET state = ?2, confirmed_offset = ?3,
                     session_secret_ref = ?4, retry_at_unix_ms = ?5,
                     remote_id = COALESCE(?6, remote_id), last_error = ?7
                     WHERE id = ?1 AND state != 'cancelled'",
                    params![
                        job,
                        name,
                        session.confirmed_offset as i64,
                        session_ref,
                        retry_at,
                        remote,
                        error
                    ],
                )
                .map_err(db_err)?;
            if changed == 0 {
                return Err(Error::NotFound(format!("active upload job {job}")));
            }
            Ok(())
        })
        .await
    }

    async fn cancel(&self, job: &str) -> Result<()> {
        let job = job.to_owned();
        self.with(move |c| {
            c.execute(
                "UPDATE upload_jobs SET state = 'cancelled'
                 WHERE id = ?1 AND state NOT IN ('completed', 'cancelled')",
                params![job],
            )
            .map_err(db_err)?;
            Ok(())
        })
        .await
    }

    async fn renew_lease(&self, job: &str, worker: &str, lease_until_unix_ms: u64) -> Result<()> {
        let (job, worker) = (job.to_owned(), worker.to_owned());
        self.with(move |c| {
            let changed = c
                .execute(
                    "UPDATE upload_jobs SET lease_until_unix_ms = ?3
                     WHERE id = ?1 AND worker = ?2 AND state = 'uploading'",
                    params![job, worker, lease_until_unix_ms as i64],
                )
                .map_err(db_err)?;
            if changed == 0 {
                return Err(Error::NotFound(format!("lease on upload job {job}")));
            }
            Ok(())
        })
        .await
    }

    async fn session(&self, job: &str) -> Result<Option<UploadSession>> {
        let job = job.to_owned();
        self.with(move |c| {
            c.query_row(
                "SELECT session_secret_ref, confirmed_offset FROM upload_jobs WHERE id = ?1",
                params![job],
                |r| {
                    Ok(r.get::<_, Option<String>>(0)?.map(|id| UploadSession {
                        id,
                        confirmed_offset: r.get::<_, i64>(1).unwrap_or(0) as u64,
                    }))
                },
            )
            .optional()
            .map(Option::flatten)
            .map_err(db_err)
        })
        .await
    }

    async fn list(&self) -> Result<Vec<JobRecord>> {
        self.with(|c| {
            let mut stmt = c
                .prepare("SELECT * FROM upload_jobs ORDER BY created_unix_ms, rowid")
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(JobRecord {
                        job: row_job(r)?,
                        state: row_state(r)?,
                        confirmed_offset: r.get::<_, i64>("confirmed_offset")? as u64,
                        attempts: r.get::<_, i64>("attempts")? as u32,
                    })
                })
                .map_err(db_err)?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db_err)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, path: &str) -> UploadJob {
        UploadJob {
            id: id.into(),
            clip_id: format!("Game/{id}.mp4"),
            title: id.into(),
            path: PathBuf::from(path),
            size: 1000,
            provider: "google-drive".into(),
            mime_type: "video/mp4".into(),
        }
    }

    #[tokio::test]
    async fn claim_is_exclusive_and_lease_expiry_recovers() {
        let q = SqliteUploadQueue::in_memory().unwrap();
        q.enqueue(job("a", "/c/a.mp4")).await.unwrap();
        q.enqueue(job("a2", "/c/a.mp4")).await.unwrap(); // same file: ignored
        q.enqueue(job("b", "/c/b.mp4")).await.unwrap();
        assert_eq!(q.list().await.unwrap().len(), 2);

        let far = now_ms() + 60_000;
        let first = q.claim_next("w1", far).await.unwrap().unwrap();
        let second = q.claim_next("w2", far).await.unwrap().unwrap();
        assert_ne!(first.id, second.id);
        assert!(q.claim_next("w3", far).await.unwrap().is_none());

        // An expired lease (crashed worker) can be claimed again.
        let q2 = SqliteUploadQueue::in_memory().unwrap();
        q2.enqueue(job("c", "/c/c.mp4")).await.unwrap();
        q2.claim_next("dead", 1).await.unwrap().unwrap();
        let again = q2.claim_next("alive", far).await.unwrap().unwrap();
        assert_eq!(again.id, "c");
        // Only the current owner can extend the lease.
        assert!(q2.renew_lease("c", "dead", far).await.is_err());
        q2.renew_lease("c", "alive", 1).await.unwrap();
        assert!(q2.claim_next("w", far).await.unwrap().is_some());
        assert!(q2.renew_lease("c", "alive", far).await.is_err());
        assert_eq!(q2.list().await.unwrap()[0].attempts, 3);
    }

    #[tokio::test]
    async fn checkpoints_retry_completion_and_cancel() {
        let q = SqliteUploadQueue::in_memory().unwrap();
        q.enqueue(job("a", "/c/a.mp4")).await.unwrap();
        let far = now_ms() + 60_000;
        q.claim_next("w", far).await.unwrap().unwrap();
        let s = UploadSession {
            id: "sess-1".into(),
            confirmed_offset: 512,
        };
        q.checkpoint("a", &s, JobState::RetryAt(now_ms() + 3_600_000))
            .await
            .unwrap();
        assert!(
            q.claim_next("w", far).await.unwrap().is_none(),
            "retry not due yet"
        );
        assert_eq!(q.session("a").await.unwrap(), Some(s.clone()));
        q.checkpoint("a", &s, JobState::RetryAt(0)).await.unwrap();
        assert!(q.claim_next("w", far).await.unwrap().is_some(), "retry due");
        q.checkpoint("a", &s, JobState::Completed("drive-1".into()))
            .await
            .unwrap();
        let rec = &q.list().await.unwrap()[0];
        assert_eq!(rec.state, JobState::Completed("drive-1".into()));
        assert_eq!(rec.confirmed_offset, 512);
        // Completed jobs cannot be cancelled; a new job for the same file is allowed.
        q.cancel("a").await.unwrap();
        assert_eq!(
            q.list().await.unwrap()[0].state,
            JobState::Completed("drive-1".into())
        );
        q.enqueue(job("b", "/c/a.mp4")).await.unwrap();
        q.cancel("b").await.unwrap();
        assert!(q.checkpoint("b", &s, JobState::Uploading).await.is_err());
        assert!(q.claim_next("w", far).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn persists_across_reopen_with_migrations() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.sqlite");
        {
            let q = SqliteUploadQueue::open(&path).unwrap();
            q.enqueue(job("a", "/c/a.mp4")).await.unwrap();
        }
        let q = SqliteUploadQueue::open(&path).unwrap();
        assert_eq!(q.list().await.unwrap().len(), 1);
        assert_eq!(q.list().await.unwrap()[0].state, JobState::Pending);
    }
}
