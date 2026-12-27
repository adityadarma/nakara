pub mod application;
pub mod command;
pub mod config;
pub mod console;
pub mod container;
pub mod env;
pub mod error;
pub mod event;
pub mod json;
pub mod module;
#[cfg(feature = "scaffold")]
pub mod scaffold;
pub mod scope;
pub mod setting;
pub mod telemetry;
pub use application::{Application, ApplicationBuilder, ApplicationConfig, ApplicationKey};
pub use chrono_tz::Tz;
pub use command::{
    BoxError, Command, CommandContext, CommandFuture, CommandResult, ProviderSelection,
};
pub use config::{Config, Configuration};
pub use console::ConsoleKernel;
pub use container::Container;
pub use error::{FrameworkError, NamedResourceError, Result};
pub use event::{EventBus, Listener, call_listener};
pub use module::{
    ExecutionMode, InitContext, Lifecycle, Provider, ProviderContext, ProviderFuture,
    RegisterContext,
};
pub use scope::{ScopedFuture, TaskScope, TaskScopes};
pub use setting::Setting;
pub use telemetry::CorrelationId;

/// Declares an application's config registry: one `module::loader` per
/// config file. It expands to `pub mod module;` for each entry and to
/// `pub fn register(builder: ApplicationBuilder) -> ApplicationBuilder`,
/// which registers every loader, so the list is written once. Attributes
/// such as `#[cfg(feature = "...")]` apply to both the module and its
/// registration. Each module appears once.
///
/// ```ignore
/// nakara::core::configs![
///     database::database,
///     cache::cache,
///     #[cfg(feature = "dynamodb")]
///     dynamodb::dynamodb_session,
///     // nakara:configs:end
/// ];
/// ```
///
/// `nakara add` inserts entries above the `nakara:configs:end` marker.
#[macro_export]
macro_rules! configs {
    ($($(#[$meta:meta])* $module:ident :: $loader:ident),* $(,)?) => {
        $($(#[$meta])* pub mod $module;)*

        /// Registers the loader of every config in this list.
        pub fn register(builder: $crate::ApplicationBuilder) -> $crate::ApplicationBuilder {
            $($(#[$meta])* let builder = builder.config($module::$loader);)*
            builder
        }
    };
}
pub mod prelude {
    pub use crate::{
        Application, ApplicationBuilder, ApplicationConfig, ApplicationKey, Command,
        CommandContext, CommandFuture, Config, Configuration, ConsoleKernel, Container,
        CorrelationId, ExecutionMode, FrameworkError, InitContext, Lifecycle, Provider,
        ProviderContext, ProviderFuture, ProviderSelection, RegisterContext, Result, Setting,
    };
}
