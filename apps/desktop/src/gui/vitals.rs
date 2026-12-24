//! Tells the logs now and then what the program uses and whether the computer slept.
use medalcraft_platform::system;
use std::time::{Duration, Instant};

const CHECK: Duration = Duration::from_secs(10);
/// Checks between two summaries.
const SUMMARY: u64 = 6;

pub fn watch() {
    let thread = std::thread::Builder::new().name("vitals".into());
    if let Err(e) = thread.spawn(check) {
        tracing::warn!(error = %e, "no summaries of the process");
    }
}

fn check() {
    let mut slept = system::slept();
    let (mut last, mut since) = (system::usage(), Instant::now());
    for n in 1..=u64::MAX {
        std::thread::sleep(CHECK);
        let now = system::slept();
        let more = now.zip(slept).map(|(now, old)| now.saturating_sub(old));
        slept = now;
        if let Some(time) = more.filter(|t| *t > Duration::from_secs(2)) {
            tracing::info!(seconds = time.as_secs(), "the computer slept");
        }
        if n % SUMMARY == 0 {
            let usage = system::usage();
            let used = usage.cpu.saturating_sub(last.cpu).as_secs_f64();
            // Of one core; FFmpeg is another process.
            let cpu = 100.0 * used / since.elapsed().as_secs_f64();
            tracing::debug!(
                memory_mib = usage.memory >> 20,
                cpu_percent = %format_args!("{cpu:.1}"),
                handles = usage.handles,
                "process"
            );
            (last, since) = (usage, Instant::now());
        }
    }
}

/// For tests of what stays after a crash, so never with the settings of a user.
pub fn crash_for_tests() {
    let Ok(how) = std::env::var("MEDALCRAFT_TEST_CRASH") else {
        return;
    };
    tracing::warn!(how, "a crash for tests in 3 seconds");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        if how == "thread" {
            crash(&how);
        }
        let _ = slint::invoke_from_event_loop(move || crash(&how));
    });
}

fn crash(how: &str) {
    match how {
        // SAFETY: wrong on purpose; the system has to end the program here.
        "native" => unsafe { std::ptr::without_provenance_mut::<u8>(8).write_volatile(1) },
        "abort" => std::process::abort(),
        _ => panic!("a panic for tests in {:?}", std::env::current_exe()),
    }
}
