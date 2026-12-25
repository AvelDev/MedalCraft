//! Transport stream writer for clip export. Timestamps are already rebased by the caller.
use super::{CLOCK_HZ, PACKET_SIZE, PAT_PID, SYNC_BYTE, TIMESTAMP_MODULO, crc32_mpeg2};

pub const PMT_PID: u16 = 0x1000;
pub const FIRST_ES_PID: u16 = 0x100;
const PROGRAM_NUMBER: u16 = 1;

#[derive(Clone, Debug)]
pub struct EsConfig {
    pub stream_type: u8,
    pub is_video: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MuxPacket<'a> {
    pub stream: usize,
    /// 90 kHz ticks, non-negative, already rebased.
    pub pts: u64,
    pub dts: u64,
    pub keyframe: bool,
    pub data: &'a [u8],
}

pub struct TsMuxer {
    streams: Vec<EsConfig>,
    continuity: Vec<u8>,
    pat_cc: u8,
    pmt_cc: u8,
    pcr_stream: usize,
    tables_written: bool,
}

impl TsMuxer {
    pub fn new(streams: Vec<EsConfig>) -> Self {
        let pcr_stream = streams.iter().position(|s| s.is_video).unwrap_or(0);
        Self {
            continuity: vec![0; streams.len()],
            streams,
            pat_cc: 0,
            pmt_cc: 0,
            pcr_stream,
            tables_written: false,
        }
    }

    pub fn pid(stream: usize) -> u16 {
        FIRST_ES_PID + stream as u16
    }

    /// Serialize one PES. PAT/PMT are repeated before every video keyframe.
    pub fn write(&mut self, packet: MuxPacket<'_>, out: &mut Vec<u8>) {
        let config = self.streams[packet.stream].clone();
        if !self.tables_written || (config.is_video && packet.keyframe) {
            self.write_tables(out);
            self.tables_written = true;
        }
        let pes = build_pes(&config, packet);
        let pid = Self::pid(packet.stream);
        let pcr = (packet.stream == self.pcr_stream).then(|| {
            // PCR runs slightly ahead of decode time so the decoder buffer never starves.
            packet.dts.saturating_sub(CLOCK_HZ / 10)
        });
        let mut offset = 0;
        let mut first = true;
        while offset < pes.len() {
            let mut ts = [0xFFu8; PACKET_SIZE];
            ts[0] = SYNC_BYTE;
            ts[1] = (if first { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1F);
            ts[2] = pid as u8;
            let cc = &mut self.continuity[packet.stream];
            let mut adaptation = Vec::new();
            if first && (pcr.is_some() || (packet.keyframe && config.is_video)) {
                let mut flags = 0u8;
                if packet.keyframe && config.is_video {
                    flags |= 0x40;
                }
                adaptation.push(flags);
                if let Some(pcr) = pcr {
                    adaptation[0] |= 0x10;
                    let base = pcr % TIMESTAMP_MODULO;
                    adaptation.extend_from_slice(&[
                        (base >> 25) as u8,
                        (base >> 17) as u8,
                        (base >> 9) as u8,
                        (base >> 1) as u8,
                        (((base & 1) as u8) << 7) | 0x7E,
                        0x00,
                    ]);
                }
            }
            let remaining = pes.len() - offset;
            let mut header_len = 4 + if adaptation.is_empty() {
                0
            } else {
                1 + adaptation.len()
            };
            let mut room = PACKET_SIZE - header_len;
            if remaining < room {
                // Stuff with an adaptation field so the payload ends the packet exactly.
                let stuffing = room - remaining;
                if adaptation.is_empty() {
                    if stuffing == 1 {
                        adaptation = Vec::new(); // length byte only (af_len = 0)
                    } else {
                        adaptation.push(0x00);
                        adaptation.extend(std::iter::repeat_n(0xFF, stuffing - 2));
                    }
                    header_len = 4 + stuffing;
                } else {
                    adaptation.extend(std::iter::repeat_n(0xFF, stuffing));
                    header_len += stuffing;
                }
                room = remaining;
                ts[3] = 0x30 | *cc;
                ts[4] = (header_len - 5) as u8;
                ts[5..5 + adaptation.len()].copy_from_slice(&adaptation);
            } else if adaptation.is_empty() {
                ts[3] = 0x10 | *cc;
            } else {
                ts[3] = 0x30 | *cc;
                ts[4] = adaptation.len() as u8;
                ts[5..5 + adaptation.len()].copy_from_slice(&adaptation);
            }
            ts[header_len..header_len + room].copy_from_slice(&pes[offset..offset + room]);
            *cc = (*cc + 1) & 0x0F;
            out.extend_from_slice(&ts);
            offset += room;
            first = false;
        }
    }

    fn write_tables(&mut self, out: &mut Vec<u8>) {
        let mut pat = vec![0x00, 0xB0, 0x00];
        pat.extend_from_slice(&1u16.to_be_bytes()); // transport_stream_id
        pat.extend_from_slice(&[0xC1, 0x00, 0x00]);
        pat.extend_from_slice(&PROGRAM_NUMBER.to_be_bytes());
        pat.extend_from_slice(&(0xE000 | PMT_PID).to_be_bytes());
        let cc = self.pat_cc;
        self.pat_cc = (cc + 1) & 0x0F;
        write_section(out, PAT_PID, cc, pat);

        let mut pmt = vec![0x02, 0xB0, 0x00];
        pmt.extend_from_slice(&PROGRAM_NUMBER.to_be_bytes());
        pmt.extend_from_slice(&[0xC1, 0x00, 0x00]);
        pmt.extend_from_slice(&(0xE000 | Self::pid(self.pcr_stream)).to_be_bytes());
        pmt.extend_from_slice(&[0xF0, 0x00]); // program_info_length = 0
        for (i, s) in self.streams.iter().enumerate() {
            pmt.push(s.stream_type);
            pmt.extend_from_slice(&(0xE000 | Self::pid(i)).to_be_bytes());
            pmt.extend_from_slice(&[0xF0, 0x00]);
        }
        let cc = self.pmt_cc;
        self.pmt_cc = (cc + 1) & 0x0F;
        write_section(out, PMT_PID, cc, pmt);
    }
}

fn write_section(out: &mut Vec<u8>, pid: u16, cc: u8, mut section: Vec<u8>) {
    let len = section.len() - 3 + 4;
    section[1] = 0xB0 | ((len >> 8) as u8 & 0x0F);
    section[2] = len as u8;
    let crc = crc32_mpeg2(&section);
    section.extend_from_slice(&crc.to_be_bytes());
    let mut ts = [0xFFu8; PACKET_SIZE];
    ts[0] = SYNC_BYTE;
    ts[1] = 0x40 | ((pid >> 8) as u8 & 0x1F);
    ts[2] = pid as u8;
    ts[3] = 0x10 | cc;
    ts[4] = 0; // pointer_field
    ts[5..5 + section.len()].copy_from_slice(&section);
    out.extend_from_slice(&ts);
}

fn write_timestamp(out: &mut Vec<u8>, prefix: u8, ts: u64) {
    let ts = ts % TIMESTAMP_MODULO;
    out.push((prefix << 4) | (((ts >> 30) as u8 & 0x07) << 1) | 1);
    out.push((ts >> 22) as u8);
    out.push((((ts >> 15) as u8) << 1) | 1);
    out.push((ts >> 7) as u8);
    out.push(((ts as u8) << 1) | 1);
}

fn build_pes(config: &EsConfig, p: MuxPacket<'_>) -> Vec<u8> {
    let with_dts = p.dts != p.pts;
    let header_data_len = if with_dts { 10 } else { 5 };
    let stream_id = if config.is_video { 0xE0 } else { 0xC0 };
    let mut pes = Vec::with_capacity(p.data.len() + 19);
    pes.extend_from_slice(&[0, 0, 1, stream_id]);
    let len = 3 + header_data_len + p.data.len();
    let declared = if len <= usize::from(u16::MAX) && !config.is_video {
        len as u16
    } else {
        0
    };
    pes.extend_from_slice(&declared.to_be_bytes());
    pes.push(0x84); // '10' marker + data_alignment_indicator
    pes.push(if with_dts { 0xC0 } else { 0x80 });
    pes.push(header_data_len as u8);
    write_timestamp(&mut pes, if with_dts { 0x3 } else { 0x2 }, p.pts);
    if with_dts {
        write_timestamp(&mut pes, 0x1, p.dts);
    }
    pes.extend_from_slice(p.data);
    pes
}

#[cfg(test)]
mod tests {
    use super::super::demux::TsDemuxer;
    use super::super::{STREAM_TYPE_AAC_ADTS, STREAM_TYPE_H264};
    use super::*;

    #[test]
    fn round_trips_through_demuxer() {
        let mut mux = TsMuxer::new(vec![
            EsConfig {
                stream_type: STREAM_TYPE_H264,
                is_video: true,
            },
            EsConfig {
                stream_type: STREAM_TYPE_AAC_ADTS,
                is_video: false,
            },
        ]);
        let big: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let small = [7u8; 10];
        let exact = [9u8; 184 - 19]; // video PES header with DTS is 19 bytes
        let mut out = Vec::new();
        let inputs = [
            (0, 90_000u64, 90_000u64, true, &big[..]),
            (1, 90_500, 90_500, true, &small[..]),
            (0, 93_000, 91_500, false, &exact[..]),
            (1, 92_420, 92_420, true, &small[..1]),
            (0, 96_000, 95_000, false, &small[..]),
        ];
        for (stream, pts, dts, keyframe, data) in inputs {
            mux.write(
                MuxPacket {
                    stream,
                    pts,
                    dts,
                    keyframe,
                    data,
                },
                &mut out,
            );
        }
        assert_eq!(out.len() % PACKET_SIZE, 0);
        let mut demux = TsDemuxer::new();
        let mut got = Vec::new();
        for chunk in out.chunks(1000) {
            got.extend(demux.push(chunk));
        }
        got.extend(demux.flush());
        assert_eq!(demux.resyncs, 0);
        got.sort_by_key(|p| (p.dts, p.pid));
        let mut expected: Vec<_> = inputs.iter().collect();
        expected.sort_by_key(|i| (i.2, TsMuxer::pid(i.0)));
        assert_eq!(got.len(), expected.len());
        for (g, e) in got.iter().zip(expected) {
            assert_eq!(g.pid, TsMuxer::pid(e.0));
            assert_eq!(g.pts, Some(e.1));
            assert_eq!(g.dts, Some(e.2));
            assert_eq!(g.data, e.4);
            if e.0 == 0 {
                assert_eq!(g.random_access, e.3);
            }
        }
    }

    #[test]
    fn a_standing_picture_does_not_wait_for_the_next_one() {
        let mut mux = TsMuxer::new(vec![EsConfig {
            stream_type: STREAM_TYPE_H264,
            is_video: true,
        }]);
        let mut demux = TsDemuxer::without_waiting();
        for size in [1usize, 5_000, 70_000] {
            let data = vec![5u8; size];
            let mut out = Vec::new();
            let pts = size as u64;
            let packet = MuxPacket {
                stream: 0,
                pts,
                dts: pts,
                keyframe: true,
                data: &data,
            };
            mux.write(packet, &mut out);
            let got = demux.push(&out);
            assert_eq!((got.len(), got[0].data.len()), (1, size));
        }
    }

    #[test]
    fn single_byte_stuffing_is_valid() {
        let mut mux = TsMuxer::new(vec![EsConfig {
            stream_type: STREAM_TYPE_AAC_ADTS,
            is_video: false,
        }]);
        // Audio-only stream carries the PCR: the first TS packet holds 176 payload bytes
        // (4 header + 8 adaptation). PES = 14 header + 345 data = 359 bytes, so the
        // second packet needs exactly one stuffing byte.
        let data = vec![1u8; 345];
        let mut out = Vec::new();
        mux.write(
            MuxPacket {
                stream: 0,
                pts: 1000,
                dts: 1000,
                keyframe: true,
                data: &data,
            },
            &mut out,
        );
        let mut demux = TsDemuxer::new();
        let got = demux.push(&out);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, data);
    }
}
