CREATE TABLE IF NOT EXISTS upload_jobs (
    id TEXT PRIMARY KEY,
    clip_id TEXT NOT NULL,
    title TEXT NOT NULL,
    provider TEXT NOT NULL,
    path TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size INTEGER NOT NULL CHECK (size >= 0),
    state TEXT NOT NULL DEFAULT 'pending',
    confirmed_offset INTEGER NOT NULL DEFAULT 0 CHECK (confirmed_offset >= 0),
    session_secret_ref TEXT,
    worker TEXT,
    lease_until_unix_ms INTEGER,
    retry_at_unix_ms INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    remote_id TEXT,
    last_error TEXT,
    created_unix_ms INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS queue_ready ON upload_jobs(state, retry_at_unix_ms);
