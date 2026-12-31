use std::{fs, io, path::Path};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::model::{Task, TaskId};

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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            paused: false,
            dry_run: false,
            startup_grace_secs: 300,
            final_warning_secs: 30,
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
