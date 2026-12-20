use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Command, Config, Container, FrameworkError, Result};

pub type ProviderFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

/// Access available to modules during the async `init` phase. It grants the
/// same container access as `register`.
pub type InitContext<'a> = RegisterContext<'a>;

/// Kind of process running the module lifecycle. Modules can read it from
/// their context, for example to skip bindings only HTTP needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    Http,
    Console,
    Worker,
    Scheduler,
}

/// Lifecycle contract shared by framework modules and application modules.
///
/// Order: `init` (all modules, awaited one at a time), `register` (all
/// modules), `boot` (all modules), the process runs, then `shutdown` in
/// reverse order. A module is always processed after the modules listed in
/// its `dependencies()`. Once a module's `init` succeeds, its `shutdown`
/// hook is guaranteed exactly once: after normal completion or when a later
/// init/register/boot step fails. Therefore `shutdown` must tolerate a
/// module that initialized but did not register or boot.
pub trait Provider: Send + Sync + 'static {
    /// Unique module name, used for dependencies, logs, and duplicate checks.
    fn name(&self) -> &'static str;

    /// Modules that must be registered and processed first.
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    /// Execution modes in which the module takes part in the lifecycle.
    /// Defaults to every mode. In other modes the module is skipped entirely
    /// (no `init`, `register`, `boot`, `shutdown`, or routes), so it neither
    /// needs its configuration nor provides its services there. A dependency
    /// on a skipped module still counts as satisfied; the dependent module
    /// must then not resolve that module's services in those modes.
    fn modes(&self) -> &'static [ExecutionMode] {
        &[
            ExecutionMode::Http,
            ExecutionMode::Console,
            ExecutionMode::Worker,
            ExecutionMode::Scheduler,
        ]
    }

    /// Async setup, such as opening a database connection. Runs before any
    /// module registers; values bound here can be resolved by dependent
    /// modules in their own `init` and in `register`. Once this returns
    /// successfully, `shutdown` is guaranteed exactly once, even if a later
    /// startup step fails.
    fn init<'a>(&'a self, _ctx: InitContext<'a>) -> ProviderFuture<'a> {
        Box::pin(async { Ok(()) })
    }

    /// Register the module's services in the container.
    fn register(&self, _ctx: &mut RegisterContext<'_>) -> Result<()> {
        Ok(())
    }

    /// Called after every module has finished `register`.
    fn boot(&self, _ctx: &ProviderContext<'_>) -> Result<()> {
        Ok(())
    }

    /// Called exactly once after a successful `init`, in reverse dependency
    /// order, when the process stops or any later startup step fails. It may
    /// run before this module's `register` or `boot`; cleanup must therefore
    /// depend only on state established by `init` and be safe for partial
    /// startup.
    fn shutdown(&self, _ctx: &ProviderContext<'_>) {}

    /// Console commands provided by the module. Collected without running the
    /// lifecycle, so the command list is available before a mode is chosen.
    fn commands(&self) -> Vec<Box<dyn Command>> {
        Vec::new()
    }
}

/// A boxed module forwards the lifecycle contract to its inner module. This
/// lets kernels store modules as plain providers without requiring
/// application-level adapters.
impl<M: ?Sized + Provider> Provider for Box<M> {
    fn name(&self) -> &'static str {
        (**self).name()
    }
    fn dependencies(&self) -> &'static [&'static str] {
        (**self).dependencies()
    }
    fn modes(&self) -> &'static [ExecutionMode] {
        (**self).modes()
    }
    fn init<'a>(&'a self, ctx: InitContext<'a>) -> ProviderFuture<'a> {
        (**self).init(ctx)
    }
    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        (**self).register(ctx)
    }
    fn boot(&self, ctx: &ProviderContext<'_>) -> Result<()> {
        (**self).boot(ctx)
    }
    fn shutdown(&self, ctx: &ProviderContext<'_>) {
        (**self).shutdown(ctx)
    }
    fn commands(&self) -> Vec<Box<dyn Command>> {
        (**self).commands()
    }
}

/// Access available to modules during the `register` phase.
pub struct RegisterContext<'a> {
    container: &'a mut Container,
    config: &'a Config,
    mode: ExecutionMode,
}

impl RegisterContext<'_> {
    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    /// Configuration registered by the application, loaded on first use.
    pub fn config<T: crate::Configuration>(&self) -> Result<Arc<T>> {
        self.config.get()
    }

    pub fn bind<T: Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.container.bind(value);
        self
    }

    pub fn bind_arc<T: Send + Sync + 'static>(&mut self, value: Arc<T>) -> &mut Self {
        self.container.bind_arc(value);
        self
    }

    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        self.container.resolve()
    }

    /// Binds `value` under `name` (see `Container::bind_named`).
    pub fn bind_named<T: Send + Sync + 'static>(
        &mut self,
        name: impl Into<String>,
        value: T,
    ) -> &mut Self {
        self.container.bind_named(name, value);
        self
    }

    /// Copies every binding of `other`, named ones included; `other` wins.
    pub fn extend(&mut self, other: &Container) -> &mut Self {
        self.container.extend(other);
        self
    }

    /// The instance of `T` bound under `name` (see `Container::bind_named`).
    pub fn resolve_named<T: Send + Sync + 'static>(
        &self,
        name: &str,
    ) -> std::result::Result<Arc<T>, crate::NamedResourceError> {
        self.container.resolve_named(name)
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.container.get()
    }

    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.container.contains::<T>()
    }

    pub fn container(&self) -> &Container {
        self.container
    }
}

/// Read-only access for modules during the `boot` and `shutdown` phases.
pub struct ProviderContext<'a> {
    container: &'a Container,
    config: &'a Config,
    mode: ExecutionMode,
}

impl ProviderContext<'_> {
    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    /// Configuration registered by the application, loaded on first use.
    pub fn config<T: crate::Configuration>(&self) -> Result<Arc<T>> {
        self.config.get()
    }

    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        self.container.resolve()
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.container.get()
    }

    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.container.contains::<T>()
    }

    pub fn container(&self) -> &Container {
        self.container
    }
}

/// Modules that have been validated, ordered, registered, and booted.
///
/// `M` can be a subtrait of `Provider`, so adapters keep access
/// to its extra capabilities after the lifecycle has started.
pub struct Lifecycle<M: ?Sized + Provider = dyn Provider> {
    mode: ExecutionMode,
    config: Config,
    container: Container,
    modules: Vec<Box<M>>,
}

impl<M: ?Sized + Provider> Lifecycle<M> {
    /// Runs the lifecycle for the modules whose `modes()` include `mode`.
    /// `config` is the application's configuration (`Application::configs()`).
    pub async fn start(
        mode: ExecutionMode,
        config: Config,
        container: Container,
        modules: Vec<Box<M>>,
    ) -> Result<Self> {
        Self::start_with(mode, config, container, modules, None).await
    }

    /// Like `start`, but initializes only `roots` and their transitive
    /// dependencies. The complete registered graph is still validated
    /// before any module initializes.
    pub async fn start_selected(
        mode: ExecutionMode,
        config: Config,
        container: Container,
        modules: Vec<Box<M>>,
        roots: &'static [&'static str],
    ) -> Result<Self> {
        Self::start_with(mode, config, container, modules, Some(roots)).await
    }

    async fn start_with(
        mode: ExecutionMode,
        config: Config,
        mut container: Container,
        modules: Vec<Box<M>>,
        roots: Option<&'static [&'static str]>,
    ) -> Result<Self> {
        let modules = order(modules, mode, roots)?;
        let mut initialized = 0;
        for module in &modules {
            let result = module
                .init(RegisterContext {
                    container: &mut container,
                    config: &config,
                    mode,
                })
                .await;
            if let Err(error) = result {
                shutdown_initialized(&modules[..initialized], mode, &config, &container);
                return Err(error);
            }
            initialized += 1;
            tracing::debug!(module = module.name(), ?mode, "module initialized");
        }
        for module in &modules {
            if let Err(error) = module.register(&mut RegisterContext {
                container: &mut container,
                config: &config,
                mode,
            }) {
                shutdown_initialized(&modules[..initialized], mode, &config, &container);
                return Err(error);
            }
        }
        let ctx = ProviderContext {
            container: &container,
            config: &config,
            mode,
        };
        for module in &modules {
            if let Err(error) = module.boot(&ctx) {
                shutdown_initialized(&modules[..initialized], mode, &config, &container);
                return Err(error);
            }
            tracing::debug!(module = module.name(), ?mode, "module booted");
        }
        Ok(Self {
            mode,
            config,
            container,
            modules,
        })
    }

    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    pub fn container(&self) -> &Container {
        &self.container
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Active modules in dependency order (the register and boot order).
    pub fn modules(&self) -> &[Box<M>] {
        &self.modules
    }

    pub fn shutdown(self) {
        shutdown_initialized(&self.modules, self.mode, &self.config, &self.container);
    }
}

fn shutdown_initialized<M: ?Sized + Provider>(
    modules: &[Box<M>],
    mode: ExecutionMode,
    config: &Config,
    container: &Container,
) {
    let ctx = ProviderContext {
        container,
        config,
        mode,
    };
    for module in modules.iter().rev() {
        module.shutdown(&ctx);
    }
}

/// Validate and order every registered module so dependencies are processed
/// first, then keep those active in `mode`. Validation covers all modules, so
/// a missing dependency or cycle fails in every mode. Modules that do not
/// depend on each other keep their registration order.
fn order<M: ?Sized + Provider>(
    modules: Vec<Box<M>>,
    mode: ExecutionMode,
    roots: Option<&[&str]>,
) -> Result<Vec<Box<M>>> {
    let mut index = HashMap::new();
    for (position, module) in modules.iter().enumerate() {
        if index.insert(module.name(), position).is_some() {
            return Err(FrameworkError::Configuration(format!(
                "module `{}` registered twice",
                module.name()
            )));
        }
    }
    for module in &modules {
        for dependency in module.dependencies() {
            if !index.contains_key(dependency) {
                return Err(FrameworkError::Configuration(format!(
                    "module `{}` requires module `{dependency}`",
                    module.name()
                )));
            }
        }
    }

    let selected = if let Some(roots) = roots {
        let mut selected = vec![false; modules.len()];
        fn select<M: ?Sized + Provider>(
            position: usize,
            modules: &[Box<M>],
            index: &HashMap<&'static str, usize>,
            selected: &mut [bool],
        ) {
            if selected[position] {
                return;
            }
            selected[position] = true;
            for dependency in modules[position].dependencies() {
                select(index[dependency], modules, index, selected);
            }
        }
        for root in roots {
            let position = index.get(root).copied().ok_or_else(|| {
                FrameworkError::Configuration(format!("selected module `{root}` is not registered"))
            })?;
            select(position, &modules, &index, &mut selected);
        }
        Some(selected)
    } else {
        None
    };

    let mut placed = vec![false; modules.len()];
    let mut sequence = Vec::with_capacity(modules.len());
    while sequence.len() < modules.len() {
        let ready = (0..modules.len()).find(|&position| {
            !placed[position]
                && modules[position]
                    .dependencies()
                    .iter()
                    .all(|dependency| placed[index[dependency]])
        });
        let Some(position) = ready else {
            return Err(cycle(&modules, &index, &placed));
        };
        placed[position] = true;
        sequence.push(position);
    }

    let mut slots: Vec<Option<Box<M>>> = modules.into_iter().map(Some).collect();
    Ok(sequence
        .into_iter()
        .map(|position| slots[position].take().expect("module placed once"))
        .filter(|module| {
            selected
                .as_ref()
                .is_none_or(|selected| selected[index[module.name()]])
        })
        .filter(|module| {
            let active = module.modes().contains(&mode);
            if !active {
                tracing::debug!(
                    module = module.name(),
                    ?mode,
                    "module not active in this mode"
                );
            }
            active
        })
        .collect())
}

fn cycle<M: ?Sized + Provider>(
    modules: &[Box<M>],
    index: &HashMap<&'static str, usize>,
    placed: &[bool],
) -> FrameworkError {
    // Every unplaced module has an unplaced dependency, so following them
    // must eventually revisit a module on the path.
    let mut path = Vec::new();
    let mut current = placed
        .iter()
        .position(|placed| !placed)
        .expect("cycle has an unplaced module");
    while !path.contains(&current) {
        path.push(current);
        current = modules[current]
            .dependencies()
            .iter()
            .map(|dependency| index[dependency])
            .find(|&position| !placed[position])
            .expect("unplaced module has an unplaced dependency");
    }
    let start = path
        .iter()
        .position(|&position| position == current)
        .unwrap();
    let names: Vec<_> = path[start..]
        .iter()
        .chain(std::iter::once(&current))
        .map(|&position| modules[position].name())
        .collect();
    FrameworkError::Configuration(format!(
        "circular module dependency: {}",
        names.join(" -> ")
    ))
}
#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
