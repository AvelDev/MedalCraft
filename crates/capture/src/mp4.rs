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

/// One frame of the picture in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sample {
    pub offset: u64,
    pub size: u32,
    /// When it is shown, in the ticks of its track; the first one of the clip has 0.
    pub pts: i64,
    pub key: bool,
}

/// The track with the picture, in the order of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Video {
    pub timescale: u32,
    /// Type of the entry in `stsd`
    pub kind: [u8; 4],
    /// Content of `avcC`, `hvcC` or `av1C`
    pub config: Vec<u8>,
    pub samples: Vec<Sample>,
    /// Lengths of the tracks of sound.
    pub sound_ms: Vec<u64>,
}

/// The index of the frames. `None` for files that are not a plain MP4 with one picture that
/// begins at once: such a file has to go through a decoder.
pub(crate) fn video(path: &Path) -> Result<Option<Video>> {
    let mut file = File::open(path)?;
    let Some((at, size)) = index(&mut file)? else {
        return Ok(None);
    };
    let mut moov = vec![0; size as usize];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut moov)?;
    Ok(read_video(&moov))
}

/// Numbers of four bytes in a box, from this place on.
fn numbers(b: &[u8], at: usize) -> Option<&[[u8; 4]]> {
    Some(b.get(at..)?.as_chunks::<4>().0)
}

/// A place in a box of version 0, or in the longer one of version 1.
fn by_version(b: &[u8], short: usize, long: usize) -> Option<usize> {
    Some(if *b.get(8)? == 1 { long } else { short })
}

fn read_video(moov: &[u8]) -> Option<Video> {
    let mvhd = find(moov, &[b"mvhd"])?;
    let clock = number(mvhd, by_version(mvhd, 20, 28)?)?;
    let (mut picture, mut sound_ms) = (None, Vec::new());
    for (_, trak) in boxes(&moov[8..])?.into_iter().filter(|(k, _)| k == b"trak") {
        match find(trak, &[b"mdia", b"hdlr"])?.get(16..20)? {
            b"vide" if picture.is_some() => return None,
            b"vide" => picture = Some(trak),
            b"soun" => {
                let tkhd = find(trak, &[b"tkhd"])?;
                // The lower half is enough for a month.
                let length = number(tkhd, by_version(tkhd, 28, 40)?)?;
                sound_ms.push(u64::from(length) * 1000 / u64::from(clock.max(1)));
            }
            _ => {}
        }
    }
    let trak = picture?;
    // A turned picture would lose its direction.
    let tkhd = find(trak, &[b"tkhd"])?;
    let matrix = numbers(tkhd, by_version(tkhd, 48, 60)?)?;
    let straight = [0x1_0000u32, 0, 0, 0, 0x1_0000].map(u32::to_be_bytes);
    if matrix.get(..5)? != straight {
        return None;
    }
    let mdhd = find(trak, &[b"mdia", b"mdhd"])?;
    let timescale = number(mdhd, by_version(mdhd, 20, 28)?)?;
    let table = |kind: &[u8; 4]| find(trak, &[b"mdia", b"minf", b"stbl", kind]);

    let stsd = table(b"stsd")?;
    if number(stsd, 12)? != 1 {
        return None;
    }
    let entry = stsd.get(16..)?;
    let kind = *entry.get(4..)?.first_chunk()?;
    let config = boxes(entry.get(86..number(entry, 0)? as usize)?)?
        .into_iter()
        .find(|(k, _)| [*b"avcC", *b"hvcC", *b"av1C"].contains(k))?;
    let config = config.1[8..].to_vec();

    let sizes = table(b"stsz")?;
    let (same, count) = (number(sizes, 12)?, number(sizes, 16)? as usize);
    let sizes = numbers(sizes, 20)?;
    // Frames of a real film never have all the same size.
    if timescale == 0 || count == 0 || same > 0 || sizes.len() < count {
        return None;
    }
    // Runs of samples with one value.
    let spread = |b: &[u8]| -> Option<Vec<u32>> {
        let mut out = Vec::with_capacity(count);
        for pair in numbers(b, 16)?.as_chunks::<2>().0 {
            let [n, value] = pair.map(u32::from_be_bytes);
            out.extend(std::iter::repeat_n(
                value,
                (n as usize).min(count - out.len()),
            ));
        }
        (out.len() == count).then_some(out)
    };
    let steps = spread(table(b"stts")?)?;
    let later = table(b"ctts").map_or(Some(vec![0; count]), spread)?;
    let chunks: Vec<u64> = match (table(b"stco"), table(b"co64")) {
        (Some(b), _) => {
            let all = numbers(b, 16)?.iter();
            all.map(|n| u32::from_be_bytes(*n).into()).collect()
        }
        (None, b) => {
            let all = b?.get(16..)?.as_chunks::<8>().0.iter();
            all.map(|n| u64::from_be_bytes(*n)).collect()
        }
    };
    // Where in the track the clip begins.
    let begins = match find(trak, &[b"edts", b"elst"]) {
        None => 0,
        Some(list) if number(list, 12)? == 1 => {
            let long = *list.get(8)? == 1;
            let high = if long { number(list, 24)? as i32 } else { 0 };
            let low = number(list, if long { 28 } else { 20 })?;
            match long {
                true => i64::from(high) << 32 | i64::from(low),
                false => i64::from(low as i32),
            }
        }
        Some(_) => return None,
    };

    let mut samples: Vec<Sample> = Vec::with_capacity(count);
    let mut dts = 0;
    let runs = numbers(table(b"stsc")?, 16)?.as_chunks::<3>().0;
    for (n, run) in runs.iter().enumerate() {
        let [first, each, _] = run.map(u32::from_be_bytes);
        let next = runs.get(n + 1).map(|r| u32::from_be_bytes(r[0]) as usize);
        let end = next.map_or(chunks.len(), |n| n.saturating_sub(1));
        for chunk in chunks.get((first as usize).checked_sub(1)?..end)? {
            let mut offset = *chunk;
            for _ in 0..each {
                let i = samples.len();
                if i == count {
                    break;
                }
                let size = u32::from_be_bytes(sizes[i]);
                samples.push(Sample {
                    offset,
                    size,
                    pts: dts + i64::from(later[i] as i32) - begins,
                    key: false,
                });
                offset += u64::from(size);
                dts += i64::from(steps[i]);
            }
        }
    }
    if samples.len() != count {
        return None;
    }
    match table(b"stss") {
        Some(b) => {
            for n in numbers(b, 16)? {
                let at = (u32::from_be_bytes(*n) as usize).checked_sub(1)?;
                samples.get_mut(at)?.key = true;
            }
        }
        None => samples.iter_mut().for_each(|s| s.key = true),
    }
    // Two milliseconds: the times of the file may be rounded.
    let first = samples.iter().map(|s| s.pts).min()?;
    if first.unsigned_abs() * 500 > u64::from(timescale) {
        return None;
    }
    Some(Video {
        timescale,
        kind,
        config,
        samples,
        sound_ms,
    })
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
