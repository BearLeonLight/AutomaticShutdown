use std::{collections::HashMap, time::Duration};

use jiff::{SignedDuration, civil::DateTime};

use crate::{
    config::Config,
    model::{PowerAction, Reminder, Task, TaskId, WhenActive},
    schedule::next_occurrence,
};

/// An occurrence noticed later than this was missed (sleep, clock change) and
/// is dropped: acting on it would surprise whoever just woke the computer.
const MISSED_AFTER: SignedDuration = SignedDuration::from_secs(60);
/// A gap between ticks this long means the computer slept.
const SLEEP_GAP: SignedDuration = SignedDuration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Nothing left to do.
    Finished,
    Scheduled {
        due: DateTime,
    },
    /// Past due, held back by an idle rule.
    Waiting {
        since: DateTime,
    },
    /// Idle long enough after waiting; last warning before acting.
    FinalWarning {
        since: DateTime,
        due: DateTime,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReminderView {
    pub task_id: TaskId,
    pub task_name: String,
    pub action: PowerAction,
    pub due: DateTime,
    pub allow_cancel: bool,
    pub snooze_minutes: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Executed,
    SkippedActive,
    GaveUpWaiting,
    WaitingForIdle,
    Missed,
    Cancelled,
    Snoozed(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    ShowReminder(ReminderView),
    CloseReminder(TaskId),
    Execute {
        task_id: TaskId,
        action: PowerAction,
    },
    Log {
        task_id: TaskId,
        task_name: String,
        event: Event,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskStatus {
    pub phase: Phase,
    pub snoozed: bool,
}

struct Runtime {
    phase: Phase,
    snoozed: bool,
    /// Lead time of the last reminder shown for the current due time.
    reminded: Option<u32>,
    reminder_open: bool,
}

enum IdleVerdict {
    Clear,
    Wait { max_wait_secs: Option<u32> },
    Skip,
}

pub struct Engine {
    config: Config,
    runtime: HashMap<TaskId, Runtime>,
    started: DateTime,
    last_tick: DateTime,
    /// Input before this moment does not count as idle time.
    idle_floor: Option<DateTime>,
}

impl Engine {
    pub fn new(config: Config, now: DateTime) -> Self {
        let mut engine = Self {
            config: Config::default(),
            runtime: HashMap::new(),
            started: now,
            last_tick: now,
            idle_floor: None,
        };
        engine.set_config(config, now);
        engine
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Tasks that did not change keep their progress, including snoozes.
    pub fn set_config(&mut self, config: Config, now: DateTime) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.config, config);
        let resumed = old.settings.paused && !self.config.settings.paused;
        let keep_all =
            !resumed && old.settings.startup_grace_secs == self.config.settings.startup_grace_secs;
        let mut effects = Vec::new();
        let mut runtime = std::mem::take(&mut self.runtime);
        for task in &self.config.tasks {
            let unchanged = keep_all && old.tasks.contains(task);
            let kept = runtime.remove(&task.id);
            let entry = match kept {
                Some(rt) if unchanged => rt,
                other => {
                    if other.is_some_and(|rt| rt.reminder_open) {
                        effects.push(Effect::CloseReminder(task.id));
                    }
                    self.fresh(task, now)
                }
            };
            self.runtime.insert(task.id, entry);
        }
        for (id, rt) in runtime {
            if rt.reminder_open {
                effects.push(Effect::CloseReminder(id));
            }
        }
        if self.config.settings.paused {
            self.close_all(&mut effects);
        }
        effects
    }

    pub fn status(&self, id: TaskId) -> Option<TaskStatus> {
        self.runtime.get(&id).map(|rt| TaskStatus {
            phase: rt.phase.clone(),
            snoozed: rt.snoozed,
        })
    }

    /// Advances every task. `idle` is the time since the last user input.
    pub fn tick(&mut self, now: DateTime, idle: Duration) -> Vec<Effect> {
        let gap = now.duration_since(self.last_tick);
        self.last_tick = now;
        let mut effects = Vec::new();
        if gap > SLEEP_GAP {
            self.idle_floor = Some(now);
        } else if gap < -SLEEP_GAP {
            // The clock went back: times computed from the old one are wrong.
            self.idle_floor = Some(now);
            self.started = self.started.min(now);
            self.close_all(&mut effects);
            for task in &self.config.tasks {
                let fresh = self.fresh(task, now);
                self.runtime.insert(task.id, fresh);
            }
        }
        if self.config.settings.paused {
            return effects;
        }
        let idle = match self.idle_floor {
            Some(floor) => idle.min(now.duration_since(floor).try_into().unwrap_or_default()),
            None => idle,
        };
        for index in 0..self.config.tasks.len() {
            let task = self.config.tasks[index].clone();
            if task.enabled {
                self.tick_task(&task, now, idle, gap > SLEEP_GAP, &mut effects);
            }
        }
        effects
    }

    /// Drops the current occurrence.
    pub fn cancel(&mut self, id: TaskId, now: DateTime) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(task) = self.active_task(id) {
            log(&task, Event::Cancelled, &mut effects);
            self.advance(&task, now, &mut effects);
        }
        effects
    }

    /// Moves the current occurrence to `minutes` after its due time, or after
    /// now when it is already past due.
    pub fn snooze(&mut self, id: TaskId, minutes: u32, now: DateTime) -> Vec<Effect> {
        let mut effects = Vec::new();
        let Some(task) = self.active_task(id) else {
            return effects;
        };
        let Some(rt) = self.runtime.get_mut(&id) else {
            return effects;
        };
        let base = match rt.phase {
            Phase::Scheduled { due } => due.max(now),
            _ => now,
        };
        let Ok(due) = base.checked_add(SignedDuration::from_mins(minutes.into())) else {
            return effects;
        };
        close(rt, id, &mut effects);
        rt.phase = Phase::Scheduled { due };
        rt.snoozed = true;
        rt.reminded = None;
        log(&task, Event::Snoozed(minutes), &mut effects);
        effects
    }

    fn active_task(&self, id: TaskId) -> Option<Task> {
        let finished = matches!(self.runtime.get(&id)?.phase, Phase::Finished);
        let task = self.config.tasks.iter().find(|t| t.id == id)?;
        (task.enabled && !finished).then(|| task.clone())
    }

    fn tick_task(
        &mut self,
        task: &Task,
        now: DateTime,
        idle: Duration,
        slept: bool,
        effects: &mut Vec<Effect>,
    ) {
        let final_warning =
            SignedDuration::from_secs(self.config.settings.final_warning_secs.into());
        let Some(rt) = self.runtime.get_mut(&task.id) else {
            return;
        };
        match rt.phase.clone() {
            Phase::Finished => {}
            Phase::Scheduled { due } if now < due => {
                let left = due.duration_since(now);
                // Of the stages already reached, only the latest matters.
                let stage = task
                    .reminders
                    .iter()
                    .filter(|r| SignedDuration::from_secs(r.before_secs.into()) >= left)
                    .min_by_key(|r| r.before_secs);
                if let Some(stage) = stage
                    && rt.reminded != Some(stage.before_secs)
                {
                    rt.reminded = Some(stage.before_secs);
                    show(rt, task, stage, due, effects);
                }
            }
            Phase::Scheduled { due } => {
                if now.duration_since(due) > MISSED_AFTER {
                    log(task, Event::Missed, effects);
                    return self.advance(task, now, effects);
                }
                match judge(task, now, idle) {
                    IdleVerdict::Clear => self.execute(task, now, effects),
                    IdleVerdict::Skip => {
                        log(task, Event::SkippedActive, effects);
                        self.advance(task, now, effects);
                    }
                    IdleVerdict::Wait { .. } => {
                        close(rt, task.id, effects);
                        rt.phase = Phase::Waiting { since: now };
                        log(task, Event::WaitingForIdle, effects);
                    }
                }
            }
            Phase::Waiting { since } => match judge(task, now, idle) {
                IdleVerdict::Clear => {
                    let stage = task.reminders.iter().min_by_key(|r| r.before_secs);
                    match (stage, now.checked_add(final_warning)) {
                        (Some(stage), Ok(due)) if !final_warning.is_zero() => {
                            rt.phase = Phase::FinalWarning { since, due };
                            show(rt, task, stage, due, effects);
                        }
                        _ => self.execute(task, now, effects),
                    }
                }
                IdleVerdict::Skip => {
                    log(task, Event::SkippedActive, effects);
                    self.advance(task, now, effects);
                }
                IdleVerdict::Wait { max_wait_secs } => {
                    let waited = now.duration_since(since);
                    if max_wait_secs.is_some_and(|m| waited >= SignedDuration::from_secs(m.into()))
                    {
                        log(task, Event::GaveUpWaiting, effects);
                        self.advance(task, now, effects);
                    }
                }
            },
            Phase::FinalWarning { since, due } => {
                if slept || !matches!(judge(task, now, idle), IdleVerdict::Clear) {
                    close(rt, task.id, effects);
                    rt.phase = Phase::Waiting { since };
                } else if now >= due {
                    self.execute(task, now, effects);
                }
            }
        }
    }

    fn execute(&mut self, task: &Task, now: DateTime, effects: &mut Vec<Effect>) {
        log(task, Event::Executed, effects);
        self.advance(task, now, effects);
        effects.push(Effect::Execute {
            task_id: task.id,
            action: task.action,
        });
    }

    fn advance(&mut self, task: &Task, now: DateTime, effects: &mut Vec<Effect>) {
        // Cancelling ahead of time must not bring the same occurrence back.
        // A snoozed due time is not an occurrence, so it does not count.
        let after = match self.runtime.get_mut(&task.id) {
            Some(rt) => {
                close(rt, task.id, effects);
                match rt.phase {
                    Phase::Scheduled { due } if !rt.snoozed => due.max(now),
                    _ => now,
                }
            }
            None => now,
        };
        let fresh = self.fresh(task, after);
        self.runtime.insert(task.id, fresh);
    }

    fn fresh(&self, task: &Task, after: DateTime) -> Runtime {
        let quiet_until = self.started.saturating_add(SignedDuration::from_secs(
            self.config.settings.startup_grace_secs.into(),
        ));
        let due = task
            .triggers
            .iter()
            .filter_map(|t| {
                let after = if t.is_high_frequency() {
                    after.max(quiet_until)
                } else {
                    after
                };
                next_occurrence(t, after)
            })
            .min();
        Runtime {
            phase: due.map_or(Phase::Finished, |due| Phase::Scheduled { due }),
            snoozed: false,
            reminded: None,
            reminder_open: false,
        }
    }

    fn close_all(&mut self, effects: &mut Vec<Effect>) {
        for (id, rt) in &mut self.runtime {
            close(rt, *id, effects);
        }
    }
}

/// Every rule in force must be satisfied. Skipping wins over waiting, and the
/// shortest waiting limit wins over longer ones.
fn judge(task: &Task, now: DateTime, idle: Duration) -> IdleVerdict {
    let mut verdict = IdleVerdict::Clear;
    for rule in &task.idle_rules {
        if rule.window.is_some_and(|w| !w.contains(now.time()))
            || idle >= Duration::from_secs(rule.timeout_secs.into())
        {
            continue;
        }
        let WhenActive::Wait { max_wait_secs } = rule.when_active else {
            return IdleVerdict::Skip;
        };
        let max_wait_secs = match verdict {
            IdleVerdict::Wait {
                max_wait_secs: other,
            } => [max_wait_secs, other].into_iter().flatten().min(),
            _ => max_wait_secs,
        };
        verdict = IdleVerdict::Wait { max_wait_secs };
    }
    verdict
}

fn show(rt: &mut Runtime, task: &Task, stage: &Reminder, due: DateTime, effects: &mut Vec<Effect>) {
    rt.reminder_open = true;
    effects.push(Effect::ShowReminder(ReminderView {
        task_id: task.id,
        task_name: task.name.clone(),
        action: task.action,
        due,
        allow_cancel: stage.allow_cancel,
        snooze_minutes: stage.snooze_minutes.clone(),
    }));
}

fn close(rt: &mut Runtime, id: TaskId, effects: &mut Vec<Effect>) {
    if std::mem::take(&mut rt.reminder_open) {
        effects.push(Effect::CloseReminder(id));
    }
}

fn log(task: &Task, event: Event, effects: &mut Vec<Effect>) {
    effects.push(Effect::Log {
        task_id: task.id,
        task_name: task.name.clone(),
        event,
    });
}
