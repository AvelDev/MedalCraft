//! Locating and launching the FFmpeg CLI. FFmpeg runs out of process: a crash or driver
//! hang in an encoder cannot take the recorder down, and no FFmpeg SDK is needed to build.
use medalcraft_core::{Error, Result};
use std::{
    collections::VecDeque,
    ffi::OsStr,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

pub const ENV_FFMPEG: &str = "MEDALCRAFT_FFMPEG";

#[derive(Clone, Debug)]
pub struct Ffmpeg {
    path: PathBuf,
}

impl Ffmpeg {
    /// Explicit path, then `MEDALCRAFT_FFMPEG`, then `PATH`.
    pub fn locate(explicit: Option<&Path>) -> Result<Self> {
        if let Some(p) = explicit.filter(|p| !p.as_os_str().is_empty()) {
            return Self::at(p.to_path_buf());
        }
        if let Some(p) = std::env::var_os(ENV_FFMPEG).filter(|p| !p.is_empty()) {
            return Self::at(PathBuf::from(p));
        }
        find_in_path("ffmpeg")
            .map(|path| Self { path })
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "ffmpeg not found in PATH; install FFmpeg or set {ENV_FFMPEG}"
                ))
            })
    }

    fn at(path: PathBuf) -> Result<Self> {
        if path.is_file() {
            Ok(Self { path })
        } else {
            Err(Error::NotFound(format!("ffmpeg binary {}", path.display())))
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `ffprobe` next to the ffmpeg binary, or from PATH.
    pub fn ffprobe(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        let sibling = self.path.with_file_name(name);
        if sibling.is_file() {
            Some(sibling)
        } else {
            find_in_path("ffprobe")
        }
    }

    /// Base command: no banner, no console window on Windows.
    pub fn command(&self) -> Command {
        command_for(&self.path)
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
            Err(Error::backend(stderr_excerpt(&out.stderr)))
        }
    }
}

pub fn command_for(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.arg("-hide_banner");
    hide_window(&mut cmd);
    cmd
}

#[cfg(windows)]
pub fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_window(_: &mut Command) {}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(&exe))
            .find(|candidate| candidate.is_file())
    })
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
}

impl StderrTail {
    const MAX: usize = 12;

    pub fn spawn_reader<R: Read + Send + 'static>(&self, reader: R) -> std::thread::JoinHandle<()> {
        let lines = Arc::clone(&self.lines);
        std::thread::Builder::new()
            .name("ffmpeg-stderr".into())
            .spawn(move || {
                for line in BufReader::new(reader)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    let line = line.trim().to_owned();
                    if line.is_empty() {
                        continue;
                    }
                    tracing::debug!(target: "ffmpeg", "{line}");
                    if let Ok(mut l) = lines.lock() {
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
