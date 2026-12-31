//! Edits one task. Triggers, idle rules and reminders are lists of
//! independent rows that can be added and removed freely.

use autoshutdown_core::{
    IdleRule, PowerAction, Reminder, Task, TaskId, TimeWindow, Trigger, WhenActive,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Selectable as _, Sizable as _, StyledExt as _,
        alert::Alert,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        date_picker::{DatePicker, DatePickerState},
        h_flex,
        input::{Input, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::*,
    *,
};
use jiff::{
    ToSpan,
    civil::{DateTime, Time},
};

use crate::{
    text,
    widgets::{card, heading, hint, icon, segmented},
};

const ACTIONS: [PowerAction; 3] = [
    PowerAction::Shutdown,
    PowerAction::ForceShutdown,
    PowerAction::Restart,
];
const UNITS: [&str; 3] = ["秒", "分鐘", "小時"];
const UNIT_SECS: [u32; 3] = [1, 60, 3600];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Once,
    Yearly,
    Monthly,
    Weekly,
    Daily,
    Hourly,
    Minutely,
}

const KINDS: [Kind; 7] = [
    Kind::Once,
    Kind::Yearly,
    Kind::Monthly,
    Kind::Weekly,
    Kind::Daily,
    Kind::Hourly,
    Kind::Minutely,
];
const KIND_LABELS: [&str; 7] = [
    "指定日期",
    "每年",
    "每月",
    "每週",
    "每日",
    "每小時",
    "每分鐘",
];

pub enum EditorEvent {
    Save(Task),
    Close,
}

impl EventEmitter<EditorEvent> for Editor {}

pub struct Editor {
    id: TaskId,
    enabled: bool,
    is_new: bool,
    name: Entity<InputState>,
    action: PowerAction,
    triggers: Vec<TriggerRow>,
    idle_rules: Vec<IdleRow>,
    reminders: Vec<ReminderRow>,
    next_key: usize,
    error: Option<String>,
}

struct TriggerRow {
    key: usize,
    kind: Kind,
    date: Entity<DatePickerState>,
    time: Entity<InputState>,
    month: Entity<InputState>,
    day: Entity<InputState>,
    weekdays: [bool; 7],
    every_hours: Entity<InputState>,
    minute: Entity<InputState>,
    every_minutes: Entity<InputState>,
}

struct Amount {
    value: Entity<InputState>,
    unit: usize,
}

struct IdleRow {
    key: usize,
    timeout: Amount,
    skip: bool,
    limited: bool,
    max_wait: Amount,
    windowed: bool,
    from: Entity<InputState>,
    to: Entity<InputState>,
}

struct ReminderRow {
    key: usize,
    before: Amount,
    allow_cancel: bool,
    allow_snooze: bool,
    snooze: Entity<InputState>,
}

/// A sensible starting point for a new task.
pub fn template(id: TaskId) -> Task {
    let reminder = |before_secs| Reminder {
        before_secs,
        allow_cancel: true,
        snooze_minutes: vec![10, 30],
    };
    Task {
        id,
        name: "每日自動關機".into(),
        enabled: true,
        action: PowerAction::Shutdown,
        triggers: vec![Trigger::Daily {
            time: default_time(),
        }],
        idle_rules: vec![default_idle_rule()],
        reminders: vec![reminder(600), reminder(60)],
    }
}

fn default_time() -> Time {
    Time::constant(23, 0, 0, 0)
}

fn default_idle_rule() -> IdleRule {
    IdleRule {
        timeout_secs: 600,
        when_active: WhenActive::Wait {
            max_wait_secs: None,
        },
        window: None,
    }
}

fn input(value: impl ToString, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let value = value.to_string();
    cx.new(|cx| InputState::new(window, cx).default_value(value))
}

fn number<T: std::str::FromStr>(
    input: &Entity<InputState>,
    what: &str,
    cx: &App,
) -> Result<T, String> {
    let value = input.read(cx).value();
    value
        .trim()
        .parse()
        .map_err(|_| format!("{what}「{value}」不是有效的數字"))
}

fn clock(input: &Entity<InputState>, cx: &App) -> Result<Time, String> {
    let value = input.read(cx).value();
    // "8:05" is as clear as "08:05".
    let text = value.trim().replace('：', ":");
    let padded = if text.find(':') == Some(1) {
        format!("0{text}")
    } else {
        text
    };
    padded
        .parse()
        .map_err(|_| format!("時間「{value}」格式錯誤，請輸入如 23:30"))
}

impl Amount {
    fn new(secs: u32, window: &mut Window, cx: &mut App) -> Self {
        let unit = (0..UNIT_SECS.len())
            .rev()
            .find(|&u| secs > 0 && secs.is_multiple_of(UNIT_SECS[u]))
            .unwrap_or(0);
        Self {
            value: input(secs / UNIT_SECS[unit], window, cx),
            unit,
        }
    }

    fn secs(&self, what: &str, cx: &App) -> Result<u32, String> {
        number::<u32>(&self.value, what, cx)?
            .checked_mul(UNIT_SECS[self.unit])
            .ok_or_else(|| format!("{what}過大"))
    }

    fn render(
        &self,
        id: impl Into<ElementId>,
        on_unit: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Div {
        h_flex()
            .gap_2()
            .child(Input::new(&self.value).small().w(px(72.)))
            .child(segmented(id, &UNITS, self.unit, on_unit))
    }
}

impl TriggerRow {
    fn new(key: usize, trigger: &Trigger, window: &mut Window, cx: &mut App) -> Self {
        let now = autoshutdown_platform::now();
        let mut row = (Kind::Daily, default_time());
        let mut at: DateTime = now
            .date()
            .checked_add(1.day())
            .unwrap_or(now.date())
            .to_datetime(default_time());
        let (mut month, mut day) = (now.month(), now.day());
        let mut days = [true, true, true, true, true, false, false];
        let (mut every_hours, mut on_minute, mut every_minutes) = (1, 0, 30);
        match trigger {
            Trigger::Once { at: t } => {
                at = *t;
                row = (Kind::Once, t.time());
            }
            Trigger::Yearly {
                month: m,
                day: d,
                time,
            } => {
                (month, day) = (*m, *d);
                row = (Kind::Yearly, *time);
            }
            Trigger::Monthly { day: d, time } => {
                day = *d;
                row = (Kind::Monthly, *time);
            }
            Trigger::Weekly { weekdays, time } => {
                days = *weekdays;
                row = (Kind::Weekly, *time);
            }
            Trigger::Daily { time } => row = (Kind::Daily, *time),
            Trigger::Hourly { every, minute } => {
                (every_hours, on_minute) = (*every, *minute);
                row.0 = Kind::Hourly;
            }
            Trigger::Minutely { every } => {
                every_minutes = *every;
                row.0 = Kind::Minutely;
            }
        }
        let date = cx.new(|cx| {
            let mut state = DatePickerState::new(window, cx).date_format("%Y-%m-%d");
            state.set_date(at.date(), window, cx);
            state
        });
        Self {
            key,
            kind: row.0,
            date,
            time: input(text::time(row.1), window, cx),
            month: input(month, window, cx),
            day: input(day, window, cx),
            weekdays: days,
            every_hours: input(every_hours, window, cx),
            minute: input(on_minute, window, cx),
            every_minutes: input(every_minutes, window, cx),
        }
    }

    fn read(&self, cx: &App) -> Result<Trigger, String> {
        let time = || clock(&self.time, cx);
        Ok(match self.kind {
            Kind::Once => {
                let date = self.date.read(cx).date_time().start().ok_or("請選擇日期")?;
                let at = date.date().to_datetime(time()?);
                if at <= autoshutdown_platform::now() {
                    return Err(format!("指定的時間 {} 已經過去", text::timestamp(at)));
                }
                Trigger::Once { at }
            }
            Kind::Yearly => Trigger::Yearly {
                month: number(&self.month, "月份", cx)?,
                day: number(&self.day, "日期", cx)?,
                time: time()?,
            },
            Kind::Monthly => Trigger::Monthly {
                day: number(&self.day, "日期", cx)?,
                time: time()?,
            },
            Kind::Weekly => Trigger::Weekly {
                weekdays: self.weekdays,
                time: time()?,
            },
            Kind::Daily => Trigger::Daily { time: time()? },
            Kind::Hourly => Trigger::Hourly {
                every: number(&self.every_hours, "小時間隔", cx)?,
                minute: number(&self.minute, "分鐘", cx)?,
            },
            Kind::Minutely => Trigger::Minutely {
                every: number(&self.every_minutes, "分鐘間隔", cx)?,
            },
        })
    }
}

impl IdleRow {
    fn new(key: usize, rule: &IdleRule, window: &mut Window, cx: &mut App) -> Self {
        let max_wait = match rule.when_active {
            WhenActive::Wait { max_wait_secs } => max_wait_secs,
            WhenActive::Skip => None,
        };
        let range = rule.window.unwrap_or(TimeWindow {
            from: Time::constant(8, 0, 0, 0),
            to: Time::constant(18, 0, 0, 0),
        });
        Self {
            key,
            timeout: Amount::new(rule.timeout_secs, window, cx),
            skip: rule.when_active == WhenActive::Skip,
            limited: max_wait.is_some(),
            max_wait: Amount::new(max_wait.unwrap_or(7200), window, cx),
            windowed: rule.window.is_some(),
            from: input(text::time(range.from), window, cx),
            to: input(text::time(range.to), window, cx),
        }
    }

    fn read(&self, cx: &App) -> Result<IdleRule, String> {
        Ok(IdleRule {
            timeout_secs: self.timeout.secs("閒置時間", cx)?,
            when_active: if self.skip {
                WhenActive::Skip
            } else {
                let limit = self.limited.then(|| self.max_wait.secs("最長等待時間", cx));
                WhenActive::Wait {
                    max_wait_secs: limit.transpose()?,
                }
            },
            window: if self.windowed {
                Some(TimeWindow {
                    from: clock(&self.from, cx)?,
                    to: clock(&self.to, cx)?,
                })
            } else {
                None
            },
        })
    }
}

impl ReminderRow {
    fn new(key: usize, reminder: &Reminder, window: &mut Window, cx: &mut App) -> Self {
        let minutes = if reminder.snooze_minutes.is_empty() {
            &[10, 30][..]
        } else {
            &reminder.snooze_minutes
        };
        let list: Vec<_> = minutes.iter().map(u32::to_string).collect();
        Self {
            key,
            before: Amount::new(reminder.before_secs, window, cx),
            allow_cancel: reminder.allow_cancel,
            allow_snooze: !reminder.snooze_minutes.is_empty(),
            snooze: input(list.join(", "), window, cx),
        }
    }

    fn read(&self, cx: &App) -> Result<Reminder, String> {
        let before_secs = self.before.secs("提醒時間", cx)?;
        if before_secs == 0 {
            return Err("提醒時間需大於 0".into());
        }
        let mut snooze_minutes = Vec::new();
        if self.allow_snooze {
            let value = self.snooze.read(cx).value();
            for part in value
                .split([',', '，', '、', ' '])
                .filter(|p| !p.is_empty())
            {
                let minutes = part
                    .parse()
                    .map_err(|_| format!("延後分鐘數「{part}」不是有效的數字"))?;
                if !snooze_minutes.contains(&minutes) {
                    snooze_minutes.push(minutes);
                }
            }
            if !(1..=3).contains(&snooze_minutes.len()) {
                return Err("延後選項請填 1 到 3 個分鐘數，例如 10, 30".into());
            }
        }
        Ok(Reminder {
            before_secs,
            allow_cancel: self.allow_cancel,
            snooze_minutes,
        })
    }
}

impl Editor {
    pub fn new(task: &Task, is_new: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut keys = 0..;
        let mut key = || keys.next().unwrap_or_default();
        let triggers = task
            .triggers
            .iter()
            .map(|t| TriggerRow::new(key(), t, window, cx))
            .collect();
        let idle_rules = task
            .idle_rules
            .iter()
            .map(|r| IdleRow::new(key(), r, window, cx))
            .collect();
        let reminders = task
            .reminders
            .iter()
            .map(|r| ReminderRow::new(key(), r, window, cx))
            .collect();
        Self {
            id: task.id,
            enabled: task.enabled,
            is_new,
            name: input(&task.name, window, cx),
            action: task.action,
            triggers,
            idle_rules,
            reminders,
            next_key: key(),
            error: None,
        }
    }

    fn take_key(&mut self) -> usize {
        self.next_key += 1;
        self.next_key - 1
    }

    fn read(&self, cx: &App) -> Result<Task, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err("請輸入名稱".into());
        }
        let mut reminders = self
            .reminders
            .iter()
            .map(|r| r.read(cx))
            .collect::<Result<Vec<_>, _>>()?;
        reminders.sort_by_key(|r| std::cmp::Reverse(r.before_secs));
        if reminders
            .windows(2)
            .any(|w| w[0].before_secs == w[1].before_secs)
        {
            return Err("有兩個提醒設定在相同時間".into());
        }
        let task = Task {
            id: self.id,
            name,
            enabled: self.enabled,
            action: self.action,
            triggers: self
                .triggers
                .iter()
                .map(|t| t.read(cx))
                .collect::<Result<_, _>>()?,
            idle_rules: self
                .idle_rules
                .iter()
                .map(|r| r.read(cx))
                .collect::<Result<_, _>>()?,
            reminders,
        };
        task.validate().map_err(text::invalid)?;
        Ok(task)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        match self.read(cx) {
            Ok(task) => cx.emit(EditorEvent::Save(task)),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
    }

    fn render_trigger(&self, index: usize, cx: &Context<Self>) -> Div {
        let row = &self.triggers[index];
        let selected = KINDS.iter().position(|k| *k == row.kind).unwrap_or(0);
        let field = |state: &Entity<InputState>, width: f32| Input::new(state).small().w(px(width));
        let details = h_flex().gap_2().items_center().flex_wrap().text_sm();
        let details = match row.kind {
            Kind::Once => details
                .child(div().w(px(160.)).child(DatePicker::new(&row.date).small()))
                .child(field(&row.time, 96.)),
            Kind::Yearly => details
                .child(field(&row.month, 56.))
                .child("月")
                .child(field(&row.day, 56.))
                .child("日")
                .child(field(&row.time, 96.)),
            Kind::Monthly => details
                .child(field(&row.day, 56.))
                .child("日")
                .child(field(&row.time, 96.))
                .child(hint("該月沒有這一天時，改在月底執行", cx)),
            Kind::Weekly => details
                .children(text::WEEKDAYS.iter().enumerate().map(|(day, label)| {
                    Button::new(("weekday", row.key * 7 + day))
                        .small()
                        .label(*label)
                        .selected(row.weekdays[day])
                        .map(|b| {
                            if row.weekdays[day] {
                                b.primary()
                            } else {
                                b.outline()
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.triggers[index].weekdays[day] ^= true;
                            cx.notify();
                        }))
                }))
                .child(field(&row.time, 96.)),
            Kind::Daily => details.child(field(&row.time, 96.)),
            Kind::Hourly => details
                .child("每")
                .child(field(&row.every_hours, 56.))
                .child("小時，於第")
                .child(field(&row.minute, 56.))
                .child("分執行（從 0 點起算）"),
            Kind::Minutely => details
                .child("每")
                .child(field(&row.every_minutes, 72.))
                .child("分鐘執行（從 0 點起算）"),
        };
        self.row(
            ("remove-trigger", row.key),
            v_flex()
                .gap_2()
                .child(segmented(
                    ("kind", row.key),
                    &KIND_LABELS,
                    selected,
                    cx.listener(move |this, kind: &usize, _, cx| {
                        this.triggers[index].kind = KINDS[*kind];
                        cx.notify();
                    }),
                ))
                .child(details),
            cx.listener(move |this, _, _, cx| {
                this.triggers.remove(index);
                cx.notify();
            }),
            cx,
        )
    }

    fn render_idle(&self, index: usize, cx: &Context<Self>) -> Div {
        let row = &self.idle_rules[index];
        let line = || h_flex().gap_2().items_center().flex_wrap().text_sm();
        self.row(
            ("remove-idle", row.key),
            v_flex()
                .gap_2()
                .child(line().child("無操作滿").child(row.timeout.render(
                    ("idle-unit", row.key),
                    cx.listener(move |this, unit: &usize, _, cx| {
                        this.idle_rules[index].timeout.unit = *unit;
                        cx.notify();
                    }),
                )))
                .child(line().child("時間到時仍在使用").child(segmented(
                    ("when-active", row.key),
                    &["等待到閒置再執行", "跳過本次"],
                    usize::from(row.skip),
                    cx.listener(move |this, choice: &usize, _, cx| {
                        this.idle_rules[index].skip = *choice == 1;
                        cx.notify();
                    }),
                )))
                .when(!row.skip, |this| {
                    this.child(
                        line()
                            .child(
                                Checkbox::new(("limited", row.key))
                                    .label("限制最長等待，超過就放棄本次")
                                    .checked(row.limited)
                                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                        this.idle_rules[index].limited = *on;
                                        cx.notify();
                                    })),
                            )
                            .when(row.limited, |this| {
                                this.child(row.max_wait.render(
                                    ("wait-unit", row.key),
                                    cx.listener(move |this, unit: &usize, _, cx| {
                                        this.idle_rules[index].max_wait.unit = *unit;
                                        cx.notify();
                                    }),
                                ))
                            }),
                    )
                })
                .child(
                    line()
                        .child(
                            Checkbox::new(("windowed", row.key))
                                .label("只在特定時段套用")
                                .checked(row.windowed)
                                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                    this.idle_rules[index].windowed = *on;
                                    cx.notify();
                                })),
                        )
                        .when(row.windowed, |this| {
                            this.child(Input::new(&row.from).small().w(px(80.)))
                                .child("至")
                                .child(Input::new(&row.to).small().w(px(80.)))
                        }),
                ),
            cx.listener(move |this, _, _, cx| {
                this.idle_rules.remove(index);
                cx.notify();
            }),
            cx,
        )
    }

    fn render_reminder(&self, index: usize, cx: &Context<Self>) -> Div {
        let row = &self.reminders[index];
        let line = || h_flex().gap_2().items_center().flex_wrap().text_sm();
        self.row(
            ("remove-reminder", row.key),
            v_flex()
                .gap_2()
                .child(
                    line()
                        .child("執行前")
                        .child(row.before.render(
                            ("before-unit", row.key),
                            cx.listener(move |this, unit: &usize, _, cx| {
                                this.reminders[index].before.unit = *unit;
                                cx.notify();
                            }),
                        ))
                        .child("彈出提醒"),
                )
                .child(
                    line()
                        .gap_4()
                        .child(
                            Checkbox::new(("allow-cancel", row.key))
                                .label("提供「取消」")
                                .checked(row.allow_cancel)
                                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                    this.reminders[index].allow_cancel = *on;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Checkbox::new(("allow-snooze", row.key))
                                .label("提供「延後」")
                                .checked(row.allow_snooze)
                                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                    this.reminders[index].allow_snooze = *on;
                                    cx.notify();
                                })),
                        )
                        .when(row.allow_snooze, |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Input::new(&row.snooze).small().w(px(120.)))
                                    .child("分鐘"),
                            )
                        }),
                ),
            cx.listener(move |this, _, _, cx| {
                this.reminders.remove(index);
                cx.notify();
            }),
            cx,
        )
    }

    fn row(
        &self,
        remove_id: impl Into<ElementId>,
        content: Div,
        on_remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Div {
        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted.opacity(0.5))
            .child(content.flex_1().min_w_0())
            .child(
                Button::new(remove_id)
                    .ghost()
                    .small()
                    .icon(icon("trash"))
                    .tooltip("移除")
                    .on_click(on_remove),
            )
    }

    fn section(
        &self,
        title: &'static str,
        description: &'static str,
        add_id: &'static str,
        on_add: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        rows: Vec<Div>,
        cx: &App,
    ) -> Div {
        card(cx)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        v_flex()
                            .child(div().font_semibold().child(title))
                            .child(hint(description, cx)),
                    )
                    .child(
                        Button::new(add_id)
                            .outline()
                            .small()
                            .icon(icon("plus"))
                            .label("新增")
                            .on_click(on_add),
                    ),
            )
            .children(rows)
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let action = ACTIONS.iter().position(|a| *a == self.action).unwrap_or(0);
        let action_hint = match self.action {
            PowerAction::Shutdown => "一般關機，有未儲存內容的程式可以阻止關機",
            PowerAction::ForceShutdown => "直接結束所有程式，未儲存的內容會遺失",
            PowerAction::Restart => "一般重新啟動，有未儲存內容的程式可以阻止",
        };
        let triggers = (0..self.triggers.len())
            .map(|i| self.render_trigger(i, cx))
            .collect();
        let idle_rules = (0..self.idle_rules.len())
            .map(|i| self.render_idle(i, cx))
            .collect();
        let reminders = (0..self.reminders.len())
            .map(|i| self.render_reminder(i, cx))
            .collect();

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_6()
                    .py_4()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().child(heading(if self.is_new {
                        "新增排程"
                    } else {
                        "編輯排程"
                    })))
                    .child(
                        Button::new("close-editor")
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(EditorEvent::Close))),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label("儲存")
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    div()
                        .px_6()
                        .pb_3()
                        .child(Alert::error("editor-error", error)),
                )
            })
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .px_6()
                        .pb_6()
                        .gap_4()
                        .child(
                            card(cx)
                                .child(div().font_semibold().child("名稱與動作"))
                                .child(Input::new(&self.name))
                                .child(segmented(
                                    "action",
                                    &["關機", "強制關機", "重新啟動"],
                                    action,
                                    cx.listener(|this, index: &usize, _, cx| {
                                        this.action = ACTIONS[*index];
                                        cx.notify();
                                    }),
                                ))
                                .child(hint(action_hint, cx)),
                        )
                        .child(self.section(
                            "觸發時間",
                            "可新增多個，任何一個時間到就會執行",
                            "add-trigger",
                            cx.listener(|this, _, window, cx| {
                                let key = this.take_key();
                                let trigger = Trigger::Daily {
                                    time: default_time(),
                                };
                                this.triggers
                                    .push(TriggerRow::new(key, &trigger, window, cx));
                                cx.notify();
                            }),
                            triggers,
                            cx,
                        ))
                        .child(self.section(
                            "閒置條件",
                            "使用鍵盤或滑鼠時不會執行；多個條件需全部符合，不設定則時間到就執行",
                            "add-idle",
                            cx.listener(|this, _, window, cx| {
                                let key = this.take_key();
                                this.idle_rules.push(IdleRow::new(
                                    key,
                                    &default_idle_rule(),
                                    window,
                                    cx,
                                ));
                                cx.notify();
                            }),
                            idle_rules,
                            cx,
                        ))
                        .child(self.section(
                            "提醒",
                            "可設定多個階段，每個階段各自決定提供哪些按鈕",
                            "add-reminder",
                            cx.listener(|this, _, window, cx| {
                                let key = this.take_key();
                                let reminder = Reminder {
                                    before_secs: 300,
                                    allow_cancel: true,
                                    snooze_minutes: vec![10, 30],
                                };
                                this.reminders
                                    .push(ReminderRow::new(key, &reminder, window, cx));
                                cx.notify();
                            }),
                            reminders,
                            cx,
                        ))
                        .overflow_y_scrollbar(),
                ),
            )
    }
}
