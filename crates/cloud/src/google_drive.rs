use async_trait::async_trait;
use medalcraft_core::{Error, Result, cloud::*};
use tokio_util::sync::CancellationToken;
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
pub const CHUNK_ALIGNMENT: usize = 256 * 1024;
/// Explicit stub: enabling dependencies does not implement OAuth or HTTP.
#[derive(Default)]
pub struct GoogleDriveUploader;
#[async_trait]
impl CloudUploader for GoogleDriveUploader {
    fn provider_id(&self) -> &'static str {
        "google-drive"
    }
    async fn authenticate(&self, _: CancellationToken) -> Result<CredentialRef> {
        Err(Error::NotImplemented("OAuth PKCE"))
    }
    async fn begin_upload(&self, _: &CredentialRef, _: &UploadJob) -> Result<UploadSession> {
        Err(Error::NotImplemented("resumable session"))
    }
    async fn upload_chunk(
        &self,
        _: &UploadSession,
        _: UploadChunk,
        _: ProgressCallback,
        _: CancellationToken,
    ) -> Result<ChunkOutcome> {
        Err(Error::NotImplemented("chunk upload"))
    }
    async fn query_status(&self, _: &UploadSession, _: u64) -> Result<ChunkOutcome> {
        Err(Error::NotImplemented("resume status"))
    }
    async fn revoke(&self, _: &CredentialRef) -> Result<()> {
        Err(Error::NotImplemented("token revocation"))
    }
}
