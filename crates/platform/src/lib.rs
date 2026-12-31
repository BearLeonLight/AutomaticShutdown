//! OS integration. Windows is the supported platform; elsewhere the crate
//! still compiles, so the workspace can be checked and tested, but every
//! operation reports that it is unsupported.

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::*;

pub const SERVICE_NAME: &str = "AutomaticShutdown";
/// Name of the installed copy of the program that runs as the service.
pub const SERVICE_EXE: &str = "autoshutdown-service.exe";
pub const CONFIG_FILE: &str = "config.json";

/// Who is asking for the shutdown. A service has no desktop session of its
/// own and needs a different system call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    Desktop,
    Service,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    NotInstalled,
    Stopped,
    Running,
}

/// Current local wall-clock time.
pub fn now() -> jiff::civil::DateTime {
    jiff::ZonedDateTime::now().datetime()
}
