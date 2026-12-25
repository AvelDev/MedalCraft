//! Capture, encode, replay and export pipeline built on an out-of-process FFmpeg.
pub mod audio;
pub mod bitstream;
pub mod denoise;
pub mod edit;
pub mod encoder;
pub mod ffmpeg;
pub mod host;
pub mod library;
mod mp4;
pub mod mux;
pub mod record;
pub mod replay;
pub mod screenshot;
pub mod ts;
pub mod video;
