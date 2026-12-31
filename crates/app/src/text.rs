//! Everything shown to the user that is derived from data (zh-TW).

use autoshutdown_core::{Event, IdleRule, Invalid, PowerAction, Reminder, Trigger, WhenActive};
use jiff::{
    ToSpan,
    civil::{DateTime, Time},
};

pub const WEEKDAYS: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

pub fn action(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Shutdown => "關機",
        PowerAction::ForceShutdown => "強制關機",
        PowerAction::Restart => "重新啟動",
    }
}

pub fn event(event: Event) -> String {
    match event {
        Event::Executed => "條件符合，開始執行".into(),
        Event::SkippedActive => "偵測到使用中，跳過本次".into(),
        Event::GaveUpWaiting => "等待閒置逾時，放棄本次".into(),
        Event::WaitingForIdle => "偵測到使用中，等待閒置".into(),
        Event::Missed => "已錯過排定時間（電腦休眠或時間變更），略過".into(),
        Event::Cancelled => "使用者取消本次".into(),
        Event::Snoozed(minutes) => format!("使用者延後 {minutes} 分鐘"),
    }
}

pub fn invalid(error: Invalid) -> &'static str {
    match error {
        Invalid::NoTrigger => "請至少新增一個觸發時間",
        Invalid::BadDate => "日期不存在，請檢查月份與日期",
        Invalid::NoWeekday => "每週觸發請至少選擇一天",
        Invalid::BadInterval => "間隔超出範圍（小時 1–23、分鐘 1–1439）",
        Invalid::BadMinute => "分鐘需介於 0–59",
        Invalid::ZeroIdle => "閒置時間需大於 0",
        Invalid::BadSnooze => "延後分鐘數需介於 1–1440",
    }
}

pub fn time(t: Time) -> String {
    if t.second() == 0 {
        t.strftime("%H:%M").to_string()
    } else {
        t.strftime("%H:%M:%S").to_string()
    }
}

pub fn timestamp(t: DateTime) -> String {
    t.strftime("%Y-%m-%d %H:%M:%S").to_string()
}

/// "今天 23:00", "明天 23:00" or a full date.
pub fn moment(t: DateTime, now: DateTime) -> String {
    let clock = time(t.time());
    if t.date() == now.date() {
        format!("今天 {clock}")
    } else if now.date().checked_add(1.day()).is_ok_and(|d| d == t.date()) {
        format!("明天 {clock}")
    } else {
        format!("{} {clock}", t.date())
    }
}

/// The two largest units, e.g. "2 小時 5 分".
pub fn duration(secs: u64) -> String {
    let units = [
        (secs / 86400, "天"),
        (secs / 3600 % 24, "小時"),
        (secs / 60 % 60, "分"),
        (secs % 60, "秒"),
    ];
    let Some(first) = units.iter().position(|(n, _)| *n > 0) else {
        return "0 秒".into();
    };
    units[first..]
        .iter()
        .take(2)
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rounded up, so a countdown ends exactly at zero.
pub fn seconds_until(t: DateTime, now: DateTime) -> u64 {
    let left = t.duration_since(now);
    let secs = left.as_secs() + i64::from(left.subsec_nanos() > 0);
    secs.max(0) as u64
}

pub fn countdown(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

pub fn trigger(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Once { at } => format!("{} {} 單次", at.date(), time(at.time())),
        Trigger::Yearly {
            month,
            day,
            time: t,
        } => format!("每年 {month}/{day} {}", time(*t)),
        Trigger::Monthly { day, time: t } => format!("每月 {day} 日 {}", time(*t)),
        Trigger::Weekly { weekdays, time: t } => {
            let days: Vec<_> = WEEKDAYS
                .iter()
                .zip(weekdays)
                .filter_map(|(name, on)| on.then_some(*name))
                .collect();
            format!("每週{} {}", days.join("、"), time(*t))
        }
        Trigger::Daily { time: t } => format!("每日 {}", time(*t)),
        Trigger::Hourly { every: 1, minute } => format!("每小時 {minute:02} 分"),
        Trigger::Hourly { every, minute } => format!("每 {every} 小時 {minute:02} 分"),
        Trigger::Minutely { every } => format!("每 {every} 分鐘"),
    }
}

pub fn idle_rule(rule: &IdleRule) -> String {
    let idle = duration(rule.timeout_secs.into());
    let mode = match rule.when_active {
        WhenActive::Skip => "否則跳過",
        WhenActive::Wait { .. } => "否則等待",
    };
    match rule.window {
        Some(w) => format!("{}–{} 閒置 {idle}，{mode}", time(w.from), time(w.to)),
        None => format!("閒置 {idle}，{mode}"),
    }
}

pub fn reminder(reminder: &Reminder) -> String {
    format!("提前 {} 提醒", duration(reminder.before_secs.into()))
}
