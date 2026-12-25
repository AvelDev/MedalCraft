//! Streaming demuxer for single-program transport streams (as produced by FFmpeg).
use super::{PACKET_SIZE, PAT_PID, SYNC_BYTE};
use std::collections::HashMap;

/// One complete PES payload (an access unit for video, one or more frames for audio).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PesPacket {
    pub pid: u16,
    pub stream_type: u8,
    /// Raw 33-bit 90 kHz timestamps.
    pub pts: Option<u64>,
    pub dts: Option<u64>,
    /// `random_access_indicator` of the first TS packet carrying this PES.
    pub random_access: bool,
    pub data: Vec<u8>,
}

#[derive(Default)]
struct PesAssembly {
    buffer: Vec<u8>,
    random_access: bool,
    expected_len: Option<usize>,
}

#[derive(Default)]
pub struct TsDemuxer {
    /// See `without_waiting`.
    eager: bool,
    carry: Vec<u8>,
    pmt_pid: Option<u16>,
    streams: HashMap<u16, u8>,
    assembling: HashMap<u16, PesAssembly>,
    /// Packets skipped while searching for sync; exposed for diagnostics.
    pub resyncs: u64,
}

impl TsDemuxer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives out a PES packet as soon as its last part is here, not with the start of the next
    /// one, which may be long after when the picture stands still. FFmpeg fills up the last
    /// part, except when the data ends exactly with it.
    pub fn without_waiting() -> Self {
        Self {
            eager: true,
            ..Self::default()
        }
    }

    /// Elementary streams announced by the PMT (PID -> stream_type).
    pub fn streams(&self) -> &HashMap<u16, u8> {
        &self.streams
    }

    /// Feed arbitrary bytes; returns every PES completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<PesPacket> {
        self.carry.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut offset = 0;
        while self.carry.len() - offset >= PACKET_SIZE {
            if self.carry[offset] != SYNC_BYTE {
                offset += 1;
                self.resyncs += 1;
                continue;
            }
            // Confirm sync with the following packet when available.
            if self.carry.len() - offset >= 2 * PACKET_SIZE
                && self.carry[offset + PACKET_SIZE] != SYNC_BYTE
            {
                offset += 1;
                self.resyncs += 1;
                continue;
            }
            let packet: [u8; PACKET_SIZE] = self.carry[offset..offset + PACKET_SIZE]
                .try_into()
                .expect("slice has packet size");
            self.handle_packet(&packet, &mut out);
            offset += PACKET_SIZE;
        }
        self.carry.drain(..offset);
        out
    }

    /// Emit PES packets that are still waiting for the next unit start (end of stream).
    pub fn flush(&mut self) -> Vec<PesPacket> {
        let pids: Vec<u16> = self.assembling.keys().copied().collect();
        let mut out = Vec::new();
        for pid in pids {
            if let Some(pes) = self.finish(pid) {
                out.push(pes);
            }
        }
        out
    }

    fn handle_packet(&mut self, p: &[u8; PACKET_SIZE], out: &mut Vec<PesPacket>) {
        if p[1] & 0x80 != 0 {
            return; // transport_error_indicator
        }
        let pusi = p[1] & 0x40 != 0;
        let pid = (u16::from(p[1] & 0x1F) << 8) | u16::from(p[2]);
        let afc = (p[3] >> 4) & 0x03;
        let mut payload_start = 4;
        let mut random_access = false;
        let mut filled_up = false;
        if afc & 0x02 != 0 {
            let af_len = usize::from(p[4]);
            if af_len > 0 && 5 + af_len <= PACKET_SIZE {
                random_access = p[5] & 0x40 != 0;
                let clock = if p[5] & 0x10 != 0 { 6 } else { 0 };
                filled_up = af_len > 1 + clock;
            }
            filled_up |= af_len == 0;
            payload_start = 5 + af_len;
        }
        if afc & 0x01 == 0 || payload_start >= PACKET_SIZE {
            return;
        }
        let payload = &p[payload_start..];
        if pid == PAT_PID {
            if pusi {
                self.parse_pat(payload);
            }
        } else if Some(pid) == self.pmt_pid {
            if pusi {
                self.parse_pmt(payload);
            }
        } else if self.streams.contains_key(&pid) {
            if pusi {
                if let Some(pes) = self.finish(pid) {
                    out.push(pes);
                }
                let expected_len = (payload.len() >= 6 && payload[..3] == [0, 0, 1])
                    .then(|| usize::from(u16::from_be_bytes([payload[4], payload[5]])))
                    .filter(|len| *len > 0)
                    .map(|len| len + 6);
                self.assembling.insert(
                    pid,
                    PesAssembly {
                        buffer: payload.to_vec(),
                        random_access,
                        expected_len,
                    },
                );
            } else if let Some(asm) = self.assembling.get_mut(&pid) {
                asm.buffer.extend_from_slice(payload);
            }
            let complete = self
                .assembling
                .get(&pid)
                .and_then(|a| a.expected_len.map(|len| a.buffer.len() >= len))
                .unwrap_or(false)
                || (self.eager && filled_up);
            if complete && let Some(pes) = self.finish(pid) {
                out.push(pes);
            }
        }
    }

    fn section(payload: &[u8]) -> Option<&[u8]> {
        let pointer = usize::from(*payload.first()?);
        let start = 1 + pointer;
        let header = payload.get(start..start + 3)?;
        let section_len = (usize::from(header[1] & 0x0F) << 8) | usize::from(header[2]);
        let section = payload.get(start..start + 3 + section_len)?;
        if section_len < 9 || super::crc32_mpeg2(section) != 0 {
            return None;
        }
        Some(section)
    }

    fn parse_pat(&mut self, payload: &[u8]) {
        let Some(section) = Self::section(payload) else {
            return;
        };
        if section[0] != 0x00 {
            return;
        }
        let entries = &section[8..section.len() - 4];
        for entry in entries.as_chunks::<4>().0 {
            let program = u16::from_be_bytes([entry[0], entry[1]]);
            if program != 0 {
                self.pmt_pid = Some((u16::from(entry[2] & 0x1F) << 8) | u16::from(entry[3]));
                return;
            }
        }
    }

    fn parse_pmt(&mut self, payload: &[u8]) {
        let Some(section) = Self::section(payload) else {
            return;
        };
        if section[0] != 0x02 || section.len() < 16 {
            return;
        }
        let info_len = (usize::from(section[10] & 0x0F) << 8) | usize::from(section[11]);
        let mut i = 12 + info_len;
        let end = section.len() - 4;
        let mut streams = HashMap::new();
        while i + 5 <= end {
            let stream_type = section[i];
            let pid = (u16::from(section[i + 1] & 0x1F) << 8) | u16::from(section[i + 2]);
            let es_info = (usize::from(section[i + 3] & 0x0F) << 8) | usize::from(section[i + 4]);
            streams.insert(pid, stream_type);
            i += 5 + es_info;
        }
        self.streams = streams;
    }

    fn finish(&mut self, pid: u16) -> Option<PesPacket> {
        let asm = self.assembling.remove(&pid)?;
        let stream_type = *self.streams.get(&pid)?;
        parse_pes(pid, stream_type, asm.random_access, asm.buffer)
    }
}

fn read_timestamp(b: &[u8]) -> u64 {
    (u64::from((b[0] >> 1) & 0x07) << 30)
        | (u64::from(b[1]) << 22)
        | (u64::from(b[2] >> 1) << 15)
        | (u64::from(b[3]) << 7)
        | u64::from(b[4] >> 1)
}

fn parse_pes(pid: u16, stream_type: u8, random_access: bool, buf: Vec<u8>) -> Option<PesPacket> {
    if buf.len() < 9 || buf[..3] != [0, 0, 1] {
        return None;
    }
    let declared = usize::from(u16::from_be_bytes([buf[4], buf[5]]));
    let flags = buf[7];
    let header_len = usize::from(buf[8]);
    let payload_start = 9 + header_len;
    if buf.len() < payload_start {
        return None;
    }
    let pts = (flags & 0x80 != 0 && header_len >= 5).then(|| read_timestamp(&buf[9..14]));
    let dts = (flags & 0xC0 == 0xC0 && header_len >= 10).then(|| read_timestamp(&buf[14..19]));
    let payload_end = if declared > 0 {
        (6 + declared).min(buf.len())
    } else {
        buf.len()
    };
    if payload_end < payload_start {
        return None;
    }
    let mut data = buf;
    data.truncate(payload_end);
    data.drain(..payload_start);
    Some(PesPacket {
        pid,
        stream_type,
        pts,
        dts: dts.or(pts),
        random_access,
        data,
    })
}
