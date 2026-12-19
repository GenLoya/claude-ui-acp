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
