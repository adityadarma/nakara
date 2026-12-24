use std::sync::Arc;

use nakara_core::{FrameworkError, Listener, Provider, RegisterContext, Result};

use crate::{
    ConnectionContext, JobEvent, JobHandler, Queue, QueueConfig, QueueFactory, QueueManager,
};

/// Job source owned by an application or package. Each package keeps jobs
/// in its own crate and contributes one source to `QueueProvider`.
pub trait JobSource: Send + Sync + 'static {
    fn jobs(&self) -> Vec<Arc<dyn JobHandler>>;
}

/// Binds a `QueueManager` built from the application's `QueueConfig`. Runs
/// in every mode, so HTTP handlers, commands, and jobs can dispatch. List
/// it in `providers/mod.rs`, after `RedisProvider` when a connection uses Redis.
///
/// ```ignore
/// QueueProvider::new().extend("sqs", |ctx| Ok(Arc::new(SqsQueue::new(..)) as Arc<dyn Queue>))
/// ```
#[derive(Default)]
pub struct QueueProvider {
    dependencies: &'static [&'static str],
    factories: Vec<(String, QueueFactory)>,
    sources: Vec<Arc<dyn JobSource>>,
    listeners: Vec<Listener<JobEvent>>,
}

impl QueueProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares application providers this configured module needs. Driver
    /// crates stay independent; the application names integrations such as
    /// `redis` or `database`, and command module selection follows them
    /// transitively.
    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub fn source(mut self, source: impl JobSource) -> Self {
        self.sources.push(Arc::new(source));
        self
    }

    /// Registers a listener for the `JobEvent`s of every worker: processing,
    /// processed, retrying, failed, and lease lost, with durations. It is
    /// called only when `QueueConfig::events` is `true`, in the worker task,
    /// so keep it short.
    pub fn listen(mut self, listener: impl Fn(&JobEvent) + Send + Sync + 'static) -> Self {
        self.listeners.push(Arc::new(listener));
        self
    }

    /// Registers the backend of kind `kind` (see `QueueManagerBuilder::extend`).
    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&ConnectionContext<'_>) -> std::result::Result<Arc<dyn Queue>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }
}

impl Provider for QueueProvider {
    fn name(&self) -> &'static str {
        "queue"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        let config = (*ctx.config::<QueueConfig>()?).clone();
        let mut builder = QueueManager::builder(config);
        for (kind, factory) in &self.factories {
            builder = builder.extend_arc(kind, factory.clone());
        }
        let manager = builder
            .build(ctx.container())
            .map_err(|error| FrameworkError::Configuration(format!("queue: {error}")))?;
        for listener in &self.listeners {
            manager.events().listen_arc(listener.clone());
        }
        ctx.bind(manager);
        Ok(())
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        if self.sources.is_empty() {
            return Vec::new();
        }
        let sources = self.sources.clone();
        crate::queue_commands(move || sources.iter().flat_map(|source| source.jobs()).collect())
    }
}
