// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::{Application, Container, Lifecycle};

use crate::{ScheduleContext, ScheduleFuture, ScheduledTask};

struct Named(&'static str);

impl ScheduledTask for Named {
    fn name(&self) -> &'static str {
        self.0
    }

    fn run<'a>(&'a self, _: ScheduleContext<'a>) -> ScheduleFuture<'a> {
        Box::pin(async { Ok(()) })
    }
}

struct Source;

impl ScheduleSource for Source {
    fn schedules(&self) -> Vec<Schedule> {
        vec![
            Schedule::new(Named("module.default")).daily_at("07:00"),
            Schedule::new(Named("module.makassar"))
                .daily_at("07:00")
                .timezone("Asia/Makassar"),
        ]
    }
}

/// `(task, timezone)` of every task after the module starts with `application`.
async fn timezones(application: Option<ApplicationConfig>) -> Vec<(String, String)> {
    let mut builder = Application::builder();
    if let Some(config) = application {
        builder = builder.config(move || Ok::<_, String>(config.clone()));
    }
    let app = builder.build().await.unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Scheduler,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(ScheduleProvider::new().source(Source)) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    let manager = lifecycle.container().resolve::<ScheduleManager>().unwrap();
    manager
        .schedules()
        .map(|task| (task.name.to_owned(), task.timezone.to_owned()))
        .collect()
}

fn expected(default: &str, own: &str) -> Vec<(String, String)> {
    vec![
        ("module.default".to_owned(), default.to_owned()),
        ("module.makassar".to_owned(), own.to_owned()),
    ]
}

#[tokio::test]
async fn tasks_without_a_timezone_use_utc_when_the_application_sets_none() {
    assert_eq!(timezones(None).await, expected("UTC", "Asia/Makassar"));
}

#[tokio::test]
async fn tasks_without_a_timezone_inherit_the_application_timezone() {
    let jakarta = ApplicationConfig::new().timezone("Asia/Jakarta");
    assert_eq!(
        timezones(Some(jakarta)).await,
        expected("Asia/Jakarta", "Asia/Makassar")
    );
}
