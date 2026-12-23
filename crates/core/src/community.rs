//! Account in the community. Optional: without a server in the settings nothing here is used.
use crate::Error;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

#[derive(Debug, thiserror::Error)]
pub enum CommunityError {
    /// No session, or the server does not know it any more.
    #[error("signed out")]
    SignedOut,
    #[error("cancelled")]
    Cancelled,
    #[error("no answer from the browser")]
    NoAnswer,
    /// The answer came from another sign-in than the one started here.
    #[error("the answer belongs to another sign-in")]
    Forged,
    /// The provider or the server did not let the person in.
    #[error("sign-in refused: {0}")]
    SignIn(String),
    /// Code of the server, such as `nick_taken`.
    #[error("refused: {0}")]
    Refused(String),
    #[error("the server does not answer: {0}")]
    Offline(String),
    /// The free server has used up its share, or was paused.
    #[error("the server has reached its limit")]
    Limit,
    /// Not a server of the community, or another project.
    #[error("unexpected answer: {0}")]
    Unexpected(String),
    #[error(transparent)]
    Local(#[from] Error),
}

pub type CommunityResult<T> = Result<T, CommunityError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Account {
    /// Signed in, but without an invitation used.
    New {
        suggested_nick: String,
    },
    Active {
        nick: String,
        has_avatar: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Application {
    pub nick: String,
    pub invite: String,
    pub adult: bool,
    /// Version of the terms that the person has seen.
    pub terms: String,
}

/// One server and project. A session of one never goes to another.
#[async_trait]
pub trait Community: Send + Sync {
    /// Asks only the secret storage of the system.
    fn signed_in(&self) -> CommunityResult<bool>;
    /// Opens the browser and waits for its answer.
    async fn sign_in(&self, cancel: CancellationToken) -> CommunityResult<()>;
    /// The session is gone from this computer even when the server does not answer.
    async fn sign_out(&self) -> CommunityResult<()>;
    async fn account(&self) -> CommunityResult<Account>;
    async fn join(&self, application: &Application) -> CommunityResult<Account>;
    async fn rename(&self, nick: &str) -> CommunityResult<Account>;
    /// A small JPEG without metadata.
    async fn set_avatar(&self, jpeg: Option<&[u8]>) -> CommunityResult<Account>;
    async fn avatar(&self) -> CommunityResult<Vec<u8>>;
    /// Everything the server knows about the account, as readable JSON.
    async fn export(&self) -> CommunityResult<String>;
    async fn delete(&self) -> CommunityResult<()>;
}
