//! Puts together one file that the user can look through and give to whoever repairs the
//! application.
use crate::{files, filter::Filter};
use chrono::{Datelike, NaiveDateTime, Timelike};
use flate2::{Compression, Crc, write::DeflateEncoder};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Goes through Discord without a subscription.
pub const LARGEST: usize = 8 * 1000 * 1000;
/// Text of the logs; more could not be looked through anyway.
const LOGS: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub text: String,
}

/// The newest logs that fit next to the other parts, the newest first. They go through the
/// filter again: another version could have written them.
pub fn logs(folder: &Path, filter: &Filter, others: &[Part]) -> Vec<Part> {
    logs_within(folder, filter, others, LARGEST)
}

fn logs_within(folder: &Path, filter: &Filter, others: &[Part], limit: usize) -> Vec<Part> {
    let size = |p: &Part| pack(p).map_or(0, |d| d.len()) + 2 * p.name.len() + 200;
    let mut zipped: usize = others.iter().map(size).sum();
    let mut plain = 0;
    let mut out = Vec::new();
    for (path, _) in files::list(folder).into_iter().rev() {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        plain += bytes.len();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let part = Part {
            name: format!("logs/{name}"),
            text: String::from_utf8_lossy(&bytes)
                .lines()
                .map(|line| filter.clean(line) + "\n")
                .collect(),
        };
        zipped += size(&part);
        if plain > LOGS || zipped > limit {
            break;
        }
        out.push(part);
    }
    out
}

fn pack(part: &Part) -> io::Result<Vec<u8>> {
    let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
    packed.write_all(part.text.as_bytes())?;
    packed.finish()
}

const PREFIX: &str = "MedalCraft-raport-";
/// Older reports go away.
const KEPT: usize = 5;

fn is_ours(name: &str) -> bool {
    let time = name
        .strip_prefix(PREFIX)
        .and_then(|n| n.strip_suffix(".zip"));
    time.is_some_and(|t| t.len() == 15 && t.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

/// The oldest first.
fn list(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = files
        .filter(|f| f.file_name().to_str().is_some_and(is_ours))
        .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
        .map(|f| f.path())
        .collect();
    found.sort();
    found
}

/// Puts the parts in one file in this folder and returns its path.
pub fn save(folder: &Path, parts: &[Part]) -> io::Result<PathBuf> {
    save_at(folder, parts, chrono::Local::now().naive_local())
}

fn save_at(folder: &Path, parts: &[Part], now: NaiveDateTime) -> io::Result<PathBuf> {
    let data = zip(parts, now)?;
    std::fs::create_dir_all(folder)?;
    let path = folder.join(format!("{PREFIX}{}.zip", now.format("%Y-%m-%d-%H%M")));
    // Never half of a report under the right name.
    let unfinished = path.with_extension("tmp");
    let written = std::fs::write(&unfinished, data)
        .and_then(|()| std::fs::rename(&unfinished, &path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&unfinished);
        });
    written?;
    let old = list(folder);
    for path in &old[..old.len().saturating_sub(KEPT)] {
        let _ = std::fs::remove_file(path);
    }
    tracing::info!(files = parts.len(), "report saved");
    Ok(path)
}

/// Removes the logs and reports, and the folder when nothing else is there. Not for a folder
/// in use.
pub fn forget(folder: &Path) -> io::Result<()> {
    let logs = files::list(folder).into_iter().map(|(path, _)| path);
    let mut result = Ok(());
    for path in logs
        .chain(list(folder))
        .chain([folder.join(crate::run::NAME)])
    {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => result = Err(e),
            _ => {}
        }
    }
    let _ = std::fs::remove_dir(folder);
    result
}

/// A plain ZIP without comments and attributes of the computer.
pub fn zip(parts: &[Part], time: NaiveDateTime) -> io::Result<Vec<u8>> {
    let number = |n: usize| u32::try_from(n).map_err(io::Error::other);
    let year = (time.year() - 1980).clamp(0, 127) as u32;
    let date = (year << 9 | time.month() << 5 | time.day()) as u16;
    let clock = (time.hour() << 11 | time.minute() << 5 | (time.second() / 2)) as u16;
    let mut out = Vec::new();
    let mut list = Vec::new();
    for part in parts {
        let data = pack(part)?;
        let name = part.name.as_bytes();
        let mut crc = Crc::new();
        crc.update(part.text.as_bytes());
        // The same fields are before the data and in the list at the end: the version,
        // names in UTF-8, deflate.
        let mut fields = Vec::new();
        for n in [20, 0x0800, 8, clock, date] {
            fields.extend(n.to_le_bytes());
        }
        for n in [crc.sum(), number(data.len())?, number(part.text.len())?] {
            fields.extend(n.to_le_bytes());
        }
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);
        let place = number(out.len())?;
        out.extend(b"PK\x03\x04");
        out.extend(&fields);
        out.extend(name);
        out.extend(data);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(fields);
        // Comment, disk and attributes.
        list.extend([0; 10]);
        list.extend(place.to_le_bytes());
        list.extend(name);
    }
    let count = (parts.len() as u16).to_le_bytes();
    let (size, place) = (number(list.len())?, number(out.len())?);
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend(size.to_le_bytes());
    out.extend(place.to_le_bytes());
    out.extend([0, 0]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn part(name: &str, text: &str) -> Part {
        Part {
            name: name.into(),
            text: text.into(),
        }
    }

    #[test]
    fn saves_and_forgets_only_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        for minute in 0..8 {
            let now = day.and_hms_opt(15, 30 + minute, 0).unwrap();
            let path = save_at(&folder, &[part("a", "b")], now).unwrap();
            let name = format!("MedalCraft-raport-2026-12-24-153{minute}.zip");
            assert_eq!(path, folder.join(name));
        }
        assert_eq!(list(&folder).len(), KEPT);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), KEPT);
        for name in ["running", "medalcraft-20261224-120000-abcdef-01.log"] {
            fs::write(folder.join(name), "x").unwrap();
        }
        fs::write(folder.join("MedalCraft-raport-moje.zip"), "x").unwrap();
        forget(&folder).unwrap();
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        fs::remove_file(left[0].path()).unwrap();
        forget(&folder).unwrap();
        assert!(!folder.exists());
        forget(&folder).unwrap();
    }

    #[test]
    fn other_programs_can_open_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let time = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let time = time.and_hms_opt(15, 30, 12).unwrap();
        let long = "wiersz z żółcią\n".repeat(5000);
        let parts = [
            part("system.txt", "MedalCraft"),
            part("puste.txt", ""),
            part("logs/a.log", &long),
        ];
        let bytes = zip(&parts, time).unwrap();
        assert!(bytes.len() < 2000);
        fs::write(dir.path().join("a.zip"), bytes).unwrap();
        let (program, args): (_, &[&str]) = if cfg!(windows) {
            ("C:/Windows/System32/tar.exe", &["-xf", "a.zip"])
        } else {
            ("python3", &["-m", "zipfile", "-e", "a.zip", "."])
        };
        let mut command = std::process::Command::new(program);
        let Ok(done) = command.args(args).current_dir(dir.path()).status() else {
            eprintln!("skipped: no {program}");
            return;
        };
        assert!(done.success());
        let read = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("logs/a.log"), long);
        assert_eq!(read("puste.txt"), "");
    }

    /// Text that cannot be packed well.
    fn noise(length: usize) -> String {
        let mut random = 1_u64;
        let letter = |_| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            match (random >> 40) % 90 {
                0 => '\n',
                n => char::from_u32(0x100 + n as u32).unwrap(),
            }
        };
        (0..length).map(letter).collect()
    }

    #[test]
    fn the_oldest_logs_give_way_and_all_go_through_the_filter() {
        let dir = tempfile::tempdir().unwrap();
        let noise = noise(70_000);
        for hour in 10..30 {
            let name = format!("medalcraft-20261224-{hour}0000-abcdef-01.log");
            let text = format!("{hour} C:\\Tajne\\x\n{noise}");
            fs::write(dir.path().join(name), text).unwrap();
        }
        fs::write(dir.path().join("inne.log"), "obce").unwrap();
        let others = [part("system.txt", "x")];
        let logs = logs_within(dir.path(), &Filter::default(), &others, 800_000);
        assert!((4..20).contains(&logs.len()), "{}", logs.len());
        assert!(logs[0].name.contains("-290000-"));
        assert!(logs[0].text.starts_with("29 <path>\n"));
        let all: Vec<Part> = others.into_iter().chain(logs).collect();
        let size = zip(&all, NaiveDateTime::default()).unwrap().len();
        assert!((500_000..=800_000).contains(&size), "{size}");
    }
}
