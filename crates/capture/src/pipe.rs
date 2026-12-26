//! The stream that goes to FFmpeg's standard input when a file is written.
use crate::{
    mkv::MkvMuxer,
    ts::{
        self,
        mux::{EsConfig, MuxPacket, TsMuxer},
    },
};
use medalcraft_core::{
    Error, Result,
    media::{Codec, EncodedPacket, TrackId},
};

pub(crate) enum PipeMuxer {
    Ts(TsMuxer),
    Mkv(MkvMuxer),
}

pub(crate) fn can_carry(codec: Codec) -> bool {
    codec == Codec::Av1 || ts::stream_type_for_codec(codec).is_some()
}

/// Options of the input, and those of an output that keeps the clock of the packets.
pub(crate) fn formats(video: Codec) -> (&'static str, &'static [&'static str]) {
    match video {
        Codec::Av1 => ("matroska", &["-video_track_timescale", "90000"]),
        _ => ("mpegts", &[]),
    }
}

impl PipeMuxer {
    /// `find` gives a packet of a track that says what is in it: a key frame of the video.
    pub fn new<'a>(
        tracks: &[(TrackId, Codec)],
        find: impl Fn(TrackId) -> Option<&'a EncodedPacket>,
    ) -> Result<Self> {
        if tracks.iter().any(|(_, codec)| *codec == Codec::Av1) {
            let heads: Option<Vec<_>> = tracks.iter().map(|(id, _)| find(*id)).collect();
            let heads = heads.ok_or_else(|| Error::format("a track without packets"))?;
            return MkvMuxer::new(&heads).map(Self::Mkv);
        }
        let config = |(_, codec): &(TrackId, Codec)| {
            Ok(EsConfig {
                stream_type: ts::stream_type_for_codec(*codec)
                    .ok_or_else(|| Error::unsupported(format!("{codec:?} in a clip")))?,
                is_video: codec.is_video(),
            })
        };
        let configs = tracks.iter().map(config).collect::<Result<_>>()?;
        Ok(Self::Ts(TsMuxer::new(configs)))
    }

    pub fn write(&mut self, packet: MuxPacket<'_>, out: &mut Vec<u8>) {
        match self {
            Self::Ts(m) => m.write(packet, out),
            Self::Mkv(m) => m.write(packet, out),
        }
    }
}
