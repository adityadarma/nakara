use std::{collections::HashMap, sync::Arc};

use nakara_core::{Application, Configuration, Container, NamedResourceError};

use crate::{LocalStorage, Storage, StorageConfig, StorageDiskConfig};

pub type DiskFactory =
    Arc<dyn Fn(&DiskContext<'_>) -> Result<Arc<dyn Storage>, String> + Send + Sync>;

pub struct DiskContext<'a> {
    name: &'a str,
    config: &'a StorageDiskConfig,
    container: &'a Container,
}

impl<'a> DiskContext<'a> {
    pub(crate) fn new(
        name: &'a str,
        config: &'a StorageDiskConfig,
        container: &'a Container,
    ) -> Self {
        Self {
            name,
            config,
            container,
        }
    }

    pub fn name(&self) -> &'a str {
        self.name
    }

    pub fn config(&self) -> &'a StorageDiskConfig {
        self.config
    }

    pub fn container(&self) -> &'a Container {
        self.container
    }

    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        let app = self
            .container
            .get::<Application>()
            .ok_or("Application is not bound; build custom disks inside a provider lifecycle")?;
        app.config::<T>().map_err(|error| error.to_string())
    }
}

pub struct StorageManager {
    default: String,
    disks: HashMap<String, Arc<dyn Storage>>,
    kinds: HashMap<String, String>,
}

impl StorageManager {
    pub fn builder(config: StorageConfig) -> StorageManagerBuilder {
        StorageManagerBuilder {
            config,
            factories: HashMap::new(),
            errors: Vec::new(),
        }
    }

    pub fn default_name(&self) -> &str {
        &self.default
    }

    pub fn default_disk(&self) -> Arc<dyn Storage> {
        self.disks[&self.default].clone()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Storage>> {
        self.disks.get(name).cloned()
    }

    pub fn disk(&self, name: &str) -> std::result::Result<Arc<dyn Storage>, NamedResourceError> {
        self.get(name)
            .ok_or_else(|| NamedResourceError::not_defined("storage disk", name))
    }

    pub fn kind(&self, name: &str) -> Option<&str> {
        self.kinds.get(name).map(String::as_str)
    }

    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.disks.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}

pub struct StorageManagerBuilder {
    config: StorageConfig,
    factories: HashMap<String, DiskFactory>,
    errors: Vec<String>,
}

impl StorageManagerBuilder {
    pub fn extend<F>(self, kind: &str, factory: F) -> Self
    where
        F: Fn(&DiskContext<'_>) -> Result<Arc<dyn Storage>, String> + Send + Sync + 'static,
    {
        self.extend_arc(kind, Arc::new(factory))
    }

    pub(crate) fn extend_arc(mut self, kind: &str, factory: DiskFactory) -> Self {
        if built_in(kind) {
            self.errors
                .push(format!("storage driver `{kind}` is built in"));
        } else if self.factories.insert(kind.to_owned(), factory).is_some() {
            self.errors
                .push(format!("storage driver `{kind}` registered twice"));
        }
        self
    }

    pub fn build(self, container: &Container) -> Result<StorageManager, String> {
        if let Some(error) = self.errors.into_iter().next() {
            return Err(error);
        }
        self.config.validate()?;
        let mut disks = HashMap::new();
        let mut kinds = HashMap::new();
        for (name, config) in &self.config.disks {
            kinds.insert(name.clone(), config.kind().to_owned());
            let disk: Arc<dyn Storage> = match config {
                StorageDiskConfig::Local(local) => Arc::new(
                    LocalStorage::from_config(local)
                        .map_err(|error| format!("disk `{name}`: {error}"))?,
                ),
                #[cfg(feature = "s3")]
                StorageDiskConfig::S3(_) => {
                    crate::S3Storage::factory(&DiskContext::new(name, config, container))?
                }
                StorageDiskConfig::Custom(kind) => {
                    let factory = self.factories.get(kind).ok_or_else(|| {
                        format!(
                            "disk `{name}`: no driver registered for kind `{kind}`; register one with StorageProvider::extend"
                        )
                    })?;
                    factory(&DiskContext::new(name, config, container))
                        .map_err(|error| format!("disk `{name}`: {error}"))?
                }
            };
            disks.insert(name.clone(), disk);
        }
        Ok(StorageManager {
            default: self.config.default_name()?.to_owned(),
            disks,
            kinds,
        })
    }
}

fn built_in(kind: &str) -> bool {
    kind == "local" || (cfg!(feature = "s3") && kind == "s3")
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
