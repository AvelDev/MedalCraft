use medalcraft_core::{
    audio::{AudioCapturer, AudioEncoder},
    cloud::{CloudUploader, UploadQueue},
    detection::GameDetector,
    hotkey::HotkeyService,
    library::ClipLibrary,
    media::ClipMuxer,
    video::{ReplayBuffer, VideoCapturer},
};
/// Protect runtime dependency injection: async ports must remain object-safe.
#[test]
fn ports_remain_dyn_compatible() {
    assert_eq!(
        std::mem::size_of::<Box<dyn VideoCapturer>>(),
        2 * std::mem::size_of::<usize>()
    );
    let _: Option<Box<dyn AudioCapturer>> = None;
    let _: Option<Box<dyn AudioEncoder>> = None;
    let _: Option<Box<dyn GameDetector>> = None;
    let _: Option<Box<dyn CloudUploader>> = None;
    let _: Option<Box<dyn UploadQueue>> = None;
    let _: Option<Box<dyn ReplayBuffer>> = None;
    let _: Option<Box<dyn ClipMuxer>> = None;
    let _: Option<Box<dyn ClipLibrary>> = None;
    let _: Option<Box<dyn HotkeyService>> = None;
}
