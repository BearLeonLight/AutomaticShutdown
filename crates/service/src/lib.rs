//! Covers the time when nobody is logged in and the desktop app cannot run.
//! While any user is logged in, the app is in charge and the service idles.
//!
//! The service is part of the desktop executable and starts with
//! `AutomaticShutdown.exe service <command>`.

#[cfg(windows)]
mod host;

/// Handles the arguments after `service`.
#[cfg(windows)]
pub fn main(args: &[String]) -> anyhow::Result<()> {
    host::main(args)
}

#[cfg(not(windows))]
pub fn main(_: &[String]) -> anyhow::Result<()> {
    anyhow::bail!("only Windows is supported")
}
