//! Named objects of the logon session: a mutex as the lock, two semaphores as the
//! question ("show the window") and the answer. Counting keeps several starts apart.
use crate::instance::{Answer, Instance, Pressed, Request, Start};
use ::windows::Win32::{
    Foundation::{
        CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_ABANDONED_0, WAIT_FAILED, WAIT_OBJECT_0,
    },
    System::Threading::{
        CreateMutexW, CreateSemaphoreW, INFINITE, ReleaseMutex, ReleaseSemaphore,
        WaitForMultipleObjects, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
};
use ::windows::core::{HSTRING, Result};
use medalcraft_core::hotkey::HotkeyAction;
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

struct Handle(HANDLE);

// SAFETY: handles of kernel objects may be used from any thread of the process.
unsafe impl Send for Handle {}
// SAFETY: as above; the kernel synchronizes the calls.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    fn mutex(name: &str) -> Result<Self> {
        // SAFETY: the name outlives the call.
        unsafe { CreateMutexW(None, false, &HSTRING::from(name)) }.map(Self)
    }

    fn semaphore(name: &str) -> Result<Self> {
        // SAFETY: the name outlives the call; the counts are valid.
        unsafe { CreateSemaphoreW(None, 0, i32::MAX, &HSTRING::from(name)) }.map(Self)
    }

    fn add_one(&self) {
        // SAFETY: the handle is an open semaphore.
        let _ = unsafe { ReleaseSemaphore(self.0, 1, None) };
    }
}

struct Signals {
    show: Handle,
    shown: Handle,
    end: AtomicBool,
}

/// A mutex belongs to a thread, so the raw handle also keeps this type on that thread.
pub struct Lock {
    mutex: HANDLE,
    _mutex: Handle,
    signals: Arc<Signals>,
    listener: Option<JoinHandle<()>>,
}

impl Lock {
    pub fn listen(&mut self, answer: Answer) -> io::Result<()> {
        let s = Arc::clone(&self.signals);
        let thread = std::thread::Builder::new().name("medalcraft-instance".into());
        self.listener = Some(thread.spawn(move || {
            loop {
                // SAFETY: `s` keeps the semaphore open.
                let woken = unsafe { WaitForSingleObject(s.show.0, INFINITE) };
                if woken != WAIT_OBJECT_0 || s.end.load(Ordering::Acquire) {
                    break;
                }
                if answer(Request::Show) {
                    s.shown.add_one();
                }
            }
        })?);
        Ok(())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.take() {
            self.signals.end.store(true, Ordering::Release);
            self.signals.show.add_one();
            let _ = listener.join();
        }
        // SAFETY: this thread owns the mutex and the handle is still open.
        let _ = unsafe { ReleaseMutex(self.mutex) };
    }
}

/// The hotkeys of Windows always work, so nobody needs commands instead of them.
pub fn press(_key: &str, _action: HotkeyAction) -> io::Result<Pressed> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn start(key: &str, patience: Option<Duration>) -> io::Result<Start> {
    let mutex = Handle::mutex(&format!("Local\\MedalCraft-{key}"))?;
    let signals = Signals {
        show: Handle::semaphore(&format!("Local\\MedalCraft-{key}-show"))?,
        shown: Handle::semaphore(&format!("Local\\MedalCraft-{key}-shown"))?,
        end: AtomicBool::new(false),
    };
    // SAFETY: the mutex handle is open.
    let mut got = unsafe { WaitForSingleObject(mutex.0, 0) };
    if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
        let Some(patience) = patience else {
            return Ok(Start::NoAnswer);
        };
        // SAFETY: plain call; without the right to give the focus away it only fails.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        signals.show.add_one();
        let either = [mutex.0, signals.shown.0];
        // SAFETY: both handles are open for the whole wait.
        got = unsafe { WaitForMultipleObjects(&either, false, patience.as_millis() as u32) };
        if got.0 == WAIT_OBJECT_0.0 + 1 {
            return Ok(Start::Shown);
        }
        if got == WAIT_FAILED {
            return Err(io::Error::last_os_error());
        }
        if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED_0 {
            return Ok(Start::NoAnswer);
        }
    }
    Ok(Start::First(Instance(Some(Lock {
        mutex: mutex.0,
        _mutex: mutex,
        signals: Arc::new(signals),
        listener: None,
    }))))
}
