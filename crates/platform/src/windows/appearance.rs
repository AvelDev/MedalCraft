//! Settings of Windows about the look, read from the registry and from the system.
use windows::{
    Win32::{
        Foundation::HWND,
        System::Registry::{
            HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
        },
        UI::WindowsAndMessaging::{
            GetForegroundWindow, IsIconic, SPI_GETCLIENTAREAANIMATION,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    },
    core::{BOOL, PCWSTR, w},
};

/// Bytes of a value of the current user.
fn read<const N: usize>(key: PCWSTR, name: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<[u8; N]> {
    let mut buffer = [0u8; N];
    let mut size = N as u32;
    // SAFETY: `buffer` and `size` describe writable memory of `size` bytes that outlives the
    // call; `key` and `name` are literals ended with a zero.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            kind,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(buffer)
}

fn theme(name: PCWSTR) -> Option<bool> {
    let bytes = read::<4>(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        name,
        RRF_RT_REG_DWORD,
    )?;
    Some(u32::from_le_bytes(bytes) != 0)
}

pub fn is_light() -> Option<bool> {
    theme(w!("AppsUseLightTheme"))
}

pub fn is_panel_light() -> Option<bool> {
    theme(w!("SystemUsesLightTheme"))
}

pub fn animates() -> bool {
    let mut on = BOOL(1);
    // SAFETY: this question writes one BOOL to the given place, which outlives the call.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_err() || on.as_bool()
}

pub fn country() -> Option<String> {
    let bytes = read::<16>(
        w!(r"Control Panel\International\Geo"),
        w!("Name"),
        RRF_RT_REG_SZ,
    )?;
    let letters = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b));
    let text: Vec<u16> = letters.take_while(|c| *c != 0).collect();
    String::from_utf16(&text).ok()
}

pub fn is_in_front(window: isize) -> bool {
    let window = HWND(window as *mut _);
    // SAFETY: neither call has preconditions; a handle that is gone is simply not in front.
    unsafe {
        !window.is_invalid() && GetForegroundWindow() == window && !IsIconic(window).as_bool()
    }
}
