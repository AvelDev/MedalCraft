//! Composition ports. Engine owns workers; UI never owns native capture handles.
use medalcraft_core::{
    audio::AudioCapturer,
    cloud::{CloudUploader, UploadQueue},
    detection::GameDetector,
    video::VideoCapturer,
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
pub struct EngineServices {
    pub video: Box<dyn VideoCapturer>,
    pub audio: Box<dyn AudioCapturer>,
    pub detector: Box<dyn GameDetector>,
    pub uploader: Arc<dyn CloudUploader>,
    pub queue: Arc<dyn UploadQueue>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    AwaitingPermission,
    Capturing,
    Saving,
    Stopping,
    Faulted(String),
}
pub struct Engine {
    pub services: EngineServices,
    pub state: EngineState,
    pub cancellation: CancellationToken,
}
impl Engine {
    pub fn new(services: EngineServices) -> Self {
        Self {
            services,
            state: EngineState::Idle,
            cancellation: CancellationToken::new(),
        }
    }
}
