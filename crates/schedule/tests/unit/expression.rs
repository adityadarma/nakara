// Compiled as a child module to retain access to crate-private details.
use chrono::{TimeZone, Utc};

use super::*;

fn utc(value: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(value)
        .unwrap()
        .with_timezone(&Utc)
}

#[test]
fn parses_lists_ranges_steps_and_names() {
    let cron: CronExpression = "*/15 8-10 1,15 JAN,MAR MON-FRI".parse().unwrap();
    assert!(cron.matches(utc("2027-01-01T08:00:00Z"), chrono_tz::UTC));
    assert!(cron.matches(utc("2027-03-15T09:30:00Z"), chrono_tz::UTC));
    assert!(!cron.matches(utc("2027-03-15T09:31:00Z"), chrono_tz::UTC));
    assert!(!cron.matches(utc("2027-02-15T09:30:00Z"), chrono_tz::UTC));
    assert!("0 0 * * 0".parse::<CronExpression>().unwrap().matches(
        Utc.with_ymd_and_hms(2027, 1, 3, 0, 0, 0).unwrap(),
        chrono_tz::UTC,
    ));
    assert!("0 0 * * 7".parse::<CronExpression>().unwrap().matches(
        Utc.with_ymd_and_hms(2027, 1, 3, 0, 0, 0).unwrap(),
        chrono_tz::UTC,
    ));
}

#[test]
fn day_and_weekday_use_cron_or_semantics() {
    let cron: CronExpression = "0 0 13 * FRI".parse().unwrap();
    // Wednesday the 13th and Friday the 15th both match.
    assert!(cron.matches(utc("2027-01-13T00:00:00Z"), chrono_tz::UTC));
    assert!(cron.matches(utc("2027-01-15T00:00:00Z"), chrono_tz::UTC));
    assert!(!cron.matches(utc("2027-01-14T00:00:00Z"), chrono_tz::UTC));
}

#[test]
fn timezone_and_dst_follow_utc_instants() {
    let berlin: Tz = "Europe/Berlin".parse().unwrap();
    let at_two_thirty: CronExpression = "30 2 * * *".parse().unwrap();
    // Spring-forward: 02:30 does not exist.
    assert!(!at_two_thirty.matches(utc("2027-03-28T00:30:00Z"), berlin));
    assert!(!at_two_thirty.matches(utc("2027-03-28T01:30:00Z"), berlin));
    // Fall-back: 02:30 occurs at two distinct UTC instants.
    assert!(at_two_thirty.matches(utc("2027-10-31T00:30:00Z"), berlin));
    assert!(at_two_thirty.matches(utc("2027-10-31T01:30:00Z"), berlin));
}

#[test]
fn rejects_invalid_expressions() {
    for value in [
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "*/0 * * * *",
        "1-0 * * * *",
        "* * * FOO *",
        "* * * * MON-",
        "*,,1 * * * *",
    ] {
        assert!(value.parse::<CronExpression>().is_err(), "{value}");
    }
}
