use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs,
    io::Write,
    path::PathBuf,
    time::Duration,
};

use autoshutdown_core::{Config, Effect, Engine, ReminderView, TaskId};
use autoshutdown_platform::{self as platform, CONFIG_FILE, Caller};
use gpui_kit::{AnyWindowHandle, App, Context, Entity, Global};
use jiff::civil::DateTime;

use crate::text;

const HISTORY_FILE: &str = "history.log";
const HISTORY_LIMIT: usize = 200;

pub struct ModelHandle(pub Entity<AppModel>);
impl Global for ModelHandle {}

pub fn model(cx: &App) -> Entity<AppModel> {
    cx.global::<ModelHandle>().0.clone()
}

pub fn update_config(cx: &mut App, edit: impl FnOnce(&mut Config)) {
    model(cx).update(cx, |m, cx| m.edit_config(edit, cx));
}

pub struct HistoryEntry {
    pub time: String,
    pub task: String,
    pub message: String,
}

pub struct AppModel {
    engine: Engine,
    data_dir: PathBuf,
    /// Set on the command line; overrides the stored setting.
    forced_dry_run: bool,
    pub error: Option<String>,
    /// Newest first.
    pub history: VecDeque<HistoryEntry>,
    pub idle: Duration,
    /// Reminders that should be on screen.
    pub reminders: BTreeMap<TaskId, ReminderView>,
    /// Reminders that have a window.
    pub popups: HashSet<TaskId>,
    pub main_window: Option<AnyWindowHandle>,
}

impl AppModel {
    pub fn load(data_dir: PathBuf, forced_dry_run: bool) -> Self {
        let path = data_dir.join(CONFIG_FILE);
        let (config, error) = match Config::load(&path) {
            Ok(config) => (config, None),
            Err(e) => {
                // Keep the damaged file: the next save replaces the original.
                _ = fs::copy(&path, path.with_extension("json.bad"));
                (
                    Config::default(),
                    Some(format!("設定檔無法讀取，已備份為 config.json.bad：{e:#}")),
                )
            }
        };
        let history = fs::read_to_string(data_dir.join(HISTORY_FILE))
            .unwrap_or_default()
            .lines()
            .rev()
            .take(HISTORY_LIMIT)
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t').map(str::to_owned);
                Some(HistoryEntry {
                    time: parts.next()?,
                    task: parts.next()?,
                    message: parts.next()?,
                })
            })
            .collect();
        Self {
            engine: Engine::new(config, platform::now()),
            data_dir,
            forced_dry_run,
            error,
            history,
            idle: Duration::ZERO,
            reminders: BTreeMap::new(),
            popups: HashSet::new(),
            main_window: None,
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn dry_run(&self) -> bool {
        self.forced_dry_run || self.engine.config().settings.dry_run
    }

    pub fn dry_run_forced(&self) -> bool {
        self.forced_dry_run
    }

    pub fn report_error(&mut self, message: String) {
        self.error = Some(message);
    }

    pub fn edit_config(&mut self, edit: impl FnOnce(&mut Config), cx: &mut Context<Self>) {
        let mut config = self.engine.config().clone();
        edit(&mut config);
        if let Err(e) = config.save(&self.data_dir.join(CONFIG_FILE)) {
            self.error = Some(format!("設定無法儲存，重新啟動後會遺失：{e:#}"));
        }
        let effects = self.engine.set_config(config, platform::now());
        self.apply(effects);
        cx.notify();
    }

    pub fn tick(&mut self, cx: &mut Context<Self>) {
        // An unreadable idle timer counts as activity, which never shuts down
        // a computer that somebody asked to protect.
        self.idle = platform::idle_time().unwrap_or_default();
        let effects = self.engine.tick(platform::now(), self.idle);
        self.apply(effects);
        cx.notify();
    }

    pub fn cancel(&mut self, id: TaskId, cx: &mut Context<Self>) {
        let effects = self.engine.cancel(id, platform::now());
        self.apply(effects);
        cx.notify();
    }

    pub fn snooze(&mut self, id: TaskId, minutes: u32, cx: &mut Context<Self>) {
        let effects = self.engine.snooze(id, minutes, platform::now());
        self.apply(effects);
        cx.notify();
    }

    pub fn dismiss_reminder(&mut self, id: TaskId, cx: &mut Context<Self>) {
        self.reminders.remove(&id);
        cx.notify();
    }

    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::ShowReminder(view) => {
                    self.reminders.insert(view.task_id, view);
                }
                Effect::CloseReminder(id) => {
                    self.reminders.remove(&id);
                }
                Effect::Log {
                    task_name, event, ..
                } => self.record(task_name, text::event(event)),
                Effect::Execute { task_id, action } => {
                    let tasks = &self.engine.config().tasks;
                    let name = tasks
                        .iter()
                        .find(|t| t.id == task_id)
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    let label = text::action(action);
                    if self.dry_run() {
                        self.record(name, format!("測試模式：未實際執行「{label}」"));
                    } else if let Err(e) = platform::perform(action, Caller::Desktop) {
                        self.error = Some(format!("「{label}」執行失敗：{e:#}"));
                        self.record(name, format!("「{label}」執行失敗：{e:#}"));
                    }
                }
            }
        }
    }

    fn record(&mut self, task: String, message: impl Into<String>) {
        let clean = |s: String| s.replace(['\t', '\n', '\r'], " ");
        let entry = HistoryEntry {
            time: text::timestamp(platform::now()),
            task: clean(task),
            message: clean(message.into()),
        };
        let written = fs::create_dir_all(&self.data_dir).and_then(|()| {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.data_dir.join(HISTORY_FILE))?;
            writeln!(file, "{}\t{}\t{}", entry.time, entry.task, entry.message)
        });
        if let Err(e) = written {
            self.error = Some(format!("紀錄無法寫入：{e}"));
        }
        self.history.push_front(entry);
        self.history.truncate(HISTORY_LIMIT);
    }

    pub fn now(&self) -> DateTime {
        platform::now()
    }
}
