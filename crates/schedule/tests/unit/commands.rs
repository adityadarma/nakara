// Compiled as a child module to retain access to crate-private details.
use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

#[test]
fn parses_run_time_and_rejects_subminute_values() {
    assert_eq!(
        run_at(&args(&["--at=2027-01-02T03:04:00+07:00"]))
            .unwrap()
            .to_rfc3339(),
        "2027-01-01T20:04:00+00:00"
    );
    for invalid in [
        args(&["--at"]),
        args(&["--at=bad"]),
        args(&["--at=2027-01-01T00:00:01Z"]),
        args(&["extra"]),
    ] {
        assert!(run_at(&invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn commands_use_scheduler_mode_and_all_modules() {
    let commands = schedule_commands();
    assert_eq!(
        commands
            .iter()
            .map(|command| command.name())
            .collect::<Vec<_>>(),
        ["schedule:list", "schedule:run", "schedule:work"]
    );
    assert!(commands.iter().all(|command| {
        command.mode() == Some(ExecutionMode::Scheduler)
            && matches!(command.providers(), ProviderSelection::All)
    }));
}
