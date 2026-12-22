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
    unavailable: HashMap<String, String>,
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

    /// The disk `name`. A disk other than the default whose settings are
    /// invalid is `Unavailable` with the reason, not a boot failure.
    pub fn disk(&self, name: &str) -> std::result::Result<Arc<dyn Storage>, NamedResourceError> {
        if let Some(reason) = self.unavailable.get(name) {
            return Err(NamedResourceError::unavailable(
                "storage disk",
                name,
                reason.clone(),
            ));
        }
        self.get(name)
            .ok_or_else(|| NamedResourceError::not_defined("storage disk", name))
    }

    pub fn kind(&self, name: &str) -> Option<&str> {
        self.kinds.get(name).map(String::as_str)
    }

    /// Names of the disks that opened, sorted.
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
        if let Some(error) = self.errors.first() {
            return Err(error.clone());
        }
        self.config.validate()?;
        let default = self.config.default_name()?.to_owned();
        let mut disks = HashMap::new();
        let mut kinds = HashMap::new();
        let mut unavailable = HashMap::new();
        for (name, config) in &self.config.disks {
            kinds.insert(name.clone(), config.kind().to_owned());
            match self.open(name, config, container) {
                Ok(disk) => {
                    disks.insert(name.clone(), disk);
                }
                Err(error) if *name != default => {
                    unavailable.insert(name.clone(), error);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(StorageManager {
            default,
            disks,
            kinds,
            unavailable,
        })
    }

    fn open(
        &self,
        name: &str,
        config: &StorageDiskConfig,
        container: &Container,
    ) -> Result<Arc<dyn Storage>, String> {
        let wrap = |error: String| format!("disk `{name}`: {error}");
        config.validate().map_err(wrap)?;
        match config {
            StorageDiskConfig::Local(local) => Ok(Arc::new(
                LocalStorage::from_config(local).map_err(|error| wrap(error.to_string()))?,
            )),
            #[cfg(feature = "s3")]
            StorageDiskConfig::S3(_) => {
                crate::S3Storage::factory(&DiskContext::new(name, config, container)).map_err(wrap)
            }
            StorageDiskConfig::Custom(kind) => {
                let factory = self.factories.get(kind).ok_or_else(|| {
                    wrap(format!(
                        "no driver registered for kind `{kind}`; register one with StorageProvider::extend"
                    ))
                })?;
                factory(&DiskContext::new(name, config, container)).map_err(wrap)
            }
        }
    }
}

fn built_in(kind: &str) -> bool {
    kind == "local" || (cfg!(feature = "s3") && kind == "s3")
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
