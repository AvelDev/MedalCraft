use medalcraft_capture::video::StubVideoCapturer;
use medalcraft_core::{Error, video::VideoCapturer};
#[test]
fn skeleton_never_claims_hardware_support() {
    let capture = StubVideoCapturer::default();
    assert!(matches!(
        capture.hardware_encoder().capabilities(),
        Err(Error::NotImplemented(_))
    ));
}
