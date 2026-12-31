use std::{fs, io, path::Path};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::model::{Task, TaskId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    #[default]
    Tray,
    Quit,
    QuitAndStopService,
    Ask,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitService {
    #[default]
    Keep,
    Stop,
    Ask,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub paused: bool,
    /// Record actions instead of carrying them out.
    pub dry_run: bool,
    /// Hourly and minutely triggers stay quiet this long after start-up, so a
    /// short interval cannot lock the user out in a boot loop.
    pub startup_grace_secs: u32,
    /// Warning shown when a held action is about to run after all.
    pub final_warning_secs: u32,
    /// What closing the main window (X or Alt+F4) does.
    pub close_action: CloseAction,
    /// Hide the main window to the tray when minimized.
    pub minimize_to_tray: bool,
    /// Show separate quit items in the tray menu instead of a single one.
    pub separate_quit_items: bool,
    /// What the single tray quit item does to a running service.
    pub quit_service: QuitService,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            paused: false,
            dry_run: false,
            startup_grace_secs: 300,
            final_warning_secs: 30,
            close_action: CloseAction::Tray,
            minimize_to_tray: true,
            separate_quit_items: true,
            quit_service: QuitService::Keep,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub tasks: Vec<Task>,
}

impl Config {
    /// A missing file yields the defaults. A damaged one is an error, so that
    /// it is never silently replaced by an empty schedule.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("invalid config file {}", path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Replaces the file atomically.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&temp, path).with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn next_task_id(&self) -> TaskId {
        self.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_json_without_window_settings_loads_with_defaults() {
        let json = r#"{
            "settings": {
                "paused": true,
                "dry_run": true,
                "startup_grace_secs": 120,
                "final_warning_secs": 15
            },
            "tasks": []
        }"#;
        let config: Config = serde_json::from_str(json).unwrap();
        assert!(config.settings.paused);
        assert!(config.settings.dry_run);
        assert_eq!(config.settings.startup_grace_secs, 120);
        assert_eq!(config.settings.final_warning_secs, 15);
        assert_eq!(config.settings.close_action, CloseAction::Tray);
        assert!(config.settings.minimize_to_tray);
        assert!(config.settings.separate_quit_items);
        assert_eq!(config.settings.quit_service, QuitService::Keep);
    }

    #[test]
    fn non_default_window_settings_round_trip() {
        let cases = [
            (CloseAction::Quit, QuitService::Stop, "quit", "stop"),
            (
                CloseAction::QuitAndStopService,
                QuitService::Ask,
                "quit_and_stop_service",
                "ask",
            ),
            (CloseAction::Ask, QuitService::Keep, "ask", "keep"),
        ];
        for (close_action, quit_service, expected_close, expected_quit) in cases {
            let config = Config {
                settings: Settings {
                    close_action,
                    minimize_to_tray: false,
                    separate_quit_items: false,
                    quit_service,
                    ..Settings::default()
                },
                tasks: Vec::new(),
            };
            let json = serde_json::to_string(&config).unwrap();
            assert!(json.contains(&format!("\"close_action\":\"{expected_close}\"")));
            assert!(json.contains(&format!("\"quit_service\":\"{expected_quit}\"")));
            let loaded: Config = serde_json::from_str(&json).unwrap();
            assert_eq!(loaded, config);
        }
    }
}
