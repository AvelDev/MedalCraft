//! Running processes. Windows is asked directly, because the library used elsewhere opens
//! every process with the right to read its memory there.
use crate::catalog::ProcessFacts;
use medalcraft_core::Result;

/// Enough to tell whether a process is the one seen before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub pid: u32,
    pub parent: u32,
    pub file: String,
    /// 0 when the system does not tell.
    pub started_at_unix_ms: u64,
}

#[cfg(all(target_os = "windows", feature = "windows-native"))]
pub use native::Table;
#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
pub use portable::Table;

#[cfg(all(target_os = "windows", feature = "windows-native"))]
mod native {
    use super::{ProcessFacts, Result, Row};
    use crate::windows::processes::{Opened, list, numbers};
    use std::collections::HashMap;

    #[derive(Debug)]
    pub struct Table(HashMap<u32, Row>);

    impl Table {
        pub fn new() -> Result<Self> {
            Ok(Self(HashMap::new()))
        }

        pub fn refresh(&mut self) -> Vec<Row> {
            let mut old = std::mem::take(&mut self.0);
            // Only for processes that may not even be asked about their name.
            let mut names = None;
            let rows = numbers().into_iter().filter_map(|pid| {
                let opened = Opened::new(pid);
                let started = opened.as_ref().and_then(Opened::started_at_unix_ms);
                let started = started.unwrap_or(0);
                // The number may belong to another process by now. When the system does not tell
                // the time for a moment, the name has to do: a game must not seem to end.
                let same = old.remove(&pid).filter(|r| {
                    r.started_at_unix_ms == started
                        || (started == 0
                            && names
                                .get_or_insert_with(list)
                                .iter()
                                .any(|n| (n.pid, n.parent, &n.file) == (pid, r.parent, &r.file)))
                });
                same.or_else(|| {
                    let known = opened.as_ref().and_then(|o| {
                        let path = o.path()?;
                        let file = path.rsplit('\\').next()?.to_owned();
                        Some((o.parent()?, file))
                    });
                    let (parent, file) = known.or_else(|| {
                        let names = names.get_or_insert_with(list).iter();
                        let mut names = names.filter(|r| r.pid == pid);
                        names.next().map(|r| (r.parent, r.file.clone()))
                    })?;
                    Some(Row {
                        pid,
                        parent,
                        file,
                        started_at_unix_ms: started,
                    })
                })
            });
            self.0 = rows.map(|r| (r.pid, r)).collect();
            self.0.values().cloned().collect()
        }

        pub fn is_settled(&self, _: &Row) -> bool {
            true
        }

        pub fn describe(&self, row: &Row) -> ProcessFacts {
            let opened = Opened::new(row.pid);
            // Only a program that runs others has to tell which one it runs.
            let java = ["java.exe", "javaw.exe"].contains(&row.file.to_lowercase().as_str());
            let line = opened.as_ref().filter(|_| java);
            ProcessFacts {
                file_name: row.file.clone(),
                exe: opened.as_ref().and_then(Opened::path),
                cmd: line.and_then(Opened::command_line).into_iter().collect(),
                environ: Vec::new(),
            }
        }
    }
}

#[cfg(not(all(target_os = "windows", feature = "windows-native")))]
mod portable {
    use super::{ProcessFacts, Result, Row};
    use medalcraft_core::Error;
    use sysinfo::{
        Pid, Process, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind,
    };

    pub struct Table(System);

    impl Table {
        pub fn new() -> Result<Self> {
            System::new()
                .map(Self)
                .map_err(|e| Error::backend(format!("process table unavailable: {e}")))
        }

        pub fn refresh(&mut self) -> Vec<Row> {
            #[cfg(all(target_os = "linux", feature = "linux-native"))]
            if crate::linux::sandbox::inside() {
                return crate::linux::kwin::rows();
            }
            let mut kind = ProcessRefreshKind::nothing()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_user(UpdateKind::OnlyIfNotSet)
                // Read by default: thousands of files every time, for rows that are left out.
                .without_tasks();
            if cfg!(target_os = "linux") {
                kind = kind.with_environ(UpdateKind::OnlyIfNotSet);
            }
            let all = ProcessesToUpdate::All;
            self.0.refresh_processes_specifics(all, true, kind);
            let running = self.0.processes().values().filter(|p| {
                // One that ended stays on the list of Linux until its parent asks about it.
                p.thread_kind().is_none() && p.status() != ProcessStatus::Zombie
            });
            running
                .map(|p| Row {
                    pid: p.pid().as_u32(),
                    parent: p.parent().map_or(0, Pid::as_u32),
                    file: file(p),
                    started_at_unix_ms: p.start_time() * 1000,
                })
                .collect()
        }

        fn process(&self, row: &Row) -> Option<&Process> {
            self.0.process(Pid::from_u32(row.pid))
        }

        /// Runs a file and belongs to the user of this program.
        pub fn is_mine(&self, row: &Row) -> bool {
            #[cfg(all(target_os = "linux", feature = "linux-native"))]
            if crate::linux::sandbox::inside() {
                return true;
            }
            let user = |pid: Pid| self.0.process(pid)?.user_id();
            self.process(row).is_some_and(|p| {
                p.exe().is_some() && p.user_id() == user(Pid::from_u32(std::process::id()))
            })
        }

        /// False when a new look at a process that is no game may tell more.
        pub fn is_settled(&self, row: &Row) -> bool {
            #[cfg(all(target_os = "linux", feature = "linux-native"))]
            if crate::linux::sandbox::inside() {
                return !crate::linux::kwin::has_news(row.pid);
            }
            let _ = row;
            true
        }

        pub fn describe(&self, row: &Row) -> ProcessFacts {
            #[cfg(all(target_os = "linux", feature = "linux-native"))]
            if crate::linux::sandbox::inside() {
                return crate::linux::kwin::describe(row);
            }
            let Some(p) = self.process(row) else {
                return ProcessFacts::default();
            };
            let texts = |items: &[std::ffi::OsString]| {
                let items = items.iter();
                items.map(|a| a.to_string_lossy().into_owned()).collect()
            };
            ProcessFacts {
                file_name: row.file.clone(),
                exe: p.exe().map(|e| e.to_string_lossy().into_owned()),
                cmd: texts(p.cmd()),
                environ: texts(p.environ()),
            }
        }
    }

    fn file(p: &Process) -> String {
        p.exe()
            .and_then(|e| e.file_name())
            .unwrap_or_else(|| p.name())
            .to_string_lossy()
            .into_owned()
    }
}
