//! One running application per user and settings file.
//!
//! The operating system drops the lock with the process, so a crash leaves nothing behind.
use std::time::Duration;

/// How long a second start waits for the first one to answer or to finish.
const PATIENCE: Duration = Duration::from_secs(30);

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
    /// `show` runs on another thread for every later start and tells whether it worked.
    pub fn listen(&mut self, show: impl Fn() -> bool + Send + 'static) {
        if let Some(lock) = &mut self.0
            && let Err(e) = lock.listen(Box::new(show))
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

fn start_within(key: &str, patience: Option<Duration>) -> Start {
    imp::start(key, patience).unwrap_or_else(|e| {
        // Running twice is better than not at all.
        tracing::warn!(error = %e, "no single instance lock");
        Start::First(Instance(None))
    })
}

pub(crate) type Show = Box<dyn Fn() -> bool + Send>;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::instance as imp;

#[cfg(target_os = "linux")]
mod imp {
    use super::{Instance, Show, Start};
    use std::{
        io::{ErrorKind, Read, Result, Write},
        os::{
            linux::net::SocketAddrExt,
            unix::{
                fs::MetadataExt,
                net::{SocketAddr, UnixListener, UnixStream},
            },
        },
        time::{Duration, Instant},
    };

    /// A name in the abstract namespace: no file, freed with the process.
    pub struct Lock(UnixListener);

    impl Lock {
        pub fn listen(&mut self, show: Show) -> Result<()> {
            let listener = self.0.try_clone()?;
            std::thread::Builder::new()
                .name("medalcraft-instance".into())
                .spawn(move || {
                    for client in listener.incoming() {
                        let Ok(mut client) = client else { break };
                        let _ = client.set_read_timeout(Some(Duration::from_secs(1)));
                        if client.read_exact(&mut [0]).is_ok() && show() {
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
        let user = std::fs::metadata("/proc/self")?.uid();
        let name = SocketAddr::from_abstract_name(format!("medalcraft-{user}-{key}"))?;
        let end = Instant::now() + patience.unwrap_or_default();
        loop {
            match UnixListener::bind_addr(&name) {
                Ok(l) => return Ok(Start::First(Instance(Some(Lock(l))))),
                Err(e) if e.kind() == ErrorKind::AddrInUse => {}
                Err(e) => return Err(e),
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Start::NoAnswer);
            }
            if let Ok(mut first) = UnixStream::connect_addr(&name) {
                first.set_read_timeout(Some(left))?;
                if first.write_all(b"1").is_ok() && first.read_exact(&mut [0]).is_ok() {
                    return Ok(Start::Shown);
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(target_os = "windows", feature = "windows-native")
)))]
mod imp {
    use super::{Instance, Show, Start};
    use std::{io::Result, time::Duration};

    pub struct Lock;

    impl Lock {
        pub fn listen(&mut self, _show: Show) -> Result<()> {
            Ok(())
        }
    }

    pub fn start(_key: &str, _patience: Option<Duration>) -> Result<Start> {
        Ok(Start::First(Instance(None)))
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
        first.listen(move || {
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
        first.listen(|| false); // the window is gone already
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
        first.listen(move || {
            count.fetch_add(1, Ordering::SeqCst);
            true
        });
        let next = std::thread::spawn(move || matches!(start_quietly(&key), Start::NoAnswer));
        assert!(next.join().unwrap());
        drop(first);
        assert_eq!(shown.load(Ordering::SeqCst), 0);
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
