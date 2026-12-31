use std::{path::PathBuf, time::Duration};

use anyhow::{Result, bail};
use autoshutdown_core::PowerAction;

use crate::{Caller, ServiceState};

const MESSAGE: &str = "only Windows is supported";

pub fn perform(_: PowerAction, _: Caller) -> Result<()> {
    bail!(MESSAGE)
}
pub fn idle_time() -> Result<Duration> {
    bail!(MESSAGE)
}
pub fn user_logged_in() -> Result<bool> {
    bail!(MESSAGE)
}
pub fn data_dir() -> Result<PathBuf> {
    bail!(MESSAGE)
}
pub fn program_dir() -> Result<PathBuf> {
    bail!(MESSAGE)
}
pub fn autostart_enabled() -> bool {
    false
}
pub fn set_autostart(_: bool) -> Result<()> {
    bail!(MESSAGE)
}
pub fn service_state() -> ServiceState {
    ServiceState::NotInstalled
}
pub fn run_service_command_elevated(_: &str) -> Result<()> {
    bail!(MESSAGE)
}
pub fn attach_console() {}
pub fn agent_running() -> bool {
    false
}
pub fn hide_window(_: isize) {}
pub fn show_window(_: isize) {}
pub fn is_window_minimized_and_visible(_: isize) -> bool {
    false
}

pub struct InstanceGuard;

impl InstanceGuard {
    pub fn acquire() -> Result<Option<Self>> {
        bail!(MESSAGE)
    }
    pub fn on_show_request(&self, _: impl Fn() + Send + 'static) -> Result<()> {
        bail!(MESSAGE)
    }
}
