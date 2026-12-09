use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt::{Debug, Formatter};
use std::sync::{Arc, OnceLock};

use crate::{BoxError, FrameworkError, Result};

type Value = Arc<dyn Any + Send + Sync>;

/// A configuration value the application registers with
/// `ApplicationBuilder::config`.
///
/// The framework calls `validate` every time a loader produces a value, so a
/// loader only reads and parses settings. Error messages must not contain
/// secret values.
pub trait Configuration: Send + Sync + Sized + 'static {
    fn validate(&self) -> std::result::Result<(), String> {
        Ok(())
    }

    /// Value used when the application registers no loader for this type.
    /// A registered loader always replaces it. `None` makes the config required.
    fn fallback() -> Option<Self> {
        None
    }
}
type Factory = Box<dyn Fn() -> std::result::Result<Value, BoxError> + Send + Sync>;

struct Entry {
    name: &'static str,
    factory: Factory,
    value: OnceLock<Value>,
}

/// Configuration supplied by the application, one value per type.
///
/// The application registers a loader per type through
/// `ApplicationBuilder::config`; framework crates read the value with
/// `get::<T>()`. A loader runs on the first `get` and its value is reused
/// afterwards, so a process only needs the settings it actually reads (for
/// example, `queue:work` never loads `AuthConfig` unless a module asks for
/// it). A failed load is not cached.
#[derive(Clone, Default)]
pub struct Config {
    entries: Arc<HashMap<TypeId, Entry>>,
}

impl Config {
    pub fn get<T: Configuration>(&self) -> Result<Arc<T>> {
        let Some(entry) = self.entries.get(&TypeId::of::<T>()) else {
            let value = T::fallback().ok_or_else(|| {
                FrameworkError::Configuration(format!(
                    "config `{}` is not registered; add `.config(..)` for it in the application",
                    type_name::<T>()
                ))
            })?;
            value.validate().map_err(|error| {
                FrameworkError::Configuration(format!("{}: {error}", type_name::<T>()))
            })?;
            return Ok(Arc::new(value));
        };
        let value = match entry.value.get() {
            Some(value) => value.clone(),
            None => {
                let value = (entry.factory)().map_err(|error| {
                    FrameworkError::Configuration(format!("{}: {error}", entry.name))
                })?;
                // Another caller may have loaded it first; keep the stored value.
                entry.value.get_or_init(|| value).clone()
            }
        };
        Ok(value
            .downcast::<T>()
            .expect("config stored under its own type"))
    }

    /// Whether the application registered a loader; fallbacks are not counted.
    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.entries.contains_key(&TypeId::of::<T>())
    }
}

impl Debug for Config {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let mut names: Vec<_> = self.entries.values().map(|entry| entry.name).collect();
        names.sort_unstable();
        f.debug_struct("Config")
            .field("registered", &names)
            .finish()
    }
}

/// Collects loaders before the application is built.
#[derive(Default)]
pub(crate) struct ConfigBuilder {
    entries: HashMap<TypeId, Entry>,
    duplicates: Vec<&'static str>,
}

impl ConfigBuilder {
    pub(crate) fn register<T, E, F>(&mut self, loader: F)
    where
        T: Configuration,
        E: Into<BoxError>,
        F: Fn() -> std::result::Result<T, E> + Send + Sync + 'static,
    {
        let entry = Entry {
            name: type_name::<T>(),
            factory: Box::new(move || {
                let value = loader().map_err(Into::into)?;
                value.validate()?;
                Ok(Arc::new(value) as Value)
            }),
            value: OnceLock::new(),
        };
        if self.entries.insert(TypeId::of::<T>(), entry).is_some() {
            self.duplicates.push(type_name::<T>());
        }
    }

    pub(crate) fn build(self) -> Result<Config> {
        if let Some(name) = self.duplicates.first() {
            return Err(FrameworkError::Configuration(format!(
                "config `{name}` registered twice"
            )));
        }
        Ok(Config {
            entries: Arc::new(self.entries),
        })
    }
}

impl Debug for ConfigBuilder {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigBuilder")
            .field("registered", &self.entries.len())
            .finish()
    }
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
