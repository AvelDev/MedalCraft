//! A note next to the logs says how a run goes. The next one reads there how it ended.
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(crate) const NAME: &str = "running";
const PANIC: &str = "panic";
const EXCEPTION: &str = "exception ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// A part of the program panicked; it may have gone on after that.
    Panic,
    /// Killed by the system: the code and the place.
    Exception(String),
    /// Without a word: killed, or a crash that nobody could note.
    Suddenly,
    /// The user signed out or the computer was turned off.
    WithSystem,
}

impl Ended {
    /// Worth a report.
    pub fn is_crash(&self) -> bool {
        *self != Self::WithSystem
    }
}

pub(crate) struct Note {
    path: PathBuf,
    file: File,
}

impl Note {
    /// How the previous run ended, unless it was the usual way, and the note of this one.
    pub fn start(
        folder: &Path,
        run: &str,
        session: &str,
    ) -> (Option<(String, Ended)>, Option<Self>) {
        let path = folder.join(NAME);
        let mut text = String::new();
        let old = File::open(&path).and_then(|f| f.take(4096).read_to_string(&mut text));
        let previous = old.ok().and_then(|_| ended(&text, session));
        let note = fs::create_dir_all(folder)
            .and_then(|()| fs::write(&path, format!("{run}\n{session}\n")))
            .and_then(|()| OpenOptions::new().append(true).open(&path))
            .map(|file| Self { path, file });
        (previous, note.ok())
    }

    pub fn panicked(mut file: &File) {
        let _ = file.write_all(format!("{PANIC}\n").as_bytes());
    }

    /// For the handlers of crashes, which write by themselves.
    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn remove(self) {
        drop(self.file);
        let _ = fs::remove_file(self.path);
    }
}

/// The name of the run and its end; `None` for a file that is not such a note.
fn ended(text: &str, session: &str) -> Option<(String, Ended)> {
    let mut lines = text.lines();
    let run = lines.next().filter(|r| {
        let known = |b: u8| b.is_ascii_hexdigit() || b == b'-';
        !r.is_empty() && r.len() < 40 && r.bytes().all(known)
    })?;
    let same = lines.next()? == session;
    let rest: Vec<&str> = lines.collect();
    let exception = rest.iter().find_map(|l| l.strip_prefix(EXCEPTION));
    let how = if let Some(e) = exception {
        Ended::Exception(e.chars().take(1500).collect())
    } else if rest.contains(&PANIC) {
        Ended::Panic
    } else if same {
        Ended::Suddenly
    } else {
        Ended::WithSystem
    };
    Some((run.to_owned(), how))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_run_knows_how_the_last_one_ended() {
        let dir = tempfile::tempdir().unwrap();
        let start = |session: &str| Note::start(dir.path(), "20261224-120000-abcdef", session);
        let how = |found: Option<(String, Ended)>| found.map(|(_, e)| e);
        let (previous, note) = start("a");
        assert_eq!(previous, None);
        note.unwrap().remove();
        assert_eq!(start("a").0, None, "the usual end");
        assert_eq!(how(start("a").0), Some(Ended::Suddenly));
        assert_eq!(how(start("b").0), Some(Ended::WithSystem));
        let (_, note) = start("b");
        Note::panicked(note.unwrap().file());
        // Also when the computer was restarted after that.
        assert_eq!(how(start("c").0), Some(Ended::Panic));
        let (_, note) = start("c");
        let mut file = note.as_ref().unwrap().file();
        file.write_all(b"\nexception 0xC0000005 x.dll+0x12\n")
            .unwrap();
        let found = start("c").0.unwrap();
        assert_eq!(found.0, "20261224-120000-abcdef");
        assert_eq!(found.1, Ended::Exception("0xC0000005 x.dll+0x12".into()));
        assert!(found.1.is_crash() && !Ended::WithSystem.is_crash());
    }

    #[test]
    fn a_strange_note_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        for text in [&b""[..], b"\n\n", b"C:\\Secret\nx", b"\xff\xfe\0", b"abc"] {
            fs::write(dir.path().join(NAME), text).unwrap();
            assert_eq!(Note::start(dir.path(), "1", "a").0, None);
        }
        fs::remove_file(dir.path().join(NAME)).unwrap();
        fs::create_dir(dir.path().join(NAME)).unwrap();
        assert!(Note::start(dir.path(), "1", "a").1.is_none());
    }
}
