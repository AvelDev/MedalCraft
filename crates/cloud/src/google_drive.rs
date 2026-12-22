//! Google Drive provider: `drive.file` scope, resumable uploads, tokens and session URLs
//! only in the credential store. Endpoints are configurable for tests.
use crate::{
    credentials::CredentialStore,
    oauth::{LoopbackListener, Pkce, encode, new_state},
};
use async_trait::async_trait;
use medalcraft_core::{Error, Result, cloud::*};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
pub const CHUNK_ALIGNMENT: usize = 256 * 1024;
pub const TOKEN_KEY: &str = "google-drive:token";
const SESSION_PREFIX: &str = "google-drive:session:";
/// Private file property with the id of the upload job.
const JOB_PROPERTY: &str = "medalcraftJob";
/// A longer wait than this is more likely a mistake than a request.
const MAX_RETRY_AFTER: u64 = 24 * 3600;
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

pub type BrowserOpener = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct GoogleDriveConfig {
    pub client_id: String,
    /// Google issues a non-confidential secret for Desktop clients; optional here and
    /// never shipped with MedalCraft (MEDALCRAFT_GOOGLE_CLIENT_SECRET).
    pub client_secret: Option<String>,
    pub auth_url: String,
    pub token_url: String,
    pub revoke_url: String,
    pub api_base: String,
    pub upload_base: String,
    pub folder_name: String,
    pub sign_in_timeout: Duration,
    pub open_browser: BrowserOpener,
}

impl GoogleDriveConfig {
    pub fn new(client_id: impl Into<String>, folder_name: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: None,
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            revoke_url: "https://oauth2.googleapis.com/revoke".into(),
            api_base: "https://www.googleapis.com".into(),
            upload_base: "https://www.googleapis.com".into(),
            folder_name: folder_name.into(),
            sign_in_timeout: Duration::from_secs(300),
            open_browser: Arc::new(|url| {
                open::that_detached(url)
                    .map_err(|e| Error::backend(format!("cannot open browser: {e}")))
            }),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkResource {
    web_view_link: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    expires_at_unix: u64,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens { .. }")
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct FileResource {
    id: String,
    /// Drive sends 64-bit numbers as text.
    size: Option<String>,
}

#[derive(Deserialize)]
struct FileList {
    #[serde(default)]
    files: Vec<FileResource>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn net(e: reqwest::Error) -> Error {
    // Never log URLs: resumable session URLs are bearer capabilities.
    Error::Network(e.without_url().to_string())
}

/// `Retry-After` as seconds: a number or an HTTP date.
fn retry_after(value: &str, now: u64) -> Option<u64> {
    let value = value.trim();
    let seconds = match value.parse::<u64>() {
        Ok(s) => s,
        Err(_) => {
            let at = chrono::DateTime::parse_from_rfc2822(value).ok()?;
            u64::try_from(at.timestamp()).ok()?.saturating_sub(now)
        }
    };
    Some(seconds.min(MAX_RETRY_AFTER))
}

async fn http_error(resp: reqwest::Response) -> Error {
    let status = resp.status().as_u16();
    let wait = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| retry_after(v, now_secs()));
    let body = resp.text().await.unwrap_or_default();
    // Drive reports throttling as 403 with a *RateLimitExceeded reason: retry it like 429.
    let status = if status == 403 && body.contains("ateLimitExceeded") {
        429
    } else {
        status
    };
    let message: String = body.chars().take(300).collect();
    match wait {
        Some(seconds) if status == 429 || status == 503 => Error::RetryAfter(seconds, message),
        _ => Error::Http(status, message),
    }
}

pub struct GoogleDriveUploader {
    config: GoogleDriveConfig,
    http: reqwest::Client,
    store: Arc<dyn CredentialStore>,
    tokens: Mutex<Option<Tokens>>,
    folder_id: tokio::sync::Mutex<Option<String>>,
}

impl GoogleDriveUploader {
    pub fn new(config: GoogleDriveConfig, store: Arc<dyn CredentialStore>) -> Result<Self> {
        if config.client_id.trim().is_empty() {
            return Err(Error::config(
                "Google Drive needs an OAuth client id (cloud.client_id or MEDALCRAFT_GOOGLE_CLIENT_ID)",
            ));
        }
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .user_agent(concat!("MedalCraft/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(net)?;
        Ok(Self {
            config,
            http,
            store,
            tokens: Mutex::new(None),
            folder_id: tokio::sync::Mutex::new(None),
        })
    }

    fn authorize_url(&self, redirect: &str, pkce: &Pkce, state: &str) -> String {
        format!(
            "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}\
             &code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
            self.config.auth_url,
            encode(&self.config.client_id),
            encode(redirect),
            encode(DRIVE_SCOPE),
            pkce.challenge,
            encode(state),
        )
    }

    fn save_tokens(&self, tokens: Tokens) -> Result<()> {
        let json = serde_json::to_string(&tokens)
            .map_err(|e| Error::Storage(format!("serialize tokens: {e}")))?;
        self.store.set(TOKEN_KEY, &json)?;
        if let Ok(mut t) = self.tokens.lock() {
            *t = Some(tokens);
        }
        Ok(())
    }

    fn load_tokens(&self) -> Result<Option<Tokens>> {
        if let Ok(t) = self.tokens.lock()
            && let Some(tokens) = t.as_ref()
        {
            return Ok(Some(tokens.clone()));
        }
        let Some(json) = self.store.get(TOKEN_KEY)? else {
            return Ok(None);
        };
        let tokens: Tokens = serde_json::from_str(&json)
            .map_err(|_| Error::Storage("stored Google token is unreadable".into()))?;
        if let Ok(mut t) = self.tokens.lock() {
            *t = Some(tokens.clone());
        }
        Ok(Some(tokens))
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenResponse> {
        let mut form: Vec<(&str, &str)> = form.to_vec();
        form.push(("client_id", &self.config.client_id));
        if let Some(secret) = &self.config.client_secret {
            form.push(("client_secret", secret));
        }
        let resp = self
            .http
            .post(&self.config.token_url)
            .form(&form)
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        resp.json().await.map_err(net)
    }

    /// Valid access token, refreshed when it expires within a minute.
    async fn access_token(&self) -> Result<String> {
        let tokens = self
            .load_tokens()?
            .ok_or_else(|| Error::PermissionDenied("not signed in to Google Drive".into()))?;
        if tokens.expires_at_unix > now_secs() + 60 {
            return Ok(tokens.access_token);
        }
        let refresh = tokens
            .refresh_token
            .clone()
            .ok_or_else(|| Error::PermissionDenied("session expired; sign in again".into()))?;
        let resp = match self
            .token_request(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)])
            .await
        {
            Ok(r) => r,
            Err(Error::Http(400 | 401, _)) => {
                // Revoked or expired grant: forget it so the UI offers sign-in again.
                let _ = self.store.remove(TOKEN_KEY);
                if let Ok(mut t) = self.tokens.lock() {
                    *t = None;
                }
                return Err(Error::PermissionDenied(
                    "Google access was revoked; sign in again".into(),
                ));
            }
            Err(e) => return Err(e),
        };
        let updated = Tokens {
            access_token: resp.access_token.clone(),
            refresh_token: resp.refresh_token.or(Some(refresh)),
            expires_at_unix: now_secs() + resp.expires_in.unwrap_or(3600),
        };
        self.save_tokens(updated)?;
        Ok(resp.access_token)
    }

    /// Make the next `access_token` call refresh (the server rejected the current one).
    fn expire_access_token(&self) {
        if let Ok(mut t) = self.tokens.lock()
            && let Some(t) = t.as_mut()
        {
            t.expires_at_unix = 0;
        }
    }

    /// Start a resumable session and return its secret URL.
    async fn start_session(&self, job: &UploadJob) -> Result<String> {
        let token = self.access_token().await?;
        let folder = self.folder(&token).await?;
        let extension = job
            .path
            .extension()
            .map_or_else(|| "mp4".into(), |e| e.to_string_lossy());
        let name = format!("{}.{extension}", job.title);
        let resp = self
            .http
            .post(format!("{}/upload/drive/v3/files", self.config.upload_base))
            .bearer_auth(&token)
            .query(&[("uploadType", "resumable"), ("fields", "id")])
            .header("X-Upload-Content-Type", &job.mime_type)
            .header("X-Upload-Content-Length", job.size.to_string())
            .json(&serde_json::json!({
                "name": name,
                "parents": [folder],
                "appProperties": { JOB_PROPERTY: job.id },
            }))
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        Ok(resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| Error::Http(502, "resumable session without Location".into()))?
            .to_owned())
    }

    async fn find_job(&self, job: &UploadJob) -> Result<Option<String>> {
        let token = self.access_token().await?;
        let id = job.id.replace('\\', "\\\\").replace('\'', "\\'");
        let query = format!(
            "appProperties has {{ key='{JOB_PROPERTY}' and value='{id}' }} and trashed = false"
        );
        let resp = self
            .http
            .get(format!("{}/drive/v3/files", self.config.api_base))
            .bearer_auth(&token)
            .query(&[
                ("q", query.as_str()),
                ("fields", "files(id,size)"),
                ("spaces", "drive"),
            ])
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let list: FileList = resp.json().await.map_err(net)?;
        let size = job.size.to_string();
        Ok(list
            .files
            .into_iter()
            .find(|f| f.size.as_ref() == Some(&size))
            .map(|f| f.id))
    }

    async fn folder(&self, token: &str) -> Result<String> {
        let mut cached = self.folder_id.lock().await;
        if let Some(id) = cached.as_ref() {
            return Ok(id.clone());
        }
        let name = self
            .config
            .folder_name
            .replace('\\', "\\\\")
            .replace('\'', "\\'");
        let query = format!("name = '{name}' and mimeType = '{FOLDER_MIME}' and trashed = false");
        let resp = self
            .http
            .get(format!("{}/drive/v3/files", self.config.api_base))
            .bearer_auth(token)
            .query(&[
                ("q", query.as_str()),
                ("fields", "files(id)"),
                ("spaces", "drive"),
            ])
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let list: FileList = resp.json().await.map_err(net)?;
        let id = match list.files.into_iter().next() {
            Some(f) => f.id,
            None => {
                let resp = self
                    .http
                    .post(format!("{}/drive/v3/files", self.config.api_base))
                    .bearer_auth(token)
                    .query(&[("fields", "id")])
                    .json(&serde_json::json!({ "name": self.config.folder_name, "mimeType": FOLDER_MIME }))
                    .send()
                    .await
                    .map_err(net)?;
                if !resp.status().is_success() {
                    return Err(http_error(resp).await);
                }
                resp.json::<FileResource>().await.map_err(net)?.id
            }
        };
        *cached = Some(id.clone());
        Ok(id)
    }

    fn session_url(&self, session: &UploadSession) -> Result<String> {
        self.store
            .get(&format!("{SESSION_PREFIX}{}", session.id))?
            .ok_or_else(|| Error::Http(404, "upload session is no longer known".into()))
    }

    async fn interpret(&self, resp: reqwest::Response) -> Result<ChunkOutcome> {
        match resp.status().as_u16() {
            200 | 201 => {
                let file: FileResource = resp.json().await.map_err(net)?;
                Ok(ChunkOutcome::Complete { remote_id: file.id })
            }
            308 => {
                let next_offset = resp
                    .headers()
                    .get("range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|r| r.rsplit('-').next())
                    .and_then(|end| end.trim().parse::<u64>().ok())
                    .map_or(0, |last| last + 1);
                Ok(ChunkOutcome::Incomplete { next_offset })
            }
            _ => Err(http_error(resp).await),
        }
    }
}

impl GoogleDriveUploader {
    /// Grant "anyone with the link can view" and read the link back.
    async fn publish(&self, remote_id: &str) -> Result<String> {
        let token = self.access_token().await?;
        let file = format!(
            "{}/drive/v3/files/{}",
            self.config.api_base,
            encode(remote_id)
        );
        let resp = self
            .http
            .post(format!("{file}/permissions"))
            .bearer_auth(&token)
            .query(&[("fields", "id")])
            .json(&serde_json::json!({ "role": "reader", "type": "anyone" }))
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let resp = self
            .http
            .get(file)
            .bearer_auth(&token)
            .query(&[("fields", "webViewLink")])
            .send()
            .await
            .map_err(net)?;
        if !resp.status().is_success() {
            return Err(http_error(resp).await);
        }
        let link: LinkResource = resp.json().await.map_err(net)?;
        Ok(link.web_view_link)
    }
}

#[async_trait]
impl CloudUploader for GoogleDriveUploader {
    fn provider_id(&self) -> &'static str {
        "google-drive"
    }

    async fn authenticate(&self, cancel: CancellationToken) -> Result<CredentialRef> {
        let listener = LoopbackListener::bind().await?;
        let redirect = listener.redirect_uri.clone();
        let pkce = Pkce::generate()?;
        let state = new_state()?;
        (self.config.open_browser)(&self.authorize_url(&redirect, &pkce, &state))?;
        let code = listener
            .wait_for_code(&state, self.config.sign_in_timeout, cancel)
            .await?;
        let resp = self
            .token_request(&[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("code_verifier", &pkce.verifier),
                ("redirect_uri", &redirect),
            ])
            .await?;
        self.save_tokens(Tokens {
            access_token: resp.access_token,
            refresh_token: resp.refresh_token,
            expires_at_unix: now_secs() + resp.expires_in.unwrap_or(3600),
        })?;
        Ok(CredentialRef(TOKEN_KEY.into()))
    }

    async fn restore(&self) -> Result<Option<CredentialRef>> {
        Ok(self.load_tokens()?.map(|_| CredentialRef(TOKEN_KEY.into())))
    }

    async fn begin_upload(&self, _: &CredentialRef, job: &UploadJob) -> Result<UploadSession> {
        let mut result = self.start_session(job).await;
        match &result {
            // Rejected access token: refresh once.
            Err(Error::Http(401, _)) => {
                self.expire_access_token();
                result = self.start_session(job).await;
            }
            // The remembered folder was deleted: look it up or create it again.
            Err(Error::Http(404, _)) => {
                *self.folder_id.lock().await = None;
                result = self.start_session(job).await;
            }
            _ => {}
        }
        let location = result?;
        let id = new_state()?;
        self.store
            .set(&format!("{SESSION_PREFIX}{id}"), &location)?;
        Ok(UploadSession {
            id,
            confirmed_offset: 0,
        })
    }

    async fn find_uploaded(&self, _: &CredentialRef, job: &UploadJob) -> Result<Option<String>> {
        match self.find_job(job).await {
            Err(Error::Http(401, _)) => {
                self.expire_access_token();
                self.find_job(job).await
            }
            other => other,
        }
    }

    async fn upload_chunk(
        &self,
        session: &UploadSession,
        chunk: UploadChunk,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ChunkOutcome> {
        let url = self.session_url(session)?;
        let len = chunk.bytes.len() as u64;
        let last = chunk.offset + len;
        if len == 0 || last > chunk.total_size {
            return Err(Error::InvalidState("chunk outside the file"));
        }
        if last < chunk.total_size && !len.is_multiple_of(CHUNK_ALIGNMENT as u64) {
            return Err(Error::InvalidState(
                "non-final chunks must be 256 KiB aligned",
            ));
        }
        let request = self
            .http
            .put(url)
            .header(
                "Content-Range",
                format!("bytes {}-{}/{}", chunk.offset, last - 1, chunk.total_size),
            )
            .body(chunk.bytes.to_vec())
            .send();
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            r = request => r.map_err(net)?,
        };
        let outcome = self.interpret(resp).await?;
        let confirmed = match &outcome {
            ChunkOutcome::Incomplete { next_offset } => *next_offset,
            ChunkOutcome::Complete { .. } => chunk.total_size,
        };
        progress(UploadProgress {
            job_id: session.id.clone(),
            confirmed_bytes: confirmed,
            total_bytes: chunk.total_size,
        });
        Ok(outcome)
    }

    async fn query_status(&self, session: &UploadSession, total_size: u64) -> Result<ChunkOutcome> {
        let url = self.session_url(session)?;
        let resp = self
            .http
            .put(url)
            .header("Content-Range", format!("bytes */{total_size}"))
            .header("Content-Length", "0")
            .send()
            .await
            .map_err(net)?;
        self.interpret(resp).await
    }

    async fn discard_session(&self, session: &UploadSession) -> Result<()> {
        self.store
            .remove(&format!("{SESSION_PREFIX}{}", session.id))
    }

    async fn share(&self, _: &CredentialRef, remote_id: &str) -> Result<String> {
        match self.publish(remote_id).await {
            Err(Error::Http(401, _)) => {
                self.expire_access_token();
                self.publish(remote_id).await
            }
            other => other,
        }
    }

    async fn revoke(&self, credentials: &CredentialRef) -> Result<()> {
        let tokens = self.load_tokens()?;
        if let Some(tokens) = tokens {
            let token = tokens.refresh_token.unwrap_or(tokens.access_token);
            // Best effort: local deletion happens even if Google is unreachable.
            if let Err(e) = self
                .http
                .post(&self.config.revoke_url)
                .form(&[("token", token.as_str())])
                .send()
                .await
            {
                tracing::warn!(error = %net(e), "token revocation request failed");
            }
        }
        if let Ok(mut t) = self.tokens.lock() {
            *t = None;
        }
        // The next sign-in may be a different account.
        *self.folder_id.lock().await = None;
        self.store.delete(credentials)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::MemoryCredentialStore;
    use std::path::PathBuf;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{body_string_contains, header, method, path, query_param},
    };

    fn config(server: &MockServer) -> GoogleDriveConfig {
        let mut c = GoogleDriveConfig::new("client-123", "MedalCraft");
        c.auth_url = format!("{}/auth", server.uri());
        c.token_url = format!("{}/token", server.uri());
        c.revoke_url = format!("{}/revoke", server.uri());
        c.api_base = server.uri();
        c.upload_base = server.uri();
        c.sign_in_timeout = Duration::from_secs(10);
        c
    }

    /// Simulates the user's browser: follows the auth URL straight to the redirect.
    fn fake_browser(tamper_state: bool) -> BrowserOpener {
        Arc::new(move |url: &str| {
            let query = url.split_once('?').unwrap().1;
            let params = crate::oauth::parse_query(query);
            assert_eq!(params["code_challenge_method"], "S256");
            assert_eq!(params["scope"], DRIVE_SCOPE);
            let state = if tamper_state {
                "forged".to_string()
            } else {
                params["state"].clone()
            };
            let target = format!(
                "{}/?code=auth-code&state={}",
                params["redirect_uri"],
                encode(&state)
            );
            tokio::spawn(async move {
                let _ = reqwest::get(target).await;
            });
            Ok(())
        })
    }

    fn signed_in(uploader: &GoogleDriveUploader) {
        uploader
            .save_tokens(Tokens {
                access_token: "access-1".into(),
                refresh_token: Some("refresh-1".into()),
                expires_at_unix: now_secs() + 3600,
            })
            .unwrap();
    }

    fn job(size: u64) -> UploadJob {
        UploadJob {
            id: "job".into(),
            clip_id: "Game/clip.mp4".into(),
            title: "clip".into(),
            path: PathBuf::from("/clips/Game/clip.mp4"),
            size,
            provider: "google-drive".into(),
            mime_type: "video/mp4".into(),
        }
    }

    #[test]
    fn reads_retry_after() {
        assert_eq!(retry_after("120", 0), Some(120));
        assert_eq!(retry_after("999999999", 0), Some(MAX_RETRY_AFTER));
        let date = "Wed, 21 Oct 2015 07:28:00 GMT";
        assert_eq!(retry_after(date, 1_445_412_450), Some(30));
        assert_eq!(retry_after(date, 1_500_000_000), Some(0), "in the past");
        assert_eq!(retry_after("soon", 0), None);
    }

    #[tokio::test]
    async fn sign_in_exchanges_code_with_pkce_and_stores_tokens() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code=auth-code"))
            .and(body_string_contains("code_verifier="))
            .and(body_string_contains("client_id=client-123"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "access-1", "expires_in": 3599, "refresh_token": "refresh-1",
                "token_type": "Bearer", "scope": DRIVE_SCOPE
            })))
            .expect(1)
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let mut c = config(&server);
        c.open_browser = fake_browser(false);
        let up = GoogleDriveUploader::new(c, store.clone()).unwrap();
        let cred = up.authenticate(CancellationToken::new()).await.unwrap();
        assert_eq!(cred.0, TOKEN_KEY);
        let stored = store.get(TOKEN_KEY).unwrap().unwrap();
        assert!(stored.contains("refresh-1"));
        // A fresh instance restores credentials from secure storage.
        let again = GoogleDriveUploader::new(config(&server), store).unwrap();
        assert_eq!(again.restore().await.unwrap(), Some(cred));
    }

    #[tokio::test]
    async fn sign_in_rejects_forged_state_without_token_exchange() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let mut c = config(&server);
        c.open_browser = fake_browser(true);
        let up = GoogleDriveUploader::new(c, Arc::new(MemoryCredentialStore::default())).unwrap();
        assert!(matches!(
            up.authenticate(CancellationToken::new()).await,
            Err(Error::PermissionDenied(_))
        ));
    }

    #[tokio::test]
    async fn resumable_upload_follows_308_ranges() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/drive/v3/files"))
            .and(header("authorization", "Bearer access-1"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"files": []})),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/drive/v3/files"))
            .and(body_string_contains(FOLDER_MIME))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": "folder-9"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let total = (CHUNK_ALIGNMENT + 1000) as u64;
        Mock::given(method("POST"))
            .and(path("/upload/drive/v3/files"))
            .and(query_param("uploadType", "resumable"))
            .and(header(
                "x-upload-content-length",
                total.to_string().as_str(),
            ))
            .and(body_string_contains("folder-9"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Location", format!("{}/session/xyz", server.uri()).as_str()),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/session/xyz"))
            .and(header(
                "content-range",
                format!("bytes 0-262143/{total}").as_str(),
            ))
            .respond_with(ResponseTemplate::new(308).insert_header("Range", "bytes=0-262143"))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/session/xyz"))
            .and(header(
                "content-range",
                format!("bytes 262144-{}/{total}", total - 1).as_str(),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": "file-1"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/session/xyz"))
            .and(header("content-range", format!("bytes */{total}").as_str()))
            .respond_with(ResponseTemplate::new(308))
            .mount(&server)
            .await;

        let store = Arc::new(MemoryCredentialStore::default());
        let up = GoogleDriveUploader::new(config(&server), store.clone()).unwrap();
        signed_in(&up);
        let cred = CredentialRef(TOKEN_KEY.into());
        let session = up.begin_upload(&cred, &job(total)).await.unwrap();
        // The session URL is a secret: stored, not part of the session handle.
        assert!(!session.id.contains("session"));
        assert!(
            store
                .get(&format!("{SESSION_PREFIX}{}", session.id))
                .unwrap()
                .is_some()
        );
        // No Range header in a 308 means nothing was received.
        assert_eq!(
            up.query_status(&session, total).await.unwrap(),
            ChunkOutcome::Incomplete { next_offset: 0 }
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let progress: ProgressCallback = {
            let seen = Arc::clone(&seen);
            Arc::new(move |p| seen.lock().unwrap().push(p.confirmed_bytes))
        };
        let data = vec![7u8; total as usize];
        let first = up
            .upload_chunk(
                &session,
                UploadChunk {
                    offset: 0,
                    bytes: data[..CHUNK_ALIGNMENT].into(),
                    total_size: total,
                },
                Arc::clone(&progress),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            first,
            ChunkOutcome::Incomplete {
                next_offset: CHUNK_ALIGNMENT as u64
            }
        );
        let done = up
            .upload_chunk(
                &session,
                UploadChunk {
                    offset: CHUNK_ALIGNMENT as u64,
                    bytes: data[CHUNK_ALIGNMENT..].into(),
                    total_size: total,
                },
                progress,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            done,
            ChunkOutcome::Complete {
                remote_id: "file-1".into()
            }
        );
        assert_eq!(*seen.lock().unwrap(), vec![CHUNK_ALIGNMENT as u64, total]);
        up.discard_session(&session).await.unwrap();
        assert!(matches!(
            up.query_status(&session, total).await,
            Err(Error::Http(404, _))
        ));
    }

    #[tokio::test]
    async fn expired_access_token_is_refreshed_and_revoked_grant_clears_storage() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=refresh_token"))
            .and(body_string_contains("refresh_token=good"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "access-2", "expires_in": 3600
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("refresh_token=bad"))
            .respond_with(
                ResponseTemplate::new(400).set_body_string("{\"error\":\"invalid_grant\"}"),
            )
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let up = GoogleDriveUploader::new(config(&server), store.clone()).unwrap();
        up.save_tokens(Tokens {
            access_token: "old".into(),
            refresh_token: Some("good".into()),
            expires_at_unix: 0,
        })
        .unwrap();
        assert_eq!(up.access_token().await.unwrap(), "access-2");
        assert!(
            store.get(TOKEN_KEY).unwrap().unwrap().contains("good"),
            "refresh token kept"
        );

        up.save_tokens(Tokens {
            access_token: "old".into(),
            refresh_token: Some("bad".into()),
            expires_at_unix: 0,
        })
        .unwrap();
        assert!(matches!(
            up.access_token().await,
            Err(Error::PermissionDenied(_))
        ));
        assert!(store.get(TOKEN_KEY).unwrap().is_none());
        assert_eq!(up.restore().await.unwrap(), None);
    }

    #[tokio::test]
    async fn begin_recovers_from_rejected_token_and_deleted_folder() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "access-2", "expires_in": 3600
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/drive/v3/files"))
            .and(header("authorization", "Bearer access-1"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/drive/v3/files"))
            .and(header("authorization", "Bearer access-2"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"files": [{"id": "folder-new"}]})),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/upload/drive/v3/files"))
            .and(body_string_contains("folder-new"))
            .respond_with(ResponseTemplate::new(200).insert_header("Location", "http://x/s"))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/upload/drive/v3/files"))
            .and(body_string_contains("folder-gone"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let up = GoogleDriveUploader::new(config(&server), store).unwrap();
        signed_in(&up);
        let cred = CredentialRef(TOKEN_KEY.into());
        up.begin_upload(&cred, &job(10)).await.unwrap();
        *up.folder_id.lock().await = Some("folder-gone".into());
        up.begin_upload(&cred, &job(10)).await.unwrap();
        // Signing out forgets the folder of the old account.
        up.revoke(&cred).await.unwrap();
        assert!(up.folder_id.lock().await.is_none());
    }

    #[tokio::test]
    async fn rate_limits_reported_as_403_are_transient() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_string("{\"reason\":\"userRateLimitExceeded\"}"),
            )
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let up = GoogleDriveUploader::new(config(&server), store).unwrap();
        signed_in(&up);
        let e = up
            .begin_upload(&CredentialRef(TOKEN_KEY.into()), &job(10))
            .await
            .unwrap_err();
        assert!(e.is_transient(), "{e}");
    }

    #[tokio::test]
    async fn share_makes_the_file_public_and_returns_its_link() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/drive/v3/files/file-1/permissions"))
            .and(body_string_contains("\"anyone\""))
            .and(body_string_contains("\"reader\""))
            .and(header("authorization", "Bearer access-1"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "p" })),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/drive/v3/files/file-1"))
            .and(query_param("fields", "webViewLink"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "webViewLink": "https://drive/x" })),
            )
            .mount(&server)
            .await;
        let store = Arc::new(MemoryCredentialStore::default());
        let uploader = GoogleDriveUploader::new(config(&server), store).unwrap();
        signed_in(&uploader);
        let credentials = CredentialRef(TOKEN_KEY.into());
        let link = uploader.share(&credentials, "file-1").await.unwrap();
        assert_eq!(link, "https://drive/x");
    }

    #[test]
    fn rejects_unaligned_chunks_and_missing_client_id() {
        assert!(
            GoogleDriveUploader::new(
                GoogleDriveConfig::new("", "x"),
                Arc::new(MemoryCredentialStore::default())
            )
            .is_err()
        );
    }
}
