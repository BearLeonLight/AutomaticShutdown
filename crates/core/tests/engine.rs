use std::time::Duration;

use autoshutdown_core::*;
use jiff::{
    SignedDuration,
    civil::{DateTime, time},
};

const BUSY: Duration = Duration::ZERO;
const AWAY: Duration = Duration::from_secs(100_000);

fn dt(s: &str) -> DateTime {
    s.parse().unwrap()
}

fn task() -> Task {
    Task {
        id: 1,
        name: "t".into(),
        enabled: true,
        action: PowerAction::Shutdown,
        triggers: vec![Trigger::Daily {
            time: time(23, 0, 0, 0),
        }],
        idle_rules: vec![],
        reminders: vec![],
    }
}

fn reminder(before_secs: u32) -> Reminder {
    Reminder {
        before_secs,
        allow_cancel: true,
        snooze_minutes: vec![10],
    }
}

fn rule(timeout_secs: u32, when_active: WhenActive) -> IdleRule {
    IdleRule {
        timeout_secs,
        when_active,
        window: None,
    }
}

struct Sim {
    engine: Engine,
    now: DateTime,
    log: Vec<(DateTime, Effect)>,
}

impl Sim {
    fn new(tasks: Vec<Task>, now: &str) -> Self {
        let config = Config {
            tasks,
            ..Default::default()
        };
        Self {
            engine: Engine::new(config, dt(now)),
            now: dt(now),
            log: vec![],
        }
    }
    /// Ticks once a second up to and including `until`.
    fn run(&mut self, until: &str, idle: Duration) -> &mut Self {
        while self.now < dt(until) {
            self.now = self.now.checked_add(SignedDuration::from_secs(1)).unwrap();
            self.tick(idle);
        }
        self
    }
    fn tick(&mut self, idle: Duration) {
        let effects = self.engine.tick(self.now, idle);
        self.log.extend(effects.into_iter().map(|e| (self.now, e)));
    }
    fn executed(&self) -> Vec<DateTime> {
        self.log
            .iter()
            .filter(|(_, e)| matches!(e, Effect::Execute { .. }))
            .map(|(t, _)| *t)
            .collect()
    }
    fn reminders(&self) -> Vec<DateTime> {
        self.log
            .iter()
            .filter(|(_, e)| matches!(e, Effect::ShowReminder(_)))
            .map(|(t, _)| *t)
            .collect()
    }
    fn has(&self, event: Event) -> bool {
        self.log
            .iter()
            .any(|(_, e)| matches!(e, Effect::Log { event: x, .. } if *x == event))
    }
}

#[test]
fn fires_once_at_the_due_time_with_every_reminder_stage() {
    let mut t = task();
    t.reminders = vec![reminder(60), reminder(600), reminder(300)];
    let mut s = Sim::new(vec![t], "2027-01-01T22:45");
    s.run("2027-01-01T23:05", BUSY);
    assert_eq!(s.executed(), [dt("2027-01-01T23:00")]);
    assert_eq!(
        s.reminders(),
        [
            dt("2027-01-01T22:50"),
            dt("2027-01-01T22:55"),
            dt("2027-01-01T22:59")
        ]
    );
    assert!(s.log.iter().any(|(_, e)| *e == Effect::CloseReminder(1)));
}

#[test]
fn starting_late_shows_only_the_current_stage() {
    let mut t = task();
    t.reminders = vec![reminder(600), reminder(300)];
    let mut s = Sim::new(vec![t], "2027-01-01T22:57");
    s.run("2027-01-01T22:59", BUSY);
    assert_eq!(s.reminders().len(), 1);
}

#[test]
fn skip_rule_drops_the_occurrence_while_active() {
    let mut t = task();
    t.idle_rules = vec![rule(600, WhenActive::Skip)];
    let mut s = Sim::new(vec![t], "2027-01-01T22:59");
    s.run("2027-01-01T23:01", BUSY)
        .run("2027-01-01T23:30", AWAY);
    assert!(s.executed().is_empty());
    assert!(s.has(Event::SkippedActive));
    assert_eq!(
        s.engine.status(1).unwrap().phase,
        Phase::Scheduled {
            due: dt("2027-01-02T23:00")
        }
    );
}

#[test]
fn wait_rule_holds_until_idle_then_warns() {
    let mut t = task();
    t.idle_rules = vec![rule(
        600,
        WhenActive::Wait {
            max_wait_secs: None,
        },
    )];
    t.reminders = vec![reminder(60)];
    let mut s = Sim::new(vec![t], "2027-01-01T22:59:30");
    s.run("2027-01-01T23:10", BUSY);
    assert!(s.executed().is_empty());
    // The warning appears, input during it goes back to waiting.
    s.run("2027-01-01T23:10:10", AWAY)
        .run("2027-01-01T23:12", BUSY);
    assert!(s.executed().is_empty());
    s.run("2027-01-01T23:13", AWAY);
    assert_eq!(s.executed(), [dt("2027-01-01T23:12:31")]);
}

#[test]
fn wait_gives_up_after_the_limit() {
    let mut t = task();
    t.idle_rules = vec![rule(
        600,
        WhenActive::Wait {
            max_wait_secs: Some(120),
        },
    )];
    let mut s = Sim::new(vec![t], "2027-01-01T22:59");
    s.run("2027-01-01T23:05", BUSY)
        .run("2027-01-01T23:10", AWAY);
    assert!(s.executed().is_empty());
    assert!(s.has(Event::GaveUpWaiting));
}

#[test]
fn rule_outside_its_window_is_ignored() {
    let mut t = task();
    t.idle_rules = vec![IdleRule {
        window: Some(TimeWindow {
            from: time(8, 0, 0, 0),
            to: time(18, 0, 0, 0),
        }),
        ..rule(600, WhenActive::Skip)
    }];
    let mut s = Sim::new(vec![t], "2027-01-01T22:59");
    s.run("2027-01-01T23:01", BUSY);
    assert_eq!(s.executed().len(), 1);
    let night = TimeWindow {
        from: time(22, 0, 0, 0),
        to: time(6, 0, 0, 0),
    };
    assert!(night.contains(time(23, 0, 0, 0)) && night.contains(time(5, 0, 0, 0)));
    assert!(!night.contains(time(12, 0, 0, 0)));
}

#[test]
fn cancel_ahead_of_time_skips_to_the_next_occurrence() {
    let mut s = Sim::new(vec![task()], "2027-01-01T22:55");
    let now = s.now;
    s.engine.cancel(1, now);
    s.run("2027-01-01T23:05", AWAY);
    assert!(s.executed().is_empty());
    assert_eq!(
        s.engine.status(1).unwrap().phase,
        Phase::Scheduled {
            due: dt("2027-01-02T23:00")
        }
    );
}

#[test]
fn snooze_moves_the_due_time_and_reminds_again() {
    let mut t = task();
    t.reminders = vec![reminder(60)];
    let mut s = Sim::new(vec![t], "2027-01-01T22:58");
    s.run("2027-01-01T22:59:30", AWAY);
    let now = s.now;
    s.engine.snooze(1, 10, now);
    s.run("2027-01-01T23:15", AWAY);
    assert_eq!(s.executed(), [dt("2027-01-01T23:10")]);
    assert_eq!(
        s.reminders(),
        [dt("2027-01-01T22:59"), dt("2027-01-01T23:09")]
    );
}

#[test]
fn snoozing_past_an_occurrence_and_cancelling_keeps_later_ones() {
    let mut t = task();
    t.triggers = vec![Trigger::Hourly {
        every: 1,
        minute: 0,
    }];
    let mut s = Sim::new(vec![t], "2027-01-01T10:00");
    s.run("2027-01-01T10:30", AWAY);
    let now = s.now;
    s.engine.snooze(1, 180, now);
    s.engine.cancel(1, now);
    assert_eq!(
        s.engine.status(1).unwrap().phase,
        Phase::Scheduled {
            due: dt("2027-01-01T11:00")
        }
    );
}

#[test]
fn occurrence_during_sleep_is_missed() {
    let mut s = Sim::new(vec![task()], "2027-01-01T22:00");
    s.tick(BUSY);
    s.now = dt("2027-01-02T08:00");
    s.tick(AWAY);
    assert!(s.executed().is_empty());
    assert!(s.has(Event::Missed));
}

#[test]
fn sleep_does_not_count_as_idle_time() {
    let mut t = task();
    t.idle_rules = vec![rule(
        600,
        WhenActive::Wait {
            max_wait_secs: None,
        },
    )];
    let mut s = Sim::new(vec![t], "2027-01-01T22:59");
    s.run("2027-01-01T23:01", BUSY);
    s.now = dt("2027-01-02T08:00");
    s.run("2027-01-02T08:09", AWAY);
    assert!(s.executed().is_empty());
    s.run("2027-01-02T08:11", AWAY);
    assert_eq!(
        s.executed(),
        [dt("2027-01-02T08:10")].map(|t| t.checked_add(SignedDuration::from_secs(1)).unwrap())
    );
}

#[test]
fn minutely_waits_for_the_startup_grace() {
    let mut t = task();
    t.triggers = vec![Trigger::Minutely { every: 1 }];
    let mut s = Sim::new(vec![t], "2027-01-01T10:00:30");
    s.run("2027-01-01T10:07", AWAY);
    assert_eq!(
        s.executed(),
        [dt("2027-01-01T10:06"), dt("2027-01-01T10:07")]
    );
}

#[test]
fn clock_moved_back_recomputes() {
    let mut s = Sim::new(vec![task()], "2027-01-05T10:00");
    s.now = dt("2027-01-01T10:00");
    s.tick(AWAY);
    assert_eq!(
        s.engine.status(1).unwrap().phase,
        Phase::Scheduled {
            due: dt("2027-01-01T23:00")
        }
    );
}

#[test]
fn paused_and_disabled_tasks_do_nothing() {
    let mut off = task();
    off.enabled = false;
    let mut s = Sim::new(vec![off], "2027-01-01T22:59");
    s.run("2027-01-01T23:01", AWAY);
    assert!(s.log.is_empty());

    let mut s = Sim::new(vec![task()], "2027-01-01T22:59");
    let mut config = s.engine.config().clone();
    config.settings.paused = true;
    s.engine.set_config(config.clone(), s.now);
    s.run("2027-01-01T23:05", AWAY);
    config.settings.paused = false;
    s.engine.set_config(config, s.now);
    s.run("2027-01-01T23:06", AWAY);
    assert!(s.executed().is_empty());
}

#[test]
fn editing_one_task_keeps_the_snooze_of_another() {
    let mut second = task();
    second.id = 2;
    let mut s = Sim::new(vec![task(), second], "2027-01-01T22:00");
    let now = s.now;
    s.engine.snooze(1, 30, now);
    let mut config = s.engine.config().clone();
    config.tasks[1].name = "renamed".into();
    s.engine.set_config(config, now);
    assert!(s.engine.status(1).unwrap().snoozed);
}

#[test]
fn config_round_trips_and_rejects_damage() {
    let dir = std::env::temp_dir().join(format!("autoshutdown-test-{}", std::process::id()));
    let path = dir.join("config.json");
    assert_eq!(Config::load(&path).unwrap(), Config::default());
    let mut t = task();
    t.idle_rules = vec![rule(
        5,
        WhenActive::Wait {
            max_wait_secs: Some(3),
        },
    )];
    t.reminders = vec![reminder(60)];
    let config = Config {
        tasks: vec![t],
        ..Default::default()
    };
    config.save(&path).unwrap();
    config.save(&path).unwrap();
    assert_eq!(Config::load(&path).unwrap(), config);
    std::fs::write(&path, "{").unwrap();
    assert!(Config::load(&path).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn validation() {
    assert_eq!(task().validate(), Ok(()));
    let with = |trigger| {
        Task {
            triggers: vec![trigger],
            ..task()
        }
        .validate()
    };
    let t = time(0, 0, 0, 0);
    assert_eq!(
        with(Trigger::Yearly {
            month: 2,
            day: 29,
            time: t
        }),
        Ok(())
    );
    assert_eq!(
        with(Trigger::Yearly {
            month: 2,
            day: 30,
            time: t
        }),
        Err(Invalid::BadDate)
    );
    assert_eq!(
        with(Trigger::Weekly {
            weekdays: [false; 7],
            time: t
        }),
        Err(Invalid::NoWeekday)
    );
    assert_eq!(
        with(Trigger::Minutely { every: 0 }),
        Err(Invalid::BadInterval)
    );
    assert_eq!(
        Task {
            triggers: vec![],
            ..task()
        }
        .validate(),
        Err(Invalid::NoTrigger)
    );
}
