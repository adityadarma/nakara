use std::{collections::HashMap, sync::Arc};

use nakara_core::{Application, Configuration, Container, EventBus, NamedResourceError};
use serde::Serialize;

use crate::config::WorkerSettings;
use crate::{JobEvent, MemoryQueue, Queue, QueueConfig, QueueConnectionConfig, Worker, dispatch};

/// Builds the backend of a kind this crate does not provide.
pub type QueueFactory =
    Arc<dyn Fn(&ConnectionContext<'_>) -> Result<Arc<dyn Queue>, String> + Send + Sync>;

/// What a driver factory receives: the connection and the container, for
/// example to resolve a Redis client.
pub struct ConnectionContext<'a> {
    name: &'a str,
    config: &'a QueueConnectionConfig,
    container: &'a Container,
}

impl<'a> ConnectionContext<'a> {
    /// Connection name, a key of `QueueConfig::connections`.
    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn config(&self) -> &'a QueueConnectionConfig {
        self.config
    }

    pub fn container(&self) -> &'a Container {
        self.container
    }

    /// Typed application config for a custom driver. Config loaders own all
    /// environment parsing; factories only construct services.
    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        let app = self
            .container
            .get::<Application>()
            .ok_or("Application is not bound; build custom drivers inside a provider lifecycle")?;
        app.config::<T>().map_err(|error| error.to_string())
    }
}

/// Every configured queue connection. Built by
/// `QueueManager::builder(..).build(container)`; `QueueProvider` binds it.
pub struct QueueManager {
    default: String,
    connections: HashMap<String, Arc<dyn Queue>>,
    /// Connection name to its kind.
    kinds: HashMap<String, String>,
    settings: WorkerSettings,
    events: EventBus<JobEvent>,
}

impl QueueManager {
    /// The `sync` and `database` kinds are built in, and `redis` with the `redis` feature;
    /// register others with `QueueManagerBuilder::extend`.
    pub fn builder(config: QueueConfig) -> QueueManagerBuilder {
        let builder = QueueManagerBuilder {
            config,
            factories: HashMap::new(),
            errors: Vec::new(),
        };
        let builder = builder.extend("database", crate::DatabaseQueue::factory);
        #[cfg(feature = "redis")]
        let builder = builder.extend("redis", crate::RedisQueue::factory);
        builder
    }

    pub fn default_name(&self) -> &str {
        &self.default
    }

    /// The default connection.
    pub fn default_connection(&self) -> Arc<dyn Queue> {
        self.connections[&self.default].clone()
    }

    /// Optional low-level lookup of connection `name`.
    pub fn get(&self, name: &str) -> Option<Arc<dyn Queue>> {
        self.connections.get(name).cloned()
    }

    /// Connection `name`, or a typed unknown-name error.
    pub fn connection(
        &self,
        name: &str,
    ) -> std::result::Result<Arc<dyn Queue>, NamedResourceError> {
        self.get(name)
            .ok_or_else(|| NamedResourceError::not_defined("queue connection", name))
    }

    /// Pushes job `name` to the default connection and returns its id.
    pub async fn dispatch<T: Serialize>(
        &self,
        name: &str,
        payload: &T,
        max_attempts: u32,
    ) -> anyhow::Result<String> {
        dispatch(
            self.default_connection().as_ref(),
            name,
            payload,
            max_attempts,
        )
        .await
    }

    /// Counts jobs on connection `name` (default when `None`).
    pub async fn stats(&self, name: Option<&str>) -> anyhow::Result<crate::QueueStats> {
        let name = name.unwrap_or(&self.default);
        self.connection(name)?.stats().await
    }

    /// A worker on connection `name` (default when `None`) with the
    /// configured timeout and poll interval.
    pub fn worker(&self, name: Option<&str>) -> std::result::Result<Worker, NamedResourceError> {
        let name = name.unwrap_or(&self.default);
        Ok(Worker::new(
            self.connection(name)?,
            self.settings.job_timeout,
            self.settings.poll_interval,
        )
        .with_connection_name(name)
        .with_events(self.events.clone()))
    }

    /// Listeners of the `JobEvent`s of every worker this manager builds.
    /// Delivery is on only when `QueueConfig::events` is `true`.
    pub fn events(&self) -> &EventBus<JobEvent> {
        &self.events
    }

    /// Names of every configured connection, sorted.
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.connections.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// The kind of connection `name`: `sync`, `redis`, or a custom kind.
    pub fn kind(&self, name: &str) -> Option<&str> {
        self.kinds.get(name).map(String::as_str)
    }
}

/// Collects driver factories, then builds the manager.
pub struct QueueManagerBuilder {
    config: QueueConfig,
    factories: HashMap<String, QueueFactory>,
    errors: Vec<String>,
}

impl QueueManagerBuilder {
    /// Registers the backend of kind `kind`: the kind of a
    /// `QueueConnectionConfig::Custom` connection, or `redis` when the
    /// `redis` feature is off. Registering a kind twice, or `sync`, fails
    /// in `build`.
    pub fn extend<F>(self, kind: &str, factory: F) -> Self
    where
        F: Fn(&ConnectionContext<'_>) -> Result<Arc<dyn Queue>, String> + Send + Sync + 'static,
    {
        self.extend_arc(kind, Arc::new(factory))
    }

    pub(crate) fn extend_arc(mut self, kind: &str, factory: QueueFactory) -> Self {
        if kind == "sync" {
            self.errors
                .push("queue driver kind `sync` is built in".into());
        } else if self.factories.insert(kind.to_owned(), factory).is_some() {
            self.errors
                .push(format!("queue driver kind `{kind}` registered twice"));
        }
        self
    }

    /// Validates the config and builds every connection. Building does not
    /// connect: a Redis queue connects on first use.
    pub fn build(self, container: &Container) -> Result<QueueManager, String> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(error);
        }
        self.config.validate()?;
        let mut connections = HashMap::new();
        let mut kinds = HashMap::new();
        for (name, config) in &self.config.connections {
            kinds.insert(name.clone(), config.kind().to_owned());
            let queue: Arc<dyn Queue> = match config {
                QueueConnectionConfig::Memory => Arc::new(MemoryQueue::new()),
                QueueConnectionConfig::Redis(_)
                | QueueConnectionConfig::Database(_)
                | QueueConnectionConfig::Custom(_) => {
                    let kind = config.kind();
                    let factory = self.factories.get(kind).ok_or_else(|| {
                        format!(
                            "connection `{name}`: no driver registered for kind `{kind}`; register one with QueueProvider::extend"
                        )
                    })?;
                    let ctx = ConnectionContext {
                        name,
                        config,
                        container,
                    };
                    factory(&ctx).map_err(|error| format!("connection `{name}`: {error}"))?
                }
            };
            connections.insert(name.clone(), queue);
        }
        let events = EventBus::new();
        events.set_enabled(self.config.events_enabled()?);
        Ok(QueueManager {
            default: self.config.default_name()?.to_owned(),
            connections,
            kinds,
            settings: self.config.worker_settings()?,
            events,
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
