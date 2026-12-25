use std::{future::Future, sync::Arc};

use nakara_core::{Container, Provider, ProviderContext, RegisterContext, Result};

use crate::Emitter;

type Registrar = Box<dyn Fn(&Emitter, &Container) -> Result<()> + Send + Sync>;

/// Binds an `Emitter` in every execution mode, so services, jobs, tasks, and
/// commands can resolve it. List it once in `providers/mod.rs`; a second one
/// fails startup because both are named `events`.
///
/// Listeners come from `on`, which needs nothing but the listener, and from
/// `listeners`, which runs at `boot` with the container, so it can resolve the
/// services a listener needs. Events emitted before `boot` are not heard by
/// the listeners of `listeners`.
///
/// ```ignore
/// EventProvider::new().listeners(crate::listeners::register)
/// ```
#[derive(Default)]
pub struct EventProvider {
    dependencies: &'static [&'static str],
    emitter: Emitter,
    registrars: Vec<Registrar>,
}

impl EventProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares providers that must start first. `nakara add` writes this
    /// when the application has providers the events package waits for.
    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    /// Calls `registrar` once at `boot`, after every provider has registered
    /// its services, with this provider's `Emitter` and the container. An
    /// error stops startup. `make:listener` adds its entries to the
    /// `register` function of `src/listeners/mod.rs`, which this takes.
    pub fn listeners<F>(mut self, registrar: F) -> Self
    where
        F: Fn(&Emitter, &Container) -> Result<()> + Send + Sync + 'static,
    {
        self.registrars.push(Box::new(registrar));
        self
    }

    /// See `Emitter::on`.
    pub fn on<E, F, Fut>(self, listener: F) -> Self
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.emitter.on(listener);
        self
    }

    /// See `Emitter::once`.
    pub fn once<E, F, Fut>(self, listener: F) -> Self
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.emitter.once(listener);
        self
    }

    pub fn emitter(&self) -> &Emitter {
        &self.emitter
    }
}

impl Provider for EventProvider {
    fn name(&self) -> &'static str {
        "events"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        ctx.bind(self.emitter.clone());
        Ok(())
    }

    fn boot(&self, ctx: &ProviderContext<'_>) -> Result<()> {
        for registrar in &self.registrars {
            registrar(&self.emitter, ctx.container())?;
        }
        Ok(())
    }

    #[cfg(feature = "scaffold")]
    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        crate::scaffold::commands()
    }
}

#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
