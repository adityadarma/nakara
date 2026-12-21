use std::collections::HashSet;
use std::fmt::Write;
use std::future::Future;
use std::pin::Pin;

use crate::{
    Application, BoxError, Command, CommandContext, CommandResult, Container, FrameworkError,
    Lifecycle, Provider, ProviderSelection, Result,
};

type BootstrapFuture =
    Pin<Box<dyn Future<Output = std::result::Result<Container, BoxError>> + Send>>;
type Bootstrap = Box<dyn Fn(Application, Container, &'static str) -> BootstrapFuture + Send + Sync>;

const LIST: [&str; 4] = ["list", "help", "-h", "--help"];

/// Runs console commands: `app <name> [arguments...]`.
///
/// Commands come from `command()`/`commands()` and `Provider::commands()`.
/// Commands whose `Command::bootstrap()` is `true` get an initial container
/// with the `Application` and the values bound by `bootstrap(..)` hooks.
/// Commands whose `mode()` is `Some(..)` then run inside the provider lifecycle:
/// register and boot before `run`, shutdown afterwards (also on failure).
pub struct ConsoleKernel<M: ?Sized + Provider = dyn Provider> {
    app: Application,
    providers: Vec<Box<M>>,
    modules: Vec<Box<M>>,
    commands: Vec<Box<dyn Command>>,
    default_command: Option<&'static str>,
    bootstraps: Vec<Bootstrap>,
}

impl<M: ?Sized + Provider> ConsoleKernel<M> {
    pub fn new(app: Application) -> Self {
        Self {
            app,
            providers: Vec::new(),
            modules: Vec::new(),
            commands: Vec::new(),
            default_command: None,
            bootstraps: Vec::new(),
        }
    }

    /// Registers framework or integration providers for console command
    /// lifecycles. Controllers belong exclusively to `HttpKernel::routes`.
    pub fn providers(mut self, providers: impl IntoIterator<Item = Box<M>>) -> Self {
        self.providers.extend(providers);
        self
    }

    /// Registers application modules for console/worker/scheduler lifecycles.
    /// These are not HTTP controllers; applications that serve HTTP register
    /// controllers through `HttpKernel::routes` instead.
    pub fn modules(mut self, modules: impl IntoIterator<Item = Box<M>>) -> Self {
        self.modules.extend(modules);
        self
    }

    pub fn command(mut self, command: impl Command) -> Self {
        self.commands.push(Box::new(command));
        self
    }

    pub fn commands(mut self, commands: impl IntoIterator<Item = Box<dyn Command>>) -> Self {
        self.commands.extend(commands);
        self
    }

    /// Command to run when no arguments are given. Without it, the command
    /// list is shown.
    pub fn default_command(mut self, name: &'static str) -> Self {
        self.default_command = Some(name);
        self
    }

    /// Adds a hook that extends the initial container, for example with the
    /// database connection. Hooks run in order, only for commands whose
    /// `Command::bootstrap()` is `true`, so commands such as `migrate` need no
    /// other configuration. A hook receives the container built so far and the
    /// command name, and returns the container.
    pub fn bootstrap<F, Fut>(mut self, bootstrap: F) -> Self
    where
        F: Fn(Application, Container, &'static str) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::result::Result<Container, BoxError>> + Send + 'static,
    {
        self.bootstraps
            .push(Box::new(move |app, container, command| {
                Box::pin(bootstrap(app, container, command))
            }));
        self
    }

    /// `args` without the program name, for example `std::env::args().skip(1)`.
    pub async fn run<I, S>(self, args: I) -> CommandResult
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let Self {
            app,
            providers,
            modules,
            mut commands,
            default_command,
            bootstraps,
        } = self;
        #[cfg(feature = "logging")]
        app.init_logging()?;
        for module in providers.iter().chain(&modules) {
            commands.extend(module.commands());
        }
        #[cfg(feature = "scaffold")]
        commands.extend(crate::scaffold::commands());
        validate(&commands)?;

        let mut args: Vec<String> = args.into_iter().map(Into::into).collect();
        let name = match (args.is_empty(), default_command) {
            (false, _) => args.remove(0),
            (true, Some(name)) => name.to_owned(),
            (true, None) => "list".to_owned(),
        };
        if LIST.contains(&name.as_str()) {
            print!("{}", listing(&app, &commands));
            return Ok(());
        }
        let Some(command) = commands.iter().find(|command| command.name() == name) else {
            eprint!("{}", listing(&app, &commands));
            return Err(format!("unknown command `{name}`").into());
        };

        let mut container = Container::new();
        if command.bootstrap() {
            container.bind(app.clone());
            for bootstrap in &bootstraps {
                container = bootstrap(app.clone(), container, command.name()).await?;
            }
        }
        let Some(mode) = command.mode() else {
            return container
                .scoped(command.run(CommandContext::new(&app, &container, None, &args)))
                .await;
        };
        // Providers must register first: application providers can resolve their
        // services in `register`/`init`. The lifecycle owns the combined list.
        let mut lifecycle_modules = providers;
        lifecycle_modules.extend(modules);
        let lifecycle = match command.providers() {
            ProviderSelection::All => {
                Lifecycle::start(mode, app.configs().clone(), container, lifecycle_modules).await?
            }
            ProviderSelection::Only(roots) => {
                Lifecycle::start_selected(
                    mode,
                    app.configs().clone(),
                    container,
                    lifecycle_modules,
                    roots,
                )
                .await?
            }
        };
        let result = lifecycle
            .container()
            .scoped(command.run(CommandContext::new(
                &app,
                lifecycle.container(),
                Some(mode),
                &args,
            )))
            .await;
        lifecycle.shutdown();
        result
    }
}

fn validate(commands: &[Box<dyn Command>]) -> Result<()> {
    let mut seen = HashSet::new();
    for command in commands {
        let name = command.name();
        if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
            return Err(FrameworkError::Configuration(format!(
                "invalid command name `{name}`"
            )));
        }
        if LIST.contains(&name) {
            return Err(FrameworkError::Configuration(format!(
                "command name `{name}` is reserved"
            )));
        }
        if !seen.insert(name) {
            return Err(FrameworkError::Configuration(format!(
                "command `{name}` registered twice"
            )));
        }
    }
    Ok(())
}

fn listing(app: &Application, commands: &[Box<dyn Command>]) -> String {
    let mut entries: Vec<_> = commands
        .iter()
        .map(|command| (command.name(), command.description()))
        .chain([("list", "Show available commands")])
        .collect();
    entries.sort_by_key(|(name, _)| *name);
    let width = entries
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or(0);
    let mut output = format!(
        "Usage: {} <command> [arguments]\n\nAvailable commands:\n",
        app.name()
    );
    for (name, description) in entries {
        let _ = writeln!(output, "  {name:<width$}  {description}");
    }
    output
}
#[cfg(test)]
#[path = "../tests/unit/console.rs"]
mod tests;
