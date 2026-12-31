use jiff::civil::{Date, DateTime, Time};
use serde::{Deserialize, Serialize};

pub type TaskId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerAction {
    /// Applications may still object, e.g. because of unsaved work.
    Shutdown,
    /// Terminates applications without waiting for them.
    ForceShutdown,
    Restart,
}

/// When a task occurs. All times are local wall-clock times.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Once {
        at: DateTime,
    },
    /// Days past the end of the month fall on its last day.
    Yearly {
        month: i8,
        day: i8,
        time: Time,
    },
    /// Days past the end of the month fall on its last day.
    Monthly {
        day: i8,
        time: Time,
    },
    /// `weekdays[0]` is Monday.
    Weekly {
        weekdays: [bool; 7],
        time: Time,
    },
    Daily {
        time: Time,
    },
    /// Hours divisible by `every`, counted from midnight.
    Hourly {
        every: u32,
        minute: i8,
    },
    /// Minutes divisible by `every`, counted from midnight.
    Minutely {
        every: u32,
    },
}

impl Trigger {
    /// Triggers frequent enough to lock the user out in a boot loop.
    pub fn is_high_frequency(&self) -> bool {
        matches!(self, Trigger::Hourly { .. } | Trigger::Minutely { .. })
    }
}

/// What to do when the user is still active at the due time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WhenActive {
    /// Hold the action until the user has been idle long enough. Gives up
    /// after `max_wait_secs`, when set.
    Wait { max_wait_secs: Option<u32> },
    /// Drop this occurrence.
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimeWindow {
    pub from: Time,
    pub to: Time,
}

impl TimeWindow {
    /// The window may cross midnight. Equal ends mean the whole day.
    pub fn contains(&self, t: Time) -> bool {
        if self.from < self.to {
            self.from <= t && t < self.to
        } else {
            t >= self.from || t < self.to
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IdleRule {
    pub timeout_secs: u32,
    pub when_active: WhenActive,
    /// Limits the rule to part of the day. `None` applies it always.
    #[serde(default)]
    pub window: Option<TimeWindow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub before_secs: u32,
    pub allow_cancel: bool,
    /// Offered snooze lengths in minutes. Empty hides the option.
    pub snooze_minutes: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub name: String,
    pub enabled: bool,
    pub action: PowerAction,
    pub triggers: Vec<Trigger>,
    #[serde(default)]
    pub idle_rules: Vec<IdleRule>,
    #[serde(default)]
    pub reminders: Vec<Reminder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoTrigger,
    BadDate,
    NoWeekday,
    BadInterval,
    BadMinute,
    ZeroIdle,
    BadSnooze,
}

impl Task {
    pub fn validate(&self) -> Result<(), Invalid> {
        if self.triggers.is_empty() {
            return Err(Invalid::NoTrigger);
        }
        for trigger in &self.triggers {
            match trigger {
                Trigger::Once { .. } | Trigger::Daily { .. } => {}
                Trigger::Yearly { month, day, .. } => {
                    // 2024 is a leap year, so 29 February is accepted.
                    Date::new(2024, *month, *day).map_err(|_| Invalid::BadDate)?;
                }
                Trigger::Monthly { day, .. } => {
                    if !(1..=31).contains(day) {
                        return Err(Invalid::BadDate);
                    }
                }
                Trigger::Weekly { weekdays, .. } => {
                    if !weekdays.contains(&true) {
                        return Err(Invalid::NoWeekday);
                    }
                }
                Trigger::Hourly { every, minute } => {
                    if !(1..=23).contains(every) {
                        return Err(Invalid::BadInterval);
                    }
                    if !(0..=59).contains(minute) {
                        return Err(Invalid::BadMinute);
                    }
                }
                Trigger::Minutely { every } => {
                    if !(1..=1439).contains(every) {
                        return Err(Invalid::BadInterval);
                    }
                }
            }
        }
        if self.idle_rules.iter().any(|r| r.timeout_secs == 0) {
            return Err(Invalid::ZeroIdle);
        }
        if self
            .reminders
            .iter()
            .flat_map(|r| &r.snooze_minutes)
            .any(|m| !(1..=1440).contains(m))
        {
            return Err(Invalid::BadSnooze);
        }
        Ok(())
    }
}
