//! A ZIP with files stored as they are, because videos do not get any smaller. Every program can
//! open it, also when it is larger than 4 GB. Only such archives are read: without packing no
//! small archive can turn into a big one.
use flate2::Crc;
use medalcraft_core::{Error, Result};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

/// Longest list of files at the end; about 100 bytes for each of them.
const LONGEST_LIST: u64 = 4 << 20;
const COPY: usize = 1 << 20;
/// Version 4.5, the first one with files above 4 GB.
const VERSION: u16 = 45;
const NAMES_IN_UTF8: u16 = 0x0800;
/// 1 January 1980: the dates of the clips are in their description.
const NO_DATE: u16 = 0x21;
/// The real number is in the extra part.
const MOVED: u32 = u32::MAX;

fn broken() -> Error {
    Error::Format("the archive is damaged".into())
}

/// Told how many bytes were copied; an error stops the work.
pub type Step<'a> = &'a mut dyn FnMut(u64) -> Result<()>;

/// Copies exactly this many bytes and returns their sum.
fn copy(from: &mut dyn Read, to: &mut dyn Write, size: u64, step: Step) -> Result<u32> {
    let mut buffer = vec![0; COPY.min(size as usize + 1)];
    let (mut crc, mut left) = (Crc::new(), size);
    while left > 0 {
        let part = buffer.len().min(usize::try_from(left).unwrap_or(COPY));
        let read = match from.read(&mut buffer[..part]) {
            Ok(0) => return Err(Error::format("the file ended too early")),
            Ok(read) => read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        crc.update(&buffer[..read]);
        to.write_all(&buffer[..read])?;
        left -= read as u64;
        step(read as u64)?;
    }
    Ok(crc.sum())
}

pub struct Writer {
    file: File,
    at: u64,
    list: Vec<u8>,
    count: u64,
}

impl Writer {
    /// `file` is new and empty.
    pub fn new(file: File) -> Self {
        Self {
            file,
            at: 0,
            list: Vec::new(),
            count: 0,
        }
    }

    pub fn add(&mut self, name: &str, size: u64, data: &mut dyn Read, step: Step) -> Result<()> {
        let length = u16::try_from(name.len()).map_err(|_| broken())?;
        // The same fields stand before the data and in the list; the sum is known at the end.
        let fields = |crc: u32, extra: u16| {
            let mut fields = Vec::new();
            for n in [VERSION, NAMES_IN_UTF8, 0, 0, NO_DATE] {
                fields.extend(n.to_le_bytes());
            }
            for n in [crc, MOVED, MOVED] {
                fields.extend(n.to_le_bytes());
            }
            fields.extend([length.to_le_bytes(), extra.to_le_bytes()].concat());
            fields
        };
        let sizes = [size.to_le_bytes(), size.to_le_bytes()].concat();
        let header = |crc| {
            let extra = [&1u16.to_le_bytes()[..], &16u16.to_le_bytes(), &sizes].concat();
            [b"PK\x03\x04", &fields(crc, 20)[..], name.as_bytes(), &extra].concat()
        };
        let begin = self.at;
        self.file.write_all(&header(0))?;
        let crc = copy(data, &mut self.file, size, step)?;
        self.at += header(0).len() as u64 + size;
        self.file.seek(SeekFrom::Start(begin))?;
        self.file.write_all(&header(crc))?;
        self.file.seek(SeekFrom::Start(self.at))?;

        self.list.extend(b"PK\x01\x02");
        self.list.extend(VERSION.to_le_bytes());
        self.list.extend(fields(crc, 28));
        // Comment, disk and attributes
        self.list.extend([0; 10]);
        self.list.extend(MOVED.to_le_bytes());
        self.list.extend(name.as_bytes());
        self.list
            .extend([1u16.to_le_bytes(), 24u16.to_le_bytes()].concat());
        self.list.extend(sizes);
        self.list.extend(begin.to_le_bytes());
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        let mut end = self.list;
        let (list, after) = (end.len() as u64, self.at + end.len() as u64);
        end.extend(b"PK\x06\x06");
        end.extend(44u64.to_le_bytes());
        end.extend([VERSION.to_le_bytes(), VERSION.to_le_bytes()].concat());
        end.extend([0; 8]);
        for n in [self.count, self.count, list, self.at] {
            end.extend(n.to_le_bytes());
        }
        end.extend(b"PK\x06\x07\0\0\0\0");
        end.extend(after.to_le_bytes());
        end.extend(1u32.to_le_bytes());
        end.extend(b"PK\x05\x06\0\0\0\0");
        end.extend([0xFF; 12]);
        end.extend([0, 0]);
        self.file.write_all(&end)?;
        Ok(self.file.sync_all()?)
    }
}

struct Entry {
    name: String,
    size: u64,
    crc: u32,
    at: u64,
}

pub struct Reader {
    file: File,
    entries: Vec<Entry>,
}

fn at<const N: usize>(bytes: &[u8], place: usize) -> Result<[u8; N]> {
    let part = bytes.get(place..).and_then(|b| b.first_chunk());
    part.copied().ok_or_else(broken)
}

fn short(bytes: &[u8], place: usize) -> Result<usize> {
    at(bytes, place).map(|b| u16::from_le_bytes(b).into())
}

fn long(bytes: &[u8], place: usize) -> Result<u32> {
    at(bytes, place).map(u32::from_le_bytes)
}

fn huge(bytes: &[u8], place: usize) -> Result<u64> {
    at(bytes, place).map(u64::from_le_bytes)
}

/// The part with large numbers among the extra ones.
fn large(mut extra: &[u8]) -> Result<&[u8]> {
    while !extra.is_empty() {
        let end = 4 + short(extra, 2)?;
        let part = extra.get(4..end).ok_or_else(broken)?;
        if short(extra, 0)? == 1 {
            return Ok(part);
        }
        extra = &extra[end..];
    }
    Err(broken())
}

fn read_entry(rest: &[u8]) -> Result<(Entry, usize)> {
    if !rest.starts_with(b"PK\x01\x02") {
        return Err(broken());
    }
    let name = 46..46 + short(rest, 28)?;
    let extra = name.end..name.end + short(rest, 30)?;
    let next = extra.end + short(rest, 32)?;
    let mut numbers = [20, 24, 42].map(|place| long(rest, place));
    // Each number of four bytes that did not fit is there, in this order.
    let (mut place, mut full) = (0, [0; 3]);
    for (from, i) in [(1, 0), (0, 1), (2, 2)] {
        let number = std::mem::replace(&mut numbers[from], Ok(0))?;
        full[i] = number.into();
        if number == MOVED {
            let part = large(rest.get(extra.clone()).ok_or_else(broken)?)?;
            full[i] = huge(part, place)?;
            place += 8;
        }
    }
    let [size, packed, begin] = full;
    let encrypted = short(rest, 8)? & 1 == 1;
    if short(rest, 10)? != 0 || size != packed || encrypted {
        return Err(Error::unsupported("a packed archive"));
    }
    let name = rest.get(name).ok_or_else(broken)?;
    let entry = Entry {
        name: String::from_utf8_lossy(name).into_owned(),
        size,
        crc: long(rest, 16)?,
        at: begin,
    };
    Ok((entry, next))
}

impl Reader {
    pub fn new(mut file: File) -> Result<Self> {
        let length = file.metadata()?.len();
        // The last record has 22 bytes, and a comment may follow. Before it are 20 bytes that
        // lead to the larger record.
        let begin = length.saturating_sub(20 + 22 + 0xFFFF);
        file.seek(SeekFrom::Start(begin))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06");
        let end = end.ok_or_else(broken)?;
        let record = &tail[end..];
        let mut place = (
            short(record, 10)? as u64,
            u64::from(long(record, 12)?),
            u64::from(long(record, 16)?),
        );
        let way = end.checked_sub(20).map(|way| &tail[way..end]);
        if let Some(way) = way.filter(|w| w.starts_with(b"PK\x06\x07")) {
            let mut record = [0; 56];
            file.seek(SeekFrom::Start(huge(way, 8)?))?;
            file.read_exact(&mut record).map_err(|_| broken())?;
            if !record.starts_with(b"PK\x06\x06") {
                return Err(broken());
            }
            place = (huge(&record, 32)?, huge(&record, 40)?, huge(&record, 48)?);
        }
        let (count, size, start) = place;
        if size > LONGEST_LIST || count > size / 46 {
            return Err(broken());
        }
        file.seek(SeekFrom::Start(start))?;
        let mut list = vec![0; size as usize];
        file.read_exact(&mut list).map_err(|_| broken())?;
        let mut entries: Vec<Entry> = Vec::new();
        let (mut rest, mut total) = (list.as_slice(), 0u64);
        for _ in 0..count {
            let (entry, next) = read_entry(rest)?;
            total = total.checked_add(entry.size).ok_or_else(broken)?;
            entries.push(entry);
            rest = rest.get(next..).ok_or_else(broken)?;
        }
        // The same bytes under many names would also grow.
        let names: HashSet<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        if total > length || names.len() != entries.len() {
            return Err(broken());
        }
        Ok(Self { file, entries })
    }

    /// Names are only compared; nothing on the disk is named after them.
    fn find(&self, name: &str) -> Result<&Entry> {
        let entry = self.entries.iter().find(|e| e.name == name);
        entry.ok_or_else(broken)
    }

    pub fn size(&self, name: &str) -> Result<u64> {
        self.find(name).map(|e| e.size)
    }

    /// All of the file, or an error.
    pub fn copy(&mut self, name: &str, to: &mut dyn Write, step: Step) -> Result<()> {
        let entry = self.find(name)?;
        let (size, crc, begin) = (entry.size, entry.crc, entry.at);
        self.file.seek(SeekFrom::Start(begin))?;
        let mut header = [0; 30];
        self.file.read_exact(&mut header).map_err(|_| broken())?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(broken());
        }
        // The extra part may have another length here than in the list.
        let skip = short(&header, 26)? + short(&header, 28)?;
        self.file.seek(SeekFrom::Current(skip as i64))?;
        if copy(&mut self.file, to, size, step)? != crc {
            return Err(broken());
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut zip = Writer::new(File::create(&path).unwrap());
        for (name, data) in files {
            let mut data = *data;
            let size = data.len() as u64;
            zip.add(name, size, &mut data, &mut |_| Ok(())).unwrap();
        }
        zip.finish().unwrap();
        std::fs::read(path).unwrap()
    }

    fn read(bytes: &[u8], name: &str) -> Result<Vec<u8>> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, bytes).unwrap();
        let mut out = Vec::new();
        Reader::new(File::open(path)?)?.copy(name, &mut out, &mut |_| Ok(()))?;
        Ok(out)
    }

    #[test]
    fn what_goes_in_comes_out() {
        let long = b"abc".repeat(700_000);
        let good = archive(&[("a", b""), ("clips/żółw.mp4", &long), ("b", b"text")]);
        assert_eq!(read(&good, "clips/żółw.mp4").unwrap(), long);
        assert_eq!(read(&good, "a").unwrap(), b"");
        assert_eq!(read(&good, "b").unwrap(), b"text");
        assert!(read(&good, "c").is_err());
        // Damage in the data, in the list and at the end, and a part that is missing.
        for place in [5_000, good.len() - 200, good.len() - 60, good.len() - 95] {
            let mut bad = good.clone();
            bad[place] ^= 0x55;
            assert!(read(&bad, "clips/żółw.mp4").is_err(), "{place}");
        }
        for length in [0, 30, good.len() / 2, good.len() - 30] {
            assert!(read(&good[..length], "b").is_err());
        }
    }

    #[test]
    fn nothing_grows() {
        let one = archive(&[("a", &[7; 1_000])]);
        let list = one.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        let entry = |name: u8| {
            let mut entry = one[list..list + 46 + 1 + 28].to_vec();
            entry[46] = name;
            entry
        };
        // An older archive without large numbers at the end, with many names for the same data.
        let many = |names: std::ops::Range<u8>| {
            let list_of_all: Vec<u8> = names.clone().flat_map(entry).collect();
            let mut bytes = [&one[..list], &list_of_all].concat();
            bytes.extend(b"PK\x05\x06\0\0\0\0");
            bytes.extend([names.len() as u8, 0, names.len() as u8, 0]);
            bytes.extend((list_of_all.len() as u32).to_le_bytes());
            bytes.extend((list as u32).to_le_bytes());
            bytes.extend([0, 0]);
            bytes
        };
        assert_eq!(read(&many(b'a'..b'b'), "a").unwrap().len(), 1_000);
        assert!(read(&many(b'a'..b'u'), "a").is_err());
        // Packed files are not read at all.
        let mut packed = many(b'a'..b'b');
        packed[list + 10] = 8;
        assert!(read(&packed, "a").is_err());
    }
}
