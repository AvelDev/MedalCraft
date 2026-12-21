use medalcraft_core::{
    Error,
    config::EncoderChoice,
    media::Codec,
    video::{EncoderBackend, EncoderCapability, select_encoder},
};

fn caps(backends: &[EncoderBackend]) -> Vec<EncoderCapability> {
    backends
        .iter()
        .map(|&backend| EncoderCapability {
            backend,
            codecs: vec![Codec::H264],
            gpu_import: false,
        })
        .collect()
}

#[test]
fn never_falls_back_to_software_silently() {
    let only_cpu = caps(&[EncoderBackend::Software]);
    assert!(matches!(
        select_encoder(EncoderChoice::AutoHardware, Codec::H264, false, &only_cpu),
        Err(Error::Unsupported(_))
    ));
    assert_eq!(
        select_encoder(EncoderChoice::AutoHardware, Codec::H264, true, &only_cpu).unwrap(),
        EncoderBackend::Software
    );
    assert!(select_encoder(EncoderChoice::Nvenc, Codec::H264, false, &only_cpu).is_err());
}

#[test]
fn prefers_hardware_in_documented_order() {
    let all = caps(&[
        EncoderBackend::Software,
        EncoderBackend::QuickSync,
        EncoderBackend::Amf,
    ]);
    assert_eq!(
        select_encoder(EncoderChoice::AutoHardware, Codec::H264, true, &all).unwrap(),
        EncoderBackend::Amf
    );
    assert!(select_encoder(EncoderChoice::AutoHardware, Codec::Hevc, false, &all).is_err());
}
