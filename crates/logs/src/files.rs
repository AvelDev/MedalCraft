//! Files of one run in the folder with the logs, and a hard limit for all of them.
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

const MIB: u64 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A longer run continues in another file.
    pub file: u64,
    /// Everything together, also the file being written.
    pub total: u64,
    pub count: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: 4 * MIB,
            total: 50 * MIB,
            count: 40,
        }
    }
}

/// `medalcraft-20261224-153012-1a2b3c-01.log`; the names sort by time.
fn is_ours(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix("medalcraft-")
        .and_then(|n| n.strip_suffix(".log"))
    else {
        return false;
    };
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    match rest.split('-').collect::<Vec<_>>()[..] {
        [day, time, run, part] => {
            (day.len(), time.len()) == (8, 6)
                && digits(day)
                && digits(time)
                && run.len() == 6
                && run.bytes().all(|b| b.is_ascii_hexdigit())
                && (2..=6).contains(&part.len())
                && digits(part)
        }
        _ => false,
    }
}

/// Our logs with their sizes, the oldest first. Other files and folders are left alone.
pub fn list(folder: &Path) -> Vec<(PathBuf, u64)> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.file_name().to_str().is_some_and(is_ours))
        // A link could point anywhere.
        .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
        .map(|f| (f.path(), f.metadata().map_or(0, |m| m.len())))
        .collect();
    found.sort();
    found
}

pub(crate) struct Files {
    folder: PathBuf,
    /// Time and number of the run.
    run: String,
    /// Written at the beginning of every file, because the older ones go first.
    header: String,
    limits: Limits,
    part: u32,
    file: Option<File>,
    size: u64,
}

impl Files {
    pub fn new(folder: PathBuf, run: String, header: String, limits: Limits) -> Self {
        Self {
            folder,
            run,
            header,
            limits,
            part: 0,
            file: None,
            size: 0,
        }
    }

    /// All or nothing would need a copy; after an error the next text goes to a new file.
    pub fn write(&mut self, text: &str) -> io::Result<()> {
        let result = self.try_write(text);
        if result.is_err() {
            self.file = None;
        }
        result
    }

    fn try_write(&mut self, text: &str) -> io::Result<()> {
        if self.size + text.len() as u64 > self.limits.file {
            self.file = None;
        }
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                let file = self.next()?;
                self.file.insert(file)
            }
        };
        // One call without a buffer: the text stays even when the process is killed now.
        file.write_all(text.as_bytes())?;
        self.size += text.len() as u64;
        Ok(())
    }

    /// Survives also the loss of power.
    pub fn sync(&self) {
        if let Some(file) = &self.file {
            let _ = file.sync_data();
        }
    }

    fn next(&mut self) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        self.make_room();
        self.part += 1;
        let name = format!("medalcraft-{}-{:02}.log", self.run, self.part);
        let mut file = File::create_new(self.folder.join(name))?;
        file.write_all(self.header.as_bytes())?;
        self.size = self.header.len() as u64;
        Ok(file)
    }

    fn make_room(&self) {
        let old = list(&self.folder);
        let mut total: u64 = old.iter().map(|(_, size)| size).sum();
        let mut count = old.len();
        for (path, size) in old {
            if total + self.limits.file <= self.limits.total && count < self.limits.count {
                break;
            }
            // One that cannot be deleted still counts.
            if fs::remove_file(path).is_ok() {
                total -= size;
                count -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Limits = Limits {
        file: 1000,
        total: 5000,
        count: 4,
    };

    fn files(folder: &Path, run: &str) -> Files {
        Files::new(folder.into(), run.into(), "head\n".into(), SMALL)
    }

    #[test]
    fn a_long_run_never_exceeds_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = files(dir.path(), "20261224-120000-abcdef");
        for n in 0..500 {
            f.write(&format!("{n:0100}\n")).unwrap();
            let all = list(dir.path());
            let total: u64 = all.iter().map(|(_, s)| s).sum();
            assert!(total <= SMALL.total && all.len() <= SMALL.count, "{total}");
        }
        let all = list(dir.path());
        let last = fs::read_to_string(&all.last().unwrap().0).unwrap();
        assert!(last.starts_with("head\n") && last.contains("499\n"));
    }

    #[test]
    fn files_of_others_stay() {
        let dir = tempfile::tempdir().unwrap();
        let foreign = [
            "zdjęcie.png",
            "medalcraft-.log",
            "medalcraft-20261224-120000-abcdef-01.log.bak",
            "medalcraft-20261224-120000-xyzxyz-01.log",
            "medalcraft-wakacje.log",
        ];
        for name in foreign {
            fs::write(dir.path().join(name), vec![b'x'; 9000]).unwrap();
        }
        // A folder with a name of a log, and a log with rubbish inside.
        fs::create_dir(dir.path().join("medalcraft-20200101-000000-000000-01.log")).unwrap();
        fs::write(
            dir.path().join("medalcraft-20200101-000000-000000-02.log"),
            [0xff, 0, 0xfe].repeat(3000),
        )
        .unwrap();
        let mut f = files(dir.path(), "20261224-120000-abcdef");
        for _ in 0..200 {
            f.write(&"y".repeat(100)).unwrap();
        }
        for name in foreign {
            assert!(dir.path().join(name).exists(), "{name}");
        }
        let left = list(dir.path());
        assert!(!left.iter().any(|(p, _)| p.ends_with("-000000-02.log")));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 6 + left.len());
    }

    #[test]
    fn a_folder_that_comes_back_gets_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        // A file in the way of the folder.
        fs::write(&folder, "").unwrap();
        let mut f = files(&folder, "20261224-120000-abcdef");
        assert!(f.write("a").is_err());
        fs::remove_file(&folder).unwrap();
        f.write("b").unwrap();
        assert_eq!(list(&folder).len(), 1);
    }
}
