//! Claude usage-limit windows.

use chrono::{DateTime, Utc};

#[derive(Clone, Debug, PartialEq)]
pub struct UsageWindow {
    /// Such as `five_hour` or `seven_day`.
    pub id: String,
    pub label: String,
    pub used_percent: Option<f64>,
    pub resets_at: Option<DateTime<Utc>>,
    pub level: UsageLevel,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsageLevel {
    #[default]
    Normal,
    Warning,
    Exhausted,
}

/// The percentages at which a window changes its level, whatever the adapter says.
const WARNING_PERCENT: f64 = 80.0;
const EXHAUSTED_PERCENT: f64 = 100.0;

impl UsageWindow {
    /// The window as it is at `now`: once its reset has passed, nothing is known
    /// about it until the next read.
    pub fn at(&self, now: DateTime<Utc>) -> Self {
        if self.resets_at.is_some_and(|reset| reset <= now) {
            let Self { id, label, .. } = self.clone();
            return Self {
                id,
                label,
                used_percent: None,
                resets_at: None,
                level: UsageLevel::Normal,
            };
        }
        let level = match (self.level, self.used_percent) {
            (UsageLevel::Exhausted, _) => UsageLevel::Exhausted,
            (_, Some(percent)) if percent >= EXHAUSTED_PERCENT => UsageLevel::Exhausted,
            (_, Some(percent)) if percent >= WARNING_PERCENT => UsageLevel::Warning,
            (level, _) => level,
        };
        Self {
            level,
            ..self.clone()
        }
    }

    pub fn short_label(&self) -> &str {
        match self.id.as_str() {
            "five_hour" => "5h",
            "seven_day" => "7d",
            _ => &self.label,
        }
    }
}

/// The time left, in its two largest units, such as `5d 12h` or `2h 59m`.
pub fn countdown(until: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (until - now).num_minutes().max(0);
    let (days, hours) = (minutes / (24 * 60), minutes / 60 % 24);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {}m", minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

/// How much of its context window a session uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextUse {
    pub used: u64,
    pub size: u64,
}

impl ContextUse {
    /// `None` when the size is unknown.
    pub fn percent(self) -> Option<f64> {
        (self.size > 0).then(|| self.used as f64 * 100.0 / self.size as f64)
    }

    pub fn is_nearly_full(self) -> bool {
        self.percent()
            .is_some_and(|percent| percent >= WARNING_PERCENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[test]
    fn counts_down_in_two_units() {
        let now = time("2026-12-19T10:00:00Z");
        for (until, text) in [
            ("2026-12-24T22:30:00Z", "5d 12h"),
            ("2026-12-19T12:59:59Z", "2h 59m"),
            ("2026-12-20T10:00:00Z", "1d 0h"),
            ("2026-12-19T10:04:10Z", "4m"),
            ("2026-12-19T09:00:00Z", "0m"),
        ] {
            assert_eq!(countdown(time(until), now), text);
        }
    }

    #[test]
    fn a_window_is_unknown_after_its_reset() {
        let window = UsageWindow {
            id: "five_hour".into(),
            label: "5-hour limit".into(),
            used_percent: Some(85.0),
            resets_at: Some(time("2026-12-19T12:00:00Z")),
            level: UsageLevel::Normal,
        };
        let before = window.at(time("2026-12-19T11:59:00Z"));
        assert_eq!(
            (before.used_percent, before.level),
            (Some(85.0), UsageLevel::Warning)
        );
        let after = window.at(time("2026-12-19T12:00:00Z"));
        assert_eq!((after.used_percent, after.resets_at), (None, None));
        assert_eq!(after.level, UsageLevel::Normal);

        let now = time("2026-12-19T11:00:00Z");
        let full = UsageWindow {
            used_percent: Some(100.0),
            ..window.clone()
        };
        assert_eq!(full.at(now).level, UsageLevel::Exhausted);
        // The adapter's own level is never lowered.
        let rejected = UsageWindow {
            level: UsageLevel::Exhausted,
            ..window
        };
        assert_eq!(rejected.at(now).level, UsageLevel::Exhausted);
    }

    #[test]
    fn warns_when_the_context_is_nearly_full() {
        let context = |used, size| ContextUse { used, size };
        assert_eq!(context(50_000, 200_000).percent(), Some(25.0));
        assert!(!context(79, 100).is_nearly_full() && context(80, 100).is_nearly_full());
        assert_eq!(context(5, 0).percent(), None);
    }
}
