//! Global hotkeys of an X11 session: passive grabs on the root window.
use medalcraft_core::{
    Error, Result,
    hotkey::{Hotkey, HotkeyAction, HotkeyEvent, HotkeyService, Key},
};
use std::{
    sync::{Arc, mpsc as std_mpsc},
    thread::JoinHandle,
};
use tokio::sync::mpsc;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, Keycode,
            Mapping, ModMask, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

type Bindings = Vec<(Hotkey, HotkeyAction)>;
type XResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const XK_NUM_LOCK: u32 = 0xff7f;

/// Values from X11/keysymdef.h.
fn keysym(key: Key) -> u32 {
    match key {
        Key::F(n) => 0xffbe + u32::from(n) - 1,
        // The unshifted level has the small letter.
        Key::Letter(c) => c.to_ascii_lowercase() as u32,
        Key::Digit(c) => c as u32,
        Key::PrintScreen => 0xff61,
        Key::Insert => 0xff63,
        Key::Delete => 0xffff,
        Key::Home => 0xff50,
        Key::End => 0xff57,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::Pause => 0xff13,
        Key::ScrollLock => 0xff14,
        Key::Space => 0x20,
    }
}

fn modifiers(hotkey: &Hotkey) -> ModMask {
    let m = hotkey.modifiers;
    [
        (m.ctrl, ModMask::CONTROL),
        (m.alt, ModMask::M1),
        (m.shift, ModMask::SHIFT),
        (m.meta, ModMask::M4),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(ModMask::from(0u16), |all, (_, mask)| all | mask)
}

/// Caps Lock and Num Lock must not matter, but a grab is for one exact set of modifiers.
fn with_locks(wanted: ModMask, num_lock: ModMask) -> Vec<ModMask> {
    let caps = ModMask::LOCK;
    let mut all = vec![wanted, wanted | caps];
    if num_lock != ModMask::from(0u16) {
        all.extend([wanted | num_lock, wanted | caps | num_lock]);
    }
    all
}

/// The keys that the current layout gives a symbol, best first: without Shift or AltGr.
fn keycodes(first: Keycode, per_key: usize, symbols: &[u32], wanted: u32) -> Vec<Keycode> {
    let mut found: Vec<(usize, Keycode)> = symbols
        .chunks(per_key.max(1))
        .enumerate()
        .filter_map(|(i, levels)| {
            let level = levels.iter().position(|s| *s == wanted)?;
            Some((level, first.checked_add(u8::try_from(i).ok()?)?))
        })
        .collect();
    found.sort_unstable();
    let best = found.first().map(|(level, _)| *level);
    found.retain(|(level, _)| Some(*level) == best);
    found.into_iter().map(|(_, code)| code).collect()
}

struct Keyboard {
    first: Keycode,
    per_key: usize,
    symbols: Vec<u32>,
    num_lock: ModMask,
}

impl Keyboard {
    fn read(x: &RustConnection) -> XResult<Self> {
        let (first, last) = (x.setup().min_keycode, x.setup().max_keycode);
        let map = x.get_keyboard_mapping(first, last - first + 1)?.reply()?;
        let mut keyboard = Self {
            first,
            per_key: map.keysyms_per_keycode.into(),
            symbols: map.keysyms,
            num_lock: ModMask::from(0u16),
        };
        let locks = keyboard.find(XK_NUM_LOCK);
        let held = x.get_modifier_mapping()?.reply()?;
        let row = usize::from(held.keycodes_per_modifier()).max(1);
        if let Some(i) = held
            .keycodes
            .chunks(row)
            .position(|keys| keys.iter().any(|k| *k != 0 && locks.contains(k)))
        {
            keyboard.num_lock = ModMask::from(1u16 << i);
        }
        Ok(keyboard)
    }

    fn find(&self, symbol: u32) -> Vec<Keycode> {
        keycodes(self.first, self.per_key, &self.symbols, symbol)
    }
}

/// Which action a key press means.
struct Grabbed {
    keys: Vec<(Keycode, ModMask, HotkeyAction)>,
    /// Without the locks and the buttons of the mouse.
    relevant: ModMask,
}

impl Grabbed {
    fn action(&self, code: Keycode, state: u16) -> Option<HotkeyAction> {
        let held = ModMask::from(state & u16::from(self.relevant));
        let hit = |k: &&(Keycode, ModMask, HotkeyAction)| k.0 == code && k.1 == held;
        self.keys.iter().find(hit).map(|k| k.2)
    }
}

fn grab(
    x: &RustConnection,
    root: Window,
    bindings: &Bindings,
) -> XResult<(Grabbed, Vec<(HotkeyAction, String)>)> {
    x.ungrab_key(0, root, ModMask::ANY)?;
    let keyboard = Keyboard::read(x)?;
    let relevant = ModMask::CONTROL | ModMask::M1 | ModMask::SHIFT | ModMask::M4;
    let (mut keys, mut failed) = (Vec::new(), Vec::new());
    for (hotkey, action) in bindings {
        let wanted = modifiers(hotkey);
        let codes = keyboard.find(keysym(hotkey.key));
        if codes.is_empty() {
            failed.push((
                *action,
                format!("the keyboard has no key for the hotkey {hotkey}"),
            ));
            continue;
        }
        let mut taken = false;
        for code in codes {
            for mask in with_locks(wanted, keyboard.num_lock) {
                let mode = GrabMode::ASYNC;
                let result = x.grab_key(false, root, mask, code, mode, mode)?.check();
                taken |= result.is_err();
            }
            keys.push((code, wanted, *action));
        }
        if taken {
            // A part of it may have worked; half a hotkey would only confuse.
            for (code, ..) in keys.iter().filter(|k| k.2 == *action) {
                for mask in with_locks(wanted, keyboard.num_lock) {
                    x.ungrab_key(*code, root, mask)?;
                }
            }
            keys.retain(|k| k.2 != *action);
            failed.push((
                *action,
                format!("hotkey {hotkey} is taken by another program"),
            ));
        }
    }
    x.flush()?;
    Ok((Grabbed { keys, relevant }, failed))
}

struct Running {
    x: Arc<RustConnection>,
    /// Gets the message that ends the thread.
    window: Window,
    thread: JoinHandle<()>,
}

#[derive(Default)]
pub struct X11Hotkeys(Option<Running>);

fn connect() -> XResult<(RustConnection, Window, Window)> {
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let window = x.generate_id()?;
    let aux = CreateWindowAux::new();
    let class = WindowClass::INPUT_ONLY;
    x.create_window(0, window, root, 0, 0, 1, 1, 0, class, 0, &aux)?
        .check()?;
    Ok((x, root, window))
}

/// The server knows that a repeating key is still down, whatever events it makes of it.
fn is_down(keys: &[u8; 32], code: Keycode) -> bool {
    keys[usize::from(code / 8)] & (1 << (code % 8)) != 0
}

fn listen(
    x: &RustConnection,
    root: Window,
    bindings: &Bindings,
    mut grabbed: Grabbed,
    events: &mpsc::Sender<HotkeyEvent>,
) -> XResult<()> {
    // A held key repeats as pairs of a release and a press of the same moment.
    let mut released = None;
    let mut down: Vec<(Keycode, HotkeyAction)> = Vec::new();
    loop {
        match x.wait_for_event()? {
            Event::KeyPress(e) => {
                let repeated = released == Some((e.detail, e.time));
                if let Some(action) = grabbed.action(e.detail, e.state.into())
                    && !repeated
                {
                    // The end of the last press got lost.
                    if down.contains(&(e.detail, action)) {
                        let _ = events.try_send(HotkeyEvent::Released(action));
                    } else {
                        down.push((e.detail, action));
                    }
                    let _ = events.try_send(HotkeyEvent::Pressed(action));
                }
            }
            Event::KeyRelease(e) => {
                released = Some((e.detail, e.time));
                if down.iter().any(|(code, _)| *code == e.detail)
                    && !is_down(&x.query_keymap()?.reply()?.keys, e.detail)
                {
                    // A modifier may be up already, so only the key counts.
                    down.retain(|(code, action)| {
                        if *code == e.detail {
                            let _ = events.try_send(HotkeyEvent::Released(*action));
                        }
                        *code != e.detail
                    });
                }
            }
            // Another layout: the same symbol may be on another key.
            Event::MappingNotify(e) if e.request != Mapping::POINTER => {
                let failed;
                (grabbed, failed) = grab(x, root, bindings)?;
                for (action, message) in failed {
                    tracing::warn!(?action, %message, "hotkey lost with the new layout");
                }
            }
            Event::ClientMessage(_) => return Ok(()),
            _ => {}
        }
    }
}

impl HotkeyService for X11Hotkeys {
    fn start(
        &mut self,
        bindings: Bindings,
        events: mpsc::Sender<HotkeyEvent>,
    ) -> Result<Vec<(HotkeyAction, String)>> {
        self.stop();
        let (x, root, window) =
            connect().map_err(|e| Error::unsupported(format!("global hotkeys: {e}")))?;
        let x = Arc::new(x);
        let connection = Arc::clone(&x);
        let (ready, grabs) = std_mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                let result = grab(&connection, root, &bindings).and_then(|(grabbed, failed)| {
                    let _ = ready.send(failed);
                    listen(&connection, root, &bindings, grabbed, &events)
                });
                if let Err(e) = result {
                    tracing::warn!(error = %e, "global hotkeys ended");
                }
            })
            .map_err(|e| Error::backend(format!("spawn hotkey thread: {e}")))?;
        self.0 = Some(Running { x, window, thread });
        grabs.recv().map_err(|_| {
            self.stop();
            Error::backend("the X server did not take the hotkeys")
        })
    }

    fn stop(&mut self) {
        if let Some(r) = self.0.take() {
            let message = ClientMessageEvent::new(32, r.window, 1u32, [0u32; 5]);
            let sent =
                r.x.send_event(false, r.window, EventMask::NO_EVENT, message)
                    .is_ok()
                    && r.x.flush().is_ok();
            // Without the X server the thread has ended by itself.
            if sent || r.thread.is_finished() {
                let _ = r.thread.join();
            }
        }
    }
}

impl Drop for X11Hotkeys {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_symbols() {
        assert_eq!(keysym(Key::F(8)), 0xffc5);
        assert_eq!(keysym(Key::F(24)), 0xffd5);
        assert_eq!(keysym(Key::Letter('S')), 0x73);
        assert_eq!(keysym(Key::Digit('7')), 0x37);
    }

    #[test]
    fn finds_the_key_without_shift() {
        // Two levels per key: 9 is `1 !`, 10 is `! 1`, 11 is `1 1`.
        let symbols = [0x31, 0x21, 0x21, 0x31, 0x31, 0x31];
        assert_eq!(keycodes(9, 2, &symbols, 0x31), [9, 11]);
        assert_eq!(keycodes(9, 2, &symbols, 0x21), [10]);
        assert!(keycodes(9, 2, &symbols, 0x32).is_empty());
    }

    #[test]
    fn reads_the_state_of_a_key() {
        let mut keys = [0; 32];
        keys[9] = 0b100;
        assert!(is_down(&keys, 74));
        assert!(!is_down(&keys, 73) && !is_down(&keys, 75) && !is_down(&keys, 255));
    }

    #[test]
    fn locks_do_not_matter() {
        let chord = Hotkey::parse("Ctrl+Alt+F8").unwrap();
        let wanted = modifiers(&chord);
        assert_eq!(wanted, ModMask::CONTROL | ModMask::M1);
        assert_eq!(with_locks(wanted, ModMask::M2).len(), 4);
        assert_eq!(with_locks(wanted, ModMask::from(0u16)).len(), 2);
        let grabbed = Grabbed {
            keys: vec![(74, wanted, HotkeyAction::SaveClip)],
            relevant: ModMask::CONTROL | ModMask::M1 | ModMask::SHIFT | ModMask::M4,
        };
        let state = u16::from(wanted | ModMask::M2 | ModMask::LOCK) | 0x100;
        assert_eq!(grabbed.action(74, state), Some(HotkeyAction::SaveClip));
        assert_eq!(grabbed.action(74, state | 1), None);
        assert_eq!(grabbed.action(75, state), None);
    }

    /// Needs an X server; CI and the check scripts have none.
    #[test]
    fn a_taken_hotkey_is_reported() {
        if std::env::var_os("DISPLAY").is_none() || medalcraft_core::session::is_wayland() {
            return;
        }
        let (tx, _rx) = mpsc::channel(4);
        let chord = Hotkey::parse("Ctrl+Alt+Shift+F9").unwrap();
        let free = Hotkey::parse("Ctrl+Alt+Shift+F10").unwrap();
        let mut first = X11Hotkeys::default();
        let bindings = vec![(chord, HotkeyAction::SaveClip)];
        assert!(
            first
                .start(bindings.clone(), tx.clone())
                .unwrap()
                .is_empty()
        );
        let mut other = X11Hotkeys::default();
        let both = vec![
            (chord, HotkeyAction::SaveClip),
            (free, HotkeyAction::ToggleRecording),
        ];
        let failed = other.start(both, tx.clone()).unwrap();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, HotkeyAction::SaveClip);
        first.stop();
        assert!(other.start(bindings, tx).unwrap().is_empty());
    }
}
