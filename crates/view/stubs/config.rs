use nakara::core::env::{self, EnvError};
use nakara::view::ViewConfig;

/// Templates are read from `VIEW_PATH` (default `views`).
/// `ViewManager::render("emails.welcome", ..)` loads `emails/welcome.<VIEW_EXTENSION>`.
pub fn view() -> Result<ViewConfig, EnvError> {
    Ok(ViewConfig::new()
        .path(env::string("VIEW_PATH"))
        .extension(env::string("VIEW_EXTENSION")))
}
