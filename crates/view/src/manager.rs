use std::sync::Arc;

use minijinja::Environment;
use serde::Serialize;

use crate::{ViewConfig, ViewError, ViewErrorKind};

/// Adds filters, functions, or globals to the MiniJinja environment.
pub type ViewConfigurator = Arc<dyn Fn(&mut Environment<'static>) + Send + Sync>;

pub struct ViewManager {
    environment: Environment<'static>,
    extension: String,
}

impl ViewManager {
    pub fn builder(config: ViewConfig) -> ViewManagerBuilder {
        ViewManagerBuilder {
            config,
            templates: Vec::new(),
            configurators: Vec::new(),
        }
    }

    /// Renders `name`, for example `"emails.welcome"` for `emails/welcome.html`.
    pub fn render<S: Serialize>(&self, name: &str, context: S) -> Result<String, ViewError> {
        let file = template_file(name, &self.extension)?;
        let template = self.environment.get_template(&file)?;
        Ok(template.render(context)?)
    }

    /// True when the template is registered in memory or readable from the template path.
    pub fn exists(&self, name: &str) -> bool {
        template_file(name, &self.extension)
            .ok()
            .is_some_and(|file| self.environment.get_template(&file).is_ok())
    }

    pub fn environment(&self) -> &Environment<'static> {
        &self.environment
    }

    #[cfg(feature = "http")]
    /// Renders `name` as an HTML response; failures become a generic 500 and are logged.
    pub fn html<S: Serialize>(
        &self,
        name: &str,
        context: S,
    ) -> Result<crate::Html, nakara_http::HttpError> {
        self.render(name, context)
            .map(crate::Html)
            .map_err(nakara_http::HttpError::internal)
    }
}

pub struct ViewManagerBuilder {
    config: ViewConfig,
    templates: Vec<(String, String)>,
    configurators: Vec<ViewConfigurator>,
}

impl ViewManagerBuilder {
    /// Registers a template from memory. It wins over a file with the same name.
    pub fn template(mut self, name: impl Into<String>, source: impl Into<String>) -> Self {
        self.templates.push((name.into(), source.into()));
        self
    }

    pub fn configure<F>(mut self, configure: F) -> Self
    where
        F: Fn(&mut Environment<'static>) + Send + Sync + 'static,
    {
        self.configurators.push(Arc::new(configure));
        self
    }

    pub(crate) fn configure_arc(mut self, configure: ViewConfigurator) -> Self {
        self.configurators.push(configure);
        self
    }

    pub fn build(self) -> Result<ViewManager, ViewError> {
        let invalid = |message: String| ViewError::new(ViewErrorKind::Render, message);
        let path = self.config.resolved_path().map_err(invalid)?;
        let extension = self.config.resolved_extension().map_err(invalid)?;
        let mut environment = Environment::new();
        environment.set_loader(minijinja::path_loader(path));
        for (name, source) in self.templates {
            let file = template_file(&name, &extension)?;
            environment.add_template_owned(file, source)?;
        }
        for configure in &self.configurators {
            configure(&mut environment);
        }
        Ok(ViewManager {
            environment,
            extension,
        })
    }
}

/// `emails.welcome` becomes `emails/welcome.html`. Segments may only contain
/// `a-z A-Z 0-9 _ -`, so a name can never leave the template directory.
pub(crate) fn template_file(name: &str, extension: &str) -> Result<String, ViewError> {
    let valid = !name.is_empty()
        && name.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        });
    if !valid {
        return Err(ViewError::new(
            ViewErrorKind::InvalidName,
            "invalid template name",
        ));
    }
    Ok(format!("{}.{extension}", name.replace('.', "/")))
}

#[cfg(test)]
#[path = "../tests/unit/manager.rs"]
mod tests;
