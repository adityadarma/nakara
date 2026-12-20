//! Template views rendered with MiniJinja.
//!
//! `ViewConfig` names the template directory and file extension, `ViewProvider`
//! binds a `ViewManager`, and `ViewManager::render` turns a template name and
//! a serializable context into a string. With the `http` feature, `Html` is a
//! response type for handlers.

mod config;
mod error;
mod facade;
mod manager;
mod module;
#[cfg(feature = "http")]
mod response;

pub use config::ViewConfig;
pub use error::{ViewError, ViewErrorKind};
pub use facade::{View, ViewScope, render};
pub use manager::{ViewConfigurator, ViewManager, ViewManagerBuilder};
pub use minijinja;
pub use module::ViewProvider;
#[cfg(feature = "http")]
pub use response::Html;

pub mod prelude {
    #[cfg(feature = "http")]
    pub use crate::Html;
    pub use crate::{View, ViewConfig, ViewManager, ViewProvider};
}
