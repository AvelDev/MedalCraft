//! Locating and launching the FFmpeg CLI. FFmpeg runs out of process: a crash or driver
//! hang in an encoder cannot take the recorder down, and no FFmpeg SDK is needed to build.
use medalcraft_core::{Error, Result};
use std::{
    collections::VecDeque,
    ffi::OsStr,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub const ENV_FFMPEG: &str = "MEDALCRAFT_FFMPEG";

#[derive(Clone, Debug)]
pub struct Ffmpeg {
    path: PathBuf,
    /// See `in_background`.
    background: bool,
}

impl Ffmpeg {
    /// Explicit path, then `MEDALCRAFT_FFMPEG`, then the folder of this program, then `PATH`.
    pub fn locate(explicit: Option<&Path>) -> Result<Self> {
        let program = std::env::current_exe().ok();
        Self::search(
            explicit,
            std::env::var_os(ENV_FFMPEG).as_deref(),
            program.as_deref().and_then(Path::parent),
            std::env::var_os("PATH").as_deref(),
        )
    }

    /// A file named by the user must exist; another one would not be what they asked for.
    fn search(
        explicit: Option<&Path>,
        variable: Option<&OsStr>,
        program_folder: Option<&Path>,
        path: Option<&OsStr>,
    ) -> Result<Self> {
        let named = [explicit, variable.map(Path::new)];
        if let Some(p) = named
            .into_iter()
            .flatten()
            .find(|p| !p.as_os_str().is_empty())
        {
            return Self::at(p.to_path_buf());
        }
        program_folder
            .map(|dir| dir.join(executable("ffmpeg")))
            .filter(|p| p.is_file())
            .or_else(|| find_in("ffmpeg", path?))
            .map(Self::new)
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "ffmpeg is neither next to the program nor in PATH; install FFmpeg or set {ENV_FFMPEG}"
                ))
            })
    }

    /// For a file picked by the user: it is FFmpeg and it can record on this system.
    pub fn check(&self) -> Result<()> {
        // Other programs are not even started.
        let named = self.path.file_stem().is_some_and(|n| {
            let n = n.to_string_lossy().to_lowercase();
            n.contains("ffmpeg")
        });
        if !named || !self.version()?.starts_with("ffmpeg version") {
            return Err(Error::unsupported("this program is not FFmpeg"));
        }
        if cfg!(windows) {
            let filters = self.run(["-filters"])?;
            let filters = String::from_utf8_lossy(&filters);
            if !["ddagrab", "gfxcapture"]
                .iter()
                .all(|f| filters.contains(f))
            {
                return Err(Error::unsupported("this FFmpeg cannot capture the screen"));
            }
        }
        Ok(())
    }

    fn at(path: PathBuf) -> Result<Self> {
        if path.is_file() {
            Ok(Self::new(path))
        } else {
            Err(Error::NotFound(format!(
                "ffmpeg binary \"{}\"",
                path.display()
            )))
        }
    }

    fn new(path: PathBuf) -> Self {
        Self {
            path,
            background: false,
        }
    }

    /// For work that nobody waits for: everything else on the computer goes first.
    pub fn in_background(&self) -> Self {
        Self {
            background: true,
            ..self.clone()
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `ffprobe` next to the ffmpeg binary, or from PATH.
    pub fn ffprobe(&self) -> Option<PathBuf> {
        let sibling = self.path.with_file_name(executable("ffprobe"));
        if sibling.is_file() {
            Some(sibling)
        } else {
            find_in_path("ffprobe")
        }
    }

    /// Base command: no banner, no console window on Windows.
    pub fn command(&self) -> Command {
        let mut command = if self.background {
            background_command_for(&self.path)
        } else {
            command_for(&self.path)
        };
        // SVT-AV1 writes a page about itself past the level of the messages of FFmpeg.
        command.env("SVT_LOG", "1");
        command
    }

    pub fn version(&self) -> Result<String> {
        let out = self
            .command()
            .arg("-version")
            .stdin(Stdio::null())
            .output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines()
            .next()
            .map(str::to_owned)
            .ok_or_else(|| Error::backend("ffmpeg -version printed nothing"))
    }

    /// Run to completion with a null stdin; returns stdout or a stderr excerpt.
    pub fn run<I, S>(&self, args: I) -> Result<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let out = self.command().args(args).stdin(Stdio::null()).output()?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            tracing::debug!(code = out.status.code(), "ffmpeg refused");
            Err(Error::backend(stderr_excerpt(&out.stderr)))
        }
    }
}

/// Waits for the end of a process that does not end by itself when something hangs, such as a
/// driver or a disk that is gone. `give_up` is asked all the time; `Some` kills the process.
pub(crate) fn wait_unless(
    child: &mut Child,
    mut give_up: impl FnMut() -> Option<Error>,
) -> Result<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if let Some(reason) = give_up() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(reason);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) fn hangs() -> Error {
    tracing::warn!("ffmpeg does not go on, so it was ended");
    Error::backend("ffmpeg stopped responding")
}

pub fn command_for(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-hide_banner");
    hide_window(&mut cmd);
    cmd
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
pub fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// The process starts with the lowest priority, so no moment of it competes with a game.
#[cfg(windows)]
fn background_command_for(program: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    const IDLE_PRIORITY_CLASS: u32 = 0x40;
    let mut cmd = Command::new(program);
    cmd.arg("-hide_banner");
    cmd.creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS);
    cmd
}

#[cfg(not(windows))]
fn background_command_for(program: &Path) -> Command {
    let mut cmd = Command::new("nice");
    cmd.args(["-n", "19"]).arg(program).arg("-hide_banner");
    cmd
}

#[cfg(not(windows))]
pub fn hide_window(_: &mut Command) {}

fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn find_in(name: &str, path: &OsStr) -> Option<PathBuf> {
    let exe = executable(name);
    std::env::split_paths(path)
        .map(|dir| dir.join(&exe))
        .find(|candidate| candidate.is_file())
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    find_in(name, &std::env::var_os("PATH")?)
}

pub fn stderr_excerpt(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(6)..];
    if tail.is_empty() {
        "ffmpeg exited with an error".into()
    } else {
        tail.join(" | ")
    }
}

/// Keeps the last lines of a child's stderr for error reporting without unbounded growth.
#[derive(Clone, Default)]
pub struct StderrTail {
    lines: Arc<Mutex<VecDeque<String>>>,
    /// The caller tells the logs about all of it at once.
    quiet: bool,
    /// From `-progress pipe:2`.
    pub(crate) repeated: Arc<AtomicU64>,
    pub(crate) skipped: Arc<AtomicU64>,
}

/// Lines that `-progress` writes between the messages.
const PROGRESS: [&str; 11] = [
    "frame",
    "fps",
    "bitrate",
    "total_size",
    "out_time_us",
    "out_time_ms",
    "out_time",
    "dup_frames",
    "drop_frames",
    "speed",
    "progress",
];

impl StderrTail {
    const MAX: usize = 12;

    pub fn quiet() -> Self {
        Self {
            quiet: true,
            ..Self::default()
        }
    }

    /// True for a line about the progress, which is no message.
    fn note_progress(&self, line: &str) -> bool {
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        match (key, value.trim().parse()) {
            ("dup_frames", Ok(n)) => self.repeated.store(n, Ordering::Relaxed),
            ("drop_frames", Ok(n)) => self.skipped.store(n, Ordering::Relaxed),
            _ => {}
        }
        PROGRESS.contains(&key) || key.starts_with("stream_")
    }

    pub fn spawn_reader<R: Read + Send + 'static>(&self, reader: R) -> std::thread::JoinHandle<()> {
        let tail = self.clone();
        std::thread::Builder::new()
            .name("ffmpeg-stderr".into())
            .spawn(move || {
                for line in BufReader::new(reader)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    let line = line.trim().to_owned();
                    if line.is_empty() || tail.note_progress(&line) {
                        continue;
                    }
                    if !tail.quiet {
                        tracing::debug!(target: "ffmpeg", "{line}");
                    }
                    if let Ok(mut l) = tail.lines.lock() {
                        if l.len() == Self::MAX {
                            l.pop_front();
                        }
                        l.push_back(line);
                    }
                }
            })
            .expect("spawn stderr thread")
    }

    pub fn summary(&self) -> Option<String> {
        let l = self.lines.lock().ok()?;
        if l.is_empty() {
            None
        } else {
            Some(
                l.iter()
                    .rev()
                    .take(4)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | "),
            )
        }
    }
}

/// Escape a value for use inside a libavfilter option (`key=value` within a filtergraph).
pub fn escape_filter_value(value: &str) -> String {
    // First level: option value escaping; second level: filtergraph escaping.
    let mut level1 = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '\\' | ':' | '\'') {
            level1.push('\\');
        }
        level1.push(c);
    }
    let mut level2 = String::with_capacity(level1.len());
    for c in level1.chars() {
        if matches!(c, '\\' | '\'' | '[' | ']' | ',' | ';' | '=') {
            level2.push('\\');
        }
        level2.push(c);
    }
    level2
}

/// Regex matching exactly the given literal (for gfxcapture's ECMAScript matchers).
pub fn exact_regex(literal: &str) -> String {
    let mut out = String::from("^");
    for c in literal.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('$');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_hangs_is_ended() {
        let Ok(ffmpeg) = Ffmpeg::locate(None) else {
            eprintln!("skipping: no ffmpeg");
            return;
        };
        let start = |seconds: &str| {
            let source = format!("anullsrc=duration={seconds}");
            ffmpeg
                .command()
                .args(["-loglevel", "quiet", "-nostdin", "-re", "-f", "lavfi"])
                .args(["-i", &source, "-f", "null", "-"])
                .stdin(Stdio::null())
                .spawn()
                .unwrap()
        };
        let begun = std::time::Instant::now();
        let mut child = start("60");
        let late = || (begun.elapsed() > Duration::from_millis(300)).then(hangs);
        assert!(wait_unless(&mut child, late).is_err());
        assert!(begun.elapsed() < Duration::from_secs(10));
        assert!(child.try_wait().unwrap().is_some(), "it is gone");
        assert!(wait_unless(&mut start("0.1"), || None).unwrap().success());
    }

    #[test]
    fn searches_from_the_most_to_the_least_explicit_place() {
        let dir = tempfile::tempdir().unwrap();
        let make = |folder: &str| {
            let folder = dir.path().join(folder);
            std::fs::create_dir(&folder).unwrap();
            let file = folder.join(executable("ffmpeg"));
            std::fs::write(&file, "").unwrap();
            (folder, file)
        };
        let (_, chosen) = make("chosen");
        let (_, variable) = make("variable");
        let (program, bundled) = make("program");
        let (path, system) = make("path");
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        let found = |explicit: Option<&Path>, variable: Option<&Path>, program: &Path| {
            let path = Some(path.as_os_str());
            Ffmpeg::search(explicit, variable.map(Path::as_os_str), Some(program), path)
                .map(|f| f.path)
        };
        let nothing = Some(Path::new(""));
        assert_eq!(
            found(Some(&chosen), Some(&variable), &program).unwrap(),
            chosen
        );
        assert_eq!(found(nothing, Some(&variable), &program).unwrap(), variable);
        assert_eq!(found(nothing, nothing, &program).unwrap(), bundled);
        assert_eq!(found(None, None, &empty).unwrap(), system);
        // A named file that is gone is an error, not a reason to take another one.
        let gone = empty.join("ffmpeg.exe");
        assert!(found(Some(&gone), None, &program).is_err());
        assert!(found(None, Some(&gone), &program).is_err());
        assert!(matches!(
            Ffmpeg::search(None, None, Some(&empty), Some(empty.as_os_str())),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn only_ffmpeg_can_be_picked() {
        let program = std::env::current_exe().unwrap();
        let other = Ffmpeg::locate(Some(&program)).unwrap();
        assert!(matches!(other.check(), Err(Error::Unsupported(_))));
        if let Ok(ffmpeg) = Ffmpeg::locate(None) {
            ffmpeg.check().unwrap();
        }
    }

    #[test]
    fn progress_is_no_message() {
        let tail = StderrTail::default();
        let text = "[nvenc] bad=thing\nframe=12\nstream_0_0_q=20.0\nout_time=N/A\n\
                    dup_frames=3\ndrop_frames=4\nprogress=continue\n";
        tail.spawn_reader(text.as_bytes()).join().unwrap();
        assert_eq!(tail.summary().unwrap(), "[nvenc] bad=thing");
        let counted = (&tail.repeated, &tail.skipped);
        assert_eq!(counted.0.load(Ordering::Relaxed), 3);
        assert_eq!(counted.1.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn escapes_filter_values() {
        assert_eq!(escape_filter_value("abc"), "abc");
        assert_eq!(escape_filter_value("a:b"), "a\\\\:b");
        assert_eq!(escape_filter_value("a,b"), "a\\,b");
        assert_eq!(escape_filter_value("x\\.exe"), "x\\\\\\\\.exe");
    }

    #[test]
    fn builds_exact_regex() {
        assert_eq!(exact_regex("Game (x64).exe"), "^Game \\(x64\\)\\.exe$");
    }

    #[test]
    fn excerpt_keeps_last_lines() {
        let text = b"a\n\nb\nc\nd\ne\nf\ng\n";
        assert_eq!(stderr_excerpt(text), "b | c | d | e | f | g");
        assert_eq!(stderr_excerpt(b""), "ffmpeg exited with an error");
    }
}
