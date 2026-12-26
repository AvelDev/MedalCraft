//! Between the adapter of the hotkeys and the engine: waits as long as a key has to be held.
//! A task of its own, because the engine may be busy when the key goes up.
use medalcraft_core::{
    hold::Holds,
    hotkey::{HotkeyEvent, Shortcut},
};
use std::time::Instant;
use tokio::sync::mpsc;

/// What the engine hears about the hotkeys.
pub(crate) enum Key {
    Run(Shortcut),
    /// Anything else that the adapter said.
    Told(HotkeyEvent),
}

/// Ends when the adapter drops its sender. A key that is down then is forgotten.
pub(crate) async fn relay(
    mut keys: mpsc::Receiver<HotkeyEvent>,
    mut holds: Holds,
    engine: mpsc::Sender<Key>,
) {
    loop {
        let next = holds.next();
        let time = async {
            match next {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        let ready = tokio::select! {
            // A key that went up in time counts before the time does.
            biased;
            event = keys.recv() => match event {
                None => return,
                Some(HotkeyEvent::Pressed(i)) => Vec::from_iter(holds.press(i, Instant::now())),
                Some(HotkeyEvent::Released(i)) => Vec::from_iter(holds.release(i, Instant::now())),
                Some(other) => {
                    let _ = engine.send(Key::Told(other)).await;
                    Vec::new()
                }
            },
            () = time => holds.due(Instant::now()),
        };
        for shortcut in ready {
            let _ = engine.send(Key::Run(shortcut)).await;
        }
    }
}
