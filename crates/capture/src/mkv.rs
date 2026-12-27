//! Matroska for FFmpeg's standard input. It carries AV1, which FFmpeg writes to a transport
//! stream as nameless data and cannot read back from one.
use crate::{
    av1,
    bitstream::AdtsHeader,
    ts::{CLOCK_HZ, mux::MuxPacket},
};
use medalcraft_core::{Error, Result, media::EncodedPacket};

/// One step of the time in nanoseconds: more exact than the 90 kHz clock of the packets.
const STEP_NS: u32 = 1_000;
const UNKNOWN_SIZE: [u8; 8] = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];

fn element(id: u32, content: &[u8]) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let mut out = bytes[id.leading_zeros() as usize / 8..].to_vec();
    out.extend((content.len() as u64 | 1 << 56).to_be_bytes());
    out.extend(content);
    out
}

fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

pub struct MkvMuxer {
    /// Until the first packet.
    header: Vec<u8>,
    video: Vec<bool>,
}

impl MkvMuxer {
    /// `heads`: a packet of every track; that of the video is a key frame.
    pub fn new(heads: &[&EncodedPacket]) -> Result<Self> {
        let mut tracks = Vec::new();
        for (i, head) in heads.iter().enumerate() {
            tracks.extend(track(i as u64 + 1, head)?);
        }
        let about = [
            element(0x4282, b"matroska"),
            number(0x4287, 4), // version, and the one needed to read it
            number(0x4285, 2),
        ];
        let info = [
            number(0x2A_D7B1, u64::from(STEP_NS)),
            element(0x4D80, b"MedalCraft"),
            element(0x5741, b"MedalCraft"),
        ];
        let mut header = element(0x1A45_DFA3, &about.concat());
        header.extend(0x1853_8067u32.to_be_bytes());
        header.extend(UNKNOWN_SIZE);
        header.extend(element(0x1549_A966, &info.concat()));
        header.extend(element(0x1654_AE6B, &tracks));
        Ok(Self {
            header,
            video: heads.iter().map(|p| p.codec.is_video()).collect(),
        })
    }

    /// Every packet is a cluster of its own, so its time needs no other one.
    pub fn write(&mut self, packet: MuxPacket<'_>, out: &mut Vec<u8>) {
        out.append(&mut self.header);
        let step = |ticks: u64| ticks * (1_000_000_000 / u64::from(STEP_NS)) / CLOCK_HZ;
        let mut cluster = |ticks: u64, data: &[u8]| {
            let key = u8::from(packet.keyframe) << 7;
            let place = [0x80 | (packet.stream as u8 + 1), 0, 0, key];
            let block = element(0xA3, &[&place, data].concat());
            out.extend(element(
                0x1F43_B675,
                &[number(0xE7, step(ticks)), block].concat(),
            ));
        };
        if self.video[packet.stream] {
            cluster(packet.pts, &av1::for_container(packet.data));
            return;
        }
        // Frames of AAC lose their headers here.
        let (mut rest, mut ticks) = (packet.data, packet.pts);
        while let Some(h) = AdtsHeader::parse(rest).filter(|h| h.frame_length <= rest.len()) {
            let (frame, next) = rest.split_at(h.frame_length);
            cluster(ticks, &frame[h.header_length..]);
            ticks += u64::from(h.samples()) * CLOCK_HZ / u64::from(h.sample_rate);
            rest = next;
        }
    }
}

fn track(id: u64, head: &EncodedPacket) -> Result<Vec<u8>> {
    let broken = |what: &str| Error::format(format!("{:?} without {what}", head.codec));
    let mut entry = [
        number(0xD7, id),
        number(0x73C5, id),
        number(0x9C, 0), // no lacing
        number(0x83, if head.codec.is_video() { 1 } else { 2 }),
    ]
    .concat();
    let (duration, name, private, about) = if head.codec.is_video() {
        let sequence =
            av1::Sequence::parse(&head.data.bytes()?).ok_or_else(|| broken("its header"))?;
        let size = [
            number(0xB0, u64::from(sequence.width)),
            number(0xBA, u64::from(sequence.height)),
        ];
        let duration = head.duration.as_nanos() as u64;
        let private = sequence.configuration();
        (duration, "V_AV1", private, element(0xE0, &size.concat()))
    } else {
        let h = AdtsHeader::parse(&head.data.bytes()?).ok_or_else(|| broken("its header"))?;
        let sound = [
            element(0xB5, &f64::from(h.sample_rate).to_be_bytes()),
            number(0x9F, u64::from(h.channels)),
        ];
        let duration = 1024 * 1_000_000_000 / u64::from(h.sample_rate);
        let private = h.configuration().to_vec();
        (duration, "A_AAC", private, element(0xE1, &sound.concat()))
    };
    if duration > 0 {
        entry.extend(number(0x23_E383, duration));
    }
    entry.extend(element(0x86, name.as_bytes()));
    entry.extend(element(0x63A2, &private));
    entry.extend(about);
    Ok(element(0xAE, &entry))
}
