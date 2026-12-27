//! Minimal elementary-stream inspection: Annex B NAL units and ADTS frames. For AV1 see `av1`.
use crate::av1;
use medalcraft_core::{media::Codec, video::Light};

/// Iterate NAL unit payloads (without start codes) of an Annex B byte stream.
pub fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::with_capacity(starts.len());
    for (n, &start) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).map_or(data.len(), |&next| next - 3);
        // Trailing zero belongs to a 4-byte start code of the next unit.
        while end > start && data[end - 1] == 0 && n + 1 < starts.len() {
            end -= 1;
        }
        if end > start {
            units.push(&data[start..end]);
        }
    }
    units.into_iter()
}

fn nal_type(codec: Codec, nal: &[u8]) -> Option<u8> {
    let first = *nal.first()?;
    match codec {
        Codec::H264 => Some(first & 0x1F),
        Codec::Hevc => Some((first >> 1) & 0x3F),
        _ => None,
    }
}

/// True when the access unit starts a decodable sequence (H.264 IDR, HEVC IRAP, AV1 key frame).
pub fn is_keyframe(codec: Codec, access_unit: &[u8]) -> bool {
    match codec {
        Codec::H264 => nal_units(access_unit).any(|n| nal_type(codec, n) == Some(5)),
        Codec::Hevc => nal_units(access_unit).any(|n| matches!(nal_type(codec, n), Some(16..=23))),
        Codec::Aac | Codec::Opus => true,
        Codec::Av1 => av1::is_keyframe(access_unit),
    }
}

fn is_parameter_set(codec: Codec, nal: &[u8]) -> bool {
    match (codec, nal_type(codec, nal)) {
        (Codec::H264, Some(t)) => t == 7 || t == 8,
        (Codec::Hevc, Some(t)) => (32..=34).contains(&t),
        _ => false,
    }
}

/// Parameter sets (SPS/PPS, plus VPS for HEVC) re-encoded with 4-byte start codes. For AV1 the
/// sequence header.
pub fn parameter_sets(codec: Codec, access_unit: &[u8]) -> Vec<u8> {
    if codec == Codec::Av1 {
        return av1::sequence_header(access_unit);
    }
    let mut out = Vec::new();
    for nal in nal_units(access_unit).filter(|n| is_parameter_set(codec, n)) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
    }
    out
}

/// The key frame with what the monitor in HDR10 reaches, for players that fit it to theirs.
pub fn with_light(codec: Codec, access_unit: &[u8], light: &Light) -> Vec<u8> {
    match codec {
        Codec::Av1 => av1::with_light(access_unit, light),
        Codec::Hevc => {
            let picture = nal_units(access_unit)
                .find(|n| nal_type(codec, n).is_some_and(|t| t < 32))
                .map_or(0, |n| n.as_ptr() as usize - access_unit.as_ptr() as usize);
            // Its start code goes with it.
            let mut at = picture.saturating_sub(3);
            if at > 0 && access_unit[at - 1] == 0 {
                at -= 1;
            }
            let (before, after) = access_unit.split_at(at);
            [before, &light_of_hevc(light), after].concat()
        }
        _ => access_unit.to_vec(),
    }
}

/// Messages 137 (colours and light of the monitor) and 144 (the brightest light).
fn light_of_hevc(light: &Light) -> Vec<u8> {
    let mut message = vec![137, 24];
    let [red, green, blue, white] = light.colours;
    for v in [green, blue, red, white].iter().flatten() {
        message.extend(((v * 50_000.0).round() as u16).to_be_bytes());
    }
    for v in [light.peak, light.darkest] {
        message.extend(((f64::from(v) * 10_000.0).round() as u32).to_be_bytes());
    }
    message.extend([144, 4]);
    for v in [light.peak, light.full] {
        message.extend((v.round() as u16).to_be_bytes());
    }
    message.push(0x80);
    let mut unit = vec![0, 0, 0, 1, 39 << 1, 1];
    let mut zeros = 0;
    for byte in message {
        if zeros == 2 && byte <= 3 {
            unit.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        unit.push(byte);
    }
    unit
}

pub fn has_parameter_sets(codec: Codec, access_unit: &[u8]) -> bool {
    if codec == Codec::Av1 {
        return !av1::sequence_header(access_unit).is_empty();
    }
    nal_units(access_unit).any(|n| is_parameter_set(codec, n))
}

/// Reads the bits of a parameter set of H.264.
struct Bits {
    data: Vec<u8>,
    at: usize,
}

impl Bits {
    fn new(nal: &[u8]) -> Self {
        // A 3 after two zeros only keeps them from looking like a start code.
        let data = nal.iter().enumerate();
        let data = data.filter(|(i, b)| **b != 3 || *i < 2 || nal[i - 2..*i] != [0, 0]);
        Self {
            data: data.map(|(_, b)| *b).collect(),
            at: 0,
        }
    }

    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// Exp-Golomb.
    fn number(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.take(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.take(zeros)?)
    }
}

/// Width and height that a parameter set of H.264 in this access unit gives to the picture.
pub fn h264_size(access_unit: &[u8]) -> Option<(u32, u32)> {
    let sps = nal_units(access_unit).find(|n| nal_type(Codec::H264, n) == Some(7))?;
    let mut b = Bits::new(sps.get(1..)?);
    let profile = b.take(8)?;
    b.take(16)?;
    b.number()?;
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128].contains(&profile) {
        chroma = b.number()?;
        if chroma == 3 {
            b.take(1)?;
        }
        b.number()?;
        b.number()?;
        b.take(1)?;
        if b.take(1)? == 1 {
            return None; // scaling lists, which no encoder here writes
        }
    }
    b.number()?;
    match b.number()? {
        0 => drop(b.number()?),
        1 => {
            b.take(1)?;
            b.number()?;
            b.number()?;
            for _ in 0..b.number()?.min(255) {
                b.number()?;
            }
        }
        _ => {}
    }
    b.number()?;
    b.take(1)?;
    let (columns, rows) = (b.number()?.checked_add(1)?, b.number()?.checked_add(1)?);
    let frames = b.take(1)?;
    if frames == 0 {
        b.take(1)?;
    }
    b.take(1)?;
    let mut cut = [0; 4];
    if b.take(1)? == 1 {
        for side in &mut cut {
            *side = b.number()?;
        }
    }
    let (across, down) = match chroma {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let size = |blocks: u32, step: u32, cut: u32| {
        let cut = cut.checked_mul(step)?;
        blocks.checked_mul(16)?.checked_sub(cut)
    };
    Some((
        size(columns, across, cut[0].checked_add(cut[1])?)?,
        size(
            rows.checked_mul(2 - frames)?,
            down * (2 - frames),
            cut[2].checked_add(cut[3])?,
        )?,
    ))
}

const ADTS_RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdtsHeader {
    pub sample_rate: u32,
    pub channels: u8,
    /// Whole frame including header.
    pub frame_length: usize,
    pub header_length: usize,
    /// Audio object type, 2 = LC.
    object: u8,
    rate_index: u8,
    /// AAC frames (1024 samples each) in this ADTS frame.
    pub raw_blocks: u8,
}

impl AdtsHeader {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < 7 || data[0] != 0xFF || data[1] & 0xF6 != 0xF0 {
            return None;
        }
        let rate_index = usize::from((data[2] >> 2) & 0x0F);
        let sample_rate = *ADTS_RATES.get(rate_index)?;
        let channels = ((data[2] & 0x01) << 2) | (data[3] >> 6);
        let frame_length = (usize::from(data[3] & 0x03) << 11)
            | (usize::from(data[4]) << 3)
            | (usize::from(data[5]) >> 5);
        let header_len = if data[1] & 0x01 == 1 { 7 } else { 9 };
        if frame_length < header_len {
            return None;
        }
        Some(Self {
            sample_rate,
            channels,
            frame_length,
            header_length: header_len,
            object: (data[2] >> 6) + 1,
            rate_index: rate_index as u8,
            raw_blocks: (data[6] & 0x03) + 1,
        })
    }
    /// `AudioSpecificConfig` for containers that keep the frames without their headers.
    pub fn configuration(&self) -> [u8; 2] {
        [
            self.object << 3 | self.rate_index >> 1,
            self.rate_index << 7 | self.channels << 3,
        ]
    }
    pub fn samples(&self) -> u32 {
        u32::from(self.raw_blocks) * 1024
    }
}

/// Total samples and format of a buffer made of whole ADTS frames.
pub fn adts_summary(data: &[u8]) -> Option<(AdtsHeader, u32)> {
    let mut offset = 0;
    let mut first = None;
    let mut samples = 0;
    while offset < data.len() {
        let header = AdtsHeader::parse(&data[offset..])?;
        if offset + header.frame_length > data.len() {
            return None;
        }
        first.get_or_insert(header);
        samples += header.samples();
        offset += header.frame_length;
    }
    first.map(|h| (h, samples))
}

/// Incremental splitter for an ADTS byte stream read from a pipe.
#[derive(Default)]
pub struct AdtsSplitter {
    buffer: Vec<u8>,
}

impl AdtsSplitter {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }
    /// Next complete frame. Skips garbage until a plausible sync word.
    pub fn next_frame(&mut self) -> Option<(AdtsHeader, Vec<u8>)> {
        loop {
            let sync = self
                .buffer
                .windows(2)
                .position(|w| w[0] == 0xFF && w[1] & 0xF6 == 0xF0)?;
            if sync > 0 {
                self.buffer.drain(..sync);
            }
            if self.buffer.len() < 7 {
                return None;
            }
            match AdtsHeader::parse(&self.buffer) {
                Some(h) if self.buffer.len() >= h.frame_length => {
                    let frame: Vec<u8> = self.buffer.drain(..h.frame_length).collect();
                    return Some((h, frame));
                }
                Some(_) => return None,
                None => {
                    self.buffer.drain(..1);
                }
            }
        }
    }
}

pub const AAC_FRAME: std::time::Duration =
    std::time::Duration::from_nanos(1024 * 1_000_000_000 / 48_000);
/// One silent AAC-LC frame, 48 kHz, for one and for two channels.
const SILENT_MONO: [u8; 11] = [
    0xff, 0xf1, 0x4c, 0x40, 0x01, 0x7f, 0xfc, 0x01, 0x18, 0x20, 0x07,
];
pub(crate) const SILENT_STEREO: [u8; 13] = [
    0xff, 0xf1, 0x4c, 0x80, 0x01, 0xbf, 0xfc, 0x21, 0x10, 0x04, 0x60, 0x8c, 0x1c,
];

/// A silent frame of the same kind as this one.
pub fn silence(like: &[u8]) -> Option<&'static [u8]> {
    let (header, _) = adts_summary(like)?;
    match (header.sample_rate, header.channels) {
        (48_000, 1) => Some(&SILENT_MONO),
        (48_000, 2) => Some(&SILENT_STEREO),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn adts_frame(payload_len: usize, rate_index: u8, channels: u8) -> Vec<u8> {
        let len = payload_len + 7;
        let mut f = vec![
            0xFF,
            0xF1,
            (1 << 6) | (rate_index << 2) | (channels >> 2),
            ((channels & 3) << 6) | ((len >> 11) as u8 & 0x03),
            ((len >> 3) & 0xFF) as u8,
            (((len & 7) as u8) << 5) | 0x1F,
            0xFC,
        ];
        f.extend(std::iter::repeat_n(0xAB, payload_len));
        f
    }

    #[test]
    fn splits_nal_units_with_mixed_start_codes() {
        let data = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9,
        ];
        let units: Vec<_> = nal_units(&data).collect();
        assert_eq!(
            units,
            vec![&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 9][..]]
        );
        assert!(is_keyframe(Codec::H264, &data));
        assert!(has_parameter_sets(Codec::H264, &data));
        assert_eq!(
            parameter_sets(Codec::H264, &data),
            vec![0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3]
        );
        assert!(!is_keyframe(Codec::H264, &[0, 0, 1, 0x41, 7]));
    }

    #[test]
    fn detects_hevc_irap() {
        // NAL type 19 (IDR_W_RADL) => first byte 19 << 1 = 0x26.
        assert!(is_keyframe(Codec::Hevc, &[0, 0, 1, 0x26, 0x01, 0xAA]));
        // NAL type 1 (TRAIL_R) => 0x02.
        assert!(!is_keyframe(Codec::Hevc, &[0, 0, 1, 0x02, 0x01, 0xAA]));
        assert!(has_parameter_sets(Codec::Hevc, &[0, 0, 1, 0x40, 0x01]));
    }

    #[test]
    fn parses_adts_headers_and_stream() {
        let f = adts_frame(100, 3, 2);
        let h = AdtsHeader::parse(&f).unwrap();
        assert_eq!((h.sample_rate, h.channels, h.frame_length), (48000, 2, 107));
        assert_eq!(h.configuration(), [0x11, 0x90]);
        let mut two = f.clone();
        two.extend(adts_frame(50, 3, 2));
        assert_eq!(adts_summary(&two).unwrap().1, 2048);

        let mut s = AdtsSplitter::default();
        s.push(&[0x00, 0x13]);
        s.push(&two[..60]);
        assert!(s.next_frame().is_none());
        s.push(&two[60..]);
        assert_eq!(s.next_frame().unwrap().1.len(), 107);
        assert_eq!(s.next_frame().unwrap().1.len(), 57);
        assert!(s.next_frame().is_none());
    }
}
