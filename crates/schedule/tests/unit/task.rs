// Compiled as a child module to retain access to crate-private details.
use super::*;

struct Probe;
impl ScheduledTask for Probe {
    fn name(&self) -> &'static str {
        "probe.cleanup"
    }
    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn task_timezone_overrides_application_default() {
    let schedule = ResolvedSchedule::resolve(
        Schedule::new(Probe)
            .daily_at("02:30")
            .timezone("Asia/Makassar")
            .without_overlapping()
            .on_one_server()
            .catch_up(Duration::from_secs(300))
            .timeout(Duration::from_secs(30)),
        chrono_tz::Asia::Jakarta,
    )
    .unwrap();
    assert_eq!(schedule.timezone, chrono_tz::Asia::Makassar);
    assert_eq!(schedule.expression.as_str(), "30 02 * * *");
    assert!(schedule.overlap && schedule.one_server);
}

#[test]
fn rejects_bad_names_timezones_and_policies() {
    struct Bad;
    impl ScheduledTask for Bad {
        fn name(&self) -> &'static str {
            "Bad Task"
        }
        fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
            Box::pin(async { Ok(()) })
        }
    }
    assert!(ResolvedSchedule::resolve(Schedule::new(Bad), chrono_tz::UTC).is_err());
    assert!(
        ResolvedSchedule::resolve(
            Schedule::new(Probe).timezone("No/Such_Zone"),
            chrono_tz::UTC
        )
        .is_err()
    );
    assert!(
        ResolvedSchedule::resolve(Schedule::new(Probe).daily_at("bad"), chrono_tz::UTC).is_err()
    );
    assert!(
        ResolvedSchedule::resolve(
            Schedule::new(Probe).catch_up(Duration::from_secs(10)),
            chrono_tz::UTC
        )
        .is_err()
    );
}
