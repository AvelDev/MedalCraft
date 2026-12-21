use medalcraft_core::{Result, cloud::CredentialRef};
/// Implement with Secret Service on Linux / Credential Manager on Windows.
/// Secret bytes must be zeroized by the implementation and excluded from Debug/logging.
pub trait CredentialStore: Send + Sync {
    fn delete(&self, credentials: &CredentialRef) -> Result<()>;
}
