//! Between the adapter of the hotkeys and the engine: waits as long as a key has to be held.
//! A task of its own, because the engine may be busy when the key goes up.
use medalcraft_core::{
    hold::Holds,
    hotkey::{HotkeyAction, HotkeyEvent},
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Ends when the adapter drops its sender. A key that is down then is forgotten.
pub(crate) async fn relay(
    mut keys: mpsc::Receiver<HotkeyEvent>,
    times: Vec<(HotkeyAction, Duration)>,
    engine: mpsc::Sender<HotkeyEvent>,
) {
    let mut holds = Holds::new(times);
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
                Some(HotkeyEvent::Pressed(a)) if holds.press(a, Instant::now()) => vec![a],
                Some(HotkeyEvent::Released(a)) if holds.release(a, Instant::now()) => vec![a],
                Some(HotkeyEvent::Pressed(_) | HotkeyEvent::Released(_)) => Vec::new(),
                Some(other) => {
                    let _ = engine.send(other).await;
                    Vec::new()
                }
            },
            () = time => holds.due(Instant::now()),
        };
        for action in ready {
            let _ = engine.send(HotkeyEvent::Pressed(action)).await;
        }
    }
}
