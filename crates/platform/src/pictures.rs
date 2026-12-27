//! Pictures from files of others: icons of programs, `.ico` files and pictures of the stores.
//! None of them is trusted. Everything has a limit, and a broken file is just no picture.
//! Programs are read as data on every system, so games of Wine have their icons too.
use image::{ImageFormat, ImageReader, Limits, RgbaImage, imageops};
use medalcraft_core::library::Icon;
use std::{
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
    path::Path,
};

/// Icons are kept up to this size: enough for the largest place on a screen scaled twice.
pub const LARGEST: u32 = 128;
const MAX_FILE: u64 = 16 << 20;
const MAX_ENTRY: u32 = 4 << 20;
const MAX_SIDE: u32 = 4096;
const MAX_MEMORY: u64 = 80 << 20;
/// Entries of one icon that are looked at; real ones have about ten.
const MAX_ENTRIES: usize = 64;
/// Fainter pixels are not seen.
const SEEN: u8 = 8;

/// On a disk of this computer; others would mean a wait and a question to a server.
pub fn is_local(path: &Path) -> bool {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    return crate::windows::icon::is_local(path);
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    !path.to_string_lossy().starts_with(r"\\")
}

fn open(path: &Path) -> Option<(File, u64)> {
    if !is_local(path) {
        return None;
    }
    // Opening a pipe would wait for somebody at its other end.
    let about = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((File::open(path).ok()?, about.len()))
}

/// The best picture of a `.ico`, `.png` or `.jpg` file, whatever its name says.
pub fn of_file(path: &Path) -> Option<Icon> {
    let (file, size) = open(path)?;
    if size > MAX_FILE {
        return None;
    }
    let mut data = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut data).ok()?;
    of_data(&data)
}

pub fn of_data(data: &[u8]) -> Option<Icon> {
    let picture = match data.strip_prefix(&[0, 0, 1, 0]) {
        Some(_) => largest(entries(data.get(4..)?, 16)?, |e| {
            let at = e.place as usize;
            data.get(at..at.checked_add(e.size as usize)?)
                .map(<[u8]>::to_vec)
        }),
        None => decode(data, None),
    }?;
    let (w, h) = picture.dimensions();
    // A banner is not an icon.
    (w.max(h) <= 2 * w.min(h)).then(|| fit(picture)).flatten()
}

/// The icon of a Windows program, the one that the system shows.
pub fn of_program(path: &Path) -> Option<Icon> {
    let (file, size) = open(path)?;
    let mut program = Program::new(file, size)?;
    let kinds = program.list(0)?;
    let kind = |k: u32| kinds.iter().find(|c| c.0 == k).map(|c| c.1);
    let (groups, icons) = (kind(Program::ICON_GROUP)?, kind(Program::ICON)?);
    let first = program.list(groups)?.first()?.1;
    let group = program.data(first)?;
    let list = group.strip_prefix(&[0, 0, 1, 0])?;
    let icons = program.list(icons)?;
    fit(largest(entries(list, 14)?, |e| {
        program.data(icons.iter().find(|c| c.0 == e.place)?.1)
    })?)
}

/// One size of an icon. `place`: where it is in the file, or its number in a program.
struct Entry {
    side: u32,
    bits: u16,
    size: u32,
    place: u32,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The list of an icon after its first four bytes; an entry takes `step` of them.
fn entries(data: &[u8], step: usize) -> Option<Vec<Entry>> {
    let count = usize::from(u16_at(data, 0)?).min(MAX_ENTRIES);
    let entry = |e: &[u8]| {
        let side = |n: u8| if n == 0 { 256 } else { u32::from(n) };
        Some(Entry {
            side: side(*e.first()?).min(side(*e.get(1)?)),
            bits: u16_at(e, 6)?,
            size: u32_at(e, 8)?,
            place: match step {
                16 => u32_at(e, 12)?,
                _ => u16_at(e, 12)?.into(),
            },
        })
    };
    Some(
        data.get(2..)?
            .chunks(step)
            .take(count)
            .filter_map(entry)
            .collect(),
    )
}

/// The smallest entry that is large enough, or else the largest. Broken ones are left out.
fn largest(
    mut all: Vec<Entry>,
    mut read: impl FnMut(&Entry) -> Option<Vec<u8>>,
) -> Option<RgbaImage> {
    all.retain(|e| e.size <= MAX_ENTRY);
    all.sort_by_key(|e| {
        let enough = e.side >= LARGEST;
        let side = if enough { e.side } else { u32::MAX - e.side };
        (!enough, side, u16::MAX - e.bits)
    });
    all.iter().find_map(|e| entry_picture(&read(e)?, e))
}

fn entry_picture(data: &[u8], entry: &Entry) -> Option<RgbaImage> {
    let picture = if data.starts_with(b"\x89PNG") {
        decode(data, Some(ImageFormat::Png))
    } else {
        // The decoder of old icons wants a whole file.
        let (w, h) = (u32_at(data, 4)?, u32_at(data, 8)? / 2);
        let side = |n: u32| (1..=256).contains(&n).then_some(n as u8);
        let mut file = vec![0, 0, 1, 0, 1, 0, side(w)?, side(h)?, 0, 0, 1, 0];
        file.extend(entry.bits.to_le_bytes());
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(22u32.to_le_bytes());
        file.extend(data);
        decode(&file, Some(ImageFormat::Ico))
    }?;
    seen(&picture).is_some().then_some(picture)
}

fn decode(data: &[u8], format: Option<ImageFormat>) -> Option<RgbaImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    let data = Cursor::new(data);
    let mut reader = match format {
        Some(format) => ImageReader::with_format(data, format),
        None => ImageReader::new(data).with_guessed_format().ok()?,
    };
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

/// Place of the visible part: left, top, width and height.
fn seen(picture: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in picture.enumerate_pixels() {
        if pixel.0[3] > SEEN {
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
        }
    }
    let (w, h) = (right.checked_sub(left)?, bottom.checked_sub(top)?);
    // A few dots are not a picture of anything.
    (w >= 4 && h >= 4).then_some((left, top, w, h))
}

/// A square around the visible part, no larger than needed.
fn fit(picture: RgbaImage) -> Option<Icon> {
    let (left, top, w, h) = seen(&picture)?;
    let side = w.max(h);
    let mut square = RgbaImage::new(side, side);
    let part = imageops::crop_imm(&picture, left, top, w, h).to_image();
    imageops::replace(
        &mut square,
        &part,
        i64::from((side - w) / 2),
        i64::from((side - h) / 2),
    );
    let square = scale(square, side.min(LARGEST));
    Some(Icon {
        width: square.width(),
        height: square.height(),
        rgba: square.into_raw(),
    })
}

/// Another size of a square picture without dark edges: the color of hidden pixels does not
/// count.
pub fn scale(mut picture: RgbaImage, side: u32) -> RgbaImage {
    if picture.width() == side || side == 0 {
        return picture;
    }
    for pixel in picture.pixels_mut() {
        let alpha = u16::from(pixel.0[3]);
        for c in &mut pixel.0[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    let mut small = imageops::resize(&picture, side, side, imageops::FilterType::CatmullRom);
    for pixel in small.pixels_mut() {
        let alpha = u16::from(pixel.0[3]);
        for c in &mut pixel.0[..3] {
            *c = (u16::from(*c) * 255 / alpha.max(1)).min(255) as u8;
        }
    }
    small
}

/// Resources of a Windows program (PE file).
struct Program {
    file: File,
    size: u64,
    /// Address in memory, length and place in the file of each part.
    sections: Vec<(u32, u32, u32)>,
    /// Place of the resources in the file.
    resources: u64,
}

/// A number of a resource and where its list or data is described.
type Child = (u32, u32);

impl Program {
    const ICON: u32 = 3;
    const ICON_GROUP: u32 = 14;
    /// Marks a list in the place of data.
    const LIST: u32 = 1 << 31;

    fn new(file: File, size: u64) -> Option<Self> {
        let mut me = Self {
            file,
            size,
            sections: Vec::new(),
            resources: 0,
        };
        let start = me.read(0, 64)?;
        if !start.starts_with(b"MZ") {
            return None;
        }
        let at = u64::from(u32_at(&start, 60)?);
        let head = me.read(at, 24)?;
        if !head.starts_with(b"PE\0\0") {
            return None;
        }
        let (sections, options) = (u16_at(&head, 6)?, u16_at(&head, 20)?);
        let more = me.read(at + 24, options.into())?;
        let directories = match u16_at(&more, 0)? {
            0x10b => 96,
            0x20b => 112,
            _ => return None,
        };
        let resources = u32_at(&more, directories + 2 * 8)?;
        let list = me.read(
            at + 24 + u64::from(options),
            u32::from(sections.min(96)) * 40,
        )?;
        for s in list.as_chunks::<40>().0 {
            me.sections
                .push((u32_at(s, 12)?, u32_at(s, 16)?, u32_at(s, 20)?));
        }
        me.resources = me.place(resources).filter(|_| resources != 0)?;
        Some(me)
    }

    fn read(&mut self, at: u64, length: u32) -> Option<Vec<u8>> {
        let end = at.checked_add(length.into())?;
        if length > MAX_ENTRY || end > self.size {
            return None;
        }
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut data = vec![0; length as usize];
        self.file.read_exact(&mut data).ok()?;
        Some(data)
    }

    fn place(&self, address: u32) -> Option<u64> {
        self.sections.iter().find_map(|(from, length, place)| {
            let inside = address.checked_sub(*from).filter(|i| i < length)?;
            Some(u64::from(*place) + u64::from(inside))
        })
    }

    fn list(&mut self, at: u32) -> Option<Vec<Child>> {
        let at = self.resources + u64::from(at & !Self::LIST);
        let head = self.read(at, 16)?;
        let count = u32::from(u16_at(&head, 12)?) + u32::from(u16_at(&head, 14)?);
        let list = self.read(at + 16, count.min(4096) * 8)?;
        let child = |c: &[u8; 8]| Some((u32_at(c, 0)?, u32_at(c, 4)?));
        list.as_chunks::<8>().0.iter().map(child).collect()
    }

    /// Of the first language that a resource has.
    fn data(&mut self, resource: u32) -> Option<Vec<u8>> {
        let at = match resource & Self::LIST {
            0 => resource,
            _ => self.list(resource)?.first()?.1,
        };
        if at & Self::LIST != 0 {
            return None;
        }
        let about = self.read(self.resources + u64::from(at), 8)?;
        let place = self.place(u32_at(&about, 0)?)?;
        self.read(place, u32_at(&about, 4)?)
    }
}

/// Files made up for tests from the public descriptions of the formats.
#[cfg(test)]
pub mod made {
    use super::*;

    pub fn plain(side: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(side, side, image::Rgba(color))
    }

    pub fn encoded(picture: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        match format {
            ImageFormat::Jpeg => image::DynamicImage::from(picture.clone())
                .into_rgb8()
                .write_to(&mut out, format),
            _ => picture.write_to(&mut out, format),
        }
        .unwrap();
        out.into_inner()
    }

    /// The old kind of an entry: rows from the bottom and a mask after them.
    pub fn old_entry(picture: &RgbaImage) -> Vec<u8> {
        let (w, h) = picture.dimensions();
        let mut out = Vec::new();
        for field in [40, w, 2 * h, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            out.extend(field.to_le_bytes());
        }
        for y in (0..h).rev() {
            for x in 0..w {
                let [r, g, b, a] = picture.get_pixel(x, y).0;
                out.extend([b, g, r, a]);
            }
        }
        out.extend(vec![0; (w.div_ceil(32) * 4 * h) as usize]);
        out
    }

    fn list(entries: &[(u32, Vec<u8>)], places: &[u32], wide: bool) -> Vec<u8> {
        let mut out = vec![0, 0, 1, 0];
        out.extend((entries.len() as u16).to_le_bytes());
        for ((side, data), place) in entries.iter().zip(places) {
            out.extend([*side as u8, *side as u8, 0, 0, 1, 0, 32, 0]);
            out.extend((data.len() as u32).to_le_bytes());
            match wide {
                true => out.extend(place.to_le_bytes()),
                false => out.extend((*place as u16).to_le_bytes()),
            }
        }
        out
    }

    pub fn ico(entries: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut at = 6 + 16 * entries.len() as u32;
        let mut places = Vec::new();
        for (_, data) in entries {
            places.push(at);
            at += data.len() as u32;
        }
        let mut out = list(entries, &places, true);
        out.extend(entries.iter().flat_map(|e| &e.1));
        out
    }

    /// A program with nothing but one icon.
    pub fn program(entries: &[(u32, Vec<u8>)]) -> Vec<u8> {
        const FROM: u32 = 0x1000;
        const PLACE: u32 = 0x200;
        const LIST: u32 = 1 << 31;
        fn children(out: &mut Vec<u8>, all: &[(u32, u32)]) {
            out.extend([0; 14]);
            out.extend((all.len() as u16).to_le_bytes());
            for (id, at) in all {
                out.extend(id.to_le_bytes());
                out.extend(at.to_le_bytes());
            }
        }
        let ids: Vec<u32> = (1..=entries.len() as u32).collect();
        let mut blobs = vec![list(entries, &ids, false)];
        blobs.extend(entries.iter().map(|e| e.1.clone()));
        let count = entries.len() as u32;
        let icons = 32;
        let group = icons + 16 + 8 * count;
        let languages = group + 24;
        let about = languages + 24 * (count + 1);
        let mut data_at = about + 16 * (count + 1);
        let mut tree = Vec::new();
        children(&mut tree, &[(3, LIST | icons), (14, LIST | group)]);
        let named: Vec<_> = ids
            .iter()
            .map(|i| (*i, LIST | (languages + 24 * i)))
            .collect();
        children(&mut tree, &named);
        children(&mut tree, &[(1, LIST | languages)]);
        for i in 0..=count {
            children(&mut tree, &[(1033, about + 16 * i)]);
        }
        for blob in &blobs {
            for field in [FROM + data_at, blob.len() as u32, 0, 0] {
                tree.extend(field.to_le_bytes());
            }
            data_at += blob.len() as u32;
        }
        tree.extend(blobs.concat());

        let mut out = vec![0; PLACE as usize];
        let mut put = |at: usize, data: &[u8]| out[at..at + data.len()].copy_from_slice(data);
        put(0, b"MZ");
        put(60, &64u32.to_le_bytes());
        put(64, b"PE\0\0");
        put(64 + 6, &1u16.to_le_bytes());
        put(64 + 20, &240u16.to_le_bytes());
        put(88, &0x20bu16.to_le_bytes());
        put(88 + 112 + 16, &FROM.to_le_bytes());
        put(88 + 240 + 12, &FROM.to_le_bytes());
        put(88 + 240 + 16, &(tree.len() as u32).to_le_bytes());
        put(88 + 240 + 20, &PLACE.to_le_bytes());
        out.extend(tree);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{made::*, *};

    const RED: [u8; 4] = [200, 30, 40, 255];
    const BLUE: [u8; 4] = [20, 60, 220, 255];

    fn png(side: u32, color: [u8; 4]) -> (u32, Vec<u8>) {
        (side, encoded(&plain(side, color), ImageFormat::Png))
    }

    fn look(icon: Option<Icon>) -> (u32, [u8; 4]) {
        let icon = icon.expect("an icon");
        let middle = (icon.width / 2 * (icon.width + 1)) as usize * 4;
        let pixel = icon.rgba[middle..middle + 4].try_into().unwrap();
        (icon.width, pixel)
    }

    fn program_of(data: &[u8]) -> Option<Icon> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.exe");
        std::fs::write(&path, data).unwrap();
        of_program(&path)
    }

    #[test]
    fn the_best_size_is_taken_from_files_and_programs() {
        let old = |side, color| (side, old_entry(&plain(side, color)));
        for entries in [
            vec![png(16, BLUE), png(256, RED), png(48, BLUE)],
            vec![old(16, BLUE), old(48, RED), old(32, BLUE)],
            // The largest one is broken.
            vec![
                (256, b"\x89PNG nothing".to_vec()),
                old(32, RED),
                old(16, BLUE),
            ],
        ] {
            let of_ico = look(of_data(&ico(&entries)));
            assert_eq!(of_ico.1, RED);
            assert_eq!(look(program_of(&program(&entries))), of_ico);
        }
        assert_eq!(look(of_data(&ico(&[png(256, RED)]))).0, LARGEST);
        assert_eq!(look(of_data(&ico(&[old(48, RED)]))).0, 48);
        assert_eq!(look(of_data(&png(32, BLUE).1)), (32, BLUE));
        let jpg = encoded(&plain(32, RED), ImageFormat::Jpeg);
        assert_eq!(look(of_data(&jpg)).0, 32);
    }

    #[test]
    fn empty_edges_go_away_and_hidden_colors_do_not_show() {
        // White that is not there around a small dark picture.
        let mut picture = plain(200, [255, 255, 255, 0]);
        for (x, y) in (60..160).flat_map(|x| (80..120).map(move |y| (x, y))) {
            picture.put_pixel(x, y, image::Rgba(RED));
        }
        let icon = of_data(&encoded(&picture, ImageFormat::Png)).unwrap();
        assert_eq!((icon.width, icon.height), (100, 100));
        let big = scale(picture, 50);
        for pixel in big.pixels().filter(|p| p.0[3] > 40) {
            let near = pixel
                .0
                .iter()
                .zip(RED)
                .take(3)
                .all(|(a, b)| a.abs_diff(b) < 12);
            assert!(near, "{pixel:?}");
        }
    }

    #[test]
    fn broken_files_give_no_picture() {
        let nothing = encoded(&plain(64, [9, 9, 9, 0]), ImageFormat::Png);
        assert!(of_data(&nothing).is_none());
        let banner = RgbaImage::from_pixel(300, 100, image::Rgba(RED));
        assert!(of_data(&encoded(&banner, ImageFormat::Png)).is_none());
        let huge = {
            // The head says 60000 x 60000 pixels.
            let mut data = png(16, RED).1;
            data[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
            data
        };
        assert!(of_data(&huge).is_none());
        for data in [
            &b""[..],
            b"MZ",
            b"\0\0\x01\0",
            b"\0\0\x01\0\xff\xff",
            b"<svg/>",
        ] {
            assert!(of_data(data).is_none());
            assert!(program_of(data).is_none());
        }
        // Cut and spoiled anywhere: any answer, but no failure and no endless work.
        let entries = [png(16, RED), (32, old_entry(&plain(32, BLUE)))];
        for whole in [ico(&entries), program(&entries)] {
            for at in (0..whole.len()).step_by(61) {
                let _ = (of_data(&whole[..at]), program_of(&whole[..at]));
            }
            for at in (0..whole.len().min(900)).step_by(3) {
                let mut bad = whole.clone();
                bad[at] = 0xff;
                let _ = (of_data(&bad), program_of(&bad));
            }
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(of_file(dir.path()).is_none());
        assert!(of_program(&dir.path().join("not-here.exe")).is_none());
    }
}
