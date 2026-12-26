//! The list of processes, asked for with the smallest right there is
//! (`PROCESS_QUERY_LIMITED_INFORMATION`). The memory of other programs is never read, so an
//! anti-cheat has nothing to object to.
use crate::processes::Row;
use ::windows::{
    Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
    },
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, UNICODE_STRING},
        Security::TOKEN_QUERY,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            ProcessStatus::EnumProcesses,
            Threading::{
                GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_BASIC_INFORMATION,
                PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::PWSTR,
};

/// Numbers of the running processes, four hundred times faster than the whole list.
pub fn numbers() -> Vec<u32> {
    let mut out = vec![0u32; 2048];
    loop {
        let bytes = size_of_val(out.as_slice()) as u32;
        let mut used = 0;
        // SAFETY: the buffer is live and has `bytes` bytes.
        if unsafe { EnumProcesses(out.as_mut_ptr(), bytes, &mut used) }.is_err() {
            return Vec::new();
        }
        if used < bytes {
            out.truncate(used as usize / size_of::<u32>());
            return out;
        }
        out.resize(out.len() * 2, 0);
    }
}

/// All processes with their names, also those that the system does not talk about.
pub fn list() -> Vec<Row> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed below, and `entry` is a live structure with its
    // size set, as the calls require.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            out.push(Row {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                file: String::from_utf16_lossy(&name[..end]),
                started_at_unix_ms: 0,
            });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// A process that may be asked about itself.
pub struct Opened(HANDLE);

impl Opened {
    /// `None` when it ended or the system does not talk about it.
    pub fn new(pid: u32) -> Option<Self> {
        // SAFETY: no pointers; the handle is closed by `drop`.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .ok()
            .map(Self)
    }

    /// False for a program with higher rights than ours, for example of an administrator.
    pub fn is_open_to_us(&self) -> bool {
        let mut token = HANDLE::default();
        // SAFETY: the process handle is open and `token` is writable; it is closed below.
        unsafe {
            let opened = OpenProcessToken(self.0, TOKEN_QUERY, &mut token).is_ok();
            if opened {
                let _ = CloseHandle(token);
            }
            opened
        }
    }

    pub fn started_at_unix_ms(&self) -> Option<u64> {
        /// 1601 to 1970 in units of 100 ns.
        const EPOCH: u64 = 116_444_736_000_000_000;
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open and all four structures are live and writable.
        unsafe { GetProcessTimes(self.0, created, exited, kernel, user) }.ok()?;
        let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        ticks.checked_sub(EPOCH).map(|t| t / 10_000)
    }

    pub fn parent(&self) -> Option<u32> {
        let mut info = PROCESS_BASIC_INFORMATION::default();
        let size = size_of::<PROCESS_BASIC_INFORMATION>() as u32;
        // SAFETY: `info` is live and has `size` bytes.
        unsafe {
            NtQueryInformationProcess(
                self.0,
                ProcessBasicInformation,
                (&raw mut info).cast(),
                size,
                &mut 0,
            )
        }
        .ok()
        .ok()?;
        Some(info.InheritedFromUniqueProcessId as u32)
    }

    pub fn path(&self) -> Option<String> {
        let mut buffer = vec![0u16; 1024];
        loop {
            let mut size = buffer.len() as u32;
            let text = PWSTR(buffer.as_mut_ptr());
            // SAFETY: `text` and `size` describe the live buffer.
            let done =
                unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, text, &mut size) };
            if done.is_ok() {
                return Some(String::from_utf16_lossy(&buffer[..size as usize]));
            }
            if buffer.len() > 1024 {
                return None;
            }
            buffer.resize(32_768, 0);
        }
    }

    /// The system keeps a copy of the command line for such questions.
    pub fn command_line(&self) -> Option<String> {
        // Whole numbers keep the structure at the start aligned.
        let mut buffer = vec![0u64; 9 * 1024];
        let mut size = 0;
        let bytes = (buffer.len() * size_of::<u64>()) as u32;
        // SAFETY: the buffer is live, aligned and has `bytes` bytes. On success it starts with
        // a UNICODE_STRING that points into the same buffer.
        unsafe {
            NtQueryInformationProcess(
                self.0,
                ProcessCommandLineInformation,
                buffer.as_mut_ptr().cast(),
                bytes,
                &mut size,
            )
            .ok()
            .ok()?;
            let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
            (!text.Buffer.is_null()).then(|| {
                let units = usize::from(text.Length) / 2;
                String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer.0, units))
            })
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: opened by `new` and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_its_own_process() {
        let me = std::process::id();
        let exe = std::env::current_exe().unwrap();
        let file = exe.file_name().unwrap().to_string_lossy().into_owned();
        let all = list();
        assert!(all.iter().any(|p| p.pid == me && p.file == file));
        assert!(numbers().contains(&me));
        let opened = Opened::new(me).unwrap();
        let parent = all.iter().find(|p| p.pid == me).unwrap().parent;
        assert_eq!(opened.parent(), Some(parent));
        assert!(opened.path().unwrap().ends_with(&file));
        assert!(
            opened
                .command_line()
                .unwrap()
                .contains(&file[..file.len() - 4])
        );
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let started = opened.started_at_unix_ms().unwrap();
        assert!(started <= now && now - started < 3_600_000);
        assert!(Opened::new(0).is_none());
    }
}
