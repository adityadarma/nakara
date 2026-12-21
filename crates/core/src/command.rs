use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Application, Container, ExecutionMode, Result};

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type CommandResult = std::result::Result<(), BoxError>;
pub type CommandFuture<'a> = Pin<Box<dyn Future<Output = CommandResult> + Send + 'a>>;

/// Which application providers a command starts when `mode()` is `Some`.
/// `Only` names root providers; the lifecycle adds their transitive
/// `Provider::dependencies`. Every registered provider is still validated for
/// duplicate names, missing dependencies, and cycles before anything starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSelection {
    /// Every provider active in the command's execution mode.
    All,
    /// Only these roots and their transitive dependencies.
    Only(&'static [&'static str]),
}

/// Console command. Register it directly on the console kernel or
/// provide it from a provider through `Provider::commands()`.
pub trait Command: Send + Sync + 'static {
    /// Name typed by the user, for example `"migrate:status"`.
    fn name(&self) -> &'static str;

    fn description(&self) -> &'static str;

    /// `Some(mode)`: register and boot every provider in `mode` before `run`,
    /// then shut them down afterwards. `None`: run without the provider lifecycle,
    /// for commands that need no application services (migrations) or that
    /// run their own lifecycle (`serve`).
    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    /// Providers started for this command. Override with `Only(&["queue"])`
    /// when the command needs a small provider subgraph. Ignored when
    /// `mode()` is `None`.
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::All
    }

    /// Whether the console kernel builds the initial container before `run`:
    /// the `Application` plus whatever the kernel's bootstraps bind (such as
    /// the database connection). Defaults to `mode().is_some()`. `serve`
    /// returns `true` with `mode()` `None`, because `HttpKernel` runs the
    /// lifecycle itself on top of that container.
    fn bootstrap(&self) -> bool {
        self.mode().is_some()
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a>;
}

pub struct CommandContext<'a> {
    app: &'a Application,
    container: &'a Container,
    mode: Option<ExecutionMode>,
    args: &'a [String],
}

impl<'a> CommandContext<'a> {
    pub fn new(
        app: &'a Application,
        container: &'a Container,
        mode: Option<ExecutionMode>,
        args: &'a [String],
    ) -> Self {
        Self {
            app,
            container,
            mode,
            args,
        }
    }

    pub fn app(&self) -> &Application {
        self.app
    }

    /// Container after the lifecycle has started, or the bootstrapped
    /// container when `mode()` is `None`. Empty when the command does not bootstrap.
    pub fn container(&self) -> &Container {
        self.container
    }

    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        self.container.resolve()
    }

    pub fn mode(&self) -> Option<ExecutionMode> {
        self.mode
    }

    /// Arguments after the command name.
    pub fn args(&self) -> &[String] {
        self.args
    }

    pub fn no_args(&self, command: &str) -> CommandResult {
        match self.args.first() {
            None => Ok(()),
            Some(arg) => Err(format!("`{command}` does not accept arguments (got `{arg}`)").into()),
        }
    }
}
