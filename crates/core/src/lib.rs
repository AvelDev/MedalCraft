//! Platform-independent contracts. No OS handles or networking implementations here.
#![forbid(unsafe_code)]
pub mod audio;
pub mod clock;
pub mod cloud;
pub mod color;
pub mod community;
pub mod config;
pub mod detection;
pub mod edit;
pub mod error;
pub mod events;
pub mod hold;
pub mod hotkey;
pub mod label;
pub mod layers;
pub mod length;
pub mod library;
pub mod live;
pub mod look;
pub mod media;
pub mod memory;
pub mod programs;
pub mod season;
pub mod session;
pub mod share;
pub mod video;
pub mod voice;
pub use error::{Error, Result};
