//! Tells the server that the user is online and what they play. Exists only while the user
//! shares it. All requests go one after another, so a late signal never follows the end.
use medalcraft_core::community::{Community, CommunityError, CommunityResult};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::{sync::watch, time::Instant};

/// The server forgets the status after 15 minutes.
const REPEAT: Duration = Duration::from_secs(10 * 60);
/// Between two signals when the game changes; the server refuses more often than 30 s.
const PAUSE: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub game: Option<String>,
}

/// What the server may have about the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    Nothing,
    Status,
    /// It did not answer to the end, so the status is left to expire.
    Expiring,
}

/// Dropping it also ends the status, in the background.
pub struct Presence {
    wanted: watch::Sender<Option<Shown>>,
    left: watch::Receiver<Left>,
}

type Answer = Pin<Box<dyn Future<Output = CommunityResult<()>> + Send>>;

impl Presence {
    /// `ended`: the server does not know the account any more.
    pub fn start(
        runtime: &tokio::runtime::Handle,
        server: Arc<dyn Community>,
        ended: impl FnOnce(CommunityError) + Send + 'static,
    ) -> Self {
        let send = move |shown: Option<Shown>| -> Answer {
            let server = Arc::clone(&server);
            Box::pin(async move {
                match shown {
                    Some(shown) => server.share_status(shown.game.as_deref()).await,
                    None => server.clear_status().await,
                }
            })
        };
        let (wanted, wishes) = watch::channel(None);
        let (state, left) = watch::channel(Left::Nothing);
        runtime.spawn(async move {
            if let Err(e) = follow(wishes, state, send).await {
                ended(e);
            }
        });
        Self { wanted, left }
    }

    pub fn show(&self, wanted: Option<Shown>) {
        self.wanted.send_if_modified(|old| {
            let changed = *old != wanted;
            *old = wanted;
            changed
        });
    }

    /// False when the status may stay on the server until it expires.
    pub async fn stop(mut self) -> bool {
        self.show(None);
        let ended = self.left.wait_for(|left| *left != Left::Status);
        match tokio::time::timeout(PATIENCE, ended).await {
            Ok(Ok(left)) => *left == Left::Nothing,
            _ => false,
        }
    }
}

async fn follow(
    mut wishes: watch::Receiver<Option<Shown>>,
    left: watch::Sender<Left>,
    send: impl Fn(Option<Shown>) -> Answer,
) -> CommunityResult<()> {
    let mut last: Option<Shown> = None;
    let mut sent_at: Option<Instant> = None;
    let mut wait = REPEAT;
    let mut open = true;
    loop {
        let wish = if open {
            wishes.borrow_and_update().clone()
        } else {
            None
        };
        let Some(wish) = wish else {
            if *left.borrow() == Left::Status {
                let cleared = send(None).await;
                if let Err(e) = &cleared {
                    tracing::info!(error = %e, "the status will expire by itself");
                }
                last = None;
                left.send_replace(match cleared {
                    Ok(()) => Left::Nothing,
                    Err(_) => Left::Expiring,
                });
            }
            if !open {
                return Ok(());
            }
            open = wishes.changed().await.is_ok();
            continue;
        };
        let pause = if last.as_ref() == Some(&wish) {
            wait
        } else {
            PAUSE
        };
        if let Some(due) = sent_at.map(|at| at + pause).filter(|t| *t > Instant::now()) {
            tokio::select! {
                () = tokio::time::sleep_until(due) => {}
                changed = wishes.changed() => {
                    open = changed.is_ok();
                    continue;
                }
            }
        }
        // Before the answer: it can be lost although the server has the status.
        left.send_replace(Left::Status);
        sent_at = Some(Instant::now());
        last = Some(wish.clone());
        wait = REPEAT;
        match send(Some(wish)).await {
            Ok(()) => {}
            Err(e @ CommunityError::SignedOut) => return Err(e),
            Err(CommunityError::Refused(code)) if code == "too_often" => wait = PAUSE,
            Err(e @ CommunityError::Refused(_)) => return Err(e),
            // No hurry: a server that is away or over its limit gets no more signals than usual.
            Err(e) => tracing::info!(error = %e, "status not sent"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Log = Arc<Mutex<Vec<(u64, Option<Option<String>>)>>>;

    fn start(
        answer: impl Fn(usize) -> CommunityResult<()> + Send + Sync + 'static,
    ) -> (Presence, Log) {
        let log = Log::default();
        let (seen, began) = (Arc::clone(&log), Instant::now());
        let send = move |shown: Option<Shown>| -> Answer {
            let mut seen = seen.lock().unwrap();
            seen.push((began.elapsed().as_secs(), shown.map(|s| s.game)));
            let answer = answer(seen.len());
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                answer
            })
        };
        let (wanted, wishes) = watch::channel(None);
        let (state, left) = watch::channel(Left::Nothing);
        tokio::spawn(follow(wishes, state, send));
        (Presence { wanted, left }, log)
    }

    fn game(name: &str) -> Option<Shown> {
        Some(Shown {
            game: Some(name.into()),
        })
    }

    async fn pass(seconds: u64) {
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_every_ten_minutes_and_ends_at_once() {
        let (p, log) = start(|_| Ok(()));
        pass(3600).await;
        assert!(
            log.lock().unwrap().is_empty(),
            "nothing before it is wanted"
        );
        p.show(game("A"));
        pass(1210).await;
        p.show(game("A"));
        p.show(game("B"));
        assert!(p.stop().await);
        pass(3600).await;
        let a = || Some(Some("A".to_owned()));
        let expected = [(3600, a()), (4200, a()), (4800, a()), (4810, None)];
        assert_eq!(*log.lock().unwrap(), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn quick_changes_wait_for_each_other() {
        let (p, log) = start(|_| Ok(()));
        p.show(Some(Shown { game: None }));
        pass(5).await;
        p.show(game("A"));
        pass(5).await;
        p.show(game("B"));
        pass(60).await;
        // The window is closed and opened again.
        p.show(None);
        pass(1).await;
        p.show(game("B"));
        pass(100).await;
        let b = || Some(Some("B".to_owned()));
        let expected = [(0, Some(None)), (60, b()), (70, None), (120, b())];
        assert_eq!(*log.lock().unwrap(), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_server_gets_no_more_signals_and_the_user_learns_about_the_rest() {
        let (p, log) = start(|_| Err(CommunityError::Offline("x".into())));
        p.show(game("A"));
        pass(1210).await;
        assert_eq!(log.lock().unwrap().len(), 3);
        assert!(!p.stop().await);
        assert_eq!(log.lock().unwrap().len(), 4);

        let (p, log) = start(|_| Err(CommunityError::Limit));
        p.show(game("A"));
        pass(5).await;
        drop(p);
        pass(5).await;
        assert_eq!(log.lock().unwrap().last().unwrap().1, None);
    }

    #[tokio::test(start_paused = true)]
    async fn stops_without_an_account_and_slows_down_when_asked() {
        let (p, log) = start(|_| Err(CommunityError::SignedOut));
        p.show(game("A"));
        pass(3600).await;
        p.show(game("B"));
        pass(3600).await;
        assert_eq!(log.lock().unwrap().len(), 1);
        assert!(!p.stop().await);

        let (p, log) = start(|n| match n {
            1 => Err(CommunityError::Refused("too_often".into())),
            _ => Ok(()),
        });
        p.show(game("A"));
        pass(650).await;
        assert_eq!(log.lock().unwrap().len(), 2);
    }
}
