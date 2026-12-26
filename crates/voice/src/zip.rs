//! Reads the few files that are wanted out of a ZIP. Nothing gets a name from the archive.
use flate2::{Crc, read::DeflateDecoder};
use medalcraft_core::{Error, Result};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Component, Path},
};

/// A few kilobytes for the archives in use.
const LIST: u64 = 1 << 20;

fn broken() -> Error {
    Error::Format("the archive is damaged".into())
}

struct Entry {
    name: String,
    packed: bool,
    crc: u32,
    size: u64,
    unpacked: u64,
    at: u64,
}

fn at<const N: usize>(bytes: &[u8], place: usize) -> Result<[u8; N]> {
    let end = place.checked_add(N).ok_or_else(broken)?;
    let part = bytes.get(place..end).ok_or_else(broken)?;
    part.try_into().map_err(|_| broken())
}

fn short(bytes: &[u8], place: usize) -> Result<usize> {
    at(bytes, place).map(|b| u16::from_le_bytes(b).into())
}

fn long(bytes: &[u8], place: usize) -> Result<u32> {
    at(bytes, place).map(u32::from_le_bytes)
}

/// The list at the end, for archives below 4 GB.
fn list(file: &mut File) -> Result<Vec<Entry>> {
    let length = file.metadata()?.len();
    // The last record has 22 bytes, and a comment may follow.
    file.seek(SeekFrom::Start(length.saturating_sub(22 + 0xFFFF)))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06");
    let end = &tail[end.ok_or_else(broken)?..];
    let (count, size, start) = (short(end, 10)?, long(end, 12)?, long(end, 16)?);
    if u64::from(size) > LIST {
        return Err(broken());
    }
    file.seek(SeekFrom::Start(start.into()))?;
    let mut list = vec![0; size as usize];
    file.read_exact(&mut list)?;
    let mut entries = Vec::new();
    let mut rest = list.as_slice();
    for _ in 0..count {
        if !rest.starts_with(b"PK\x01\x02") {
            return Err(broken());
        }
        let name = 46..46 + short(rest, 28)?;
        let next = name.end + short(rest, 30)? + short(rest, 32)?;
        entries.push(Entry {
            packed: match short(rest, 10)? {
                0 => false,
                8 => true,
                _ => return Err(broken()),
            },
            crc: long(rest, 16)?,
            size: long(rest, 20)?.into(),
            unpacked: long(rest, 24)?.into(),
            at: long(rest, 42)?.into(),
            name: String::from_utf8_lossy(rest.get(name).ok_or_else(broken)?).into_owned(),
        });
        rest = rest.get(next..).ok_or_else(broken)?;
    }
    Ok(entries)
}

/// Counts the sum of what goes through.
struct Summed<W>(W, Crc);

impl<W: Write> Write for Summed<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.0.write(bytes)?;
        self.1.update(&bytes[..written]);
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Writes the wanted files, (name in the archive, path in `folder`), all of them or an error.
pub fn unpack(mut archive: File, wanted: &[(String, &str)], folder: &Path) -> Result<()> {
    let entries = list(&mut archive)?;
    for (name, path) in wanted {
        let inside = |c| matches!(c, Component::Normal(_));
        if !Path::new(path).components().all(inside) {
            return Err(broken());
        }
        let entry = entries.iter().find(|e| e.name == *name);
        let entry = entry.ok_or_else(broken)?;
        // Its own header repeats the name; the extra part may have another length there.
        archive.seek(SeekFrom::Start(entry.at))?;
        let mut header = [0; 30];
        archive.read_exact(&mut header)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(broken());
        }
        let skip = short(&header, 26)? + short(&header, 28)?;
        archive.seek(SeekFrom::Current(skip as i64))?;
        let data = (&mut archive).take(entry.size);
        let path = folder.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = Summed(File::create(&path)?, Crc::new());
        // One byte more shows that there is too much.
        let most = entry.unpacked + 1;
        let written = if entry.packed {
            io::copy(&mut DeflateDecoder::new(data).take(most), &mut out)
        } else {
            io::copy(&mut data.take(most), &mut out)
        };
        if written? != entry.unpacked || out.1.sum() != entry.crc {
            return Err(broken());
        }
        out.0.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};

    /// (name, contents, packed)
    fn zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, text, packed) in files {
            let mut crc = Crc::new();
            crc.update(text);
            let mut data = text.to_vec();
            if *packed {
                let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
                e.write_all(text).unwrap();
                data = e.finish().unwrap();
            }
            let mut fields = Vec::new();
            for n in [20_u16, 0, if *packed { 8 } else { 0 }, 0, 0] {
                fields.extend(n.to_le_bytes());
            }
            for n in [crc.sum(), data.len() as u32, text.len() as u32] {
                fields.extend(n.to_le_bytes());
            }
            fields.extend((name.len() as u16).to_le_bytes());
            let place = out.len() as u32;
            // The extra part is only in the header of the file.
            out.extend(
                [
                    &b"PK\x03\x04"[..],
                    &fields,
                    &[3, 0],
                    name.as_bytes(),
                    b"abc",
                ]
                .concat(),
            );
            out.extend(data);
            list.extend([&b"PK\x01\x02\x14\x00"[..], &fields, &[0; 12]].concat());
            list.extend(place.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let (size, place) = (list.len() as u32, out.len() as u32);
        out.extend(list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend([size.to_le_bytes(), place.to_le_bytes()].concat());
        out.extend([0, 0]);
        out
    }

    fn unpacked(bytes: &[u8], wanted: &[(&str, &str)]) -> (Result<()>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, bytes).unwrap();
        let wanted: Vec<_> = wanted.iter().map(|(a, b)| ((*a).to_owned(), *b)).collect();
        let folder = dir.path().join("out/in");
        (unpack(File::open(path).unwrap(), &wanted, &folder), dir)
    }

    #[test]
    fn takes_only_what_is_wanted() {
        let long = b"abc".repeat(5000);
        let bytes = zip(&[
            ("a/", b"", false),
            ("a/b/c.txt", &long, true),
            ("a/plain", b"text", false),
            ("a/other", b"no", false),
        ]);
        let wanted = [("a/b/c.txt", "b/c.txt"), ("a/plain", "plain")];
        let (done, dir) = unpacked(&bytes, &wanted);
        done.unwrap();
        let out = dir.path().join("out/in");
        assert_eq!(std::fs::read(out.join("b/c.txt")).unwrap(), long);
        assert_eq!(std::fs::read(out.join("plain")).unwrap(), b"text");
        assert_eq!(std::fs::read_dir(out).unwrap().count(), 2);
        assert!(unpacked(&bytes, &[("a/none", "none")]).0.is_err());
    }

    #[test]
    fn nothing_gets_out_of_the_folder() {
        for name in ["../evil", "a/../../evil", "/evil", "C:\\evil", ".."] {
            let bytes = zip(&[(name, b"x", false), ("good", b"y", false)]);
            // A name from the archive is only compared.
            let (done, dir) = unpacked(&bytes, &[("good", "good")]);
            done.unwrap();
            assert!(!dir.path().join("evil").exists() && !dir.path().join("out/evil").exists());
            if cfg!(windows) || !name.contains('\\') {
                assert!(unpacked(&bytes, &[(name, name)]).0.is_err(), "{name}");
            }
        }
    }

    #[test]
    fn damage_is_seen() {
        let good = zip(&[("a", &b"text ".repeat(100), true)]);
        for place in [0, 14, 40, good.len() - 53, good.len() - 20] {
            let mut bytes = good.clone();
            bytes[place] ^= 0x55;
            let done = unpacked(&bytes, &[("a", "a")]).0;
            // The sum in the header of the file itself is not read.
            assert!(done.is_err() || place == 14, "{place}");
        }
        for length in [0, 10, good.len() / 2] {
            assert!(unpacked(&good[..length], &[("a", "a")]).0.is_err());
        }
    }
}
