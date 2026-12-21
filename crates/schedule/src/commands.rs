use std::sync::Arc;

use chrono::{DateTime, Timelike, Utc};
use nakara_core::{
    BoxError, Command, CommandContext, CommandFuture, ExecutionMode, ProviderSelection,
};

use crate::{OccurrenceOutcome, ScheduleManager, TickReport, runner::floor_minute};

pub fn schedule_commands() -> Vec<Box<dyn Command>> {
    vec![
        Box::new(ScheduleList),
        Box::new(ScheduleRun),
        Box::new(ScheduleWork),
    ]
}

fn manager(ctx: &CommandContext<'_>) -> Result<Arc<ScheduleManager>, BoxError> {
    ctx.container().get::<ScheduleManager>().ok_or_else(|| {
        "ScheduleManager is not registered; add ScheduleProvider to providers".into()
    })
}

fn scheduler_mode() -> Option<ExecutionMode> {
    Some(ExecutionMode::Scheduler)
}

struct ScheduleList;
impl Command for ScheduleList {
    fn name(&self) -> &'static str {
        "schedule:list"
    }
    fn description(&self) -> &'static str {
        "List scheduled tasks and their policies"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        scheduler_mode()
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::All
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            ctx.no_args(self.name())?;
            let manager = manager(&ctx)?;
            let mut found = false;
            for schedule in manager.schedules() {
                found = true;
                let mut policies = Vec::new();
                if schedule.without_overlapping {
                    policies.push("without-overlap".to_owned());
                }
                if schedule.on_one_server {
                    policies.push("one-server".to_owned());
                }
                if let Some(catch_up) = schedule.catch_up {
                    policies.push(format!("catch-up={}s", catch_up.as_secs()));
                }
                if let Some(timeout) = schedule.timeout {
                    policies.push(format!("timeout={}s", timeout.as_secs()));
                }
                println!(
                    "{}  {}  {}  {}",
                    schedule.name,
                    schedule.expression,
                    schedule.timezone,
                    if policies.is_empty() {
                        "-".into()
                    } else {
                        policies.join(",")
                    }
                );
            }
            if !found {
                println!("no scheduled tasks");
            }
            Ok(())
        })
    }
}

struct ScheduleRun;
impl Command for ScheduleRun {
    fn name(&self) -> &'static str {
        "schedule:run"
    }
    fn description(&self) -> &'static str {
        "Run tasks due this minute: schedule:run [--at <RFC3339>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        scheduler_mode()
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::All
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let at = run_at(ctx.args())?;
            let report = manager(&ctx)?.run_tick(at).await?;
            print_report(&report);
            if report.failed() {
                Err("one or more scheduled tasks failed".into())
            } else {
                Ok(())
            }
        })
    }
}

fn run_at(args: &[String]) -> Result<DateTime<Utc>, BoxError> {
    let value = match args {
        [] => return Ok(floor_minute(Utc::now())),
        [flag, value] if flag == "--at" => value.as_str(),
        [flag] if flag.starts_with("--at=") => flag.trim_start_matches("--at="),
        _ => return Err("usage: schedule:run [--at <RFC3339>]".into()),
    };
    if value.is_empty() {
        return Err("usage: schedule:run [--at <RFC3339>]".into());
    }
    let value = DateTime::parse_from_rfc3339(value)
        .map_err(|_| "--at must be an RFC3339 timestamp aligned to a minute")?
        .with_timezone(&Utc);
    if value.second() != 0 || value.nanosecond() != 0 {
        return Err("--at must be an RFC3339 timestamp aligned to a minute".into());
    }
    Ok(value)
}

struct ScheduleWork;
impl Command for ScheduleWork {
    fn name(&self) -> &'static str {
        "schedule:work"
    }
    fn description(&self) -> &'static str {
        "Run the scheduler until SIGINT/SIGTERM"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        scheduler_mode()
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::All
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            ctx.no_args(self.name())?;
            manager(&ctx)?.work_until(shutdown_signal()).await?;
            Ok(())
        })
    }
}

fn print_report(report: &TickReport) {
    if report.occurrences.is_empty() {
        println!("no tasks due");
    }
    for occurrence in &report.occurrences {
        let outcome = match &occurrence.outcome {
            OccurrenceOutcome::Completed => "completed".to_owned(),
            OccurrenceOutcome::Failed(error) => format!("failed: {error}"),
            OccurrenceOutcome::TimedOut => "timed out".into(),
            OccurrenceOutcome::Panicked => "panicked".into(),
            OccurrenceOutcome::OverlapSkipped => "skipped: overlapping".into(),
            OccurrenceOutcome::NotLeader => "skipped: another server claimed it".into(),
        };
        println!("{}  {outcome}", occurrence.task);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received; waiting for scheduled tasks");
}
#[cfg(test)]
#[path = "../tests/unit/commands.rs"]
mod tests;
