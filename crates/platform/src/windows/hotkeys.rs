use super::processes::Opened;
use crate::hotkeys::virtual_key;
use ::windows::Win32::{
    Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
            MOD_WIN, RegisterHotKey, UnregisterHotKey,
        },
        WindowsAndMessaging::{
            GetMessageW, KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
            WM_HOTKEY, WM_QUIT, WM_TIMER,
        },
    },
};
use medalcraft_core::{
    Error, Result,
    hotkey::{Hotkey, HotkeyAction, HotkeyEvent, HotkeyService},
};
use std::{sync::mpsc as std_mpsc, thread::JoinHandle};
use tokio::sync::mpsc;

fn modifiers(h: &Hotkey) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    if h.modifiers.ctrl {
        m |= MOD_CONTROL;
    }
    if h.modifiers.alt {
        m |= MOD_ALT;
    }
    if h.modifiers.shift {
        m |= MOD_SHIFT;
    }
    if h.modifiers.meta {
        m |= MOD_WIN;
    }
    m
}

/// How often a key that is down is asked whether it still is. Only then.
const LOOK_MS: u32 = 15;

fn is_down(hotkey: &Hotkey) -> bool {
    // SAFETY: no preconditions; the highest bit means that the key is down.
    unsafe { GetAsyncKeyState(virtual_key(hotkey.key) as i32) < 0 }
}

/// Windows tells the state of the keys only while a program with our rights or lower is in
/// front, although the hotkeys work in every one.
fn sees_keys() -> bool {
    super::foreground_pid()
        .and_then(Opened::new)
        .is_none_or(|p| p.is_open_to_us())
}

/// RegisterHotKey tells only about the press, so the release has to be looked for.
#[derive(Default)]
struct Held {
    /// Places in the bindings, and whether the state of the key can be seen. One that cannot
    /// counts as held until the next press: a hotkey that never works would be worse.
    down: Vec<(usize, bool)>,
    timer: usize,
}

impl Held {
    fn press(&mut self, index: usize, hotkey: &Hotkey, tell: impl Fn(bool, usize)) {
        // MOD_NOREPEAT: it is a new press, whatever happened to the end of the last one.
        self.release(|i| i == index, &tell);
        tell(true, index);
        let seen = is_down(hotkey);
        if seen || !sees_keys() {
            self.down.push((index, seen));
        } else {
            tell(false, index);
        }
        self.follow();
    }

    fn look(&mut self, bindings: &[(Hotkey, HotkeyAction)], tell: impl Fn(bool, usize)) {
        let seen: Vec<usize> = self.down.iter().filter(|d| d.1).map(|d| d.0).collect();
        self.release(|i| seen.contains(&i) && !is_down(&bindings[i].0), &tell);
        self.follow();
    }

    fn release(&mut self, up: impl Fn(usize) -> bool, tell: &impl Fn(bool, usize)) {
        self.down.retain(|(index, _)| {
            let up = up(*index);
            if up {
                tell(false, *index);
            }
            !up
        });
    }

    /// The timer runs only while there is something to look at.
    fn follow(&mut self) {
        let wanted = self.down.iter().any(|d| d.1);
        // SAFETY: a timer of this thread without a window; it ends with the thread at last.
        unsafe {
            if wanted && self.timer == 0 {
                self.timer = SetTimer(None, 0, LOOK_MS, None);
            } else if !wanted && self.timer != 0 {
                let _ = KillTimer(None, self.timer);
                self.timer = 0;
            }
        }
    }
}

/// RegisterHotKey with a thread message queue (no window). Hotkeys belong to the
/// registering thread, so registration, the message loop and cleanup share one thread.
#[derive(Default)]
pub struct WindowsHotkeys {
    thread: Option<(u32, JoinHandle<()>)>,
}

impl HotkeyService for WindowsHotkeys {
    fn start(
        &mut self,
        bindings: Vec<(Hotkey, HotkeyAction)>,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(HotkeyAction, String)>> {
        self.stop();
        let (ready_tx, ready_rx) = std_mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                let mut msg = MSG::default();
                // SAFETY: creates this thread's message queue; `msg` is a valid MSG.
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                }
                let (mut registered, mut failed) = (Vec::new(), Vec::new());
                for (id, (hotkey, action)) in bindings.iter().enumerate() {
                    let id = id as i32 + 1;
                    // SAFETY: thread-level hotkey (no HWND); unregistered below on this thread.
                    let result = unsafe {
                        RegisterHotKey(None, id, modifiers(hotkey), virtual_key(hotkey.key))
                    };
                    match result {
                        Ok(()) => registered.push(id),
                        Err(e) => {
                            let taken = e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult();
                            let why = if taken { "is taken" } else { "is unavailable" };
                            failed.push((*action, format!("hotkey {hotkey} {why}: {e}")));
                        }
                    }
                }
                // SAFETY: no preconditions.
                let thread_id = unsafe { GetCurrentThreadId() };
                let _ = ready_tx.send((thread_id, failed));
                let tell = |pressed, index: usize| {
                    if let Some((_, action)) = bindings.get(index) {
                        let _ = events.try_send(if pressed {
                            HotkeyEvent::Pressed(*action)
                        } else {
                            HotkeyEvent::Released(*action)
                        });
                    }
                };
                let mut held = Held::default();
                loop {
                    // SAFETY: `msg` is valid; returns 0 on WM_QUIT and -1 on error.
                    let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                    if r.0 <= 0 || msg.message == WM_QUIT {
                        break;
                    }
                    if msg.message == WM_HOTKEY {
                        let index = msg.wParam.0.saturating_sub(1);
                        if let Some((hotkey, _)) = bindings.get(index) {
                            held.press(index, hotkey, tell);
                        }
                    } else if msg.message == WM_TIMER {
                        held.look(&bindings, tell);
                    }
                }
                for id in registered {
                    // SAFETY: `id` was registered by this thread.
                    let _ = unsafe { UnregisterHotKey(None, id) };
                }
            })
            .map_err(|e| Error::backend(format!("spawn hotkey thread: {e}")))?;
        match ready_rx.recv() {
            Ok((thread_id, failed)) => {
                self.thread = Some((thread_id, handle));
                Ok(failed)
            }
            Err(_) => Err(Error::backend("hotkey thread exited")),
        }
    }

    fn stop(&mut self) {
        if let Some((thread_id, handle)) = self.thread.take() {
            // SAFETY: posting to a thread id we created; harmless if it already exited.
            let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = handle.join();
        }
    }
}

impl Drop for WindowsHotkeys {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without touching the keyboard: a key that is up, and one that cannot be seen.
    #[test]
    fn every_press_ends() {
        let bindings = vec![(Hotkey::parse("F23").unwrap(), HotkeyAction::SaveClip)];
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |pressed, index: usize| told.borrow_mut().push((pressed, index));
        let mut held = Held {
            down: vec![(0, true)],
            timer: 0,
        };
        held.look(&bindings, tell);
        assert_eq!(told.take(), [(false, 0)]);
        assert!(held.down.is_empty() && held.timer == 0);

        held.down.push((0, false));
        held.look(&bindings, tell);
        assert!(told.borrow().is_empty() && held.down.len() == 1);
        held.press(0, &bindings[0].0, tell);
        assert_eq!(told.take()[..2], [(false, 0), (true, 0)]);
    }

    #[test]
    fn registers_and_releases_an_unusual_chord() {
        let mut hk = WindowsHotkeys::default();
        let (tx, _rx) = mpsc::channel(4);
        let chord = Hotkey::parse("Ctrl+Alt+Shift+F23").unwrap();
        let bindings = vec![(chord, HotkeyAction::SaveClip)];
        assert!(hk.start(bindings.clone(), tx.clone()).unwrap().is_empty());
        // The same chord cannot be registered twice while held; another one still works.
        let mut other = WindowsHotkeys::default();
        let free = Hotkey::parse("Ctrl+Alt+Shift+F24").unwrap();
        let both = vec![
            (chord, HotkeyAction::SaveClip),
            (free, HotkeyAction::ToggleRecording),
        ];
        let failed = other.start(both, tx.clone()).unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, HotkeyAction::SaveClip);
        hk.stop();
        assert!(other.start(bindings, tx).unwrap().is_empty());
    }
}
