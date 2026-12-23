//! A named event that exists as long as any process of this program file runs.
use crate::closing::{Closed, Quit};
use ::windows::Win32::{
    Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, WAIT_OBJECT_0},
    System::Threading::{
        CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
    },
};
use ::windows::core::HSTRING;
use std::{
    io,
    time::{Duration, Instant},
};

fn name() -> io::Result<String> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let hash = exe
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    Ok(format!("Local\\MedalCraft-quit-{hash:016x}"))
}

pub fn listen(quit: Quit) -> io::Result<()> {
    listen_to(&name()?, quit)
}

pub fn close_others(patience: Duration) -> io::Result<Closed> {
    close(&name()?, patience)
}

fn listen_to(name: &str, quit: Quit) -> io::Result<()> {
    // SAFETY: the name outlives the call. The handle is never closed: the system does it at
    // the very end of the process, and only then the name disappears.
    let event = unsafe { CreateEventW(None, true, false, &HSTRING::from(name)) }?;
    let event = event.0 as usize;
    std::thread::Builder::new()
        .name("medalcraft-closing".into())
        .spawn(move || {
            // SAFETY: the event stays open for the life of the process, see above.
            if unsafe { WaitForSingleObject(HANDLE(event as *mut _), INFINITE) } == WAIT_OBJECT_0 {
                quit();
            }
        })?;
    Ok(())
}

/// Signals the event, unless `signal` is off; false when it does not exist.
fn touch(name: &HSTRING, signal: bool) -> io::Result<bool> {
    // SAFETY: the name outlives the call; the handle is closed once, at the end.
    unsafe {
        let event = match OpenEventW(EVENT_MODIFY_STATE, false, name) {
            Ok(event) => event,
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        let done = if signal { SetEvent(event) } else { Ok(()) };
        let _ = CloseHandle(event);
        done?;
    }
    Ok(true)
}

fn close(name: &str, patience: Duration) -> io::Result<Closed> {
    let name = HSTRING::from(name);
    // The event stays signalled, so a copy started meanwhile ends too.
    if !touch(&name, true)? {
        return Ok(Closed::NothingRan);
    }
    let end = Instant::now() + patience;
    while touch(&name, false)? {
        if Instant::now() >= end {
            return Ok(Closed::StillRuns);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(Closed::Ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_copy_is_asked_and_one_that_stays_is_reported() {
        let name = format!("Local\\MedalCraft-quit-test-{}", std::process::id());
        let short = Duration::from_millis(100);
        assert_eq!(close(&name, short).unwrap(), Closed::NothingRan);
        let (asked, count) = std::sync::mpsc::channel();
        for _ in 0..2 {
            let asked = asked.clone();
            listen_to(&name, Box::new(move || asked.send(()).unwrap())).unwrap();
        }
        assert!(count.recv_timeout(short).is_err());
        // This process holds the event, so it counts as running.
        assert_eq!(close(&name, short).unwrap(), Closed::StillRuns);
        for _ in 0..2 {
            count.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }
}
