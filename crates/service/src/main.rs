//! Covers the time when nobody is logged in and the desktop app cannot run.
//! While any user is logged in, the app is in charge and the service idles.

#[cfg(windows)]
mod host;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    host::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("only Windows is supported");
    std::process::exit(1);
}
