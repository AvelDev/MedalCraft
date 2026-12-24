//! Which sign-in to the system this is: another one means that the previous run ended
//! because the user signed out or the computer was turned off.

#[cfg(windows)]
pub(crate) fn name() -> String {
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = HANDLE::default();
    let mut found = TOKEN_STATISTICS::default();
    let size = size_of::<TOKEN_STATISTICS>() as u32;
    let mut written = 0;
    // SAFETY: the pointers lead to local variables of the right size, and the token is
    // closed once, only when it was opened.
    let known = unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_ok() && {
            let read = GetTokenInformation(
                token,
                TokenStatistics,
                Some((&raw mut found).cast()),
                size,
                &mut written,
            );
            let _ = CloseHandle(token);
            read.is_ok()
        }
    };
    let id = found.AuthenticationId;
    if known {
        format!("{:x}-{:x}", id.HighPart, id.LowPart)
    } else {
        "unknown".into()
    }
}

#[cfg(not(windows))]
pub(crate) fn name() -> String {
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    format!("{}/{session}", boot.trim())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_session_keeps_its_name() {
        let name = super::name();
        assert!(!name.is_empty() && !name.contains('\n'));
        assert_eq!(name, super::name());
    }
}
