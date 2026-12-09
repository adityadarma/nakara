use std::{fmt, str::FromStr};

use chrono::{DateTime, Datelike, Timelike};
use chrono_tz::Tz;

/// Conventional five-field cron expression:
/// `minute hour day-of-month month day-of-week`.
///
/// Fields accept `*`, comma lists, inclusive ranges, and `/step`. Months
/// accept JAN-DEC; weekdays SUN-SAT and both 0 and 7 for Sunday. Like Vixie
/// cron, when both day-of-month and day-of-week are restricted, either one
/// matching makes the date due. All other fields must match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronExpression {
    source: String,
    minute: Field,
    hour: Field,
    day: Field,
    month: Field,
    weekday: Field,
    day_any: bool,
    weekday_any: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    min: u8,
    allowed: Vec<bool>,
}

impl Field {
    fn new(min: u8, max: u8) -> Self {
        Self {
            min,
            allowed: vec![false; usize::from(max - min + 1)],
        }
    }

    fn insert(&mut self, value: u8) {
        self.allowed[usize::from(value - self.min)] = true;
    }

    fn contains(&self, value: u8) -> bool {
        value
            .checked_sub(self.min)
            .and_then(|index| self.allowed.get(usize::from(index)))
            .copied()
            .unwrap_or(false)
    }
}

impl CronExpression {
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Whether UTC minute `instant`, represented in `timezone`, matches.
    /// Iterating UTC instants means spring-forward gaps do not run and a
    /// fall-back repeated local minute can match twice.
    pub fn matches(&self, instant: DateTime<chrono::Utc>, timezone: Tz) -> bool {
        let local = instant.with_timezone(&timezone);
        if !self.minute.contains(local.minute() as u8)
            || !self.hour.contains(local.hour() as u8)
            || !self.month.contains(local.month() as u8)
        {
            return false;
        }
        let day = self.day.contains(local.day() as u8);
        let weekday = self
            .weekday
            .contains(local.weekday().num_days_from_sunday() as u8);
        match (self.day_any, self.weekday_any) {
            (true, true) => true,
            (true, false) => weekday,
            (false, true) => day,
            (false, false) => day || weekday,
        }
    }
}

impl fmt::Display for CronExpression {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

impl FromStr for CronExpression {
    type Err = String;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let fields: Vec<&str> = source.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields.as_slice() else {
            return Err(
                "cron expression must have five fields: minute hour day-of-month month day-of-week"
                    .into(),
            );
        };
        Ok(Self {
            source: fields.join(" "),
            minute: parse_field(minute, 0, 59, &[], false)
                .map_err(|error| format!("minute: {error}"))?,
            hour: parse_field(hour, 0, 23, &[], false).map_err(|error| format!("hour: {error}"))?,
            day: parse_field(day, 1, 31, &[], false)
                .map_err(|error| format!("day-of-month: {error}"))?,
            month: parse_field(
                month,
                1,
                12,
                &[
                    ("JAN", 1),
                    ("FEB", 2),
                    ("MAR", 3),
                    ("APR", 4),
                    ("MAY", 5),
                    ("JUN", 6),
                    ("JUL", 7),
                    ("AUG", 8),
                    ("SEP", 9),
                    ("OCT", 10),
                    ("NOV", 11),
                    ("DEC", 12),
                ],
                false,
            )
            .map_err(|error| format!("month: {error}"))?,
            weekday: parse_field(
                weekday,
                0,
                7,
                &[
                    ("SUN", 0),
                    ("MON", 1),
                    ("TUE", 2),
                    ("WED", 3),
                    ("THU", 4),
                    ("FRI", 5),
                    ("SAT", 6),
                ],
                true,
            )
            .map_err(|error| format!("day-of-week: {error}"))?,
            day_any: *day == "*",
            weekday_any: *weekday == "*",
        })
    }
}

fn parse_field(
    source: &str,
    min: u8,
    max: u8,
    names: &[(&str, u8)],
    sunday_seven: bool,
) -> Result<Field, String> {
    if source.is_empty() {
        return Err("field is empty".into());
    }
    let storage_max = if sunday_seven { 6 } else { max };
    let mut field = Field::new(min, storage_max);
    for item in source.split(',') {
        if item.is_empty() {
            return Err("empty list item".into());
        }
        let (base, step) = match item.split_once('/') {
            Some((base, step)) if !base.is_empty() && !step.is_empty() => {
                let step = step
                    .parse::<u8>()
                    .map_err(|_| format!("invalid step `{step}`"))?;
                if step == 0 {
                    return Err("step must be greater than zero".into());
                }
                (base, step)
            }
            Some(_) => return Err(format!("invalid stepped value `{item}`")),
            None => (item, 1),
        };
        let (start, end) = if base == "*" {
            (min, max)
        } else if let Some((start, end)) = base.split_once('-') {
            let start = value(start, min, max, names)?;
            let end = value(end, min, max, names)?;
            if start > end {
                return Err(format!("range `{base}` must be ascending"));
            }
            (start, end)
        } else {
            let start = value(base, min, max, names)?;
            // `5/10` means from 5 through the field maximum.
            (start, if item.contains('/') { max } else { start })
        };
        for raw in (start..=end).step_by(usize::from(step)) {
            let normalized = if sunday_seven && raw == 7 { 0 } else { raw };
            field.insert(normalized);
        }
    }
    if !field.allowed.iter().any(|allowed| *allowed) {
        return Err("field selects no values".into());
    }
    Ok(field)
}

fn value(source: &str, min: u8, max: u8, names: &[(&str, u8)]) -> Result<u8, String> {
    let upper = source.to_ascii_uppercase();
    let value = names
        .iter()
        .find_map(|(name, value)| (*name == upper).then_some(*value))
        .or_else(|| source.parse::<u8>().ok())
        .ok_or_else(|| format!("invalid value `{source}`"))?;
    if !(min..=max).contains(&value) {
        return Err(format!("value `{source}` must be from {min} to {max}"));
    }
    Ok(value)
}
#[cfg(test)]
#[path = "../tests/unit/expression.rs"]
mod tests;
