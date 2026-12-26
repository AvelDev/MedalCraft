//! What the computer is, for reports about problems. Nothing here names a device that the
//! user could have named, a disk or a folder. `None` and empty lists mean "not known".
use std::{path::Path, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemInfo {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub threads: Option<usize>,
    pub memory: Option<u64>,
    pub free_memory: Option<u64>,
    pub gpus: Vec<Gpu>,
    pub monitors: Vec<Monitor>,
    pub disk: Disk,
    /// Devices that play and that record.
    pub sound: Option<(usize, usize)>,
    /// Of the default output: samples per second and channels.
    pub sound_format: Option<(u32, u16)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub driver: Option<String>,
    pub memory: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    pub width: u32,
    pub height: u32,
    pub hz: Option<u32>,
    pub scale_percent: Option<u32>,
    pub hdr: Option<bool>,
}

/// The one with the clips.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    /// Such as "SSD, NVMe".
    pub kind: Option<String>,
    pub file_system: Option<String>,
}

/// What this process uses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub memory: u64,
    /// Of all threads since the start.
    pub cpu: Duration,
    pub handles: Option<u32>,
}

/// Asks drivers and devices, so not on the UI thread. `clips` has to exist.
pub fn read(clips: &Path) -> SystemInfo {
    let mut info = SystemInfo {
        threads: std::thread::available_parallelism().ok().map(Into::into),
        ..SystemInfo::default()
    };
    processor(&mut info);
    native::read(&mut info, clips);
    info
}

/// Of the whole computer, in bytes.
pub fn memory() -> Option<u64> {
    let mut info = SystemInfo::default();
    processor(&mut info);
    info.memory
}

fn processor(info: &mut SystemInfo) {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};
    let wanted = RefreshKind::nothing()
        .with_cpu(CpuRefreshKind::nothing())
        .with_memory(MemoryRefreshKind::nothing().with_ram());
    if let Ok(system) = System::new_with_specifics(wanted) {
        let name = system.cpus().first().map(|c| c.brand().trim().to_owned());
        info.cpu = name.filter(|n| !n.is_empty());
        info.memory = Some(system.total_memory()).filter(|m| *m > 0);
        info.free_memory = info.memory.map(|_| system.available_memory());
    }
}

/// Of this process; zeros when the system does not tell.
pub fn usage() -> Usage {
    native::usage().unwrap_or_default()
}

/// How long the computer has slept since it was turned on.
pub fn slept() -> Option<Duration> {
    native::slept()
}

#[cfg(all(target_os = "windows", feature = "windows-native"))]
use crate::windows::system as native;

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use std::{fs, os::unix::fs::MetadataExt};

    pub fn read(info: &mut SystemInfo, clips: &Path) {
        info.os = os();
        info.gpus = gpus();
        #[cfg(feature = "linux-native")]
        {
            let monitors = crate::linux::x11::monitors().into_iter();
            info.monitors = monitors
                .map(|m| Monitor {
                    width: m.width,
                    height: m.height,
                    ..Monitor::default()
                })
                .collect();
            info.sound = crate::linux::pipewire::count_devices();
        }
        info.disk = disk(clips).unwrap_or_default();
    }

    fn text(path: impl AsRef<Path>) -> Option<String> {
        let text = fs::read_to_string(path).ok()?;
        Some(text.trim().to_owned()).filter(|t| !t.is_empty())
    }

    fn os() -> Option<String> {
        let release = text("/etc/os-release")?;
        let name = release
            .lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
        let kernel = text("/proc/sys/kernel/osrelease").unwrap_or_default();
        let session = if medalcraft_core::session::is_wayland() {
            "Wayland"
        } else {
            "X11"
        };
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let name = name.trim_matches('"');
        Some(format!("{name}, Linux {kernel}, {session} {desktop}"))
    }

    fn gpus() -> Vec<Gpu> {
        let cards = fs::read_dir("/sys/class/drm").into_iter().flatten();
        let mut names: Vec<String> = cards
            .flatten()
            .filter_map(|c| c.file_name().into_string().ok())
            .filter(|n| {
                n.strip_prefix("card")
                    .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        names.sort();
        let one = |name: String| {
            let device = Path::new("/sys/class/drm").join(name).join("device");
            let id = |file| text(device.join(file)).map(|t| t.trim_start_matches("0x").to_owned());
            let driver = fs::read_link(device.join("driver")).ok();
            let driver = driver.and_then(|d| d.file_name()?.to_str().map(str::to_owned));
            Some(Gpu {
                name: format!("PCI {}:{}", id("vendor")?, id("device")?),
                driver: match text("/sys/module/nvidia/version") {
                    Some(version) if driver.as_deref() == Some("nvidia") => {
                        Some(format!("nvidia {version}"))
                    }
                    _ => driver,
                },
                memory: None,
            })
        };
        names.into_iter().filter_map(one).collect()
    }

    fn disk(clips: &Path) -> Option<Disk> {
        let device = fs::metadata(clips).ok()?.dev();
        // As in `gnu_dev_major` and `gnu_dev_minor`.
        let major = (device >> 8) & 0xfff | (device >> 32) & !0xfff;
        let minor = device & 0xff | (device >> 12) & !0xff;
        let number = format!("{major}:{minor}");
        let mounts = text("/proc/self/mountinfo")?;
        let file_system = mounts.lines().find_map(|line| {
            let (mount, source) = line.split_once(" - ")?;
            (mount.split(' ').nth(2)? == number).then(|| source.split(' ').next())?
        });
        let block = Path::new("/sys/dev/block").join(&number);
        // A partition has no queue of its own.
        let rotates = ["queue/rotational", "../queue/rotational"]
            .iter()
            .find_map(|file| text(block.join(file)));
        Some(Disk {
            kind: rotates.map(|r| if r == "1" { "HDD" } else { "SSD" }.into()),
            file_system: file_system.map(Into::into),
        })
    }

    pub fn usage() -> Option<Usage> {
        let status = text("/proc/self/status")?;
        let resident = status.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
        let resident: u64 = resident.split_whitespace().next()?.parse().ok()?;
        let stat = text("/proc/self/stat")?;
        // The name of the program may have spaces.
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        let ticks = |n: usize| fields.get(n)?.parse::<u64>().ok();
        Some(Usage {
            memory: resident * 1024,
            // Linux shows this always as if there were 100 ticks in a second.
            cpu: Duration::from_millis((ticks(11)? + ticks(12)?) * 10),
            handles: fs::read_dir("/proc/self/fd").ok().map(|d| d.count() as u32),
        })
    }

    pub fn slept() -> Option<Duration> {
        #[cfg(feature = "linux-native")]
        {
            use rustix::time::{ClockId, clock_gettime};
            let read = |clock| {
                let t = clock_gettime(clock);
                Duration::new(
                    t.tv_sec.try_into().unwrap_or(0),
                    t.tv_nsec.try_into().unwrap_or(0),
                )
            };
            let working = read(ClockId::Monotonic);
            Some(read(ClockId::Boottime).saturating_sub(working))
        }
        #[cfg(not(feature = "linux-native"))]
        None
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(target_os = "windows", feature = "windows-native")
)))]
mod native {
    use super::*;

    pub fn read(_: &mut SystemInfo, _: &Path) {}

    pub fn usage() -> Option<Usage> {
        None
    }

    pub fn slept() -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_is_described_without_private_things() {
        let dir = tempfile::tempdir().unwrap();
        let info = read(dir.path());
        assert!(info.memory.unwrap() > 1 << 30, "{info:?}");
        assert!(info.threads.unwrap() > 0);
        assert!(info.os.is_some(), "{info:?}");
        let text = format!("{info:?}").to_lowercase();
        for name in ["USERNAME", "COMPUTERNAME", "USER", "HOSTNAME"] {
            if let Ok(value) = std::env::var(name)
                && value.len() > 3
            {
                assert!(!text.contains(&value.to_lowercase()), "{name}");
            }
        }
        assert!(!text.contains("display"), "{text}");
    }

    #[test]
    fn the_process_knows_what_it_uses() {
        let begin = usage();
        let mut n = 0_u64;
        let until = std::time::Instant::now() + Duration::from_millis(200);
        while std::time::Instant::now() < until {
            n = std::hint::black_box(n + 1);
        }
        let end = usage();
        assert!(end.memory > 1 << 20, "{end:?}");
        assert!(end.cpu > begin.cpu, "{begin:?} {end:?}");
        assert!(slept().is_none_or(|s| s < Duration::from_secs(3600 * 24 * 3650)));
    }
}
