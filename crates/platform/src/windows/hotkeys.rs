use crate::hotkeys::virtual_key;
use ::windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
            RegisterHotKey, UnregisterHotKey,
        },
        WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
        },
    },
};
use medalcraft_core::{
    Error, Result,
    hotkey::{Hotkey, HotkeyAction, HotkeyService},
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
        events: mpsc::Sender<HotkeyAction>,
    ) -> Result<()> {
        self.stop();
        let (ready_tx, ready_rx) = std_mpsc::channel::<std::result::Result<u32, String>>();
        let handle = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                let mut msg = MSG::default();
                // SAFETY: creates this thread's message queue; `msg` is a valid MSG.
                unsafe {
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                }
                let mut registered = Vec::new();
                for (id, (hotkey, _)) in bindings.iter().enumerate() {
                    let id = id as i32 + 1;
                    // SAFETY: thread-level hotkey (no HWND); unregistered below on this thread.
                    let result = unsafe {
                        RegisterHotKey(None, id, modifiers(hotkey), virtual_key(hotkey.key))
                    };
                    if let Err(e) = result {
                        for id in registered {
                            // SAFETY: `id` was registered by this thread.
                            let _ = unsafe { UnregisterHotKey(None, id) };
                        }
                        let _ = ready_tx.send(Err(format!(
                            "hotkey {hotkey} is unavailable (used by another app?): {e}"
                        )));
                        return;
                    }
                    registered.push(id);
                }
                // SAFETY: no preconditions.
                let thread_id = unsafe { GetCurrentThreadId() };
                let _ = ready_tx.send(Ok(thread_id));
                loop {
                    // SAFETY: `msg` is valid; returns 0 on WM_QUIT and -1 on error.
                    let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                    if r.0 <= 0 || msg.message == WM_QUIT {
                        break;
                    }
                    if msg.message == WM_HOTKEY {
                        let index = msg.wParam.0.saturating_sub(1);
                        if let Some((_, action)) = bindings.get(index) {
                            let _ = events.try_send(*action);
                        }
                    }
                }
                for id in registered {
                    // SAFETY: `id` was registered by this thread.
                    let _ = unsafe { UnregisterHotKey(None, id) };
                }
            })
            .map_err(|e| Error::backend(format!("spawn hotkey thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => {
                self.thread = Some((thread_id, handle));
                Ok(())
            }
            Ok(Err(message)) => {
                let _ = handle.join();
                Err(Error::backend(message))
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

    #[test]
    fn registers_and_releases_an_unusual_chord() {
        let mut hk = WindowsHotkeys::default();
        let (tx, _rx) = mpsc::channel(4);
        let chord = Hotkey::parse("Ctrl+Alt+Shift+F23").unwrap();
        hk.start(vec![(chord, HotkeyAction::SaveClip)], tx.clone())
            .unwrap();
        // The same chord cannot be registered twice while held.
        let mut other = WindowsHotkeys::default();
        assert!(
            other
                .start(vec![(chord, HotkeyAction::SaveClip)], tx.clone())
                .is_err()
        );
        hk.stop();
        other
            .start(vec![(chord, HotkeyAction::SaveClip)], tx)
            .unwrap();
    }
}
