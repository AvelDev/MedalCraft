#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("backend not implemented: {0}")]
    NotImplemented(&'static str),
    #[error("unsupported capability: {0}")]
    Unsupported(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("invalid state: {0}")]
    InvalidState(&'static str),
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    /// A runtime backend (FFmpeg process, OS API) failed after it was started.
    #[error("backend failure: {0}")]
    Backend(String),
    /// Malformed bitstream, container or serialized data.
    #[error("format error: {0}")]
    Format(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("network: {0}")]
    Network(String),
    #[error("storage: {0}")]
    Storage(String),
}

impl Error {
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported(message.into())
    }
    pub fn config(message: impl Into<String>) -> Self {
        Self::InvalidConfig(message.into())
    }
    pub fn backend(message: impl Into<String>) -> Self {
        Self::Backend(message.into())
    }
    pub fn format(message: impl Into<String>) -> Self {
        Self::Format(message.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
