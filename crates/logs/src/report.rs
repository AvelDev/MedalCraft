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

const PREFIX: &str = "MedalCraft-report-";
/// Reports of the versions up to 0.1.0-alpha.6. They are cleaned up in the same way.
const OLD_PREFIX: &str = "MedalCraft-raport-";
/// Older reports go away.
const KEPT: usize = 5;

fn is_ours(name: &str) -> bool {
    let time = name
        .strip_prefix(PREFIX)
        .or_else(|| name.strip_prefix(OLD_PREFIX))
        .and_then(|n| n.strip_suffix(".zip"));
    time.is_some_and(|t| t.len() == 15 && t.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

/// The oldest first; the names from older versions sort before the new ones.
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

fn name_at(now: NaiveDateTime) -> String {
    format!("{PREFIX}{}.zip", now.format("%Y-%m-%d-%H%M"))
}

/// Name for a report made now.
pub fn name() -> String {
    name_at(chrono::Local::now().naive_local())
}

/// Puts the parts in this very file, chosen by the user.
pub fn save_to(path: &Path, parts: &[Part]) -> io::Result<()> {
    write(path, parts, chrono::Local::now().naive_local())?;
    tracing::info!(files = parts.len(), "report saved in a chosen place");
    Ok(())
}

fn write(path: &Path, parts: &[Part], now: NaiveDateTime) -> io::Result<()> {
    let data = zip(parts, now)?;
    // Never half of a report under the right name.
    let unfinished = path.with_added_extension("medalcraft-tmp");
    std::fs::write(&unfinished, data)
        .and_then(|()| std::fs::rename(&unfinished, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&unfinished);
        })
}

/// Lines from the end of the newest log in the text of a report.
const LAST_LINES: usize = 200;

/// The report as one text, for where a file cannot be given: everything but the logs, and the
/// end of the newest one.
pub fn as_text(parts: &[Part]) -> String {
    let mut out = String::new();
    let mut logs = 0;
    for part in parts {
        let mut text = part.text.as_str();
        if part.name.starts_with("logs/") {
            logs += 1;
            if logs > 1 {
                continue;
            }
            let start = text
                .rmatch_indices('\n')
                .nth(LAST_LINES)
                .map(|(i, _)| i + 1);
            text = &text[start.unwrap_or(0)..];
        }
        out.push_str(&format!("=== {} ===\n{}\n\n", part.name, text.trim_end()));
    }
    out
}

/// Puts the parts in one file in this folder and returns its path.
pub fn save(folder: &Path, parts: &[Part]) -> io::Result<PathBuf> {
    save_at(folder, parts, chrono::Local::now().naive_local())
}

fn save_at(folder: &Path, parts: &[Part], now: NaiveDateTime) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let path = folder.join(name_at(now));
    write(&path, parts, now)?;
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
            let name = format!("MedalCraft-report-2026-12-24-153{minute}.zip");
            assert_eq!(path, folder.join(name));
        }
        assert_eq!(list(&folder).len(), KEPT);
        let old = folder.join("MedalCraft-raport-2026-12-25-1200.zip");
        fs::write(&old, "x").unwrap();
        save_at(
            &folder,
            &[part("a", "b")],
            day.and_hms_opt(15, 37, 0).unwrap(),
        )
        .unwrap();
        assert!(!old.exists(), "a report of an older version goes first");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), KEPT);
        for name in ["running", "medalcraft-20261224-120000-abcdef-01.log"] {
            fs::write(folder.join(name), "x").unwrap();
        }
        fs::write(folder.join("MedalCraft-report-mine.zip"), "x").unwrap();
        forget(&folder).unwrap();
        let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        fs::remove_file(left[0].path()).unwrap();
        forget(&folder).unwrap();
        assert!(!folder.exists());
        forget(&folder).unwrap();
    }

    #[test]
    fn a_report_in_a_chosen_place_is_whole_or_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report ż.zip");
        fs::write(&path, "older").unwrap();
        let parts = [part("description.txt", "No sound\n")];
        save_to(&path, &parts).unwrap();
        assert!(fs::read(&path).unwrap().starts_with(b"PK"));
        assert!(save_to(&dir.path().join("not here/report.zip"), &parts).is_err());
        let taken = dir.path().join("folder.zip");
        fs::create_dir(&taken).unwrap();
        assert!(save_to(&taken, &parts).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "no leftovers");
        assert!(is_ours(&name()), "{}", name());
    }

    #[test]
    fn the_text_has_the_end_of_the_newest_log_only() {
        let long: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        let text = as_text(&[
            part("description.txt", "It hangs\n"),
            part("state.txt", "a = 1\n"),
            part("logs/new.log", &long),
            part("logs/old.log", "long ago\n"),
        ]);
        let start = "=== description.txt ===\nIt hangs\n\n=== state.txt ===\na = 1\n\n=== logs/new.log ===\nline 800\n";
        assert!(text.starts_with(start), "{text}");
        assert!(text.ends_with("line 999\n\n") && !text.contains("long ago"));
    }

    #[test]
    fn other_programs_can_open_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let time = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let time = time.and_hms_opt(15, 30, 12).unwrap();
        let long = "wiersz z żółcią\n".repeat(5000);
        let parts = [
            part("system.txt", "MedalCraft"),
            part("empty.txt", ""),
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
        assert_eq!(read("empty.txt"), "");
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
            let text = format!("{hour} C:\\Secret\\x\n{noise}");
            fs::write(dir.path().join(name), text).unwrap();
        }
        fs::write(dir.path().join("other.log"), "foreign").unwrap();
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
