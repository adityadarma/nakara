use nakara::core::env::{self, EnvError};
use nakara::view::ViewConfig;

pub fn view() -> Result<ViewConfig, EnvError> {
    Ok(ViewConfig {
        path: env::string("VIEW_PATH").into(),
        extension: env::string("VIEW_EXTENSION").into(),
    })
}
