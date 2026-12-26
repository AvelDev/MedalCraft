use medalcraft_core::{
    Error,
    config::EncoderChoice,
    media::Codec,
    video::{EncoderBackend, EncoderCapability, select_encoder, select_recording},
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

#[test]
fn av1_without_an_encoder_becomes_h264_and_other_codecs_do_not() {
    let can = |backend, codecs: &[Codec]| EncoderCapability {
        backend,
        codecs: codecs.to_vec(),
        gpu_import: false,
    };
    let old = [can(EncoderBackend::Nvenc, &[Codec::H264])];
    let auto = |codec, software, caps: &[EncoderCapability]| {
        select_recording(EncoderChoice::AutoHardware, codec, software, caps).ok()
    };
    let h264 = Some((EncoderBackend::Nvenc, Codec::H264));
    assert_eq!(auto(Codec::Av1, false, &old), h264);
    assert_eq!(auto(Codec::Hevc, false, &old), None);
    assert_eq!(auto(Codec::Av1, false, &[]), None);
    let with_processor = [
        old[0].clone(),
        can(EncoderBackend::Software, &[Codec::H264, Codec::Av1]),
    ];
    // The processor helps only when it is allowed to.
    assert_eq!(auto(Codec::Av1, false, &with_processor), h264);
    assert_eq!(
        auto(Codec::Av1, true, &with_processor),
        Some((EncoderBackend::Software, Codec::Av1))
    );
}
