use medalcraft_capture::{audio::StubAudioCapturer, video::StubVideoCapturer};
use medalcraft_cloud::{google_drive::GoogleDriveUploader, queue::SqliteUploadQueue};
use medalcraft_engine::{Engine, EngineServices};
use medalcraft_platform::stub::StubGameDetector;
use std::sync::Arc;
fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let engine = Engine::new(EngineServices {
        video: Box::<StubVideoCapturer>::default(),
        audio: Box::new(StubAudioCapturer),
        detector: Box::new(StubGameDetector),
        uploader: Arc::new(GoogleDriveUploader),
        queue: Arc::new(SqliteUploadQueue),
    });
    tracing::info!(state = ?engine.state, "MedalCraft skeleton: native recording and uploads are not implemented");
}
