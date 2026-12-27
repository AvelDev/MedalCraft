//! The parts of VOSK in the folder of the application: brings them from the network, checks
//! them against the sums below and says what the model knows.
use crate::zip;
use medalcraft_core::{Error, Result, voice::words};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// One ZIP and what is kept of it.
struct Package {
    url: &'static str,
    /// Of the ZIP.
    bytes: u64,
    sha256: &'static str,
    /// The only folder in the ZIP; it has the same name on the disk.
    folder: &'static str,
    /// Needed files in it; the rest is left out.
    files: &'static [&'static str],
    /// Bytes of those files.
    unpacked: u64,
}

#[cfg(windows)]
const PROGRAM: Package = Package {
    url: "https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-win64-0.3.45.zip",
    bytes: 14_882_445,
    sha256: "f1dcc9cca460630f81ea8f71794f69c80bed6556d2a4e6237b5785e1d2dff34b",
    folder: "vosk-win64-0.3.45",
    files: &[
        "libvosk.dll",
        "libstdc++-6.dll",
        "libgcc_s_seh-1.dll",
        "libwinpthread-1.dll",
    ],
    unpacked: 54_040_350,
};
#[cfg(not(windows))]
const PROGRAM: Package = Package {
    url: "https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-linux-x86_64-0.3.45.zip",
    bytes: 7_185_065,
    sha256: "bbdc8ed85c43979f6443142889770ea95cbfbc56cffb5c5dcd73afa875c5fbb2",
    folder: "vosk-linux-x86_64-0.3.45",
    files: &["libvosk.so"],
    unpacked: 25_986_496,
};
const MODEL: Package = Package {
    url: "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip",
    bytes: 41_205_931,
    sha256: "30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498",
    folder: "vosk-model-small-en-us-0.15",
    files: &[
        "am/final.mdl",
        "conf/mfcc.conf",
        "conf/model.conf",
        "graph/Gr.fst",
        "graph/HCLr.fst",
        "graph/disambig_tid.int",
        "graph/phones/word_boundary.int",
        "ivector/final.dubm",
        "ivector/final.ie",
        "ivector/final.mat",
        "ivector/global_cmvn.stats",
        "ivector/online_cmvn.conf",
        "ivector/splice.conf",
        "README",
    ],
    unpacked: 70_898_967,
};
const POLISH: Package = Package {
    url: "https://alphacephei.com/vosk/models/vosk-model-small-pl-0.22.zip",
    bytes: 52_979_372,
    sha256: "c4cd16498ea544f446f9e9a55cbd602b71cfe5a2b6f2b0834d81e1b6fce15f0d",
    folder: "vosk-model-small-pl-0.22",
    files: MODEL.files,
    unpacked: 95_652_517,
};
/// Polish comes only when a phrase needs it.
const PACKAGES: [&Package; 3] = [&PROGRAM, &MODEL, &POLISH];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Polish,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Polish];

    fn package(self) -> &'static Package {
        match self {
            Self::English => &MODEL,
            Self::Polish => &POLISH,
        }
    }
}

/// There are ready files for this system.
pub const SUPPORTED: bool = cfg!(all(
    any(windows, target_os = "linux"),
    target_arch = "x86_64"
));

/// On the disk, and while it listens (measured on Windows), in millions of bytes.
pub fn needs(folder: &Path) -> (u64, u64) {
    let base = PROGRAM.unpacked + MODEL.unpacked;
    let (bytes, memory) = match POLISH.is_in(folder) {
        true => (base + POLISH.unpacked, 350),
        false => (base, 150),
    };
    (bytes.div_ceil(1_000_000), memory)
}

pub(crate) fn library(folder: &Path) -> PathBuf {
    folder.join(PROGRAM.folder).join(PROGRAM.files[0])
}

pub(crate) fn model(folder: &Path, language: Language) -> PathBuf {
    folder.join(language.package().folder)
}

impl Package {
    fn is_in(&self, folder: &Path) -> bool {
        let own = folder.join(self.folder);
        self.files.iter().all(|f| own.join(f).is_file())
    }
}

/// Enough to listen to English phrases.
pub fn installed(folder: &Path) -> bool {
    PROGRAM.is_in(folder) && MODEL.is_in(folder)
}

/// Takes the pieces of a file as they come and lets only the expected one through.
struct Incoming {
    file: File,
    sum: Sha256,
    bytes: u64,
}

impl Incoming {
    fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            file: File::create(path)?,
            sum: Sha256::new(),
            bytes: 0,
        })
    }

    fn take(&mut self, piece: &[u8], limit: u64) -> Result<()> {
        self.bytes += piece.len() as u64;
        if self.bytes > limit {
            return Err(damaged());
        }
        self.sum.update(piece);
        Ok(self.file.write_all(piece)?)
    }

    fn finish(self, bytes: u64, sha256: &str) -> Result<()> {
        let sum: String = self
            .sum
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if self.bytes != bytes || sum != sha256 {
            return Err(damaged());
        }
        Ok(self.file.sync_all()?)
    }
}

fn damaged() -> Error {
    Error::Format("the downloaded file is not the expected one".into())
}

/// The address stays out of the logs.
fn network(e: reqwest::Error) -> Error {
    Error::Network(e.without_url().to_string())
}

/// Brings what is missing. `progress`: downloaded bytes and all of them. Nothing half done
/// stays after an error; a part that is complete stays and is not downloaded again.
pub async fn install(
    folder: &Path,
    polish: bool,
    progress: &(dyn Fn(u64, u64) + Sync),
    cancel: &CancellationToken,
) -> Result<()> {
    if !SUPPORTED {
        return Err(Error::unsupported("no speech recognition for this system"));
    }
    std::fs::create_dir_all(folder)?;
    let result = tokio::select! {
        result = install_missing(folder, polish, progress) => result,
        () = cancel.cancelled() => Err(Error::Cancelled),
    };
    for package in PACKAGES {
        let _ = std::fs::remove_file(folder.join(package.folder).with_added_extension("zip"));
    }
    result
}

async fn install_missing(
    folder: &Path,
    polish: bool,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<()> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .user_agent("MedalCraft")
        .connect_timeout(Duration::from_secs(20))
        // Without news, not for the whole file.
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(network)?;
    let wanted = &PACKAGES[..if polish { 3 } else { 2 }];
    let missing: Vec<_> = wanted.iter().filter(|p| !p.is_in(folder)).collect();
    let all = missing.iter().map(|p| p.bytes).sum();
    let mut before = 0;
    progress(0, all);
    for package in missing {
        let path = folder.join(package.folder).with_added_extension("zip");
        let mut incoming = Incoming::new(&path)?;
        let answer = client.get(package.url).send().await.map_err(network)?;
        let mut answer = answer.error_for_status().map_err(network)?;
        while let Some(piece) = answer.chunk().await.map_err(network)? {
            incoming.take(&piece, package.bytes)?;
            progress(before + incoming.bytes, all);
        }
        before += package.bytes;
        let folder = folder.to_owned();
        let package: &'static Package = package;
        tokio::task::spawn_blocking(move || {
            incoming.finish(package.bytes, package.sha256)?;
            unpack(&path, package, &folder)
        })
        .await
        .map_err(|e| Error::backend(e.to_string()))??;
    }
    tracing::info!("speech recognition is downloaded");
    Ok(())
}

/// The folder gets its name only when everything is in it.
fn unpack(path: &Path, package: &Package, folder: &Path) -> Result<()> {
    let ready = folder.join(package.folder);
    let unfinished = ready.with_added_extension("new");
    let clear = |folder: &Path| match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    clear(&unfinished)?;
    let wanted = package
        .files
        .iter()
        .map(|f| (format!("{}/{f}", package.folder), *f));
    let done = zip::unpack(File::open(path)?, &wanted.collect::<Vec<_>>(), &unfinished);
    let done = done.and_then(|()| {
        // An incomplete one from before
        clear(&ready)?;
        Ok(std::fs::rename(&unfinished, &ready)?)
    });
    if done.is_err() {
        let _ = clear(&unfinished);
    }
    done
}

/// Not for a running application.
pub fn forget(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// How each phrase can be heard.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// For each phrase the words to listen to in each language. They differ from the phrase
    /// when a word had to be put together from others.
    pub(crate) spoken: Vec<Vec<(Language, Vec<String>)>>,
    /// Words of each phrase that can never be heard.
    pub unknown: Vec<Vec<String>>,
    /// The Polish model is not here, and some phrase is not English.
    pub polish_missing: bool,
}

/// The words come from the list in one file of each model: loading the models takes much more
/// time and memory.
pub fn plan(folder: &Path, phrases: &[String]) -> Result<Plan> {
    let phrases: Vec<_> = phrases.iter().map(|p| words(p)).collect();
    let whole = || phrases.iter().flatten().cloned().collect::<HashSet<_>>();
    let english = known(folder, Language::English, whole())?;
    let polish = match POLISH.is_in(folder) {
        true => Some(known(
            folder,
            Language::Polish,
            whole().iter().flat_map(|w| parts(w)).collect(),
        )?),
        false => None,
    };
    let mut plan = Plan::default();
    for phrase in &phrases {
        let has = |known: &HashSet<String>| phrase.iter().all(|w| known.contains(w));
        let (mut spoken, mut unknown) = (Vec::new(), Vec::new());
        if has(&english) {
            spoken.push((Language::English, phrase.clone()));
        }
        match &polish {
            // Some Polish words are also on the English list, so both listen. But "clip" is
            // English, and the Polish model took other sentences for "medal clip at".
            Some(polish)
                if has(polish) && (spoken.is_empty() || !phrase.iter().any(|w| w == "clip")) =>
            {
                spoken.push((Language::Polish, phrase.clone()));
            }
            Some(polish) if spoken.is_empty() => {
                let mut built = Vec::new();
                for word in phrase {
                    match build(word, polish) {
                        Some(parts) => built.extend(parts),
                        None => unknown.push(word.clone()),
                    }
                }
                if unknown.is_empty() {
                    spoken.push((Language::Polish, built));
                }
            }
            None if spoken.is_empty() => {
                plan.polish_missing = true;
                unknown.extend(phrase.iter().filter(|w| !english.contains(*w)).cloned());
            }
            _ => {}
        }
        if phrase.is_empty() {
            spoken.clear();
        }
        plan.spoken.push(spoken);
        plan.unknown.push(unknown);
    }
    Ok(plan)
}

fn known(folder: &Path, language: Language, all: HashSet<String>) -> Result<HashSet<String>> {
    let mut wanted = all.iter().map(|w| w.clone().into_bytes()).collect();
    let mut file = BufReader::new(File::open(model(folder, language).join("graph/Gr.fst"))?);
    remove_known(&mut file, &mut wanted)?;
    let known = all.into_iter().filter(|w| !wanted.contains(w.as_bytes()));
    Ok(known.collect())
}

/// Every piece of the word that could be a word.
fn parts(word: &str) -> Vec<String> {
    let letters: Vec<char> = word.chars().collect();
    let from = |a: usize| (a + 1..=letters.len()).map(move |b| (a, b));
    (0..letters.len())
        .flat_map(from)
        .map(|(a, b)| letters[a..b].iter().collect())
        .collect()
}

/// Polish is read as it is written, so a word that the model does not have, like "klipuj",
/// sounds like two that it has: "klip uj". At most one letter at an end is left out.
fn build(word: &str, known: &HashSet<String>) -> Option<Vec<String>> {
    if known.contains(word) {
        return Some(vec![word.to_owned()]);
    }
    let letters: Vec<char> = word.chars().collect();
    let n = letters.len();
    let shorter = [(0, n), (0, n.saturating_sub(1)), (1, n)];
    let mut tries = shorter
        .iter()
        .filter(|(a, b)| (*a, *b) == (0, n) || *b >= a + 4);
    tries.find_map(|(a, b)| join(&letters[*a..*b], known))
}

/// The fewest known pieces, and of those the least even: long ones are heard best.
fn join(letters: &[char], known: &HashSet<String>) -> Option<Vec<String>> {
    const VOWELS: &str = "aeiouyąęó";
    let mut best: Vec<Option<(usize, usize, Vec<String>)>> = vec![None; letters.len() + 1];
    best[0] = Some((0, usize::MAX, Vec::new()));
    for end in 1..=letters.len() {
        for start in 0..end {
            let piece: String = letters[start..end].iter().collect();
            let speakable = end - start > 1 && piece.contains(|c| VOWELS.contains(c));
            let Some((count, rest, before)) = &best[start] else {
                continue;
            };
            if !speakable || !known.contains(&piece) {
                continue;
            }
            let (count, rest) = (count + 1, rest - (end - start).pow(2));
            if best[end]
                .as_ref()
                .is_none_or(|b| (count, rest) < (b.0, b.1))
            {
                let pieces = before.iter().cloned().chain([piece]).collect();
                best[end] = Some((count, rest, pieces));
            }
        }
    }
    best.pop()?.map(|b| b.2).filter(|p| !p.is_empty())
}

/// Reads the list of symbols at the beginning of an OpenFst file.
fn remove_known(file: &mut impl Read, wanted: &mut HashSet<Vec<u8>>) -> Result<()> {
    const FST: i32 = 2_125_659_606;
    const SYMBOLS: i32 = 2_125_658_996;
    const HAS_SYMBOLS: i32 = 1;
    let broken = || Error::Format("the list of words cannot be read".into());
    let number = |file: &mut dyn Read| -> Result<i32> {
        let mut bytes = [0; 4];
        file.read_exact(&mut bytes)?;
        Ok(i32::from_le_bytes(bytes))
    };
    let text = |file: &mut dyn Read, into: &mut Vec<u8>| -> Result<()> {
        let length = usize::try_from(number(file)?).ok().filter(|l| *l < 10_000);
        into.resize(length.ok_or_else(broken)?, 0);
        Ok(file.read_exact(into)?)
    };
    let mut word = Vec::new();
    if number(file)? != FST {
        return Err(broken());
    }
    // Its type and the type of its arcs.
    text(file, &mut word)?;
    text(file, &mut word)?;
    number(file)?;
    let flags = number(file)?;
    // Properties, the start and the numbers of states and arcs
    file.read_exact(&mut [0; 32])?;
    if flags & HAS_SYMBOLS == 0 || number(file)? != SYMBOLS {
        return Err(broken());
    }
    text(file, &mut word)?;
    let mut long = [0; 8];
    file.read_exact(&mut long)?;
    file.read_exact(&mut long)?;
    for _ in 0..i64::from_le_bytes(long) {
        if wanted.is_empty() {
            break;
        }
        text(file, &mut word)?;
        file.read_exact(&mut long)?;
        wanted.remove(&word);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receive(pieces: &[&[u8]], bytes: u64, sum: &str) -> Result<Vec<u8>> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut incoming = Incoming::new(&path)?;
        for piece in pieces {
            incoming.take(piece, bytes)?;
        }
        incoming.finish(bytes, sum)?;
        Ok(std::fs::read(path)?)
    }

    #[test]
    fn only_the_expected_file_gets_through() {
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(receive(&[b"a", b"bc"], 3, ABC).unwrap(), b"abc");
        let refused = |pieces: &[&[u8]], bytes| {
            assert!(matches!(receive(pieces, bytes, ABC), Err(Error::Format(_))));
        };
        refused(&[b"abd"], 3);
        refused(&[b"ab"], 3);
        refused(&[b"abc", b"d"], 3);
        refused(&[], 3);
    }

    #[tokio::test]
    async fn a_cancelled_download_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        // Whichever is first: without a network it could also fail.
        if SUPPORTED {
            assert!(
                install(dir.path(), true, &|_, _| {}, &cancel)
                    .await
                    .is_err()
            );
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(!installed(dir.path()));
    }

    #[test]
    fn a_broken_archive_leaves_the_folder_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, "not a ZIP").unwrap();
        assert!(unpack(&path, &MODEL, dir.path()).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_missing_word_is_put_together() {
        let known: HashSet<String> = ["klip", "kli", "uj", "pa", "nagrywa", "kino", "w"]
            .map(Into::into)
            .into();
        let build = |word| build(word, &known).map(|p| p.join(" "));
        assert_eq!(build("kino").as_deref(), Some("kino"));
        assert_eq!(build("klipuj").as_deref(), Some("klip uj"));
        assert_eq!(build("klipa").as_deref(), Some("kli pa"));
        assert_eq!(build("sklipuj").as_deref(), Some("klip uj"));
        assert_eq!(build("nagrywaj").as_deref(), Some("nagrywa"));
        for word in ["clutch", "s", "ujx", ""] {
            assert_eq!(build(word), None, "{word}");
        }
        assert!(parts("żół").contains(&"ół".to_owned()));
    }

    #[test]
    fn reads_the_words_of_a_model() {
        let text = |t: &str| [&(t.len() as i32).to_le_bytes(), t.as_bytes()].concat();
        let mut file = 2_125_659_606_i32.to_le_bytes().to_vec();
        file.extend([text("ngram"), text("standard")].concat());
        file.extend([4_i32.to_le_bytes(), 1_i32.to_le_bytes()].concat());
        file.extend([0; 32]);
        file.extend(2_125_658_996_i32.to_le_bytes());
        file.extend(text("words.txt"));
        file.extend([2_i64.to_le_bytes(), 2_i64.to_le_bytes()].concat());
        for word in ["medal", "clip"] {
            file.extend(text(word));
            file.extend(7_i64.to_le_bytes());
        }
        let mut wanted: HashSet<_> = [b"clip".to_vec(), b"medalcraft".to_vec()].into();
        remove_known(&mut file.as_slice(), &mut wanted).unwrap();
        assert_eq!(wanted, [b"medalcraft".to_vec()].into());
        assert!(remove_known(&mut &file[..60], &mut wanted).is_err());
        assert!(remove_known(&mut &b"text of something"[..], &mut wanted).is_err());
    }
}
