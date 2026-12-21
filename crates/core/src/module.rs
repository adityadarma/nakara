use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::{Command, Config, Container, FrameworkError, Result};

pub type ProviderFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

/// Access available to providers during the async `init` phase. It grants the
/// same container access as `register`.
pub type InitContext<'a> = RegisterContext<'a>;

/// Kind of process running the provider lifecycle. Providers can read it from
/// their context, for example to skip bindings only HTTP needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    Http,
    Console,
    Worker,
    Scheduler,
}

/// Lifecycle contract shared by framework providers and application providers.
///
/// Order: `init` (all providers, awaited one at a time), `register` (all
/// providers), `boot` (all providers), the process runs, then `shutdown` in
/// reverse order. A provider is always processed after the providers listed in
/// its `dependencies()`. Once a provider's `init` succeeds, its `shutdown`
/// hook is guaranteed exactly once: after normal completion or when a later
/// init/register/boot step fails. Therefore `shutdown` must tolerate a
/// provider that initialized but did not register or boot.
pub trait Provider: Send + Sync + 'static {
    /// Unique provider name, used for dependencies, logs, and duplicate checks.
    fn name(&self) -> &'static str;

    /// Providers that must be registered and processed first.
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    /// Execution modes in which the provider takes part in the lifecycle.
    /// Defaults to every mode. In other modes the provider is skipped entirely
    /// (no `init`, `register`, `boot`, `shutdown`, or routes), so it neither
    /// needs its configuration nor provides its services there. A dependency
    /// on a skipped provider still counts as satisfied; the dependent provider
    /// must then not resolve that provider's services in those modes.
    fn modes(&self) -> &'static [ExecutionMode] {
        &[
            ExecutionMode::Http,
            ExecutionMode::Console,
            ExecutionMode::Worker,
            ExecutionMode::Scheduler,
        ]
    }

    /// Async setup, such as opening a database connection. Runs before any
    /// provider registers; values bound here can be resolved by dependent
    /// providers in their own `init` and in `register`. Once this returns
    /// successfully, `shutdown` is guaranteed exactly once, even if a later
    /// startup step fails.
    fn init<'a>(&'a self, _ctx: InitContext<'a>) -> ProviderFuture<'a> {
        Box::pin(async { Ok(()) })
    }

    /// Register the provider's services in the container.
    fn register(&self, _ctx: &mut RegisterContext<'_>) -> Result<()> {
        Ok(())
    }

    /// Called after every provider has finished `register`.
    fn boot(&self, _ctx: &ProviderContext<'_>) -> Result<()> {
        Ok(())
    }

    /// Called exactly once after a successful `init`, in reverse dependency
    /// order, when the process stops or any later startup step fails. It may
    /// run before this provider's `register` or `boot`; cleanup must therefore
    /// depend only on state established by `init` and be safe for partial
    /// startup.
    fn shutdown(&self, _ctx: &ProviderContext<'_>) {}

    /// Console commands provided by the provider. Collected without running the
    /// lifecycle, so the command list is available before a mode is chosen.
    fn commands(&self) -> Vec<Box<dyn Command>> {
        Vec::new()
    }
}

/// A boxed provider forwards the lifecycle contract to its inner provider. This
/// lets kernels store providers as plain providers without requiring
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

/// Access available to providers during the `register` phase.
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

/// Read-only access for providers during the `boot` and `shutdown` phases.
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

/// Providers that have been validated, ordered, registered, and booted.
///
/// `M` can be a subtrait of `Provider`, so adapters keep access
/// to its extra capabilities after the lifecycle has started.
pub struct Lifecycle<M: ?Sized + Provider = dyn Provider> {
    mode: ExecutionMode,
    config: Config,
    container: Container,
    providers: Vec<Box<M>>,
}

impl<M: ?Sized + Provider> Lifecycle<M> {
    /// Runs the lifecycle for the providers whose `modes()` include `mode`.
    /// `config` is the application's configuration (`Application::configs()`).
    pub async fn start(
        mode: ExecutionMode,
        config: Config,
        container: Container,
        providers: Vec<Box<M>>,
    ) -> Result<Self> {
        Self::start_with(mode, config, container, providers, None).await
    }

    /// Like `start`, but initializes only `roots` and their transitive
    /// dependencies. The complete registered graph is still validated
    /// before any provider initializes.
    pub async fn start_selected(
        mode: ExecutionMode,
        config: Config,
        container: Container,
        providers: Vec<Box<M>>,
        roots: &'static [&'static str],
    ) -> Result<Self> {
        Self::start_with(mode, config, container, providers, Some(roots)).await
    }

    async fn start_with(
        mode: ExecutionMode,
        config: Config,
        mut container: Container,
        providers: Vec<Box<M>>,
        roots: Option<&'static [&'static str]>,
    ) -> Result<Self> {
        let providers = order(providers, mode, roots)?;
        let mut initialized = 0;
        for provider in &providers {
            let result = provider
                .init(RegisterContext {
                    container: &mut container,
                    config: &config,
                    mode,
                })
                .await;
            if let Err(error) = result {
                shutdown_initialized(&providers[..initialized], mode, &config, &container);
                return Err(error);
            }
            initialized += 1;
            tracing::debug!(provider = provider.name(), ?mode, "provider initialized");
        }
        for provider in &providers {
            if let Err(error) = provider.register(&mut RegisterContext {
                container: &mut container,
                config: &config,
                mode,
            }) {
                shutdown_initialized(&providers[..initialized], mode, &config, &container);
                return Err(error);
            }
        }
        let ctx = ProviderContext {
            container: &container,
            config: &config,
            mode,
        };
        for provider in &providers {
            if let Err(error) = provider.boot(&ctx) {
                shutdown_initialized(&providers[..initialized], mode, &config, &container);
                return Err(error);
            }
            tracing::debug!(provider = provider.name(), ?mode, "provider booted");
        }
        Ok(Self {
            mode,
            config,
            container,
            providers,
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

    /// Active providers in dependency order (the register and boot order).
    pub fn providers(&self) -> &[Box<M>] {
        &self.providers
    }

    pub fn shutdown(self) {
        shutdown_initialized(&self.providers, self.mode, &self.config, &self.container);
    }
}

fn shutdown_initialized<M: ?Sized + Provider>(
    providers: &[Box<M>],
    mode: ExecutionMode,
    config: &Config,
    container: &Container,
) {
    let ctx = ProviderContext {
        container,
        config,
        mode,
    };
    for provider in providers.iter().rev() {
        provider.shutdown(&ctx);
    }
}

/// Validate and order every registered provider so dependencies are processed
/// first, then keep those active in `mode`. Validation covers all providers, so
/// a missing dependency or cycle fails in every mode. Providers that do not
/// depend on each other keep their registration order.
fn order<M: ?Sized + Provider>(
    providers: Vec<Box<M>>,
    mode: ExecutionMode,
    roots: Option<&[&str]>,
) -> Result<Vec<Box<M>>> {
    let mut index = HashMap::new();
    for (position, provider) in providers.iter().enumerate() {
        if index.insert(provider.name(), position).is_some() {
            return Err(FrameworkError::Configuration(format!(
                "provider `{}` registered twice",
                provider.name()
            )));
        }
    }
    for provider in &providers {
        for dependency in provider.dependencies() {
            if !index.contains_key(dependency) {
                return Err(FrameworkError::Configuration(format!(
                    "provider `{}` requires provider `{dependency}`",
                    provider.name()
                )));
            }
        }
    }

    let selected = if let Some(roots) = roots {
        let mut selected = vec![false; providers.len()];
        fn select<M: ?Sized + Provider>(
            position: usize,
            providers: &[Box<M>],
            index: &HashMap<&'static str, usize>,
            selected: &mut [bool],
        ) {
            if selected[position] {
                return;
            }
            selected[position] = true;
            for dependency in providers[position].dependencies() {
                select(index[dependency], providers, index, selected);
            }
        }
        for root in roots {
            let position = index.get(root).copied().ok_or_else(|| {
                FrameworkError::Configuration(format!(
                    "selected provider `{root}` is not registered"
                ))
            })?;
            select(position, &providers, &index, &mut selected);
        }
        Some(selected)
    } else {
        None
    };

    let mut placed = vec![false; providers.len()];
    let mut sequence = Vec::with_capacity(providers.len());
    while sequence.len() < providers.len() {
        let ready = (0..providers.len()).find(|&position| {
            !placed[position]
                && providers[position]
                    .dependencies()
                    .iter()
                    .all(|dependency| placed[index[dependency]])
        });
        let Some(position) = ready else {
            return Err(cycle(&providers, &index, &placed));
        };
        placed[position] = true;
        sequence.push(position);
    }

    let mut slots: Vec<Option<Box<M>>> = providers.into_iter().map(Some).collect();
    Ok(sequence
        .into_iter()
        .map(|position| slots[position].take().expect("provider placed once"))
        .filter(|provider| {
            selected
                .as_ref()
                .is_none_or(|selected| selected[index[provider.name()]])
        })
        .filter(|provider| {
            let active = provider.modes().contains(&mode);
            if !active {
                tracing::debug!(
                    provider = provider.name(),
                    ?mode,
                    "provider not active in this mode"
                );
            }
            active
        })
        .collect())
}

fn cycle<M: ?Sized + Provider>(
    providers: &[Box<M>],
    index: &HashMap<&'static str, usize>,
    placed: &[bool],
) -> FrameworkError {
    // Every unplaced provider has an unplaced dependency, so following them
    // must eventually revisit a provider on the path.
    let mut path = Vec::new();
    let mut current = placed
        .iter()
        .position(|placed| !placed)
        .expect("cycle has an unplaced provider");
    while !path.contains(&current) {
        path.push(current);
        current = providers[current]
            .dependencies()
            .iter()
            .map(|dependency| index[dependency])
            .find(|&position| !placed[position])
            .expect("unplaced provider has an unplaced dependency");
    }
    let start = path
        .iter()
        .position(|&position| position == current)
        .unwrap();
    let names: Vec<_> = path[start..]
        .iter()
        .chain(std::iter::once(&current))
        .map(|&position| providers[position].name())
        .collect();
    FrameworkError::Configuration(format!(
        "circular provider dependency: {}",
        names.join(" -> ")
    ))
}
#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
