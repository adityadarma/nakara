// Compiled as a child module to retain access to crate-private details.
use std::sync::{Arc, Mutex};

use super::*;
use crate::{CommandFuture, ExecutionMode, ProviderContext, ProviderSelection, RegisterContext};

type Log = Arc<Mutex<Vec<String>>>;

fn push(log: &Log, event: impl Into<String>) {
    log.lock().unwrap().push(event.into());
}

fn events(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

struct Seed(&'static str);

struct Probe {
    name: &'static str,
    mode: Option<ExecutionMode>,
    fail: bool,
    log: Log,
}

impl Command for Probe {
    fn name(&self) -> &'static str {
        self.name
    }
    fn description(&self) -> &'static str {
        "probe"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        self.mode
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let seed = ctx.container().get::<Seed>().map_or("none", |seed| seed.0);
            push(
                &self.log,
                format!("run:{}:{seed}:{}", self.name, ctx.args().join(",")),
            );
            if self.fail {
                return Err("probe failed".into());
            }
            Ok(())
        })
    }
}

fn probe(name: &'static str, mode: Option<ExecutionMode>, log: &Log) -> Box<Probe> {
    Box::new(Probe {
        name,
        mode,
        fail: false,
        log: log.clone(),
    })
}

struct ProbeProvider(Log);

impl Provider for ProbeProvider {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        push(&self.0, format!("register:{:?}", ctx.mode()));
        Ok(())
    }
    fn boot(&self, _ctx: &ProviderContext<'_>) -> Result<()> {
        push(&self.0, "boot");
        Ok(())
    }
    fn shutdown(&self, _ctx: &ProviderContext<'_>) {
        push(&self.0, "shutdown");
    }
    fn commands(&self) -> Vec<Box<dyn Command>> {
        let mut fail = probe("probe:fail", Some(ExecutionMode::Console), &self.0);
        fail.fail = true;
        vec![
            probe("probe:console", Some(ExecutionMode::Console), &self.0),
            probe("probe:raw", None, &self.0),
            fail,
        ]
    }
}

async fn kernel(log: &Log) -> ConsoleKernel {
    let app = Application::builder().name("test").build().await.unwrap();
    let bootstrap_log = log.clone();
    ConsoleKernel::new(app)
        .providers([Box::new(ProbeProvider(log.clone())) as Box<dyn Provider>])
        .bootstrap(move |app, mut container, command| {
            let log = bootstrap_log.clone();
            async move {
                assert!(container.contains::<Application>());
                assert_eq!(app.name(), "test");
                push(&log, format!("bootstrap:{command}"));
                container.bind(Seed("seeded"));
                Ok(container)
            }
        })
}

#[tokio::test]
async fn module_command_runs_inside_lifecycle() {
    let log = Log::default();
    kernel(&log)
        .await
        .run(["probe:console", "a", "b"])
        .await
        .unwrap();
    assert_eq!(
        events(&log),
        [
            "bootstrap:probe:console",
            "register:Console",
            "boot",
            "run:probe:console:seeded:a,b",
            "shutdown"
        ]
    );
}

struct Selective(Log);
impl Command for Selective {
    fn name(&self) -> &'static str {
        "selective"
    }
    fn description(&self) -> &'static str {
        "probe selected modules"
    }
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["required"])
    }
    fn run<'a>(&'a self, _ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            push(&self.0, "run:selective");
            Ok(())
        })
    }
}

struct NamedProvider {
    name: &'static str,
    dependencies: &'static [&'static str],
    log: Log,
}
impl Provider for NamedProvider {
    fn name(&self) -> &'static str {
        self.name
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }
    fn register(&self, _ctx: &mut RegisterContext<'_>) -> Result<()> {
        push(&self.log, format!("register:{}", self.name));
        Ok(())
    }
    fn shutdown(&self, _ctx: &ProviderContext<'_>) {
        push(&self.log, format!("shutdown:{}", self.name));
    }
}

#[tokio::test]
async fn command_starts_only_selected_modules_and_dependencies() {
    let log = Log::default();
    let app = Application::builder().build().await.unwrap();
    ConsoleKernel::new(app)
        .providers([
            Box::new(NamedProvider {
                name: "unrelated",
                dependencies: &[],
                log: log.clone(),
            }) as Box<dyn Provider>,
            Box::new(NamedProvider {
                name: "required",
                dependencies: &["dependency"],
                log: log.clone(),
            }),
            Box::new(NamedProvider {
                name: "dependency",
                dependencies: &[],
                log: log.clone(),
            }),
        ])
        .command(Selective(log.clone()))
        .run(["selective"])
        .await
        .unwrap();
    assert_eq!(
        events(&log),
        [
            "register:dependency",
            "register:required",
            "run:selective",
            "shutdown:required",
            "shutdown:dependency"
        ]
    );
}

#[tokio::test]
async fn failed_command_still_shuts_modules_down() {
    let log = Log::default();
    let result = kernel(&log).await.run(["probe:fail"]).await;
    assert!(result.is_err_and(|error| error.to_string() == "probe failed"));
    assert_eq!(events(&log).last().unwrap(), "shutdown");
}

#[tokio::test]
async fn command_without_mode_skips_bootstrap_and_lifecycle() {
    let log = Log::default();
    kernel(&log).await.run(["probe:raw", "x"]).await.unwrap();
    assert_eq!(events(&log), ["run:probe:raw:none:x"]);
}

struct Bootstrapped(Log);
impl Command for Bootstrapped {
    fn name(&self) -> &'static str {
        "probe:bootstrapped"
    }
    fn description(&self) -> &'static str {
        "probe"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn bootstrap(&self) -> bool {
        true
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let seed = ctx.container().get::<Seed>().map_or("none", |seed| seed.0);
            push(&self.0, format!("run:{seed}"));
            Ok(())
        })
    }
}

#[tokio::test]
async fn bootstrap_without_lifecycle_gets_container_but_no_module_hooks() {
    let log = Log::default();
    kernel(&log)
        .await
        .command(Bootstrapped(log.clone()))
        .run(["probe:bootstrapped"])
        .await
        .unwrap();
    assert_eq!(events(&log), ["bootstrap:probe:bootstrapped", "run:seeded"]);
}

#[tokio::test]
async fn default_command_runs_without_arguments() {
    let log = Log::default();
    kernel(&log)
        .await
        .default_command("probe:raw")
        .run(Vec::<String>::new())
        .await
        .unwrap();
    assert_eq!(events(&log), ["run:probe:raw:none:"]);
}

#[tokio::test]
async fn unknown_command_fails_without_running_anything() {
    let log = Log::default();
    let result = kernel(&log).await.run(["nope"]).await;
    assert!(result.is_err_and(|error| error.to_string() == "unknown command `nope`"));
    assert!(events(&log).is_empty());
    kernel(&log).await.run(["list"]).await.unwrap();
    assert!(events(&log).is_empty());
}

#[tokio::test]
async fn rejects_duplicate_and_reserved_names_before_running() {
    let log = Log::default();
    let duplicate = kernel(&log)
        .await
        .command(*probe("probe:raw", None, &log))
        .run(["probe:raw"])
        .await;
    assert!(duplicate.is_err_and(|error| {
        error
            .to_string()
            .contains("command `probe:raw` registered twice")
    }));
    let reserved = kernel(&log)
        .await
        .command(*probe("list", None, &log))
        .run(["probe:raw"])
        .await;
    assert!(reserved.is_err_and(|error| error.to_string().contains("`list` is reserved")));
    assert!(events(&log).is_empty());
}

#[tokio::test]
async fn listing_is_sorted_and_includes_list() {
    let log = Log::default();
    let app = Application::builder().name("app").build().await.unwrap();
    let commands: Vec<Box<dyn Command>> = vec![
        probe("serve", None, &log),
        probe("migrate:status", None, &log),
    ];
    let output = listing(&app, &commands);
    let names: Vec<_> = output
        .lines()
        .skip(3)
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(names, ["list", "migrate:status", "serve"]);
    assert!(output.starts_with("Usage: app <command>"));
}

tokio::task_local! {
    static SCOPED: &'static str;
}

struct Scoped;

impl crate::TaskScope for Scoped {
    fn enter<'a>(&'a self, work: crate::ScopedFuture<'a>) -> crate::ScopedFuture<'a> {
        Box::pin(SCOPED.scope("scoped", work))
    }
}

struct ReadsScope(Arc<Mutex<Option<&'static str>>>);

impl Command for ReadsScope {
    fn name(&self) -> &'static str {
        "scope:read"
    }
    fn description(&self) -> &'static str {
        "reads the task scope"
    }
    fn run<'a>(&'a self, _ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            *self.0.lock().unwrap() = SCOPED.try_with(|value| *value).ok();
            Ok(())
        })
    }
}

#[tokio::test]
async fn commands_run_inside_the_task_scopes_of_their_container() {
    let seen = Arc::new(Mutex::new(None));
    let app = Application::builder().name("test").build().await.unwrap();
    let kernel: ConsoleKernel = ConsoleKernel::new(app);
    kernel
        .command(ReadsScope(seen.clone()))
        .bootstrap(|_app, mut container, _command| async move {
            container.bind(crate::TaskScopes::new().with(Scoped));
            Ok(container)
        })
        .run(["scope:read"])
        .await
        .unwrap();
    assert_eq!(*seen.lock().unwrap(), Some("scoped"));
}
