use std::sync::Arc;

use nakara_core::{
    BoxError, Command, CommandContext, CommandFuture, ExecutionMode, ProviderSelection,
};

use crate::{FailedJob, JobHandler, QueueManager, QueueStats, Unsupported};

type HandlerFactory = dyn Fn() -> Vec<Arc<dyn JobHandler>> + Send + Sync;

/// `queue:work`, `queue:failed`, `queue:retry`, `queue:stats`, and
/// `queue:health`. The application does not call this directly:
/// `QueueProvider::commands` creates these commands from its explicitly
/// composed `JobSource`s. `handlers` runs only for `queue:work`, after the
/// modules have booted in `ExecutionMode::Worker`; handlers receive that
/// container in `JobHandler::handle`. Every command uses the `QueueManager`
/// bound by `QueueProvider`, so the commands boot the modules first.
pub fn queue_commands(
    handlers: impl Fn() -> Vec<Arc<dyn JobHandler>> + Send + Sync + 'static,
) -> Vec<Box<dyn Command>> {
    #[allow(unused_mut)]
    let mut commands: Vec<Box<dyn Command>> = vec![
        Box::new(QueueWork(Arc::new(handlers))),
        Box::new(QueueFailed),
        Box::new(QueueRetry),
        Box::new(QueueStatsCommand),
        Box::new(QueueHealth),
    ];
    #[cfg(feature = "scaffold")]
    commands.push(Box::new(MakeJob));
    commands
}

fn manager(ctx: &CommandContext<'_>) -> std::result::Result<Arc<QueueManager>, BoxError> {
    ctx.container()
        .get::<QueueManager>()
        .ok_or_else(|| "QueueManager is not registered; add QueueProvider to the providers".into())
}

struct QueueWork(Arc<HandlerFactory>);

impl Command for QueueWork {
    fn name(&self) -> &'static str {
        "queue:work"
    }
    fn description(&self) -> &'static str {
        "Process queued jobs until SIGINT/SIGTERM: queue:work [connection]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Worker)
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let connection = match ctx.args() {
                [] => None,
                [name] => Some(name.as_str()),
                _ => return Err("usage: queue:work [connection]".into()),
            };
            let manager = manager(&ctx)?;
            let worker = manager
                .worker(connection)?
                .with_container(ctx.container().clone());
            let handlers = (self.0)();
            tracing::info!(
                connection = connection.unwrap_or(manager.default_name()),
                handlers = handlers.len(),
                "queue worker started"
            );
            worker.run(&handlers).await?;
            Ok(())
        })
    }
}

struct QueueFailed;

impl Command for QueueFailed {
    fn name(&self) -> &'static str {
        "queue:failed"
    }
    fn description(&self) -> &'static str {
        "List failed jobs, newest first"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["queue"])
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            ctx.no_args(self.name())?;
            let failed = manager(&ctx)?.default_connection().failed().await?;
            if failed.is_empty() {
                println!("no failed jobs");
            }
            for entry in failed {
                match entry {
                    FailedJob::Job(job) => println!("{}", failed_job_line(&job)),
                    // Contents can contain application data; expose only the size.
                    FailedJob::Unreadable { bytes } => {
                        println!("[unreadable entry, {bytes} bytes]")
                    }
                }
            }
            Ok(())
        })
    }
}

/// Operator-safe line: `last_error` is produced only by `JobError::persisted`.
fn failed_job_line(job: &crate::Envelope) -> String {
    format!(
        "{}  {}  attempts {}/{}  {}",
        nakara_core::telemetry::redact_text(&job.id),
        nakara_core::telemetry::redact_text(&job.name),
        job.attempts,
        job.max_attempts,
        job.last_error.as_deref().unwrap_or("-")
    )
}

struct QueueRetry;

impl Command for QueueRetry {
    fn name(&self) -> &'static str {
        "queue:retry"
    }
    fn description(&self) -> &'static str {
        "Requeue failed jobs: queue:retry <job-id|all>"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["queue"])
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let target = match ctx.args() {
                [all] if all == "all" => None,
                [id] => Some(id.as_str()),
                _ => return Err("usage: queue:retry <job-id|all>".into()),
            };
            let retried = manager(&ctx)?.default_connection().retry(target).await?;
            if let (Some(id), 0) = (target, retried) {
                return Err(format!("no failed job with id `{id}`").into());
            }
            println!("requeued {retried} job(s)");
            Ok(())
        })
    }
}

/// One connection (default when absent) or every configured connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target<'a> {
    Default,
    One(&'a str),
    All,
}

fn selected_target<'a>(arg: Option<&'a str>) -> Target<'a> {
    match arg {
        None => Target::Default,
        Some("all") => Target::All,
        Some(name) => Target::One(name),
    }
}

fn names(manager: &QueueManager, target: Target<'_>) -> Vec<String> {
    match target {
        Target::Default => vec![manager.default_name().to_owned()],
        Target::One(name) => vec![name.to_owned()],
        Target::All => manager.names().into_iter().map(str::to_owned).collect(),
    }
}

async fn stats(manager: &QueueManager, name: &str) -> Result<QueueStats, BoxError> {
    manager.connection(name)?.stats().await.map_err(|error| {
        match error.downcast_ref::<Unsupported>() {
            Some(unsupported) => format!("connection `{name}`: {unsupported}").into(),
            None => format!("connection `{name}`: {error}").into(),
        }
    })
}

fn stats_line(manager: &QueueManager, name: &str, stats: QueueStats) -> String {
    format!(
        "{name} ({}) ready={} delayed={} leased={} failed={}",
        manager.kind(name).unwrap_or("custom"),
        stats.ready,
        stats.delayed,
        stats.leased,
        stats.failed
    )
}

struct QueueStatsCommand;

impl Command for QueueStatsCommand {
    fn name(&self) -> &'static str {
        "queue:stats"
    }

    fn description(&self) -> &'static str {
        "Show ready, delayed, leased, and failed counts: queue:stats [connection|all]"
    }

    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["queue"])
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let target = match ctx.args() {
                [] => Target::Default,
                [name] => selected_target(Some(name)),
                _ => return Err("usage: queue:stats [connection|all]".into()),
            };
            let manager = manager(&ctx)?;
            for name in names(&manager, target) {
                println!(
                    "{}",
                    stats_line(&manager, &name, stats(&manager, &name).await?)
                );
            }
            Ok(())
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Limits {
    ready: Option<u64>,
    delayed: Option<u64>,
    leased: Option<u64>,
    failed: Option<u64>,
}

impl Limits {
    fn violations(self, stats: QueueStats) -> Vec<String> {
        [
            ("ready", stats.ready, self.ready),
            ("delayed", stats.delayed, self.delayed),
            ("leased", stats.leased, self.leased),
            ("failed", stats.failed, self.failed),
        ]
        .into_iter()
        .filter_map(|(name, value, max)| {
            max.filter(|max| value > *max)
                .map(|max| format!("{name} {value} > {max}"))
        })
        .collect()
    }
}

fn health_options(args: &[String]) -> Result<(Target<'_>, Limits), BoxError> {
    let usage = || -> BoxError {
        "usage: queue:health [connection|all] [--max-ready N] [--max-delayed N] [--max-leased N] [--max-failed N]".into()
    };
    let mut target = Target::Default;
    let mut target_set = false;
    let mut limits = Limits::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if target_set {
                return Err(usage());
            }
            target = selected_target(Some(arg));
            target_set = true;
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg.as_str(), None),
        };
        let value = match inline {
            Some(value) if !value.is_empty() => value,
            Some(_) => return Err(usage()),
            None => args.next().map(String::as_str).ok_or_else(usage)?,
        };
        let value: u64 = value
            .parse()
            .map_err(|_| format!("{flag} must be a non-negative whole number; {}", usage()))?;
        let slot = match flag {
            "--max-ready" => &mut limits.ready,
            "--max-delayed" => &mut limits.delayed,
            "--max-leased" => &mut limits.leased,
            "--max-failed" => &mut limits.failed,
            _ => return Err(usage()),
        };
        if slot.replace(value).is_some() {
            return Err(usage());
        }
    }
    Ok((target, limits))
}

struct QueueHealth;

impl Command for QueueHealth {
    fn name(&self) -> &'static str {
        "queue:health"
    }

    fn description(&self) -> &'static str {
        "Check queue connectivity and count limits: queue:health [connection|all] [--max-* N]"
    }

    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["queue"])
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let (target, limits) = health_options(ctx.args())?;
            let manager = manager(&ctx)?;
            let mut unhealthy = Vec::new();
            for name in names(&manager, target) {
                let counts = stats(&manager, &name).await?;
                let violations = limits.violations(counts);
                let line = stats_line(&manager, &name, counts);
                if violations.is_empty() {
                    println!("healthy {line}");
                } else {
                    println!("unhealthy {line}: {}", violations.join(", "));
                    unhealthy.push(format!("{name}: {}", violations.join(", ")));
                }
            }
            if unhealthy.is_empty() {
                Ok(())
            } else {
                Err(format!("queue health failed: {}", unhealthy.join("; ")).into())
            }
        })
    }
}

#[cfg(feature = "scaffold")]
struct MakeJob;
#[cfg(feature = "scaffold")]
impl Command for MakeJob {
    fn name(&self) -> &'static str {
        "make:job"
    }
    fn description(&self) -> &'static str {
        "Create and register a job: make:job <name> [--force]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let (name, force) = match ctx.args() {
                [name] => (name.as_str(), false),
                [name, flag] if flag == "--force" => (name.as_str(), true),
                [flag, name] if flag == "--force" => (name.as_str(), true),
                _ => return Err("usage: make:job <name> [--force]".into()),
            };
            let root = crate::scaffold::application_root()?;
            let file = crate::scaffold::make_job(name, &crate::scaffold::jobs_path(&root)?, force)?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/commands.rs"]
mod tests;
