//! Notes panics of Rust and, on Windows, exceptions of the system.
use crate::{
    PATIENCE,
    queue::{Entry, Queue, THREAD},
    run::Note,
};
use std::{
    fs::File,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use tracing::Level;

static HAPPENED: AtomicBool = AtomicBool::new(false);
static NOTE: Mutex<Option<File>> = Mutex::new(None);

/// A panic does not always end the program, but it is always worth a report.
pub(crate) fn happened() -> bool {
    HAPPENED.load(Relaxed)
}

pub(crate) fn hook(queue: Arc<Queue>) {
    std::panic::set_hook(Box::new(move |info| {
        HAPPENED.store(true, Relaxed);
        let thread = std::thread::current();
        let place = info.location().map_or_else(String::new, |l| {
            format!("{}:{}:{}", source(l.file()), l.line(), l.column())
        });
        let text = if thread.name() == Some(THREAD) {
            // The message could be the text that could not be cleaned.
            format!("panic in the logs at {place}")
        } else {
            let name = thread.name().unwrap_or("unnamed");
            let why = info.payload_as_str().unwrap_or("(no message)");
            format!("panic in thread {name} at {place}: {why}\n{}", stack())
        };
        for terminal in [false, true] {
            let entry = Entry::new(Level::ERROR, "panic", text.clone(), vec![], terminal);
            queue.push(entry);
        }
        if let Ok(note) = NOTE.try_lock()
            && let Some(note) = &*note
        {
            Note::panicked(note);
        }
        queue.flush(PATIENCE);
    }));
}

/// Without the folders of the computer on which the program was built.
fn source(file: &str) -> String {
    let file = file.replace('\\', "/");
    if let Some((_, rest)) = file.rsplit_once("/registry/src/") {
        // The next folder is the name of the registry.
        return rest.split_once('/').map_or(rest, |(_, r)| r).to_owned();
    }
    for mark in ["library/", "crates/", "apps/", "checkouts/"] {
        if let Some((_, rest)) = file.rsplit_once(&format!("/{mark}")) {
            return format!("{mark}{rest}");
        }
    }
    if file.starts_with('/') || file.contains(':') {
        return file.rsplit('/').next().unwrap_or_default().to_owned();
    }
    file
}

/// Names of functions are not in the released program, so these are offsets in it.
#[cfg(windows)]
fn stack() -> String {
    windows::stack()
}

#[cfg(not(windows))]
fn stack() -> String {
    let text = std::backtrace::Backtrace::force_capture().to_string();
    let mut out = String::from("stack:");
    for line in text.lines().take(120) {
        let line = line.trim();
        match line.strip_prefix("at ") {
            Some(place) => out += &format!(" at {}", source(place)),
            None => out += &format!("\n{line}"),
        }
    }
    out
}

/// From now on crashes are written to this note.
pub(crate) fn watch(note: &Note) {
    let file = note.file().try_clone().ok();
    #[cfg(windows)]
    if let Some(file) = &file {
        windows::watch(file);
    }
    *NOTE.lock().unwrap_or_else(PoisonError::into_inner) = file;
}

/// Closes the note, so that it can be deleted.
pub(crate) fn unwatch() {
    #[cfg(windows)]
    windows::unwatch();
    *NOTE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(windows)]
mod windows {
    use std::{
        ffi::c_void,
        fmt::{self, Write as _},
        fs::File,
        os::windows::io::AsRawHandle,
        ptr::null_mut,
        sync::atomic::{AtomicPtr, Ordering::Relaxed},
    };
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::WriteFile,
        System::{
            Diagnostics::Debug::{
                EXCEPTION_POINTERS, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter,
            },
            LibraryLoader::GetModuleHandleW,
            Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery},
            ProcessStatus::GetMappedFileNameW,
            Threading::GetCurrentProcess,
        },
    };

    /// The open note. The handler must not wait for a lock.
    static NOTE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
    /// Where this program is in the memory.
    static PROGRAM: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

    /// Let the system go on with its own handling of a crash.
    const CONTINUE_SEARCH: i32 = 0;

    /// Text without the heap, which may be broken by then.
    struct Fixed<const N: usize> {
        bytes: [u8; N],
        length: usize,
    }

    impl<const N: usize> Fixed<N> {
        fn new() -> Self {
            Self {
                bytes: [0; N],
                length: 0,
            }
        }

        fn text(&self) -> &[u8] {
            &self.bytes[..self.length]
        }
    }

    impl<const N: usize> fmt::Write for Fixed<N> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            for byte in s.bytes() {
                let place = self.bytes.get_mut(self.length).ok_or(fmt::Error)?;
                *place = byte;
                self.length += 1;
            }
            Ok(())
        }
    }

    fn find_program() {
        // SAFETY: asks only for the address of this program, which never goes away.
        if let Ok(program) = unsafe { GetModuleHandleW(None) } {
            PROGRAM.store(program.0, Relaxed);
        }
    }

    pub fn watch(note: &File) {
        find_program();
        NOTE.store(note.as_raw_handle(), Relaxed);
        // SAFETY: the handler has the right signature and lives as long as the program.
        unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
    }

    pub fn unwatch() {
        NOTE.store(null_mut(), Relaxed);
    }

    /// The module and the offset in it. Asks the kernel and not the loader, whose lock may
    /// be held by the thread that crashed.
    fn place(address: *const c_void, out: &mut impl fmt::Write) {
        let mut memory = MEMORY_BASIC_INFORMATION::default();
        let size = size_of::<MEMORY_BASIC_INFORMATION>();
        // SAFETY: any address may be asked about; the answer goes to a local variable.
        let known = unsafe { VirtualQuery(Some(address), &mut memory, size) } != 0;
        let base = memory.AllocationBase;
        if !known || base.is_null() {
            let _ = write!(out, "nowhere");
            return;
        }
        let offset = (address as usize).wrapping_sub(base as usize);
        // The user may have given the program any name.
        if base == PROGRAM.load(Relaxed) {
            let _ = write!(out, "program+{offset:#x}");
            return;
        }
        let mut name = [0_u16; 300];
        // SAFETY: the buffer is local and its length goes with it.
        let length = unsafe { GetMappedFileNameW(GetCurrentProcess(), address, &mut name) };
        let path = &name[..(length as usize).min(name.len())];
        let last = path.rsplit(|c| *c == u16::from(b'\\')).next();
        let last = last.unwrap_or_default();
        if last.is_empty() {
            let _ = write!(out, "code");
        }
        for c in last.iter().take(40) {
            let c = u8::try_from(*c).map_or('?', char::from);
            let _ = out.write_char(if c.is_ascii_graphic() { c } else { '?' });
        }
        let _ = write!(out, "+{offset:#x}");
    }

    fn frames(skip: u32, count: usize, out: &mut impl fmt::Write) {
        let mut frames = [null_mut::<c_void>(); 40];
        let count = count.min(frames.len());
        // SAFETY: writes at most as many addresses as the slice has.
        let found = unsafe { RtlCaptureStackBackTrace(skip, &mut frames[..count], None) };
        for frame in &frames[..usize::from(found).min(count)] {
            let _ = out.write_char(' ');
            place(*frame, out);
        }
    }

    pub fn stack() -> String {
        // The note may not be open yet.
        find_program();
        let mut out = String::from("stack:");
        frames(2, 40, &mut out);
        out
    }

    fn note(text: &[u8]) {
        let file = NOTE.load(Relaxed);
        if !file.is_null() {
            // SAFETY: the note stays open until `unwatch` forgets it, and the text is alive
            // during the call.
            let _ = unsafe { WriteFile(HANDLE(file), Some(text), None, None) };
        }
    }

    unsafe extern "system" fn on_exception(info: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system gives valid pointers for the time of the call.
        let record = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) };
        let Some(record) = record else {
            return CONTINUE_SEARCH;
        };
        let mut text = Fixed::<200>::new();
        let code = record.ExceptionCode.0;
        let _ = write!(text, "exception {code:#010X} at ");
        place(record.ExceptionAddress, &mut text);
        // First what is sure, then the stack, which may be broken.
        note(text.text());
        let mut text = Fixed::<1200>::new();
        let _ = write!(text, ", stack:");
        frames(0, 24, &mut text);
        note(text.text());
        note(b"\n");
        CONTINUE_SEARCH
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn places_are_modules_with_offsets() {
            let text = stack();
            assert!(text.starts_with("stack: program+0x"), "{text}");
            assert!(text.to_lowercase().contains("kernel32.dll+0x"), "{text}");
            assert!(!text.contains('\\'), "{text}");
            let mut out = String::new();
            place(null_mut(), &mut out);
            assert_eq!(out, "nowhere");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::source;

    #[test]
    fn sources_do_not_tell_who_built_the_program() {
        for (file, wanted) in [
            (
                r"C:\Users\ktoś\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\slint-1.19.1\src\a.rs",
                "slint-1.19.1/src/a.rs",
            ),
            (r"crates\engine\src\lib.rs", "crates/engine/src/lib.rs"),
            (
                "/home/x/MedalCraft/apps/desktop/src/main.rs",
                "apps/desktop/src/main.rs",
            ),
            (
                "/rustc/0a1b2c/library/core/src/option.rs",
                "library/core/src/option.rs",
            ),
            (r"D:\inne\miejsce\x.rs", "x.rs"),
        ] {
            assert_eq!(source(file), wanted);
        }
    }
}
