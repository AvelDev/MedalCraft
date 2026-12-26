use crate::system::{Disk, Gpu, Monitor, SystemInfo, Usage};
use ::wasapi::{DeviceEnumerator, Direction};
use ::windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE},
        Graphics::{
            Dxgi::{
                Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, CreateDXGIFactory1,
                DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1, IDXGIDevice,
                IDXGIFactory1, IDXGIOutput6,
            },
            Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW},
        },
        Storage::FileSystem::{
            BusTypeNvme, BusTypeSata, BusTypeUsb, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES,
            FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetVolumeInformationW,
            GetVolumePathNameW, OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{
                DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY,
                PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID,
                STORAGE_PROPERTY_QUERY, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty,
            },
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            SystemInformation::GetTickCount64,
            Threading::{GetCurrentProcess, GetProcessHandleCount, GetProcessTimes},
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    },
    core::{HSTRING, Interface, PCWSTR},
};
use std::{path::Path, time::Duration};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_REMOTE: u32 = 4;

pub fn read(info: &mut SystemInfo, clips: &Path) {
    info.os = os();
    graphics(info);
    info.disk = disk(clips).unwrap_or_default();
    // COM is initialised per thread; keep the caller's apartment untouched.
    let sound = std::thread::spawn(|| sound().ok()).join().ok().flatten();
    if let Some((count, format)) = sound {
        info.sound = Some(count);
        info.sound_format = format;
    }
}

fn os() -> Option<String> {
    let build = super::build_number()?;
    // Windows 11 still calls itself 10 in the registry.
    let name = if build >= 22000 { 11 } else { 10 };
    // Windows 10 2004 has only the older name of it.
    let version = super::registry_text("DisplayVersion")
        .or_else(|| super::registry_text("ReleaseId"))
        .unwrap_or_default();
    Some(format!("Windows {name} {version} ({build})"))
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
        .trim()
        .to_owned()
}

fn graphics(info: &mut SystemInfo) {
    // SAFETY: COM calls on interfaces that these functions return and keep alive.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return;
        };
        for n in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(n) else {
                return;
            };
            let Ok(about) = adapter.GetDesc1() else {
                continue;
            };
            let flags = DXGI_ADAPTER_FLAG(about.Flags as i32);
            if flags.0 & DXGI_ADAPTER_FLAG_SOFTWARE.0 != 0 {
                continue;
            }
            let driver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok();
            let gpu = Gpu {
                name: text(&about.Description),
                driver: driver.map(|v| {
                    let part = |shift: u32| (v >> shift) & 0xffff;
                    format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0))
                }),
                memory: Some(about.DedicatedVideoMemory as u64),
            };
            // Virtual monitors show the same card again.
            if !info.gpus.contains(&gpu) {
                info.gpus.push(gpu);
            }
            info.monitors.extend(monitors(&adapter));
        }
    }
}

fn monitors(adapter: &IDXGIAdapter1) -> Vec<Monitor> {
    let mut out = Vec::new();
    for n in 0.. {
        // SAFETY: COM calls on interfaces kept alive here.
        let about = unsafe {
            let Ok(output) = adapter.EnumOutputs(n) else {
                break;
            };
            output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1())
        };
        let Ok(about) = about else { continue };
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let (mut dpi, mut same) = (0, 0);
        // SAFETY: the name ends with zero, `mode` has its size and the rest are local
        // variables that outlive the calls.
        let (known, scaled) = unsafe {
            (
                EnumDisplaySettingsW(
                    PCWSTR(about.DeviceName.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
                .as_bool(),
                GetDpiForMonitor(about.Monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).is_ok(),
            )
        };
        let area = about.DesktopCoordinates;
        out.push(Monitor {
            width: if known {
                mode.dmPelsWidth
            } else {
                (area.right - area.left).unsigned_abs()
            },
            height: if known {
                mode.dmPelsHeight
            } else {
                (area.bottom - area.top).unsigned_abs()
            },
            // 0 and 1 mean "whatever the hardware does".
            hz: Some(mode.dmDisplayFrequency).filter(|hz| known && *hz > 1),
            scale_percent: scaled.then_some(dpi * 100 / 96),
            hdr: Some(about.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020),
        });
    }
    out
}

fn disk(clips: &Path) -> Option<Disk> {
    let mut root = [0_u16; 512];
    // SAFETY: strings end with zero and the buffers go with their lengths.
    let (kind, file_system) = unsafe {
        GetVolumePathNameW(&HSTRING::from(clips), &mut root).ok()?;
        let root = PCWSTR(root.as_ptr());
        let mut name = [0_u16; 64];
        let known = GetVolumeInformationW(root, None, None, None, None, Some(&mut name));
        (GetDriveTypeW(root), known.ok().map(|()| text(&name)))
    };
    let root = text(&root);
    let kind = match kind {
        DRIVE_REMOTE => Some("network".to_owned()),
        _ => device(root.trim_end_matches('\\')).map(|known| {
            if kind == DRIVE_REMOVABLE {
                format!("{known}, removable")
            } else {
                known
            }
        }),
    };
    Some(Disk { kind, file_system })
}

fn device(volume: &str) -> Option<String> {
    let path = HSTRING::from(format!(r"\\.\{volume}"));
    // SAFETY: the path ends with zero. Without any rights the handle is good only for
    // questions about the device, and those need no administrator.
    let handle = unsafe {
        CreateFileW(
            &path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    let seek = ask::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(handle, StorageDeviceSeekPenaltyProperty);
    let about = ask::<STORAGE_DEVICE_DESCRIPTOR>(handle, StorageDeviceProperty);
    // SAFETY: opened above and closed once.
    let _ = unsafe { CloseHandle(handle) };
    // SAFETY: every byte except 0 means true there; read as a number.
    let seeks = seek.map(|s| unsafe { *(&raw const s.IncursSeekPenalty).cast::<u8>() } != 0);
    let kind = match seeks {
        Some(true) => "HDD",
        Some(false) => "SSD",
        None => "unknown",
    };
    let bus = match about.map(|a| a.BusType) {
        Some(b) if b == BusTypeNvme => ", NVMe",
        Some(b) if b == BusTypeSata => ", SATA",
        Some(b) if b == BusTypeUsb => ", USB",
        _ => "",
    };
    Some(format!("{kind}{bus}"))
}

/// `T` has to be the plain structure that belongs to this property.
fn ask<T: Default>(handle: HANDLE, property: STORAGE_PROPERTY_ID) -> Option<T> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: property,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let (mut answer, mut length) = (T::default(), 0);
    // SAFETY: both buffers are local and go with their sizes; a longer answer is cut.
    unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some((&raw mut answer).cast()),
            size_of::<T>() as u32,
            Some(&mut length),
            None,
        )
    }
    .ok()?;
    Some(answer)
}

type Sound = ((usize, usize), Option<(u32, u16)>);

fn sound() -> Result<Sound, ::wasapi::WasapiError> {
    let _ = ::wasapi::initialize_mta();
    let devices = DeviceEnumerator::new()?;
    let count = |direction| -> Result<usize, ::wasapi::WasapiError> {
        let all = devices.get_device_collection(direction)?;
        Ok(all.get_nbr_devices()? as usize)
    };
    let format = devices
        .get_default_device(Direction::Render)
        .and_then(|d| d.get_device_format())
        .ok()
        .map(|f| (f.get_samplespersec(), f.get_nchannels()));
    Ok((
        (count(Direction::Render)?, count(Direction::Capture)?),
        format,
    ))
}

pub fn usage() -> Option<Usage> {
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut times = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut times;
    let mut handles = 0;
    // SAFETY: the handle of this process needs no closing, and all answers go to local
    // variables of the right size.
    unsafe {
        let me = GetCurrentProcess();
        GetProcessMemoryInfo(me, &mut memory, size).ok()?;
        GetProcessTimes(me, created, ended, kernel, user).ok()?;
        GetProcessHandleCount(me, &mut handles).ok()?;
    }
    let ticks = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some(Usage {
        memory: memory.WorkingSetSize as u64,
        cpu: Duration::from_nanos((ticks(kernel) + ticks(user)) * 100),
        handles: Some(handles),
    })
}

pub fn slept() -> Option<Duration> {
    let mut working = 0;
    // SAFETY: writes one number to a local variable; the other call has no arguments.
    let all = unsafe {
        QueryUnbiasedInterruptTime(&mut working).ok().ok()?;
        GetTickCount64()
    };
    Some(Duration::from_millis(all.saturating_sub(working / 10_000)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_about_the_computer() {
        let mut info = SystemInfo::default();
        read(&mut info, &std::env::temp_dir());
        println!("{info:#?}");
        assert!(info.os.unwrap().starts_with("Windows 1"));
        assert!(info.disk.file_system.is_some());
        assert!(slept().is_some());
    }
}
