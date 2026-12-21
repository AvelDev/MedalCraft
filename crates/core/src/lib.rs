//! Platform-independent contracts. No OS handles or networking implementations here.
#![forbid(unsafe_code)]
pub mod audio;
pub mod cloud;
pub mod detection;
pub mod error;
pub mod media;
pub mod video;
pub use error::{Error, Result};
