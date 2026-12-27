//! Template views rendered with MiniJinja.
//!
//! `ViewConfig` names the template directory and file extension, `ViewProvider`
//! binds a `ViewManager`, and `ViewManager::render` turns a template name and
//! a serializable context into a string. With the `http` feature, `Html` is a
//! response type for handlers, and `Views` renders with the data that
//! `ViewProvider::share` adds to every page.

mod config;
mod error;
mod facade;
mod manager;
mod module;
#[cfg(feature = "http")]
mod response;
#[cfg(feature = "http")]
mod views;

pub use config::ViewConfig;
pub use error::{ViewError, ViewErrorKind};
pub use facade::{View, ViewScope, render};
pub use manager::{ViewConfigurator, ViewManager, ViewManagerBuilder};
pub use minijinja;
pub use module::ViewProvider;
#[cfg(feature = "http")]
pub use response::Html;
#[cfg(feature = "http")]
pub use views::{ComposerFuture, ViewComposer, Views};

pub mod prelude {
    #[cfg(feature = "http")]
    pub use crate::{Html, Views};
    pub use crate::{View, ViewConfig, ViewManager, ViewProvider};
}
