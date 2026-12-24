use std::{collections::HashMap, sync::Arc};

use nakara_core::{
    ApplicationConfig, Configuration, ExecutionMode, FrameworkError, Listener, Provider,
    RegisterContext, Result,
};

use crate::{
    MemoryScheduleStore, Schedule, ScheduleConfig, ScheduleEvent, ScheduleManager, ScheduleSource,
    ScheduleStore, ScheduleStoreConfig, ScheduleStoreContext, StoreFactory,
    commands::schedule_commands,
};

/// Scheduler provider. Active only in `ExecutionMode::Scheduler`; its
/// commands still appear in the console command list before the lifecycle
/// starts.
#[derive(Default)]
pub struct ScheduleProvider {
    dependencies: &'static [&'static str],
    sources: Vec<Arc<dyn ScheduleSource>>,
    factories: Vec<(String, StoreFactory)>,
    listeners: Vec<Listener<ScheduleEvent>>,
}

impl ScheduleProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn depends_on(mut self, dependencies: &'static [&'static str]) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub fn source(mut self, source: impl ScheduleSource) -> Self {
        self.sources.push(Arc::new(source));
        self
    }

    /// Registers a listener for the `ScheduleEvent`s of every task:
    /// starting, finished, failed (with timing and delay), and skipped. It
    /// is called only when `ScheduleConfig::events` is `true`, in the
    /// scheduler task that ran the occurrence, so keep it short.
    pub fn listen(mut self, listener: impl Fn(&ScheduleEvent) + Send + Sync + 'static) -> Self {
        self.listeners.push(Arc::new(listener));
        self
    }

    pub fn extend<F>(mut self, kind: &str, factory: F) -> Self
    where
        F: Fn(&ScheduleStoreContext<'_>) -> std::result::Result<Arc<dyn ScheduleStore>, String>
            + Send
            + Sync
            + 'static,
    {
        self.factories.push((kind.to_owned(), Arc::new(factory)));
        self
    }

    fn definitions(&self) -> Vec<Schedule> {
        self.sources
            .iter()
            .flat_map(|source| source.schedules())
            .collect()
    }
}

impl Provider for ScheduleProvider {
    fn name(&self) -> &'static str {
        "schedule"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn modes(&self) -> &'static [ExecutionMode] {
        &[ExecutionMode::Scheduler]
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        let application = ctx.config::<ApplicationConfig>()?;
        let timezone = application
            .timezone_value()
            .map_err(|error| FrameworkError::Configuration(format!("schedule: {error}")))?;
        let config = (*ctx.config::<ScheduleConfig>()?).clone();
        config
            .validate()
            .map_err(|error| FrameworkError::Configuration(format!("schedule: {error}")))?;
        let mut factories = HashMap::new();
        for (kind, factory) in &self.factories {
            if crate::config::built_in_kind(kind) {
                return Err(FrameworkError::Configuration(format!(
                    "schedule: store kind `{kind}` is built in"
                )));
            }
            if factories.insert(kind.as_str(), factory).is_some() {
                return Err(FrameworkError::Configuration(format!(
                    "schedule: store kind `{kind}` registered twice"
                )));
            }
        }
        let name = config
            .store_name()
            .map_err(|error| FrameworkError::Configuration(format!("schedule: {error}")))?;
        let store_config = &config.stores[name];
        let store: Arc<dyn ScheduleStore> = match store_config {
            ScheduleStoreConfig::Memory => Arc::new(MemoryScheduleStore::new()),
            #[cfg(feature = "redis")]
            ScheduleStoreConfig::Redis(_) => crate::RedisScheduleStore::factory(
                &ScheduleStoreContext::new(name, store_config, ctx.container()),
            )
            .map_err(|error| FrameworkError::Configuration(format!("schedule: {error}")))?,
            ScheduleStoreConfig::Custom(kind) => {
                let factory = factories.get(kind.as_str()).ok_or_else(|| {
                    FrameworkError::Configuration(format!(
                        "schedule: store `{name}`: no store registered for kind `{kind}`; register one with ScheduleProvider::extend"
                    ))
                })?;
                factory(&ScheduleStoreContext::new(
                    name,
                    store_config,
                    ctx.container(),
                ))
                .map_err(|error| {
                    FrameworkError::Configuration(format!("schedule: store `{name}`: {error}"))
                })?
            }
        };
        let manager = ScheduleManager::from_parts(
            self.definitions(),
            timezone,
            &config,
            store,
            ctx.container().clone(),
        )
        .map_err(|error| FrameworkError::Configuration(format!("schedule: {error}")))?;
        for listener in &self.listeners {
            manager.events().listen_arc(listener.clone());
        }
        ctx.bind(manager);
        Ok(())
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        if self.sources.is_empty() {
            Vec::new()
        } else {
            schedule_commands()
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/module.rs"]
mod tests;
