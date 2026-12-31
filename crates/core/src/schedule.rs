use jiff::{
    ToSpan,
    civil::{Date, DateTime, Time},
};

use crate::model::Trigger;

/// The first occurrence strictly after `after`.
pub fn next_occurrence(trigger: &Trigger, after: DateTime) -> Option<DateTime> {
    let today = after.date();
    match trigger {
        Trigger::Once { at } => (*at > after).then_some(*at),
        Trigger::Yearly { month, day, time } => (0..=1).find_map(|n| {
            let year = today.year().checked_add(n)?;
            later(clamped(year, *month, *day)?.to_datetime(*time), after)
        }),
        Trigger::Monthly { day, time } => (0..=1).find_map(|n| {
            let month = today.first_of_month().checked_add(n.months()).ok()?;
            later(
                clamped(month.year(), month.month(), *day)?.to_datetime(*time),
                after,
            )
        }),
        Trigger::Weekly { weekdays, time } => (0..=7).find_map(|n| {
            let date = today.checked_add(n.days()).ok()?;
            let index = date.weekday().to_monday_zero_offset() as usize;
            weekdays[index]
                .then(|| later(date.to_datetime(*time), after))
                .flatten()
        }),
        Trigger::Daily { time } => {
            (0..=1).find_map(|n| later(today.checked_add(n.days()).ok()?.to_datetime(*time), after))
        }
        Trigger::Hourly { every, minute } => {
            let every = usize::try_from(*every).ok().filter(|n| *n > 0)?;
            (0..=1).find_map(|n| {
                let date = today.checked_add(n.days()).ok()?;
                (0..24i8).step_by(every).find_map(|hour| {
                    let time = Time::new(hour, *minute, 0, 0).ok()?;
                    later(date.to_datetime(time), after)
                })
            })
        }
        Trigger::Minutely { every } => {
            let every = i32::try_from(*every).ok().filter(|n| *n > 0)?;
            let minute = i32::from(after.hour()) * 60 + i32::from(after.minute());
            let next = (minute / every + 1) * every;
            if next < 24 * 60 {
                let time = Time::new((next / 60) as i8, (next % 60) as i8, 0, 0).ok()?;
                Some(today.to_datetime(time))
            } else {
                Some(today.tomorrow().ok()?.to_datetime(Time::midnight()))
            }
        }
    }
}

fn later(candidate: DateTime, after: DateTime) -> Option<DateTime> {
    (candidate > after).then_some(candidate)
}

fn clamped(year: i16, month: i8, day: i8) -> Option<Date> {
    let first = Date::new(year, month, 1).ok()?;
    Date::new(year, month, day.clamp(1, first.days_in_month())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn dt(s: &str) -> DateTime {
        s.parse().unwrap()
    }
    fn next(t: &Trigger, after: &str) -> Option<DateTime> {
        next_occurrence(t, dt(after))
    }

    #[test]
    fn once_fires_only_in_the_future() {
        let t = Trigger::Once {
            at: dt("2027-01-02T03:00"),
        };
        assert_eq!(next(&t, "2027-01-01T00:00"), Some(dt("2027-01-02T03:00")));
        assert_eq!(next(&t, "2027-01-02T03:00"), None);
    }

    #[test]
    fn daily_rolls_over_at_the_exact_time() {
        let t = Trigger::Daily {
            time: time(23, 30, 0, 0),
        };
        assert_eq!(
            next(&t, "2027-12-31T23:29:59"),
            Some(dt("2027-12-31T23:30"))
        );
        assert_eq!(next(&t, "2027-12-31T23:30"), Some(dt("2028-01-01T23:30")));
    }

    #[test]
    fn weekly_wraps_to_the_same_weekday() {
        let mut weekdays = [false; 7];
        weekdays[4] = true; // Friday; 2027-01-01 is one.
        assert_eq!(date(2027, 1, 1).weekday().to_monday_zero_offset(), 4);
        let t = Trigger::Weekly {
            weekdays,
            time: time(8, 0, 0, 0),
        };
        assert_eq!(next(&t, "2027-01-01T07:00"), Some(dt("2027-01-01T08:00")));
        assert_eq!(next(&t, "2027-01-01T08:00"), Some(dt("2027-01-08T08:00")));
    }

    #[test]
    fn monthly_clamps_to_the_last_day() {
        let t = Trigger::Monthly {
            day: 31,
            time: time(1, 0, 0, 0),
        };
        assert_eq!(next(&t, "2027-01-31T02:00"), Some(dt("2027-02-28T01:00")));
        assert_eq!(next(&t, "2027-12-31T02:00"), Some(dt("2028-01-31T01:00")));
    }

    #[test]
    fn yearly_leap_day() {
        let t = Trigger::Yearly {
            month: 2,
            day: 29,
            time: time(1, 0, 0, 0),
        };
        assert_eq!(next(&t, "2027-01-01T00:00"), Some(dt("2027-02-28T01:00")));
        assert_eq!(next(&t, "2027-03-01T00:00"), Some(dt("2028-02-29T01:00")));
    }

    #[test]
    fn hourly_and_minutely_align_to_midnight() {
        let t = Trigger::Hourly {
            every: 6,
            minute: 15,
        };
        assert_eq!(next(&t, "2027-01-01T06:15"), Some(dt("2027-01-01T12:15")));
        assert_eq!(next(&t, "2027-01-01T18:15"), Some(dt("2027-01-02T00:15")));
        let t = Trigger::Minutely { every: 7 };
        assert_eq!(
            next(&t, "2027-01-01T00:07:30"),
            Some(dt("2027-01-01T00:14"))
        );
        assert_eq!(next(&t, "2027-01-01T23:58"), Some(dt("2027-01-02T00:00")));
    }
}
