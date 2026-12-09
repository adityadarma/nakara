use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt::{Debug, Formatter};
use std::sync::Arc;

use crate::{FrameworkError, NamedResourceError, Result};

type Services = HashMap<TypeId, Arc<dyn Any + Send + Sync>>;
type Named = HashMap<(TypeId, String), Arc<dyn Any + Send + Sync>>;

/// Simple service container: one instance per type, shared through `Arc`,
/// plus any number of named instances per type (for example one
/// `Database` service per configured connection). Named instances let a
/// crate ask for "the `reporting` connection" without depending on the
/// crate that created it.
#[derive(Clone, Default)]
pub struct Container {
    services: Arc<Services>,
    named: Arc<Named>,
}

impl Container {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind<T: Send + Sync + 'static>(&mut self, value: T) -> &mut Self {
        self.bind_arc(Arc::new(value))
    }

    pub fn bind_arc<T: Send + Sync + 'static>(&mut self, value: Arc<T>) -> &mut Self {
        Arc::make_mut(&mut self.services).insert(TypeId::of::<T>(), value);
        self
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.services
            .get(&TypeId::of::<T>())
            .cloned()
            .and_then(|service| service.downcast::<T>().ok())
    }

    pub fn resolve<T: Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        self.get::<T>().ok_or_else(|| {
            FrameworkError::Configuration(format!("service `{}` is not bound", type_name::<T>()))
        })
    }

    pub fn contains<T: Send + Sync + 'static>(&self) -> bool {
        self.services.contains_key(&TypeId::of::<T>())
    }

    /// Binds `value` under `name`, beside the unnamed instance of `T`.
    pub fn bind_named<T: Send + Sync + 'static>(
        &mut self,
        name: impl Into<String>,
        value: T,
    ) -> &mut Self {
        self.bind_named_arc(name, Arc::new(value))
    }

    pub fn bind_named_arc<T: Send + Sync + 'static>(
        &mut self,
        name: impl Into<String>,
        value: Arc<T>,
    ) -> &mut Self {
        Arc::make_mut(&mut self.named).insert((TypeId::of::<T>(), name.into()), value);
        self
    }

    /// The instance of `T` bound under `name`.
    pub fn get_named<T: Send + Sync + 'static>(&self, name: &str) -> Option<Arc<T>> {
        self.named
            .get(&(TypeId::of::<T>(), name.to_owned()))
            .cloned()
            .and_then(|service| service.downcast::<T>().ok())
    }

    pub fn resolve_named<T: Send + Sync + 'static>(
        &self,
        name: &str,
    ) -> std::result::Result<Arc<T>, NamedResourceError> {
        self.get_named::<T>(name)
            .ok_or_else(|| NamedResourceError::not_defined(type_name::<T>(), name))
    }

    /// Copies every service of `other` into this container; `other` wins on conflicts.
    pub fn extend(&mut self, other: &Container) {
        if !other.services.is_empty() {
            let services = Arc::make_mut(&mut self.services);
            for (id, service) in other.services.iter() {
                services.insert(*id, service.clone());
            }
        }
        if !other.named.is_empty() {
            let named = Arc::make_mut(&mut self.named);
            for (key, service) in other.named.iter() {
                named.insert(key.clone(), service.clone());
            }
        }
    }
}

impl Debug for Container {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Container")
            .field("services", &self.services.len())
            .field("named", &self.named.len())
            .finish()
    }
}
#[cfg(test)]
#[path = "../tests/unit/container.rs"]
mod tests;
