// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn provides_queue_commands() {
    let commands = queue_commands(Vec::new);
    let names: Vec<_> = commands.iter().map(|command| command.name()).collect();
    #[allow(unused_mut)]
    let mut expected = vec![
        "queue:work",
        "queue:failed",
        "queue:retry",
        "queue:stats",
        "queue:health",
    ];
    #[cfg(feature = "scaffold")]
    expected.push("make:job");
    assert_eq!(names, expected);
    assert_eq!(commands[0].mode(), Some(ExecutionMode::Worker));
    assert!(
        commands[1..5]
            .iter()
            .all(|command| command.mode() == Some(ExecutionMode::Console))
    );
    assert!(
        commands[1..5]
            .iter()
            .all(|command| matches!(command.providers(), ProviderSelection::Only(&["queue"])))
    );
    #[cfg(feature = "scaffold")]
    assert!(commands[5].mode().is_none());
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn parses_health_target_and_limits() {
    let args = strings(&[
        "all",
        "--max-ready=10",
        "--max-delayed",
        "2",
        "--max-leased=3",
        "--max-failed",
        "0",
    ]);
    assert_eq!(
        health_options(&args).unwrap(),
        (
            Target::All,
            Limits {
                ready: Some(10),
                delayed: Some(2),
                leased: Some(3),
                failed: Some(0),
            },
        )
    );
    for bad in [
        strings(&["one", "two"]),
        strings(&["--max-ready"]),
        strings(&["--max-ready=-1"]),
        strings(&["--max-ready=1", "--max-ready=2"]),
        strings(&["--unknown=1"]),
    ] {
        assert!(health_options(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn health_limits_report_every_violation() {
    let stats = QueueStats {
        ready: 11,
        delayed: 2,
        leased: 4,
        failed: 1,
    };
    assert_eq!(
        Limits {
            ready: Some(10),
            delayed: None,
            leased: Some(3),
            failed: Some(0),
        }
        .violations(stats),
        ["ready 11 > 10", "leased 4 > 3", "failed 1 > 0"]
    );
    assert!(Limits::default().violations(stats).is_empty());
}

#[tokio::test]
async fn stats_and_health_use_named_connections_and_exit_unhealthy() {
    use nakara_core::{Application, CommandContext, Container};

    use crate::{QueueConfig, QueueConnectionConfig, QueueManager, dispatch};

    let config = QueueConfig::new("default")
        .connection("default", QueueConnectionConfig::Memory)
        .connection("reports", QueueConnectionConfig::Memory);
    let manager = QueueManager::builder(config)
        .build(&Container::new())
        .unwrap();
    assert_eq!(manager.names(), ["default", "reports"]);
    assert_eq!(manager.kind("default"), Some("sync"));
    dispatch(
        manager.connection("reports").unwrap().as_ref(),
        "probe",
        &(),
        1,
    )
    .await
    .unwrap();
    let app = Application::builder().build().await.unwrap();
    let mut container = Container::new();
    container.bind(manager);
    let commands = queue_commands(Vec::new);
    async fn run(
        commands: &[Box<dyn Command>],
        app: &Application,
        container: &Container,
        name: &str,
        args: &[String],
    ) -> Result<(), BoxError> {
        commands
            .iter()
            .find(|command| command.name() == name)
            .unwrap()
            .run(CommandContext::new(app, container, None, args))
            .await
    }
    run(
        &commands,
        &app,
        &container,
        "queue:stats",
        &strings(&["all"]),
    )
    .await
    .unwrap();
    run(
        &commands,
        &app,
        &container,
        "queue:health",
        &strings(&["reports", "--max-ready=1"]),
    )
    .await
    .unwrap();
    let error = run(
        &commands,
        &app,
        &container,
        "queue:health",
        &strings(&["all", "--max-ready=0"]),
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "queue health failed: reports: ready 1 > 0"
    );
    assert!(
        run(
            &commands,
            &app,
            &container,
            "queue:stats",
            &strings(&["missing"]),
        )
        .await
        .unwrap_err()
        .to_string()
        .contains("queue connection `missing`")
    );
}

#[test]
fn failed_job_output_contains_only_the_persisted_safe_error() {
    let job = crate::Envelope {
        id: "id".into(),
        name: "report.send".into(),
        correlation_id: nakara_core::CorrelationId::default(),
        payload: serde_json::json!({"password":"not printed"}),
        attempts: 2,
        max_attempts: 3,
        last_error: Some("report_failed: report could not be stored".into()),
    };
    let line = failed_job_line(&job);
    assert!(line.contains("report_failed: report could not be stored"));
    assert!(!line.contains("not printed"));
}
