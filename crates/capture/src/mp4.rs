//! A finished recording keeps only the tracks in which something was heard, with the names of
//! the programs, which are not known when the file begins. Only the index of the file is
//! written again; hours of picture and sound stay where they are.
use medalcraft_core::{
    Error, Result,
    media::{SILENT_FRAME, Sound, TrackId, sound_order},
    programs::{Program, TrackNames},
};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

/// Frames in MP4 have no header of their own.
const SILENT: u32 = SILENT_FRAME as u32 - 7;
/// An index of a day of recording has about 200 MB.
const LARGEST: u64 = 1 << 30;

fn number(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// Boxes one after another: type and the whole box.
fn boxes(mut b: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let size = number(b, 0)? as usize;
        let kind = *b.get(4..)?.first_chunk()?;
        if size < 8 || size > b.len() {
            return None;
        }
        out.push((kind, &b[..size]));
        b = &b[size..];
    }
    Some(out)
}

fn make(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = (content.len() + 8) as u32;
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// The box at the end of a path of types.
fn find<'a>(whole: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(whole, |b, kind| {
        let all = boxes(&b[8..])?;
        all.into_iter().find(|(k, _)| k == *kind).map(|(_, b)| b)
    })
}

/// The same box with other boxes in it.
fn change(
    whole: &[u8],
    mut each: impl FnMut(&[u8; 4], &[u8]) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut content = Vec::with_capacity(whole.len());
    for (kind, b) in boxes(&whole[8..])? {
        match each(&kind, b) {
            Some(new) => content.extend(new),
            None => content.extend(b),
        }
    }
    Some(make(whole[4..].first_chunk()?, &content))
}

/// Start of the name in `hdlr`, after the type of the track.
const NAME: usize = 8 + 24;

struct Track<'a> {
    whole: &'a [u8],
    sound: bool,
    title: String,
    heard: bool,
}

impl<'a> Track<'a> {
    fn read(whole: &'a [u8]) -> Option<Self> {
        let hdlr = find(whole, &[b"mdia", b"hdlr"])?;
        let name = hdlr.get(NAME..)?;
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        let sizes = find(whole, &[b"mdia", b"minf", b"stbl", b"stsz"])?;
        let heard = match number(sizes, 12)? {
            0 => {
                let sizes = sizes.get(20..)?.as_chunks::<4>().0;
                sizes.iter().any(|s| u32::from_be_bytes(*s) > SILENT)
            }
            same => same > SILENT && number(sizes, 16)? > 0,
        };
        Some(Self {
            whole,
            sound: hdlr.get(16..20)? == b"soun",
            title: String::from_utf8_lossy(&name[..end]).into_owned(),
            heard,
        })
    }

    /// `first`: players choose it when they play only one.
    fn write(&self, title: &str, first: bool) -> Option<Vec<u8>> {
        let mut named = false;
        let name = make(b"name", title.as_bytes());
        let mut whole = change(self.whole, |kind, b| match kind {
            b"tkhd" => {
                let mut b = b.to_vec();
                b[11] = b[11] & !1 | u8::from(first);
                Some(b)
            }
            b"mdia" => change(b, |kind, b| {
                (kind == b"hdlr")
                    .then(|| make(b"hdlr", &[&b[8..NAME], title.as_bytes(), &[0]].concat()))
            }),
            b"udta" => {
                named = true;
                let mut has_name = false;
                let mut b = change(b, |kind, _| {
                    has_name |= kind == b"name";
                    (kind == b"name").then(|| name.clone())
                })?;
                if !has_name {
                    b.extend(&name);
                    b = make(b"udta", &b[8..]);
                }
                Some(b)
            }
            _ => None,
        })?;
        if !named {
            whole.extend(make(b"udta", &name));
            whole = make(b"trak", &whole[8..]);
        }
        Some(whole)
    }
}

/// The new index and the names of the tracks of sound in it.
fn rewrite(moov: &[u8], names: &TrackNames) -> Option<(Vec<u8>, Vec<String>)> {
    let all = boxes(&moov[8..])?;
    let is_track = |kind: &[u8; 4]| kind == b"trak";
    let tracks: Option<Vec<Track>> = all
        .iter()
        .filter(|(k, _)| is_track(k))
        .map(|(_, b)| Track::read(b))
        .collect();
    let mut sound = Vec::new();
    for t in tracks?.into_iter().filter(|t| t.sound && t.heard) {
        let program = Program::from_title(&t.title);
        let slot = program.as_ref().and_then(Program::slot);
        let named = slot.and_then(|n| names.program(TrackId::program(n)));
        let title = named.map_or(t.title.clone(), |p| p.title());
        let fixed = || Sound::ALL.into_iter().find(|s| s.title() == t.title);
        let order = match (program, slot) {
            (_, Some(n)) => sound_order(TrackId::program(n), names),
            // Named before.
            (Some(p), None) => (2, p.category, TrackId::program(0)),
            _ => sound_order(fixed().map_or(TrackId::MIXED, Sound::track), names),
        };
        sound.push((order, title, t));
    }
    sound.sort_by_key(|(order, _, _)| *order);
    let mut written = Vec::new();
    for (i, (_, title, track)) in sound.iter().enumerate() {
        written.extend(track.write(title, i == 0)?);
    }
    let mut content = Vec::with_capacity(moov.len());
    let mut last_track = all.iter().rposition(|(k, _)| is_track(k))?;
    for (kind, b) in &all {
        if !is_track(kind) || !Track::read(b)?.sound {
            content.extend(*b);
        }
        if last_track == 0 {
            content.append(&mut written);
        }
        last_track = last_track.wrapping_sub(1);
    }
    let titles = sound.into_iter().map(|(_, title, _)| title).collect();
    Some((make(b"moov", &content), titles))
}

/// Place and size of the index. `None` for a file in fragments.
fn index(file: &mut File) -> Result<Option<(u64, u64)>> {
    let end = file.metadata()?.len();
    let (mut at, mut found) = (0, None);
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 16];
        let read = 16.min(end - at) as usize;
        file.read_exact(&mut head[..read])?;
        let size = match number(&head, 0) {
            Some(1) if read == 16 => u64::from_be_bytes(head[8..].try_into().expect("8 bytes")),
            Some(size) => u64::from(size),
            None => 0,
        };
        if size < 8 || size > end - at {
            return Ok(None);
        }
        match &head[4..8] {
            b"moof" => return Ok(None),
            b"moov" if found.is_none() => found = Some((at, size)),
            _ => {}
        }
        at += size;
    }
    Ok(found.filter(|f| at == end && f.1 < LARGEST))
}

/// Names of the tracks of sound that stay. `None` when the file is not a finished one. A crash
/// or a full disk at any moment leaves a file that can be played.
pub fn tidy(path: &Path, names: &TrackNames) -> Result<Option<Vec<String>>> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let Some((at, size)) = index(&mut file)? else {
        return Ok(None);
    };
    let mut moov = vec![0; size as usize];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut moov)?;
    let (new, titles) =
        rewrite(&moov, names).ok_or_else(|| Error::format("the index of the file is broken"))?;
    // Players use the first index they meet, so the new one does not count yet.
    let end = file.seek(SeekFrom::End(0))?;
    if let Err(e) = file.write_all(&new).and_then(|()| file.sync_data()) {
        file.set_len(end)?;
        return Err(e.into());
    }
    file.seek(SeekFrom::Start(at + 4))?;
    file.write_all(b"free")?;
    file.sync_data()?;
    Ok(Some(titles))
}
