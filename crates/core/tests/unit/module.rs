// Compiled as a child provider to retain access to crate-private details.
use std::sync::Mutex;

use super::*;

type Log = Arc<Mutex<Vec<String>>>;

struct Recorder {
    name: &'static str,
    dependencies: &'static [&'static str],
    modes: &'static [ExecutionMode],
    fail_init: bool,
    fail_register: bool,
    fail_boot: bool,
    log: Log,
}

impl Recorder {
    fn new(name: &'static str, dependencies: &'static [&'static str], log: &Log) -> Box<Self> {
        Box::new(Self {
            name,
            dependencies,
            modes: &[ExecutionMode::Console],
            fail_init: false,
            fail_register: false,
            fail_boot: false,
            log: log.clone(),
        })
    }

    fn push(&self, event: &str) {
        self.log
            .lock()
            .unwrap()
            .push(format!("{event}:{}", self.name));
    }
}

#[derive(Debug, PartialEq)]
struct Registered(&'static str);

/// Bound by `db` during `init`; stands in for a database connection.
struct Connection;

impl Provider for Recorder {
    fn name(&self) -> &'static str {
        self.name
    }
    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }
    fn modes(&self) -> &'static [ExecutionMode] {
        self.modes
    }
    fn init<'a>(&'a self, mut ctx: InitContext<'a>) -> ProviderFuture<'a> {
        Box::pin(async move {
            assert_eq!(ctx.mode(), ExecutionMode::Console);
            // Yield once so the test proves `start` awaits each init.
            tokio::task::yield_now().await;
            if self.dependencies.contains(&"db") {
                ctx.resolve::<Connection>()?;
            }
            if self.name == "db" {
                ctx.bind(Connection);
            }
            self.push("init");
            if self.fail_init {
                return Err(FrameworkError::Startup(format!(
                    "{} init failed",
                    self.name
                )));
            }
            Ok(())
        })
    }
    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        assert_eq!(ctx.mode(), ExecutionMode::Console);
        assert!(ctx.contains::<Connection>());
        if self.name == "db" {
            ctx.bind(Registered("db"));
        }
        self.push("register");
        if self.fail_register {
            return Err(FrameworkError::Startup(format!(
                "{} register failed",
                self.name
            )));
        }
        Ok(())
    }
    fn boot(&self, ctx: &ProviderContext<'_>) -> Result<()> {
        // All providers are registered before any provider boots.
        assert_eq!(*ctx.resolve::<Registered>()?, Registered("db"));
        self.push("boot");
        if self.fail_boot {
            return Err(FrameworkError::Startup(format!("{} failed", self.name)));
        }
        Ok(())
    }
    fn shutdown(&self, _ctx: &ProviderContext<'_>) {
        self.push("shutdown");
    }
}

fn events(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

async fn start(providers: Vec<Box<dyn Provider>>) -> Result<Lifecycle> {
    Lifecycle::start(
        ExecutionMode::Console,
        Config::default(),
        Container::new(),
        providers,
    )
    .await
}

#[tokio::test]
async fn dependencies_run_first_and_shutdown_is_reversed() {
    let log = Log::default();
    let lifecycle = start(vec![
        Recorder::new("todos", &["auth"], &log),
        Recorder::new("auth", &["db"], &log),
        Recorder::new("health", &[], &log),
        Recorder::new("db", &[], &log),
    ])
    .await
    .unwrap();
    let names: Vec<_> = lifecycle.providers().iter().map(|m| m.name()).collect();
    assert_eq!(names, ["health", "db", "auth", "todos"]);
    assert_eq!(lifecycle.mode(), ExecutionMode::Console);
    lifecycle.shutdown();
    assert_eq!(
        events(&log),
        [
            "init:health",
            "init:db",
            "init:auth",
            "init:todos",
            "register:health",
            "register:db",
            "register:auth",
            "register:todos",
            "boot:health",
            "boot:db",
            "boot:auth",
            "boot:todos",
            "shutdown:todos",
            "shutdown:auth",
            "shutdown:db",
            "shutdown:health",
        ]
    );
}

#[tokio::test]
async fn modules_outside_the_mode_are_skipped_but_satisfy_dependencies() {
    let log = Log::default();
    let mut auth = Recorder::new("auth", &["db"], &log);
    auth.modes = &[ExecutionMode::Http];
    // `jobs` depends on `auth`; it still starts in Console mode, where
    // `auth` is skipped, as long as `auth` is registered.
    let lifecycle = start(vec![
        Recorder::new("jobs", &["auth"], &log),
        auth,
        Recorder::new("db", &[], &log),
    ])
    .await
    .unwrap();
    let names: Vec<_> = lifecycle.providers().iter().map(|m| m.name()).collect();
    assert_eq!(names, ["db", "jobs"]);
    lifecycle.shutdown();
    assert!(events(&log).iter().all(|event| !event.ends_with(":auth")));

    // Validation still covers skipped providers.
    let mut orphan = Recorder::new("orphan", &["missing"], &log);
    orphan.modes = &[ExecutionMode::Http];
    let result = start(vec![orphan]).await;
    assert!(result.is_err_and(|e| e.to_string().contains("requires provider `missing`")));
}

#[tokio::test]
async fn modules_read_application_config() {
    struct Port(u16);
    impl crate::Configuration for Port {}
    struct UsesConfig;
    impl Provider for UsesConfig {
        fn name(&self) -> &'static str {
            "uses-config"
        }
        fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
            let port = ctx.config::<Port>()?;
            ctx.bind(Port(port.0 + 1));
            Ok(())
        }
    }
    let app = crate::Application::builder()
        .config(|| Ok::<_, String>(Port(41)))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(UsesConfig) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    assert_eq!(lifecycle.container().resolve::<Port>().unwrap().0, 42);
}

#[tokio::test]
async fn rejects_duplicate_and_missing_modules_before_init() {
    let log = Log::default();
    let duplicate = start(vec![
        Recorder::new("db", &[], &log),
        Recorder::new("db", &[], &log),
    ])
    .await;
    assert!(duplicate.is_err_and(|e| e.to_string().contains("provider `db` registered twice")));
    let missing = start(vec![Recorder::new("todos", &["auth"], &log)]).await;
    assert!(missing.is_err_and(|e| e.to_string().contains("requires provider `auth`")));
    assert!(events(&log).is_empty());
}

#[tokio::test]
async fn reports_circular_dependency_path() {
    let log = Log::default();
    let result = start(vec![
        Recorder::new("db", &[], &log),
        Recorder::new("a", &["b"], &log),
        Recorder::new("b", &["c"], &log),
        Recorder::new("c", &["a"], &log),
    ])
    .await;
    assert!(result.is_err_and(|e| {
        e.to_string()
            .contains("circular provider dependency: a -> b -> c -> a")
    }));
    let result = start(vec![Recorder::new("self", &["self"], &log)]).await;
    assert!(result.is_err_and(|e| e.to_string().contains("self -> self")));
    assert!(events(&log).is_empty());
}

#[tokio::test]
async fn selected_roots_start_only_their_transitive_dependencies() {
    let log = Log::default();
    let lifecycle = Lifecycle::start_selected(
        ExecutionMode::Console,
        Config::default(),
        Container::new(),
        vec![
            Recorder::new("health", &[], &log) as Box<dyn Provider>,
            Recorder::new("todos", &["auth"], &log),
            Recorder::new("auth", &["db"], &log),
            Recorder::new("cache", &[], &log),
            Recorder::new("db", &[], &log),
        ],
        &["todos"],
    )
    .await
    .unwrap();
    assert_eq!(
        lifecycle
            .providers()
            .iter()
            .map(|provider| provider.name())
            .collect::<Vec<_>>(),
        ["db", "auth", "todos"]
    );
    assert!(
        events(&log)
            .iter()
            .all(|event| { !event.ends_with(":health") && !event.ends_with(":cache") })
    );
    lifecycle.shutdown();
    assert_eq!(
        &events(&log)[9..],
        ["shutdown:todos", "shutdown:auth", "shutdown:db"]
    );

    let log = Log::default();
    let result = Lifecycle::start_selected(
        ExecutionMode::Console,
        Config::default(),
        Container::new(),
        vec![Recorder::new("db", &[], &log) as Box<dyn Provider>],
        &["missing"],
    )
    .await;
    assert!(result.is_err_and(|error| {
        error
            .to_string()
            .contains("selected provider `missing` is not registered")
    }));
    assert!(events(&log).is_empty());
}

#[tokio::test]
async fn init_runs_in_dependency_order_before_any_register() {
    let log = Log::default();
    // `auth` resolves `Connection` in its own init, so this fails unless
    // `db` (listed later) is initialized first.
    start(vec![
        Recorder::new("auth", &["db"], &log),
        Recorder::new("db", &[], &log),
    ])
    .await
    .unwrap();
    assert_eq!(events(&log)[..3], ["init:db", "init:auth", "register:db"]);
}

#[tokio::test]
async fn init_failure_shuts_down_only_modules_that_initialized_successfully() {
    let log = Log::default();
    let mut db = Recorder::new("db", &[], &log);
    db.fail_init = true;
    let result = start(vec![
        Recorder::new("cache", &[], &log),
        db,
        Recorder::new("auth", &["db"], &log),
    ])
    .await;
    assert!(result.is_err_and(|e| e.to_string().contains("db init failed")));
    assert_eq!(events(&log), ["init:cache", "init:db", "shutdown:cache"]);
}

#[tokio::test]
async fn first_and_last_init_failures_clean_the_exact_completed_prefix() {
    let first_log = Log::default();
    let mut first = Recorder::new("first", &[], &first_log);
    first.fail_init = true;
    let error = start(vec![first, Recorder::new("later", &[], &first_log)])
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("first init failed"));
    assert_eq!(events(&first_log), ["init:first"]);

    let last_log = Log::default();
    let mut last = Recorder::new("auth", &["db"], &last_log);
    last.fail_init = true;
    let error = start(vec![
        Recorder::new("cache", &[], &last_log),
        Recorder::new("db", &[], &last_log),
        last,
    ])
    .await
    .err()
    .unwrap();
    assert!(error.to_string().contains("auth init failed"));
    assert_eq!(
        events(&last_log),
        [
            "init:cache",
            "init:db",
            "init:auth",
            "shutdown:db",
            "shutdown:cache"
        ]
    );
}

#[tokio::test]
async fn register_failure_shuts_down_every_initialized_module_in_reverse() {
    let log = Log::default();
    let mut auth = Recorder::new("auth", &["db"], &log);
    auth.fail_register = true;
    let error = start(vec![
        Recorder::new("db", &[], &log),
        Recorder::new("cache", &[], &log),
        auth,
        Recorder::new("todos", &["auth"], &log),
    ])
    .await
    .err()
    .unwrap();
    assert!(error.to_string().contains("auth register failed"));
    assert_eq!(
        events(&log)[4..],
        [
            "register:db",
            "register:cache",
            "register:auth",
            "shutdown:todos",
            "shutdown:auth",
            "shutdown:cache",
            "shutdown:db"
        ]
    );
}

#[tokio::test]
async fn boot_failure_shuts_down_every_initialized_module_in_reverse() {
    let log = Log::default();
    let mut auth = Recorder::new("auth", &["db"], &log);
    auth.fail_boot = true;
    let result = start(vec![
        Recorder::new("db", &[], &log),
        Recorder::new("cache", &[], &log),
        auth,
        Recorder::new("todos", &["auth"], &log),
    ])
    .await;
    assert!(result.is_err_and(|e| e.to_string().contains("auth failed")));
    assert_eq!(
        events(&log)[8..],
        [
            "boot:db",
            "boot:cache",
            "boot:auth",
            "shutdown:todos",
            "shutdown:auth",
            "shutdown:cache",
            "shutdown:db"
        ]
    );
}
