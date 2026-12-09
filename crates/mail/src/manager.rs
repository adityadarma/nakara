use std::{collections::HashMap, sync::Arc};

use nakara_core::{Application, Configuration, Container, NamedResourceError};

#[cfg(feature = "sendmail")]
use crate::SendmailMailer;
#[cfg(feature = "smtp")]
use crate::SmtpMailer;
use crate::{ArrayMailer, FailMailer, LogMailer, MailConfig, MailTransport, MailerConfig};

pub type MailerFactory =
    Arc<dyn Fn(&MailerContext<'_>) -> Result<Arc<dyn MailTransport>, String> + Send + Sync>;

pub struct MailerContext<'a> {
    name: &'a str,
    config: &'a MailerConfig,
    container: &'a Container,
}

impl<'a> MailerContext<'a> {
    pub fn name(&self) -> &'a str {
        self.name
    }
    pub fn config(&self) -> &'a MailerConfig {
        self.config
    }
    pub fn container(&self) -> &'a Container {
        self.container
    }
    pub fn app_config<T: Configuration>(&self) -> Result<Arc<T>, String> {
        self.container
            .get::<Application>()
            .ok_or_else(|| "Application is not bound".to_owned())?
            .config::<T>()
            .map_err(|_| "application configuration unavailable".to_owned())
    }
}

pub struct MailManager {
    default: String,
    mailers: HashMap<String, Arc<dyn MailTransport>>,
}

impl MailManager {
    pub fn builder(config: MailConfig) -> MailManagerBuilder {
        MailManagerBuilder {
            config,
            factories: HashMap::new(),
            errors: Vec::new(),
        }
    }
    pub fn default_name(&self) -> &str {
        &self.default
    }
    pub fn default_mailer(&self) -> Arc<dyn MailTransport> {
        self.mailers[&self.default].clone()
    }
    pub fn mailer(&self, name: &str) -> Result<Arc<dyn MailTransport>, NamedResourceError> {
        self.mailers
            .get(name)
            .cloned()
            .ok_or_else(|| NamedResourceError::not_defined("mail transport", name))
    }
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<_> = self.mailers.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }
}

pub struct MailManagerBuilder {
    config: MailConfig,
    factories: HashMap<String, MailerFactory>,
    errors: Vec<String>,
}

impl MailManagerBuilder {
    pub fn extend<F>(self, kind: &str, factory: F) -> Self
    where
        F: Fn(&MailerContext<'_>) -> Result<Arc<dyn MailTransport>, String> + Send + Sync + 'static,
    {
        self.extend_arc(kind, Arc::new(factory))
    }

    pub(crate) fn extend_arc(mut self, kind: &str, factory: MailerFactory) -> Self {
        if !crate::config::valid_name(kind)
            || ["smtp", "sendmail", "log", "array", "fail"].contains(&kind)
        {
            self.errors.push("invalid or built-in mailer kind".into());
        } else if self.factories.insert(kind.to_owned(), factory).is_some() {
            self.errors.push("mailer kind registered twice".into());
        }
        self
    }

    pub fn build(self, container: &Container) -> Result<MailManager, String> {
        if let Some(error) = self.errors.first() {
            return Err(error.clone());
        }
        self.config.validate()?;
        let mut mailers: HashMap<String, Arc<dyn MailTransport>> = HashMap::new();
        for (name, config) in &self.config.mailers {
            let mailer: Arc<dyn MailTransport> = match config {
                #[cfg(feature = "smtp")]
                MailerConfig::Smtp(config) => Arc::new(SmtpMailer::new(config)?),
                #[cfg(feature = "sendmail")]
                MailerConfig::Sendmail(config) => Arc::new(SendmailMailer::new(config)?),
                MailerConfig::Log => Arc::new(LogMailer),
                MailerConfig::Array => Arc::new(ArrayMailer::new()),
                MailerConfig::Fail => Arc::new(FailMailer),
                MailerConfig::Custom(kind) => {
                    let factory = self
                        .factories
                        .get(kind)
                        .ok_or_else(|| "custom mailer kind is not registered".to_owned())?;
                    factory(&MailerContext {
                        name,
                        config,
                        container,
                    })
                    .map_err(|_| "custom mailer factory failed".to_owned())?
                }
            };
            mailers.insert(name.clone(), mailer);
        }
        Ok(MailManager {
            default: self.config.default_name()?.to_owned(),
            mailers,
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
