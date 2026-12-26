//! MPEG transport stream: just enough to read FFmpeg's pipe output and to write clips.
pub mod demux;
pub mod mux;

pub const PACKET_SIZE: usize = 188;
pub const SYNC_BYTE: u8 = 0x47;
pub const PAT_PID: u16 = 0x0000;
pub const CLOCK_HZ: u64 = 90_000;
/// PTS/DTS are 33-bit counters of a 90 kHz clock.
pub const TIMESTAMP_MODULO: u64 = 1 << 33;

pub const STREAM_TYPE_AAC_ADTS: u8 = 0x0F;
pub const STREAM_TYPE_H264: u8 = 0x1B;
pub const STREAM_TYPE_HEVC: u8 = 0x24;
/// "Private data": FFmpeg has no name for AV1 here, but the pictures and their times are whole.
/// The pipe of a capture has nothing else of this type.
pub const STREAM_TYPE_PRIVATE: u8 = 0x06;

use medalcraft_core::media::Codec;
use std::time::Duration;

pub fn codec_for_stream_type(stream_type: u8) -> Option<Codec> {
    match stream_type {
        STREAM_TYPE_H264 => Some(Codec::H264),
        STREAM_TYPE_HEVC => Some(Codec::Hevc),
        STREAM_TYPE_AAC_ADTS => Some(Codec::Aac),
        STREAM_TYPE_PRIVATE => Some(Codec::Av1),
        _ => None,
    }
}

/// `None`: nobody could read it back, see `mkv`.
pub fn stream_type_for_codec(codec: Codec) -> Option<u8> {
    match codec {
        Codec::H264 => Some(STREAM_TYPE_H264),
        Codec::Hevc => Some(STREAM_TYPE_HEVC),
        Codec::Aac => Some(STREAM_TYPE_AAC_ADTS),
        Codec::Av1 | Codec::Opus => None,
    }
}

pub fn ticks_to_duration(ticks: u64) -> Duration {
    Duration::from_nanos((u128::from(ticks) * 1_000_000_000 / u128::from(CLOCK_HZ)) as u64)
}

pub fn duration_to_ticks(d: Duration) -> u64 {
    (d.as_nanos() * u128::from(CLOCK_HZ) / 1_000_000_000) as u64
}

/// CRC-32/MPEG-2 used by PSI sections.
pub fn crc32_mpeg2(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Extends wrapping 33-bit timestamps into a monotonic 64-bit tick counter.
#[derive(Clone, Debug, Default)]
pub struct TimestampUnwrapper {
    last: Option<u64>,
}

impl TimestampUnwrapper {
    pub fn unwrap(&mut self, raw: u64) -> u64 {
        let raw = raw % TIMESTAMP_MODULO;
        let value = match self.last {
            None => raw,
            Some(last) => {
                let epoch = last - (last % TIMESTAMP_MODULO);
                let candidates = [
                    epoch.wrapping_sub(TIMESTAMP_MODULO).wrapping_add(raw),
                    epoch + raw,
                    epoch + TIMESTAMP_MODULO + raw,
                ];
                *candidates
                    .iter()
                    .filter(|c| **c < u64::MAX / 2)
                    .min_by_key(|c| c.abs_diff(last))
                    .unwrap_or(&(epoch + raw))
            }
        };
        // Only advance the reference: B-frame PTS may legitimately go backwards a little.
        if self.last.is_none_or(|l| value > l) {
            self.last = Some(value);
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_known_pat() {
        // PAT from an FFmpeg stream: program 1 -> PMT PID 0x1000.
        let section = [
            0x00, 0xB0, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01, 0xF0, 0x00,
        ];
        assert_eq!(crc32_mpeg2(&section), 0x2AB1_04B2);
    }

    #[test]
    fn unwraps_33_bit_rollover() {
        let mut u = TimestampUnwrapper::default();
        let near_end = TIMESTAMP_MODULO - 3000;
        assert_eq!(u.unwrap(near_end), near_end);
        assert_eq!(u.unwrap(1000), TIMESTAMP_MODULO + 1000);
        // Slightly older (B-frame) value right after the wrap stays in the new epoch window.
        assert_eq!(u.unwrap(TIMESTAMP_MODULO - 1000), TIMESTAMP_MODULO - 1000);
        assert_eq!(u.unwrap(5000), TIMESTAMP_MODULO + 5000);
    }

    #[test]
    fn tick_conversion_round_trips() {
        let d = Duration::from_millis(1500);
        assert_eq!(duration_to_ticks(d), 135_000);
        assert_eq!(ticks_to_duration(135_000), d);
    }
}
