//! One running application per user and settings file.
//!
//! The operating system drops the lock with the process, so a crash leaves nothing behind.
use medalcraft_core::hotkey::HotkeyAction;
use std::time::Duration;

/// How long a second start waits for the first one to answer or to finish.
const PATIENCE: Duration = Duration::from_secs(30);

/// What the running application is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// A second start: come to the front.
    Show,
    /// A command bound to keys of the desktop.
    Press(HotkeyAction),
}

/// How the running application answered to `press`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Done,
    NoAnswer,
    NotRunning,
}

/// Whether `press` works here.
pub const PRESSES: bool = cfg!(target_os = "linux");

pub enum Start {
    /// Nobody else runs with this key.
    First(Instance),
    /// The running application has shown its window.
    Shown,
    /// Another one holds the lock but does not react.
    NoAnswer,
}

/// Holds the lock until dropped. Must stay on the thread that got it.
pub struct Instance(pub(crate) Option<imp::Lock>);

impl Instance {
    /// `answer` runs on another thread for every request and tells whether it worked.
    pub fn listen(&mut self, answer: impl Fn(Request) -> bool + Send + 'static) {
        if let Some(lock) = &mut self.0
            && let Err(e) = lock.listen(Box::new(answer))
        {
            tracing::warn!(error = %e, "a second start will not show the window");
        }
    }
}

pub fn start(key: &str) -> Start {
    start_within(key, Some(PATIENCE))
}

/// Leaves a running application alone; `NoAnswer` when there is one.
pub fn start_quietly(key: &str) -> Start {
    start_within(key, None)
}

/// Do what the hotkey of the action does, in the running application.
pub fn press(key: &str, action: HotkeyAction) -> std::io::Result<Pressed> {
    imp::press(key, action)
}

fn start_within(key: &str, patience: Option<Duration>) -> Start {
    imp::start(key, patience).unwrap_or_else(|e| {
        // Running twice is better than not at all.
        tracing::warn!(error = %e, "no single instance lock");
        Start::First(Instance(None))
    })
}

pub(crate) type Answer = Box<dyn Fn(Request) -> bool + Send>;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::instance as imp;

#[cfg(target_os = "linux")]
mod imp {
    use super::{Answer, Instance, Pressed, Request, Start};
    use medalcraft_core::hotkey::HotkeyAction;
    use std::{
        fs::TryLockError,
        io::{Error, ErrorKind, Read, Result, Write},
        os::{
            linux::net::SocketAddrExt,
            unix::{
                fs::MetadataExt,
                net::{SocketAddr, UnixListener, UnixStream},
            },
        },
        path::PathBuf,
        time::{Duration, Instant},
    };

    /// A name in the abstract namespace: no file, freed with the process. Flatpak has a
    /// namespace for every copy of the application, so there it is a file next to a lock.
    pub struct Lock(UnixListener, #[allow(dead_code)] Option<std::fs::File>);

    /// One byte says it all; an older version understands every one as `Show`.
    fn byte(request: Request) -> u8 {
        match request {
            Request::Show => b'1',
            Request::Press(HotkeyAction::SaveClip) => b'c',
            Request::Press(HotkeyAction::ToggleRecording) => b'r',
            Request::Press(HotkeyAction::TakeScreenshot) => b's',
            Request::Press(HotkeyAction::AddMark) => b'm',
            Request::Press(HotkeyAction::SaveGame) => b'g',
            Request::Press(HotkeyAction::SaveSecond) => b'2',
            Request::Press(HotkeyAction::Overlay) => b'o',
            Request::Press(HotkeyAction::ToggleLive) => b'l',
        }
    }

    fn request(byte: u8) -> Option<Request> {
        let presses = HotkeyAction::ALL.map(Request::Press);
        std::iter::once(Request::Show)
            .chain(presses)
            .find(|r| self::byte(*r) == byte)
    }

    /// The folder that all copies in Flatpak share.
    fn shared() -> Option<PathBuf> {
        let id = std::env::var_os("FLATPAK_ID")?;
        let folder = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        Some(folder.join("app").join(id)).filter(|f| f.is_dir())
    }

    /// `None`: another copy holds it. The lock ends with the process, the socket stays behind.
    pub(super) fn bind(key: &str, name: &SocketAddr) -> Result<Option<Lock>> {
        let taken = |e: Error| match e.kind() {
            ErrorKind::AddrInUse => Ok(None),
            _ => Err(e),
        };
        let Some(path) = name.as_pathname() else {
            let listener = UnixListener::bind_addr(name);
            return listener.map_or_else(taken, |l| Ok(Some(Lock(l, None))));
        };
        let lock = path.with_file_name(format!("medalcraft-{key}.lock"));
        let lock = std::fs::File::options()
            .create(true)
            .append(true)
            .open(lock)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e),
        }
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        Ok(Some(Lock(UnixListener::bind_addr(name)?, Some(lock))))
    }

    fn name(key: &str) -> Result<SocketAddr> {
        if let Some(folder) = shared() {
            return SocketAddr::from_pathname(folder.join(format!("medalcraft-{key}.socket")));
        }
        let user = std::fs::metadata("/proc/self")?.uid();
        SocketAddr::from_abstract_name(format!("medalcraft-{user}-{key}"))
    }

    impl Lock {
        pub fn listen(&mut self, answer: Answer) -> Result<()> {
            let listener = self.0.try_clone()?;
            std::thread::Builder::new()
                .name("medalcraft-instance".into())
                .spawn(move || {
                    for client in listener.incoming() {
                        let Ok(mut client) = client else { break };
                        let _ = client.set_read_timeout(Some(Duration::from_secs(1)));
                        let mut asked = [0];
                        if client.read_exact(&mut asked).is_ok()
                            && request(asked[0]).is_some_and(&answer)
                        {
                            let _ = client.write_all(b"1");
                        }
                    }
                })?;
            Ok(())
        }
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            use std::os::fd::AsFd;
            // Ends `accept` in the thread, which then closes the last copy of the socket.
            if let Ok(fd) = self.0.as_fd().try_clone_to_owned() {
                let _ = UnixStream::from(fd).shutdown(std::net::Shutdown::Both);
            }
        }
    }

    pub fn start(key: &str, patience: Option<Duration>) -> Result<Start> {
        let name = name(key)?;
        let end = Instant::now() + patience.unwrap_or_default();
        loop {
            if let Some(lock) = bind(key, &name)? {
                return Ok(Start::First(Instance(Some(lock))));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Start::NoAnswer);
            }
            if let Ok(mut first) = UnixStream::connect_addr(&name) {
                first.set_read_timeout(Some(left))?;
                if first.write_all(&[byte(Request::Show)]).is_ok()
                    && first.read_exact(&mut [0]).is_ok()
                {
                    return Ok(Start::Shown);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn press(key: &str, action: HotkeyAction) -> Result<Pressed> {
        let mut first = match UnixStream::connect_addr(&name(key)?) {
            Ok(s) => s,
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
                return Ok(Pressed::NotRunning);
            }
            Err(e) => return Err(e),
        };
        first.set_read_timeout(Some(Duration::from_secs(10)))?;
        first.write_all(&[byte(Request::Press(action))])?;
        Ok(match first.read_exact(&mut [0]) {
            Ok(()) => Pressed::Done,
            Err(_) => Pressed::NoAnswer,
        })
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(target_os = "windows", feature = "windows-native")
)))]
mod imp {
    use super::{Answer, Instance, Pressed, Start};
    use medalcraft_core::hotkey::HotkeyAction;
    use std::{io::Result, time::Duration};

    pub struct Lock;

    impl Lock {
        pub fn listen(&mut self, _answer: Answer) -> Result<()> {
            Ok(())
        }
    }

    pub fn start(_key: &str, _patience: Option<Duration>) -> Result<Start> {
        Ok(Start::First(Instance(None)))
    }

    pub fn press(_key: &str, _action: HotkeyAction) -> Result<Pressed> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(all(
    test,
    any(
        target_os = "linux",
        all(target_os = "windows", feature = "windows-native")
    )
))]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn key(name: &str) -> String {
        format!("test-{}-{name}", std::process::id())
    }

    #[test]
    fn every_later_start_shows_the_first_one() {
        let key = key("show");
        let Start::First(mut first) = start(&key) else {
            panic!("the lock is taken")
        };
        // Starts made before the window exists are not lost.
        let later: Vec<_> = (0..3)
            .map(|_| {
                let key = key.clone();
                std::thread::spawn(move || matches!(start(&key), Start::Shown))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(200));
        let shown = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&shown);
        first.listen(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            true
        });
        assert!(later.into_iter().all(|t| t.join().unwrap()));
        assert_eq!(shown.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn different_keys_do_not_meet() {
        let a = start(&key("a"));
        let b = start(&key("b"));
        assert!(matches!((a, b), (Start::First(_), Start::First(_))));
    }

    #[test]
    fn a_start_during_the_end_of_the_first_one_takes_over() {
        let key = key("end");
        let Start::First(mut first) = start(&key) else {
            panic!("the lock is taken")
        };
        first.listen(|_| false); // the window is gone already
        let next = {
            let key = key.clone();
            std::thread::spawn(move || matches!(start(&key), Start::First(_)))
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(!next.is_finished());
        drop(first);
        assert!(next.join().unwrap());
    }

    #[test]
    fn a_quiet_start_does_not_bother_the_first_one() {
        let key = key("quiet");
        let Start::First(mut first) = start(&key) else {
            panic!("the lock is taken")
        };
        let shown = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&shown);
        first.listen(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            true
        });
        let next = std::thread::spawn(move || matches!(start_quietly(&key), Start::NoAnswer));
        assert!(next.join().unwrap());
        drop(first);
        assert_eq!(shown.load(Ordering::SeqCst), 0);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_command_reaches_the_running_application() {
        let key = key("press");
        let all = HotkeyAction::ALL;
        assert_eq!(press(&key, all[0]).unwrap(), Pressed::NotRunning);
        let Start::First(mut first) = start(&key) else {
            panic!("the lock is taken")
        };
        let (heard, requests) = std::sync::mpsc::channel();
        first.listen(move |r| {
            let _ = heard.send(r);
            r != Request::Press(HotkeyAction::TakeScreenshot)
        });
        let answers = all.map(|a| press(&key, a).unwrap());
        let wanted = all.map(|a| match a {
            HotkeyAction::TakeScreenshot => Pressed::NoAnswer,
            _ => Pressed::Done,
        });
        assert_eq!(answers, wanted);
        let heard: Vec<_> = requests.try_iter().collect();
        assert_eq!(heard, all.map(Request::Press));
        drop(first);
        assert_eq!(press(&key, all[0]).unwrap(), Pressed::NotRunning);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn copies_in_a_sandbox_meet_in_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let name = std::os::unix::net::SocketAddr::from_pathname(folder.path().join("a.socket"));
        let name = name.unwrap();
        let first = imp::bind("a", &name).unwrap();
        assert!(first.is_some() && imp::bind("a", &name).unwrap().is_none());
        drop(first);
        // The file of the socket is still there, as after a crash.
        assert!(folder.path().join("a.socket").exists());
        assert!(imp::bind("a", &name).unwrap().is_some());
    }

    #[test]
    fn silence_is_reported() {
        let key = key("silent");
        let _first = start(&key);
        let next = std::thread::spawn(move || {
            matches!(
                start_within(&key, Some(Duration::from_millis(200))),
                Start::NoAnswer
            )
        });
        assert!(next.join().unwrap());
    }
}
