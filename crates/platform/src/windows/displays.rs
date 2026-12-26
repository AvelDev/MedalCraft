use crate::displays::DisplayInfo;
use ::windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    },
    Foundation::{LPARAM, RECT},
    Graphics::{
        Dxgi::{
            Common::{
                DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE180,
                DXGI_MODE_ROTATION_ROTATE270,
            },
            CreateDXGIFactory1, IDXGIFactory1,
        },
        Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW,
            GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
        },
    },
};
use ::windows::core::{BOOL, PCWSTR};
use medalcraft_core::video::{CaptureTarget, Output};

const MONITORINFOF_PRIMARY: u32 = 1;

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the address of the Vec passed by `list` below, which outlives
    // EnumDisplayMonitors; the callback runs synchronously on the same thread.
    let out = unsafe { &mut *(data.0 as *mut Vec<DisplayInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a properly sized MONITORINFOEXW with cbSize set, as required.
    let ok = unsafe { GetMonitorInfoW(monitor, (&mut info as *mut MONITORINFOEXW).cast()) };
    if ok.as_bool() {
        let r = info.monitorInfo.rcMonitor;
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        // Monitor rectangles are DPI-virtualised for unaware processes; the current
        // display mode reports physical pixels, which is what capture produces.
        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: szDevice is NUL-terminated by GetMonitorInfoW; `mode` is sized correctly.
        let physical = unsafe {
            EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
        }
        .as_bool()
        .then_some((mode.dmPelsWidth, mode.dmPelsHeight))
        .filter(|(w, h)| *w > 0 && *h > 0);
        let (width, height) = physical.unwrap_or((
            (r.right - r.left).max(0) as u32,
            (r.bottom - r.top).max(0) as u32,
        ));
        out.push(DisplayInfo {
            index: out.len() as u32,
            id: String::from_utf16_lossy(&info.szDevice[..len]),
            title: String::new(),
            handle: monitor.0 as usize as u64,
            name: String::from_utf16_lossy(&info.szDevice[..len]),
            x: r.left,
            y: r.top,
            width,
            height,
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    BOOL(1)
}

pub fn list() -> Vec<DisplayInfo> {
    let mut out: Vec<DisplayInfo> = Vec::new();
    // SAFETY: the callback only dereferences `out` during this synchronous call.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut out as *mut Vec<DisplayInfo> as isize),
        );
    }
    let names = names();
    for d in &mut out {
        if let Some(n) = names.iter().find(|n| n.source == d.name) {
            (d.id, d.title) = (n.id.clone(), n.title.clone());
        }
    }
    out
}

/// First build where Windows Graphics Capture can work without a yellow border around what it
/// takes (`IsBorderRequired`). Windows 10 ends at 19045.
const NO_BORDER_BUILD: u32 = 20348;

pub fn draws_border(build: Option<u32>) -> bool {
    build.is_some_and(|build| build < NO_BORDER_BUILD)
}

/// A monitor as DXGI, and so FFmpeg, counts it.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    adapter: u32,
    index: u32,
    monitor: u64,
    rotation: u32,
}

fn degrees(rotation: DXGI_MODE_ROTATION) -> u32 {
    match rotation {
        DXGI_MODE_ROTATION_ROTATE90 => 90,
        DXGI_MODE_ROTATION_ROTATE180 => 180,
        DXGI_MODE_ROTATION_ROTATE270 => 270,
        _ => 0,
    }
}

pub fn outputs() -> Vec<Found> {
    let mut all = Vec::new();
    // SAFETY: COM calls on interfaces that these functions return and keep alive.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return all;
        };
        for adapter in 0.. {
            let Ok(card) = factory.EnumAdapters(adapter) else {
                break;
            };
            for index in 0.. {
                let Ok(output) = card.EnumOutputs(index) else {
                    break;
                };
                let Ok(about) = output.GetDesc() else {
                    continue;
                };
                all.push(Found {
                    adapter,
                    index,
                    monitor: about.Monitor.0 as usize as u64,
                    rotation: degrees(about.Rotation),
                });
            }
        }
    }
    all
}

/// The numbers of `list` need not be those of DXGI, so the monitor is found by its handle.
pub fn output_of(
    target: &CaptureTarget,
    shown: &[DisplayInfo],
    outputs: &[Found],
) -> Option<Output> {
    let display = match target {
        CaptureTarget::Monitor { handle, .. } => shown.iter().find(|d| d.handle == *handle),
        CaptureTarget::Display(index) => {
            let index: u32 = index.parse().ok()?;
            shown.iter().find(|d| d.index == index)
        }
        _ => None,
    }?;
    let found = outputs.iter().find(|o| o.monitor == display.handle)?;
    Some(Output {
        adapter: found.adapter,
        index: found.index,
        rotation: found.rotation,
        width: display.width,
        height: display.height,
    })
}

struct Name {
    /// Such as "\\\\.\\DISPLAY1", which changes with the order of the monitors.
    source: String,
    title: String,
    id: String,
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|c| *c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// "\\\\?\\DISPLAY#MODEL#INSTANCE#{class}" without its ends: "MODEL#INSTANCE".
fn identity(path: &str) -> Option<String> {
    let mut parts = path.split('#').skip(1);
    let (model, instance) = (parts.next()?, parts.next()?);
    (!model.is_empty()).then(|| format!("{model}#{instance}"))
}

/// Names and identities of the monitors in use; empty when Windows does not tell.
fn names() -> Vec<Name> {
    let (mut paths, mut modes) = (Vec::new(), Vec::new());
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    // SAFETY: the counts are live, and the second call gets buffers of the sizes it is told.
    let done = unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .is_err()
        {
            return Vec::new();
        }
        paths.resize(path_count as usize, DISPLAYCONFIG_PATH_INFO::default());
        modes.resize(mode_count as usize, DISPLAYCONFIG_MODE_INFO::default());
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if done.is_err() {
        return Vec::new();
    }
    paths.truncate(path_count as usize);
    let named = |p: &DISPLAYCONFIG_PATH_INFO| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            },
            ..Default::default()
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: both structures are live and start with a header that tells their kind and
        // size.
        let known = unsafe {
            DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
        };
        known.then_some(())?;
        Some(Name {
            source: text(&source.viewGdiDeviceName),
            title: text(&target.monitorFriendlyDeviceName),
            id: identity(&text(&target.monitorDevicePath))?,
        })
    };
    paths.iter().filter_map(named).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_has_the_model_and_the_socket() {
        let path = r"\\?\DISPLAY#GSM5B7F#5&1a2b3c&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(identity(path).unwrap(), "GSM5B7F#5&1a2b3c&0&UID4352");
        assert_eq!(identity("WinDisc"), None);
    }

    #[test]
    fn only_windows_10_draws_a_border() {
        for (build, border) in [
            (Some(17763), true),
            (Some(19045), true),
            (Some(20348), false),
            (Some(22000), false),
            (Some(26200), false),
            (None, false),
        ] {
            assert_eq!(draws_border(build), border, "{build:?}");
        }
    }

    #[test]
    fn a_monitor_is_found_by_its_handle_and_not_by_its_number() {
        let shown = |index, handle, (width, height)| DisplayInfo {
            index,
            handle,
            name: String::new(),
            title: String::new(),
            id: String::new(),
            x: 0,
            y: 0,
            width,
            height,
            primary: false,
        };
        let shown = [
            shown(0, 11, (1920, 1080)),
            shown(1, 22, (1080, 1920)),
            shown(2, 33, (800, 600)),
        ];
        let found = |adapter, index, monitor, rotation| Found {
            adapter,
            index,
            monitor,
            rotation,
        };
        let outputs = [found(0, 0, 22, 90), found(1, 0, 11, 0)];
        let output = |target| output_of(&target, &shown, &outputs);
        let by_number = output(CaptureTarget::Display("0".into())).unwrap();
        assert_eq!((by_number.adapter, by_number.index), (1, 0));
        let by_handle = output(CaptureTarget::Monitor {
            handle: 22,
            area: shown[1].area(),
            part: None,
        });
        let turned = Output {
            adapter: 0,
            index: 0,
            rotation: 90,
            width: 1080,
            height: 1920,
        };
        assert_eq!(by_handle, Some(turned));
        assert_eq!(output(CaptureTarget::Display("2".into())), None);
        assert_eq!(output(CaptureTarget::Display("7".into())), None);
        assert_eq!(output(CaptureTarget::Window("id:11".into())), None);
    }

    #[test]
    fn dxgi_knows_every_monitor() {
        let (all, outputs) = (list(), outputs());
        for d in &all {
            let target = CaptureTarget::Display(d.index.to_string());
            assert!(output_of(&target, &all, &outputs).is_some(), "{}", d.index);
        }
    }

    #[test]
    fn every_monitor_has_its_own_identity() {
        let all = list();
        for (i, d) in all.iter().enumerate() {
            assert!(!d.id.is_empty() && d.handle != 0);
            assert!(all[..i].iter().all(|other| other.id != d.id));
        }
    }
}
