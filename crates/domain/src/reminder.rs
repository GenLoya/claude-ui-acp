//! When reminders fire. Times are local, in the time zone that the caller passes.

use chrono::{
    DateTime, Datelike as _, Days, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Timelike as _,
    Utc, Weekday,
};

use crate::{
    bot::next_id,
    state::{AppState, Owner, Reminder, Schedule},
};

/// A reminder that fires later than this was missed, for example while the
/// computer slept.
const LATE: TimeDelta = TimeDelta::minutes(5);

/// The first time after `after`. `None` when there is none.
pub fn next_fire<Tz: TimeZone>(schedule: &Schedule, after: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let zone = after.timezone();
    let on_days = |time: NaiveTime, wanted: &dyn Fn(Weekday) -> bool| {
        let today = after.date_naive();
        // The same weekday next week, when today's time has passed.
        (0..=7)
            .filter_map(|days| today.checked_add_days(Days::new(days)))
            .filter(|day| wanted(day.weekday()))
            .map(|day| in_zone(&zone, day.and_time(time)))
            .find(|fire| fire > after)
    };
    match schedule {
        Schedule::Once { at } => Some(in_zone(&zone, *at)).filter(|fire| fire > after),
        Schedule::Daily { time } => on_days(*time, &|_| true),
        Schedule::Weekly { days, time } => on_days(*time, &|day| days.contains(&day)),
    }
}

/// A time that the clock shows twice is the first one. One that it skips is the
/// first time after the gap.
fn in_zone<Tz: TimeZone>(zone: &Tz, local: NaiveDateTime) -> DateTime<Tz> {
    let mut time = local;
    loop {
        if let Some(found) = zone.from_local_datetime(&time).earliest() {
            return found;
        }
        time = time.with_second(0).unwrap_or(time) + TimeDelta::minutes(1);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fired {
    pub id: String,
    pub title: String,
    pub message: Option<String>,
    pub link: Option<Owner>,
    pub missed: bool,
}

/// What the user fills in to create or edit a reminder.
#[derive(Clone, Debug, PartialEq)]
pub struct ReminderDraft {
    pub title: String,
    pub message: Option<String>,
    pub link: Option<Owner>,
    pub schedule: Schedule,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ReminderError {
    #[error("Give the reminder a title")]
    NoTitle,
    #[error("Choose at least one weekday")]
    NoDays,
    #[error("That time has already passed")]
    InThePast,
}

impl Reminder {
    /// Whether its only fire time has passed.
    pub fn is_completed(&self) -> bool {
        self.enabled && self.next_fire.is_none()
    }

    pub fn set_enabled<Tz: TimeZone>(&mut self, enabled: bool, now: &DateTime<Tz>) {
        self.enabled = enabled;
        self.arm(now);
    }

    fn arm<Tz: TimeZone>(&mut self, now: &DateTime<Tz>) {
        let next = self
            .enabled
            .then(|| next_fire(&self.schedule, now))
            .flatten();
        self.next_fire = next.map(|fire| fire.with_timezone(&Utc));
    }
}

impl AppState {
    /// Creates a reminder, or edits the one with `id`, and enables it.
    pub fn save_reminder<Tz: TimeZone>(
        &mut self,
        id: Option<&str>,
        draft: ReminderDraft,
        now: &DateTime<Tz>,
    ) -> Result<(), ReminderError> {
        let title = draft.title.trim().to_owned();
        if title.is_empty() {
            return Err(ReminderError::NoTitle);
        }
        let Some(next) = next_fire(&draft.schedule, now) else {
            return Err(match draft.schedule {
                Schedule::Once { .. } => ReminderError::InThePast,
                Schedule::Daily { .. } | Schedule::Weekly { .. } => ReminderError::NoDays,
            });
        };
        let known = id.and_then(|id| self.reminders.iter().position(|known| known.id == id));
        let id = match known {
            Some(index) => self.reminders[index].id.clone(),
            None => next_id(
                "reminder",
                self.reminders.iter().map(|known| known.id.as_str()),
            ),
        };
        let ReminderDraft {
            message,
            link,
            schedule,
            ..
        } = draft;
        let message = message.filter(|message| !message.trim().is_empty());
        let next_fire = Some(next.with_timezone(&Utc));
        let reminder = Reminder {
            id,
            title,
            message,
            link,
            schedule,
            enabled: true,
            next_fire,
        };
        match known {
            Some(index) => self.reminders[index] = reminder,
            None => self.reminders.push(reminder),
        }
        Ok(())
    }

    /// Takes every reminder whose time has come, once each, and arms it again.
    /// At `launch`, they were all missed.
    pub fn fire_reminders<Tz: TimeZone>(&mut self, now: &DateTime<Tz>, launch: bool) -> Vec<Fired> {
        let mut fired = Vec::new();
        for reminder in self
            .reminders
            .iter_mut()
            .filter(|reminder| reminder.enabled)
        {
            let Some(due) = reminder.next_fire.filter(|due| due <= now) else {
                continue;
            };
            fired.push(Fired {
                id: reminder.id.clone(),
                title: reminder.title.clone(),
                message: reminder.message.clone(),
                link: reminder.link.clone(),
                missed: launch || now.clone().with_timezone(&Utc) - due > LATE,
            });
            reminder.arm(now);
        }
        fired
    }

    pub fn next_reminder(&self) -> Option<DateTime<Utc>> {
        self.reminders
            .iter()
            .filter(|reminder| reminder.enabled)
            .filter_map(|it| it.next_fire)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use chrono_tz::{America::New_York, Tz};

    use super::*;

    fn local(text: &str) -> DateTime<Tz> {
        New_York
            .from_local_datetime(&text.parse().unwrap())
            .earliest()
            .unwrap()
    }

    fn at(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    #[test]
    fn weekly_goes_from_monday_to_friday_and_around() {
        let days = vec![Weekday::Mon, Weekday::Fri];
        let schedule = Schedule::Weekly {
            days,
            time: at(9, 0),
        };
        let next = |after: &str| next_fire(&schedule, &local(after)).unwrap();
        // 2026-12-21 is a Monday.
        assert_eq!(next("2026-12-21T08:59:59"), local("2026-12-21T09:00:00"));
        assert_eq!(next("2026-12-21T09:00:00"), local("2026-12-25T09:00:00"));
        assert_eq!(next("2026-12-25T09:00:00"), local("2026-12-28T09:00:00"));

        let monday = Schedule::Weekly {
            days: vec![Weekday::Mon],
            time: at(9, 0),
        };
        let next = next_fire(&monday, &local("2026-12-21T09:00:00"));
        assert_eq!(next, Some(local("2026-12-28T09:00:00")));
        let never = Schedule::Weekly {
            days: vec![],
            time: at(9, 0),
        };
        assert_eq!(next_fire(&never, &local("2026-12-21T09:00:00")), None);
    }

    #[test]
    fn daily_keeps_its_local_time_across_clock_changes() {
        // New York skips 02:00-03:00 on 2026-03-08 and repeats 01:00-02:00 on 2026-11-01.
        let daily = |hour, minute| Schedule::Daily {
            time: at(hour, minute),
        };
        let next = |schedule: &Schedule, after: &DateTime<Tz>| next_fire(schedule, after).unwrap();

        let morning = next(&daily(9, 0), &local("2026-03-07T09:00:00"));
        assert_eq!(morning, local("2026-03-08T09:00:00"));
        assert_eq!(morning - local("2026-03-07T09:00:00"), TimeDelta::hours(23));

        let skipped = next(&daily(2, 30), &local("2026-03-07T12:00:00"));
        assert_eq!(skipped, local("2026-03-08T03:00:00"));
        assert_eq!(next(&daily(2, 30), &skipped), local("2026-03-09T02:30:00"));

        let repeated = next(&daily(1, 30), &local("2026-10-31T12:00:00"));
        assert_eq!(repeated, local("2026-11-01T01:30:00"));
        // It does not fire again an hour later.
        assert_eq!(next(&daily(1, 30), &repeated), local("2026-11-02T01:30:00"));
    }

    fn draft(title: &str, schedule: Schedule) -> ReminderDraft {
        ReminderDraft {
            title: title.into(),
            message: None,
            link: None,
            schedule,
        }
    }

    #[test]
    fn a_one_off_completes_and_a_missed_one_fires_once() {
        let mut state = AppState::default();
        let now = local("2026-12-21T08:00:00");
        let once = Schedule::Once {
            at: "2026-12-21T09:00:00".parse().unwrap(),
        };
        state
            .save_reminder(None, draft("once", once.clone()), &now)
            .unwrap();
        state
            .save_reminder(
                None,
                draft("daily", Schedule::Daily { time: at(10, 0) }),
                &now,
            )
            .unwrap();
        assert_eq!(
            state.next_reminder(),
            Some(local("2026-12-21T09:00:00").to_utc())
        );
        assert!(state.fire_reminders(&now, false).is_empty());

        let fired = state.fire_reminders(&local("2026-12-21T09:00:01"), false);
        assert_eq!(
            fired
                .iter()
                .map(|it| (&*it.title, it.missed))
                .collect::<Vec<_>>(),
            [("once", false)]
        );
        assert!(state.reminders[0].is_completed());
        assert_eq!(
            state.next_reminder(),
            Some(local("2026-12-21T10:00:00").to_utc())
        );

        // Three days pass while the app is closed.
        let launch = local("2026-12-24T12:00:00");
        let fired = state.fire_reminders(&launch, true);
        assert_eq!(
            fired
                .iter()
                .map(|it| (&*it.title, it.missed))
                .collect::<Vec<_>>(),
            [("daily", true)]
        );
        assert_eq!(
            state.next_reminder(),
            Some(local("2026-12-25T10:00:00").to_utc())
        );
        assert!(state.fire_reminders(&launch, true).is_empty());

        state.reminders[1].set_enabled(false, &launch);
        assert_eq!(state.next_reminder(), None);
        assert!(!state.reminders[1].is_completed());
    }

    #[test]
    fn refuses_reminders_that_cannot_fire() {
        let mut state = AppState::default();
        let now = local("2026-12-21T08:00:00");
        let mut error = |title, schedule| {
            state
                .save_reminder(None, draft(title, schedule), &now)
                .err()
        };
        let daily = Schedule::Daily { time: at(9, 0) };
        let past = Schedule::Once {
            at: "2026-12-21T07:00:00".parse().unwrap(),
        };
        assert_eq!(error(" ", daily), Some(ReminderError::NoTitle));
        assert_eq!(error("a", past), Some(ReminderError::InThePast));
        let no_days = Schedule::Weekly {
            days: vec![],
            time: at(9, 0),
        };
        assert_eq!(error("a", no_days), Some(ReminderError::NoDays));
    }
}
