//! Polling game detector built on `sysinfo`, with Windows foreground tracking and Linux
//! `/proc` hints. Runs with normal user rights: no injection, hooks or driver access.
use crate::catalog::{GameCatalog, ProcessFacts};
use async_trait::async_trait;
use medalcraft_core::{
    Error, Result,
    detection::{GameDetector, GameEvent, GraphicsApi, ProcessInfo},
    media::ProcessIdentity,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct ProcessGameDetector {
    catalog: Arc<GameCatalog>,
    poll: Duration,
    system: Arc<Mutex<System>>,
}

impl ProcessGameDetector {
    pub fn new(catalog: GameCatalog, poll: Duration) -> Result<Self> {
        let system =
            System::new().map_err(|e| Error::backend(format!("process table unavailable: {e}")))?;
        Ok(Self {
            catalog: Arc::new(catalog),
            poll,
            system: Arc::new(Mutex::new(system)),
        })
    }

    async fn scan(&self) -> Result<Vec<ProcessInfo>> {
        let (system, catalog) = (Arc::clone(&self.system), Arc::clone(&self.catalog));
        tokio::task::spawn_blocking(move || {
            let mut system = system
                .lock()
                .map_err(|_| Error::InvalidState("process table poisoned"))?;
            Ok(scan(&mut system, &catalog))
        })
        .await
        .map_err(|e| Error::backend(format!("process scan: {e}")))?
    }
}

fn identity(system: &System, pid: Pid) -> Option<ProcessIdentity> {
    system.process(pid).map(|p| ProcessIdentity {
        pid: pid.as_u32(),
        started_at_unix_ms: p.start_time() * 1000,
    })
}

fn refresh_kind() -> ProcessRefreshKind {
    let kind = ProcessRefreshKind::nothing()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet);
    if cfg!(target_os = "linux") {
        kind.with_environ(UpdateKind::OnlyIfNotSet)
    } else {
        kind
    }
}

fn graphics_hint(pid: u32) -> GraphicsApi {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/maps"))
            .map(|maps| crate::catalog::graphics_from_maps(&maps))
            .unwrap_or(GraphicsApi::Unknown)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        GraphicsApi::Unknown
    }
}

/// Classify every running process; one entry per game title (oldest process wins).
pub fn scan(system: &mut System, catalog: &GameCatalog) -> Vec<ProcessInfo> {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    let mut games: Vec<ProcessInfo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut procs: Vec<_> = system
        .processes()
        .values()
        .filter(|p| p.thread_kind().is_none())
        .collect();
    procs.sort_by_key(|p| (p.start_time(), p.pid()));
    for p in procs {
        let exe = p.exe().map(|e| e.to_string_lossy().into_owned());
        let file_name = p
            .exe()
            .and_then(|e| e.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.name().to_string_lossy().into_owned());
        let facts = ProcessFacts {
            file_name,
            exe: exe.clone(),
            cmd: p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            environ: p
                .environ()
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
        };
        let Some(class) = catalog.classify(&facts) else {
            continue;
        };
        if !seen.insert(class.name.to_lowercase()) {
            continue;
        }
        let pid = p.pid().as_u32();
        games.push(ProcessInfo {
            identity: ProcessIdentity {
                pid,
                started_at_unix_ms: p.start_time() * 1000,
            },
            name: class.name,
            executable: exe.map(PathBuf::from).unwrap_or_default(),
            parent: p.parent().and_then(|pp| identity(system, pp)),
            runtime: class.runtime,
            graphics: graphics_hint(pid),
            steam_app_id: class.steam_app_id,
            window: None,
        });
    }
    find_windows(system, &mut games);
    games
}

/// Assign the largest visible window of each game; child processes count as the game,
/// because some titles start a small process that launches the real one.
fn find_windows(system: &System, games: &mut [ProcessInfo]) {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    if !games.is_empty() {
        let mut best = vec![0u64; games.len()];
        for w in crate::windows::game_windows::list() {
            let mut pid = Some(Pid::from_u32(w.pid));
            let owner = (0..4).find_map(|_| {
                let current = pid?;
                let hit = games
                    .iter()
                    .position(|g| g.identity.pid == current.as_u32());
                pid = system.process(current).and_then(|p| p.parent());
                hit
            });
            if let Some(i) = owner
                && w.area > best[i]
            {
                best[i] = w.area;
                games[i].window = Some(w.window);
            }
        }
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    let _ = (system, games);
}

/// Diff two scans into ordered start/exit events.
pub fn diff(previous: &[ProcessInfo], current: &[ProcessInfo]) -> Vec<GameEvent> {
    let before: HashSet<&ProcessIdentity> = previous.iter().map(|g| &g.identity).collect();
    let after: HashSet<&ProcessIdentity> = current.iter().map(|g| &g.identity).collect();
    let mut events: Vec<GameEvent> = previous
        .iter()
        .filter(|g| !after.contains(&g.identity))
        .map(|g| GameEvent::GameExited(g.identity.clone()))
        .collect();
    events.extend(
        current
            .iter()
            .filter(|g| !before.contains(&g.identity))
            .map(|g| GameEvent::GameStarted(g.clone())),
    );
    events.extend(
        current
            .iter()
            .filter(|g| {
                previous
                    .iter()
                    .any(|p| p.identity == g.identity && p.window != g.window)
            })
            .map(|g| GameEvent::WindowChanged(g.clone())),
    );
    events
}

fn foreground_identity(system: &Arc<Mutex<System>>) -> Option<ProcessIdentity> {
    #[cfg(all(target_os = "windows", feature = "windows-native"))]
    {
        let pid = crate::windows::foreground_pid()?;
        let system = system.lock().ok()?;
        identity(&system, Pid::from_u32(pid))
    }
    #[cfg(not(all(target_os = "windows", feature = "windows-native")))]
    {
        let _ = system;
        None
    }
}

#[async_trait]
impl GameDetector for ProcessGameDetector {
    async fn get_process_info(&self, process: &ProcessIdentity) -> Result<Option<ProcessInfo>> {
        Ok(self
            .scan()
            .await?
            .into_iter()
            .find(|g| &g.identity == process))
    }

    async fn snapshot(&self) -> Result<Vec<ProcessInfo>> {
        self.scan().await
    }

    async fn watch(
        &mut self,
        events: mpsc::Sender<GameEvent>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let mut previous: Vec<ProcessInfo> = Vec::new();
        let mut foreground: Option<ProcessIdentity> = None;
        let mut failures: HashMap<&'static str, u32> = HashMap::new();
        loop {
            match self.scan().await {
                Ok(current) => {
                    for event in diff(&previous, &current) {
                        if events.send(event).await.is_err() {
                            return Ok(());
                        }
                    }
                    previous = current;
                }
                Err(e) => {
                    let count = failures.entry("scan").or_default();
                    *count += 1;
                    tracing::warn!(error = %e, "process scan failed");
                    if *count == 3 && events.send(GameEvent::RescanRequired).await.is_err() {
                        return Ok(());
                    }
                }
            }
            let fg = foreground_identity(&self.system);
            if fg != foreground {
                foreground = fg.clone();
                if events.send(GameEvent::ForegroundChanged(fg)).await.is_err() {
                    return Ok(());
                }
            }
            tokio::select! {
                _ = cancel.cancelled() => return Ok(()),
                _ = tokio::time::sleep(self.poll) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_core::detection::Runtime;

    fn game(pid: u32, name: &str) -> ProcessInfo {
        ProcessInfo {
            identity: ProcessIdentity {
                pid,
                started_at_unix_ms: 1000 + u64::from(pid),
            },
            name: name.into(),
            executable: PathBuf::new(),
            parent: None,
            runtime: Runtime::Native,
            graphics: GraphicsApi::Unknown,
            steam_app_id: None,
            window: None,
        }
    }

    #[test]
    fn diff_reports_exits_then_starts() {
        let a = game(1, "A");
        let b = game(2, "B");
        let c = game(3, "C");
        let events = diff(&[a.clone(), b.clone()], &[b, c.clone()]);
        assert_eq!(
            events,
            vec![GameEvent::GameExited(a.identity), GameEvent::GameStarted(c)]
        );
        assert!(diff(&[], &[]).is_empty());
    }

    #[test]
    fn diff_reports_a_late_window_once() {
        let before = game(1, "A");
        let mut after = before.clone();
        after.window = Some(medalcraft_core::detection::GameWindow {
            handle: 5,
            minimized: false,
        });
        assert_eq!(
            diff(&[before], std::slice::from_ref(&after)),
            vec![GameEvent::WindowChanged(after.clone())]
        );
        assert!(diff(&[after.clone()], &[after]).is_empty());
    }

    #[tokio::test]
    async fn scan_runs_and_finds_user_listed_test_process() {
        // The test binary itself is declared a game through the user list.
        let me = std::env::current_exe().unwrap();
        let file = me.file_name().unwrap().to_string_lossy().into_owned();
        let detector = ProcessGameDetector::new(
            GameCatalog::new(std::slice::from_ref(&file), &[]),
            Duration::from_millis(250),
        )
        .unwrap();
        let games = detector.snapshot().await.unwrap();
        let found = games
            .iter()
            .find(|g| g.identity.pid == std::process::id())
            .expect("test process classified via extra_games");
        assert!(found.identity.started_at_unix_ms > 0);
        assert!(
            detector
                .get_process_info(&found.identity)
                .await
                .unwrap()
                .is_some()
        );
    }
}
