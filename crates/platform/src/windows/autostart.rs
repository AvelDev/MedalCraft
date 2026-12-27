//! `Run` entry of the current user, together with the switch of the Task Manager.
use crate::autostart::BACKGROUND;
use ::windows::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, WIN32_ERROR},
    System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
        RegGetValueW, RegSetKeyValueW,
    },
};
use ::windows::core::HSTRING;
use std::{io, path::Path};

const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion";
/// Windows ignores longer commands in `Run`.
const MAX_COMMAND: usize = 260;

pub struct Entry {
    run: HSTRING,
    approved: HSTRING,
    name: HSTRING,
    command: String,
}

fn check(result: WIN32_ERROR) -> io::Result<()> {
    result.ok().map_err(io::Error::from)
}

fn delete(key: &HSTRING, name: &HSTRING) -> io::Result<()> {
    // SAFETY: both names are NUL-terminated and outlive the call.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => check(result),
    }
}

impl Entry {
    pub fn new(exe: &Path, profile: Option<(&str, &Path)>) -> Option<Self> {
        Some(Self::under(ROOT, exe, profile))
    }

    fn under(root: &str, exe: &Path, profile: Option<(&str, &Path)>) -> Self {
        let mut name = "MedalCraft".to_owned();
        let mut command = format!("\"{}\" {BACKGROUND}", exe.display());
        if let Some((id, config)) = profile {
            let config = std::path::absolute(config).unwrap_or_else(|_| config.to_path_buf());
            name = format!("{name} {id}");
            command = format!("{command} --config \"{}\"", config.display());
        }
        Self {
            run: format!(r"{root}\Run").into(),
            approved: format!(r"{root}\Explorer\StartupApproved\Run").into(),
            name: name.into(),
            command,
        }
    }

    fn command(&self) -> Option<String> {
        let mut text = [0u16; MAX_COMMAND + 1];
        let mut bytes = size_of_val(&text) as u32;
        // SAFETY: the buffer is writable and `bytes` holds its size.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &self.run,
                &self.name,
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        let end = text.iter().position(|c| *c == 0)?;
        (result.is_ok()).then(|| String::from_utf16_lossy(&text[..end]))
    }

    /// Switched off in the Task Manager: the first byte is odd then.
    fn blocked(&self) -> bool {
        let mut data = [0u8; 12];
        let mut bytes = data.len() as u32;
        // SAFETY: the buffer is writable and `bytes` holds its size.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &self.approved,
                &self.name,
                RRF_RT_REG_BINARY,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        (result.is_ok() || result == ERROR_MORE_DATA) && data[0] & 1 == 1
    }

    /// An entry of a copy in another folder does not count.
    pub fn enabled(&self) -> bool {
        self.command()
            .is_some_and(|c| c.to_lowercase() == self.command.to_lowercase())
            && !self.blocked()
    }

    pub fn enable(&self) -> io::Result<()> {
        let text: Vec<u16> = self.command.encode_utf16().chain([0]).collect();
        if text.len() > MAX_COMMAND {
            return Err(io::Error::other("the path of the program is too long"));
        }
        // SAFETY: the data pointer and its size in bytes describe `text`.
        check(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &self.run,
                &self.name,
                REG_SZ.0,
                Some(text.as_ptr().cast()),
                size_of_val(text.as_slice()) as u32,
            )
        })?;
        delete(&self.approved, &self.name)
    }

    pub fn remove(&self) -> io::Result<()> {
        delete(&self.run, &self.name)?;
        delete(&self.approved, &self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    /// A key of its own under HKCU, removed at the end; the real entries are not touched.
    struct TestRoot(String);

    impl TestRoot {
        fn new(name: &str) -> Self {
            Self(format!(
                r"Software\MedalCraft-test-{}-{name}",
                std::process::id()
            ))
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            // SAFETY: the key name is valid and belongs to this test.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
        }
    }

    fn task_manager(entry: &Entry, on: bool) {
        let mut data = [0u8; 12];
        data[0] = if on { 2 } else { 3 };
        // SAFETY: the data pointer and size describe `data`.
        check(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &entry.approved,
                &entry.name,
                REG_BINARY.0,
                Some(data.as_ptr().cast()),
                data.len() as u32,
            )
        })
        .unwrap();
    }

    #[test]
    fn switch_follows_the_registry_and_the_task_manager() {
        let root = TestRoot::new("switch");
        let entry = Entry::under(&root.0, Path::new(r"C:\Programy\Zażółć\m.exe"), None);
        assert!(!entry.enabled());
        entry.remove().unwrap(); // nothing to remove is fine

        entry.enable().unwrap();
        assert!(entry.enabled());
        assert_eq!(
            entry.command().unwrap(),
            r#""C:\Programy\Zażółć\m.exe" --background"#
        );
        task_manager(&entry, false);
        assert!(!entry.enabled());
        task_manager(&entry, true);
        assert!(entry.enabled());

        task_manager(&entry, false);
        entry.enable().unwrap(); // the user's newest wish wins
        assert!(entry.enabled());
        entry.remove().unwrap();
        assert!(!entry.enabled() && entry.command().is_none() && !entry.blocked());
    }

    #[test]
    fn copies_and_profiles_have_their_own_state() {
        let root = TestRoot::new("copies");
        let main = Entry::under(&root.0, Path::new(r"C:\a\m.exe"), None);
        let copy = Entry::under(&root.0, Path::new(r"C:\b\m.exe"), None);
        let config = Path::new(r"C:\t\trial.toml");
        let test = Entry::under(&root.0, Path::new(r"C:\a\m.exe"), Some(("01", config)));
        main.enable().unwrap();
        assert!(!copy.enabled() && !test.enabled());
        test.enable().unwrap();
        assert!(
            test.command()
                .unwrap()
                .ends_with(r#"--background --config "C:\t\trial.toml""#)
        );
        test.remove().unwrap();
        assert!(main.enabled());
    }

    #[test]
    fn a_command_that_windows_would_ignore_is_refused() {
        let root = TestRoot::new("long");
        let exe = format!(r"C:\{}\m.exe", "x".repeat(MAX_COMMAND));
        let entry = Entry::under(&root.0, Path::new(&exe), None);
        assert!(entry.enable().is_err() && !entry.enabled());
    }
}
