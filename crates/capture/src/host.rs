/// Host family used to pick capture sources and encoder candidates. Passed explicitly so
/// argument builders can be unit-tested for every platform on any machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    Windows,
    Linux,
    /// Linux where only the desktop itself hands out pictures of the screen.
    Wayland,
    Other,
}

impl HostOs {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if medalcraft_core::session::is_wayland() {
            Self::Wayland
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }
}
