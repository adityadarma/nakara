use nakara_core::{Configuration, Setting};

const DEFAULT_PATH: &str = "views";
const DEFAULT_EXTENSION: &str = "html";

/// Where templates live and which extension a template name resolves to.
///
/// `ViewManager::render("emails.welcome", ..)` reads
/// `<path>/emails/welcome.<extension>`. MiniJinja chooses HTML escaping from
/// that extension: `html`, `htm`, and `xml` are escaped, other extensions are not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewConfig {
    pub path: Setting<String>,
    pub extension: Setting<String>,
}

impl ViewConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn path(mut self, path: impl Into<Setting<String>>) -> Self {
        self.path = path.into();
        self
    }

    pub fn extension(mut self, extension: impl Into<Setting<String>>) -> Self {
        self.extension = extension.into();
        self
    }

    pub fn resolved_path(&self) -> Result<String, String> {
        self.path
            .resolve(DEFAULT_PATH.to_owned())
            .map_err(|error| error.to_string())
    }

    pub fn resolved_extension(&self) -> Result<String, String> {
        self.extension
            .resolve(DEFAULT_EXTENSION.to_owned())
            .map_err(|error| error.to_string())
    }
}

impl Configuration for ViewConfig {
    fn validate(&self) -> Result<(), String> {
        if self.resolved_path()?.trim().is_empty() {
            return Err("view path must not be empty".into());
        }
        let extension = self.resolved_extension()?;
        let valid = !extension.is_empty()
            && extension.len() <= 16
            && extension
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
        if !valid {
            return Err(
                "view extension must be 1-16 characters of a-z or 0-9, without a dot".into(),
            );
        }
        Ok(())
    }
}
