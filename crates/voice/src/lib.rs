//! Hears spoken phrases with VOSK (Apache-2.0), which works on this computer alone. The library
//! and the small English model are downloaded when the user turns the clips with the voice on, and
//! the Polish one when a phrase needs it.
pub mod files;
mod listen;
mod vosk;
mod zip;

pub use listen::{Microphone, VoskListener};
