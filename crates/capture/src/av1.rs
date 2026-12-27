//! AV1 elementary stream: open bitstream units (OBU) and the sequence header.
//! One packet holds one temporal unit: everything needed to show one picture.
use medalcraft_core::video::Light;

const SEQUENCE_HEADER: u8 = 1;
const TEMPORAL_DELIMITER: u8 = 2;
const METADATA: u8 = 5;
const FRAME_HEADER: u8 = 3;
const FRAME: u8 = 6;
const HAS_SIZE: u8 = 0x02;

struct Obu<'a> {
    kind: u8,
    /// One byte, or two with the layer of the picture.
    header: &'a [u8],
    payload: &'a [u8],
}

impl Obu<'_> {
    /// With its size, which the last unit of a packet may leave out.
    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.header[0] | HAS_SIZE);
        out.extend(&self.header[1..]);
        let mut size = self.payload.len();
        while size >= 0x80 {
            out.push(size as u8 | 0x80);
            size >>= 7;
        }
        out.push(size as u8);
        out.extend(self.payload);
    }
}

/// Value and the number of its bytes.
fn leb128(data: &[u8]) -> Option<(usize, usize)> {
    let mut value = 0u64;
    for (i, byte) in data.iter().take(8).enumerate() {
        value |= u64::from(byte & 0x7F) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((usize::try_from(value).ok()?, i + 1));
        }
    }
    None
}

/// Stops at the first broken unit.
fn obus(mut data: &[u8]) -> impl Iterator<Item = Obu<'_>> {
    std::iter::from_fn(move || {
        let first = *data.first()?;
        if first & 0x80 != 0 {
            return None;
        }
        let (header, rest) = data.split_at_checked(1 + usize::from(first >> 2 & 1))?;
        let (size, skip) = if first & HAS_SIZE != 0 {
            leb128(rest)?
        } else {
            (rest.len(), 0)
        };
        let (payload, next) = rest[skip..].split_at_checked(size)?;
        data = next;
        Some(Obu {
            kind: first >> 3 & 0x0F,
            header,
            payload,
        })
    })
}

/// Decoding can start here: the first picture of the unit is a shown key frame.
pub fn is_keyframe(unit: &[u8]) -> bool {
    let picture = obus(unit).find(|o| matches!(o.kind, FRAME_HEADER | FRAME));
    // show_existing_frame = 0, frame_type = KEY_FRAME, show_frame = 1.
    picture.is_some_and(|o| o.payload.first().is_some_and(|b| b & 0xF0 == 0x10))
}

/// The sequence header as a unit with its size; empty when there is none.
pub fn sequence_header(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(header) = obus(unit).find(|o| o.kind == SEQUENCE_HEADER) {
        header.write(&mut out);
    }
    out
}

/// The light of HDR10 behind the sequence header.
pub fn with_light(unit: &[u8], light: &Light) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len() + 64);
    let fixed = |v: f32, bits: u32| (v * (1u32 << bits) as f32).round();
    // Each begins with its kind and ends with one bit of 1.
    let mut brightest = vec![1];
    brightest.extend((light.peak as u16).to_be_bytes());
    brightest.extend((light.full as u16).to_be_bytes());
    brightest.push(0x80);
    let mut screen = vec![2];
    for v in light.colours.iter().flatten() {
        screen.extend((fixed(*v, 16) as u16).to_be_bytes());
    }
    screen.extend((fixed(light.peak, 8) as u32).to_be_bytes());
    screen.extend((fixed(light.darkest, 14) as u32).to_be_bytes());
    screen.push(0x80);
    for obu in obus(unit) {
        obu.write(&mut out);
        if obu.kind == SEQUENCE_HEADER {
            for payload in [&brightest, &screen] {
                let header = &[METADATA << 3];
                Obu {
                    kind: METADATA,
                    header,
                    payload,
                }
                .write(&mut out);
            }
        }
    }
    out
}

/// As a container wants it: every unit has a size and there are no temporal delimiters.
pub fn for_container(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len() + 8);
    for obu in obus(unit).filter(|o| o.kind != TEMPORAL_DELIMITER) {
        obu.write(&mut out);
    }
    out
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    fn flag(&mut self) -> Option<bool> {
        self.read(1).map(|b| b == 1)
    }
}

/// What a container says about the stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequence {
    pub width: u32,
    pub height: u32,
    profile: u8,
    level: u8,
    tier: bool,
    high_bit_depth: bool,
    twelve_bit: bool,
    monochrome: bool,
    subsampling: (bool, bool),
    chroma_position: u8,
    /// The header itself.
    unit: Vec<u8>,
}

impl Sequence {
    /// `sequence_header_obu()` of the AV1 specification, 5.5.
    pub fn parse(unit: &[u8]) -> Option<Self> {
        let header = obus(unit).find(|o| o.kind == SEQUENCE_HEADER)?;
        let mut s = Self::default();
        header.write(&mut s.unit);
        let mut b = Bits {
            data: header.payload,
            at: 0,
        };
        s.profile = b.read(3)? as u8;
        b.flag()?; // still_picture
        let reduced = b.flag()?;
        if reduced {
            s.level = b.read(5)? as u8;
        } else {
            s.points(&mut b)?;
        }
        let (wide, high) = (b.read(4)? + 1, b.read(4)? + 1);
        (s.width, s.height) = (b.read(wide)? + 1, b.read(high)? + 1);
        if !reduced && b.flag()? {
            b.read(4 + 3)?; // lengths of the frame identifiers
        }
        b.read(3)?; // 128x128 blocks, filter_intra, intra_edge_filter
        if !reduced {
            b.read(4)?; // interintra, masked compound, warped motion, dual filter
            let order_hint = b.flag()?;
            if order_hint {
                b.read(2)?; // joint compound, reference motion vectors
            }
            // A tool that every picture chooses for itself counts as switched on.
            let screen_content = b.flag()? || b.flag()?;
            if screen_content && !b.flag()? {
                b.flag()?; // seq_force_integer_mv
            }
            if order_hint {
                b.read(3)?;
            }
        }
        b.read(3)?; // super-resolution, CDEF, loop restoration
        s.color(&mut b)?;
        Some(s)
    }

    /// Operating points; the first one is the whole stream.
    fn points(&mut self, b: &mut Bits) -> Option<()> {
        let mut delay_bits = None;
        if b.flag()? {
            b.read(32)?;
            b.read(32)?;
            if b.flag()? {
                // num_ticks_per_picture, a number of a variable length
                let mut zeros = 0;
                while !b.flag()? {
                    zeros += 1;
                }
                if zeros < 32 {
                    b.read(zeros)?;
                }
            }
            if b.flag()? {
                delay_bits = Some(b.read(5)? + 1);
                b.read(32)?;
                b.read(5 + 5)?;
            }
        }
        let display_delay = b.flag()?;
        for point in 0..=b.read(5)? {
            b.read(12)?;
            let level = b.read(5)? as u8;
            let tier = level > 7 && b.flag()?;
            if point == 0 {
                (self.level, self.tier) = (level, tier);
            }
            if let Some(bits) = delay_bits
                && b.flag()?
            {
                b.read(bits)?;
                b.read(bits)?;
                b.flag()?;
            }
            if display_delay && b.flag()? {
                b.read(4)?;
            }
        }
        Some(())
    }

    fn color(&mut self, b: &mut Bits) -> Option<()> {
        self.high_bit_depth = b.flag()?;
        self.twelve_bit = self.profile == 2 && self.high_bit_depth && b.flag()?;
        self.monochrome = self.profile != 1 && b.flag()?;
        let described = b.flag()?;
        let color = if described { b.read(24)? } else { 0x02_02_02 };
        if self.monochrome {
            self.subsampling = (true, true);
            return Some(());
        }
        // BT.709 primaries, sRGB transfer and no matrix: always full chroma.
        if color == 0x01_0D_00 {
            return Some(());
        }
        b.flag()?; // color_range
        self.subsampling = match self.profile {
            0 => (true, true),
            1 => (false, false),
            _ if self.twelve_bit => {
                let x = b.flag()?;
                (x, x && b.flag()?)
            }
            _ => (true, false),
        };
        if self.subsampling == (true, true) {
            self.chroma_position = b.read(2)? as u8;
        }
        Some(())
    }

    /// Decoders can go on from one to the other: the same size and the same kind of colours.
    pub fn same_picture(&self, other: &Self) -> bool {
        let look = |s: &Self| {
            let bits = (s.high_bit_depth, s.twelve_bit, s.monochrome, s.subsampling);
            (s.width, s.height, s.profile, bits)
        };
        look(self) == look(other)
    }

    /// `AV1CodecConfigurationRecord`, the content of the `av1C` box.
    pub fn configuration(&self) -> Vec<u8> {
        let bit = |on: bool, place: u8| u8::from(on) << place;
        let mut out = vec![
            0x81, // marker and version
            self.profile << 5 | self.level,
            bit(self.tier, 7)
                | bit(self.high_bit_depth, 6)
                | bit(self.twelve_bit, 5)
                | bit(self.monochrome, 4)
                | bit(self.subsampling.0, 3)
                | bit(self.subsampling.1, 2)
                | self.chroma_position,
            0,
        ];
        out.extend(&self.unit);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
        let byte = |two: &[u8]| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap();
        digits.chunks(2).map(byte).collect()
    }

    /// 320x180, a key frame and the picture after it, from libaom 3 in FFmpeg 9.0.2.
    pub fn from_libaom() -> [Vec<u8>; 2] {
        [
            "1200 0a0b 0000 0004 3cfe ccda f900 40 32 45 1000 8400 0208 2088 0000 b455 54e3 c4b2
             7a13 f43d e2ca 2814 3206 69fd bd84 6a35 f55e 3bad ffce 36eb b7a6 1cc0 10fa c3f3 18cf
             d80f 6331 dfaa ded8 907c 0484 9e74 df1d 9b83 53",
            "1200 3217 3003 8080 fdf8 0690 0016 5965 8a04 1080 0097 f96c c7dd d0",
        ]
        .map(bytes)
    }

    /// The same from SVT-AV1, which says more in its header.
    pub fn from_svt() -> [Vec<u8>; 2] {
        [
            "1200 0a0b 0200 0004 a1e7 f662 57c8 02 3219 1000 8be0 0a28 4102 0000 03ce 0a13 707e
             5897 bab2 20e9 72dd d8",
            "1200 3214 3002 0000 0000 2a63 0000 0080 0080 00aa bc2d b040",
        ]
        .map(bytes)
    }

    #[test]
    fn tells_key_frames_of_real_encoders() {
        for [key, next] in [from_libaom(), from_svt()] {
            assert_eq!(obus(&key).map(|o| o.kind).collect::<Vec<_>>(), [2, 1, 6]);
            assert_eq!(obus(&next).map(|o| o.kind).collect::<Vec<_>>(), [2, 6]);
            assert!(is_keyframe(&key) && !is_keyframe(&next));
            assert_eq!(sequence_header(&key), key[2..15]);
            assert!(sequence_header(&next).is_empty());
            // The delimiter is all that has to go.
            assert_eq!(for_container(&key), key[2..]);
            assert_eq!(for_container(&next), next[2..]);
        }
    }

    #[test]
    fn a_unit_without_its_size_gets_one() {
        let [key, _] = from_libaom();
        let whole = for_container(&key);
        let mut bare = whole.clone();
        let picture = 13;
        bare[picture] &= !HAS_SIZE;
        bare.remove(picture + 1);
        assert!(is_keyframe(&bare));
        assert_eq!(for_container(&bare), whole);
        // A long unit has a size of two bytes, and one with a layer has two bytes of header.
        let long = [&[0x34, 0x00][..], &[7; 300]].concat();
        let sized = for_container(&long);
        assert_eq!(sized[..4], [0x36, 0x00, 0xAC, 0x02]);
        assert_eq!(for_container(&sized), sized);
    }

    #[test]
    fn describes_the_stream_as_ffmpeg_does() {
        for [key, _] in [from_libaom(), from_svt()] {
            let s = Sequence::parse(&key).unwrap();
            assert_eq!((s.width, s.height), (320, 180));
            let made = s.configuration();
            assert_eq!(made[..4], [0x81, 0x00, 0x0C, 0x00]);
            assert_eq!(made[4..], key[2..15]);
        }
    }

    #[test]
    fn broken_data_is_no_key_frame() {
        let [key, _] = from_libaom();
        for end in 0..key.len() {
            let cut = &key[..end];
            assert!(!is_keyframe(cut), "{end}");
            let _ = Sequence::parse(cut);
        }
        assert!(!is_keyframe(&[0xFF; 40]));
        assert!(!is_keyframe(&[
            0x0A, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF
        ]));
        // Shown again, an intra picture, and a key frame that is not shown yet.
        for first in [0x90, 0x50, 0x00] {
            assert!(!is_keyframe(&[0x32, 0x01, first]), "{first:x}");
        }
        assert!(Sequence::parse(&[]).is_none());
    }
}
